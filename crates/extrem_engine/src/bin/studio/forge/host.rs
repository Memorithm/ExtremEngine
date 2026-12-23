//! Finds the 3D modelling application installed by the person and runs the
//! modelling script in it, without a window, a network or a user profile.
use super::super::Result;
use std::ffi::OsString;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Variable that names the executable when it is not in a usual place.
pub(super) const VARIABLE: &str = "EXTREM_BLENDER";
const OLDEST: (u32, u32) = (4, 0);
const SCRIPT_NAME: &str = "atelier_objet.py";
const SCRIPT_CHECK: u64 = fingerprint(include_bytes!("../../../../forge/atelier_objet.py"));
const PROBE_LIMIT: Duration = Duration::from_secs(60);
const BUILD_LIMIT: Duration = Duration::from_secs(300);
const LOG_LIMIT: u64 = 256 * 1024;

/// Detects a script from another version. It is not an authentication.
const fn fingerprint(data: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    let mut i = 0;
    while i < data.len() {
        hash = (hash ^ data[i] as u64).wrapping_mul(0x100_0000_01b3);
        i += 1;
    }
    hash
}

#[derive(Clone, Debug)]
pub(super) struct Host {
    program: PathBuf,
    pub version: (u32, u32),
    pub label: String,
}

fn missing() -> String {
    format!(
        "Blender est introuvable. Installez-le depuis https://www.blender.org/download/ \
         (version {}.{} ou plus récente). S’il est déjà installé ailleurs, donnez le chemin \
         complet de l’exécutable dans la variable d’environnement {VARIABLE}, \
         puis relancez le serveur.",
        OLDEST.0, OLDEST.1
    )
}

/// Subfolders of `parent` that hold the executable, most recent name first.
fn installed(parent: &Path, file: &str) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(parent) else {
        return Vec::new();
    };
    let mut found: Vec<(Vec<u32>, PathBuf)> = entries
        .take(256)
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            if !name.to_ascii_lowercase().starts_with("blender") {
                return None;
            }
            let numbers = name
                .split(|c: char| !c.is_ascii_digit())
                .filter_map(|n| n.parse().ok())
                .collect();
            let path = entry.path().join(file);
            path.is_file().then_some((numbers, path))
        })
        .collect();
    found.sort_by(|a, b| b.cmp(a));
    found.into_iter().map(|(_, path)| path).collect()
}

fn candidates() -> Vec<PathBuf> {
    let file = if cfg!(windows) {
        "blender.exe"
    } else {
        "blender"
    };
    let mut paths = Vec::new();
    if cfg!(windows) {
        for base in ["ProgramFiles", "ProgramW6432", "ProgramFiles(x86)"] {
            if let Some(base) = std::env::var_os(base).map(PathBuf::from) {
                paths.extend(installed(&base.join("Blender Foundation"), file));
                paths.push(base.join(r"Steam\steamapps\common\Blender").join(file));
            }
        }
        if let Some(base) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
            paths.extend(installed(&base.join(r"Programs\Blender Foundation"), file));
        }
    } else if cfg!(target_os = "macos") {
        paths.push("/Applications/Blender.app/Contents/MacOS/Blender".into());
    }
    // Relative entries would let the current folder choose the program.
    if let Some(list) = std::env::var_os("PATH") {
        paths.extend(
            std::env::split_paths(&list)
                .filter(|p| p.is_absolute())
                .map(|p| p.join(file)),
        );
    }
    if !cfg!(windows) {
        paths.extend(installed(Path::new("/opt"), file));
        paths.push("/snap/bin/blender".into());
    }
    paths
}

fn parse_version(text: &str) -> Option<(u32, u32)> {
    let version = text
        .lines()
        .find_map(|l| l.trim().strip_prefix("Blender "))?;
    let mut numbers = version
        .split(|c: char| !c.is_ascii_digit())
        .map(str::parse::<u32>);
    Some((numbers.next()?.ok()?, numbers.next()?.ok()?))
}

/// Scratch folder removed with everything the modelling left in it.
pub(super) struct Workspace(PathBuf);

impl Workspace {
    pub fn new() -> Result<Self> {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("extrem-forge-{}-{stamp}", std::process::id()));
        std::fs::create_dir(&dir)?;
        Ok(Self(dir))
    }

    pub fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Runs a process to its end with its output in a file, never in ours: the
/// server's own output carries the protocol.
fn run(mut command: Command, space: &Workspace, limit: Duration) -> Result<(bool, String)> {
    let path = space.file("journal.txt");
    let log = File::create(&path)?;
    command
        .current_dir(&space.0)
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log);
    // The person's modelling scripts and settings must not take part.
    for variable in [
        "BLENDER_USER_RESOURCES",
        "BLENDER_USER_CONFIG",
        "BLENDER_USER_SCRIPTS",
        "BLENDER_USER_EXTENSIONS",
        "PYTHONPATH",
        "PYTHONHOME",
        "PYTHONSTARTUP",
    ] {
        command.env_remove(variable);
    }
    command.env("BLENDER_USER_RESOURCES", space.file("profil"));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command.spawn()?;
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if start.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!(
                "La modélisation a dépassé {} secondes et a été arrêtée. Simplifiez l’objet.",
                limit.as_secs()
            )
            .into());
        }
        std::thread::sleep(Duration::from_millis(40));
    };
    let mut bytes = Vec::new();
    File::open(path)?.take(LOG_LIMIT).read_to_end(&mut bytes)?;
    Ok((
        status.success(),
        String::from_utf8_lossy(&bytes).into_owned(),
    ))
}

impl Host {
    pub fn find() -> Result<Self> {
        if let Some(path) = std::env::var_os(VARIABLE).filter(|p| !p.is_empty()) {
            let path = PathBuf::from(path);
            if !path.is_absolute() || !path.is_file() {
                return Err(format!(
                    "{VARIABLE} doit donner le chemin complet de l’exécutable de Blender, \
                     par exemple C:\\Program Files\\Blender Foundation\\Blender 5.2\\blender.exe"
                )
                .into());
            }
            return Self::probe(path);
        }
        let mut refusal = None;
        for path in candidates().into_iter().filter(|p| p.is_file()) {
            match Self::probe(path) {
                Ok(host) => return Ok(host),
                Err(e) => refusal = refusal.or(Some(e)),
            }
        }
        Err(refusal.unwrap_or_else(|| missing().into()))
    }

    fn probe(program: PathBuf) -> Result<Self> {
        let space = Workspace::new()?;
        let mut command = Command::new(&program);
        command.arg("--version");
        let (ok, text) = run(command, &space, PROBE_LIMIT)
            .map_err(|e| format!("{} ne démarre pas : {e}", program.display()))?;
        let version = parse_version(&text)
            .filter(|_| ok)
            .ok_or_else(|| format!("{} n’est pas un Blender utilisable", program.display()))?;
        if version < OLDEST {
            return Err(format!(
                "Blender {}.{} est trop ancien, il faut la version {}.{} ou plus récente",
                version.0, version.1, OLDEST.0, OLDEST.1
            )
            .into());
        }
        Ok(Self {
            program,
            version,
            label: format!("Blender {}.{}", version.0, version.1),
        })
    }

    /// Runs the modelling script on files of the workspace.
    pub fn model(&self, space: &Workspace, arguments: &[OsString]) -> Result<()> {
        let script = script()?;
        let mut command = Command::new(&self.program);
        command.args(["--background", "--factory-startup", "--disable-autoexec"]);
        if self.version >= (4, 2) {
            command.arg("--offline-mode");
        }
        command.args(["--python-exit-code", "3", "--python"]);
        command.arg(script).arg("--").args(arguments);
        let (ok, log) = run(command, space, BUILD_LIMIT)?;
        if ok && log.lines().any(|l| l.trim() == "EXTREM_OBJET_OK") {
            return Ok(());
        }
        let reason = log
            .lines()
            .rev()
            .find_map(|l| l.trim().strip_prefix("EXTREM_OBJET_ERREUR "))
            .map(|l| l.chars().take(400).collect::<String>())
            .unwrap_or_else(|| {
                let tail: Vec<&str> = log.lines().rev().take(4).collect();
                let tail: Vec<&str> = tail.into_iter().rev().collect();
                tail.join(" / ").chars().take(400).collect()
            });
        Err(format!("La modélisation a échoué : {reason}").into())
    }
}

/// The script installed with the Studio, or the one of the source tree.
fn script() -> Result<PathBuf> {
    let beside = std::env::current_exe()?
        .parent()
        .map(|dir| dir.join("forge").join(SCRIPT_NAME));
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("forge")
        .join(SCRIPT_NAME);
    let path = beside
        .into_iter()
        .chain([source])
        .find(|p| p.is_file())
        .ok_or("Le dossier forge est absent à côté de Studio, réinstallez Extrem Studio")?;
    let mut bytes = Vec::new();
    File::open(&path)?.take(1 << 20).read_to_end(&mut bytes)?;
    if fingerprint(&bytes) != SCRIPT_CHECK {
        return Err(
            "Le script de modélisation ne correspond pas à cette version de Studio, réinstallez-la"
                .into(),
        );
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_read_from_the_first_matching_line() {
        assert_eq!(parse_version("warning\nBlender 5.2.6 LTS\n"), Some((5, 2)));
        assert_eq!(parse_version("Blender 4.0.2\n\tbuild date"), Some((4, 0)));
        assert_eq!(parse_version("other 5.2"), None);
    }

    #[test]
    fn the_newest_installation_comes_first() -> Result<()> {
        let space = Workspace::new()?;
        for name in ["Blender 4.5", "Blender 5.10", "Blender 5.2", "Autre 9.0"] {
            std::fs::create_dir(space.file(name))?;
            std::fs::write(space.file(name).join("app"), b"")?;
        }
        let found = installed(&space.0, "app");
        let names: Vec<_> = found
            .iter()
            .map(|p| p.parent().unwrap().file_name().unwrap().to_str().unwrap())
            .collect();
        assert_eq!(names, ["Blender 5.10", "Blender 5.2", "Blender 4.5"]);
        Ok(())
    }

    #[test]
    fn the_script_of_this_version_is_found() -> Result<()> {
        assert!(script()?.is_file());
        Ok(())
    }
}
