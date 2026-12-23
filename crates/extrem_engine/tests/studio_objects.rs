//! Objects modelled on demand, through the same local server a model uses.
use serde_json::{Value, json};
use std::ffi::OsStr;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

struct Scratch(PathBuf);

impl Scratch {
    fn new(label: &str) -> Self {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("extrem-{label}-{}-{stamp}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        Self(dir)
    }

    fn project(&self) -> PathBuf {
        self.0.join("ExtremStudio").join("Projets").join("Essai")
    }

    fn scenes(&self) -> Vec<String> {
        let mut paths: Vec<_> = std::fs::read_dir(self.project().join("Scenes"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension() == Some(OsStr::new("ron")))
            .collect();
        paths.sort();
        paths
            .iter()
            .map(|p| std::fs::read_to_string(p).unwrap())
            .collect()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn example(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

fn door() -> Value {
    example(include_str!("../forge/exemples/porte.json"))
}

/// Calls the tools in order and returns their results.
fn drive(scratch: &Scratch, modeler: Option<&str>, calls: &[(&str, Value)]) -> Vec<Value> {
    let mut command = Command::new(env!("CARGO_BIN_EXE_studio"));
    command
        .arg("--mcp")
        .env("HOME", &scratch.0)
        .env("USERPROFILE", &scratch.0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(path) = modeler {
        command.env("EXTREM_BLENDER", path);
    }
    let mut child = command.spawn().unwrap();
    let mut input = child.stdin.take().unwrap();
    let hello = json!({"jsonrpc":"2.0","id":0,"method":"initialize","params":{
        "protocolVersion":"2025-11-25","capabilities":{},
        "clientInfo":{"name":"studio-object-tests","version":"1"}}});
    writeln!(input, "{hello}").unwrap();
    writeln!(
        input,
        "{}",
        json!({"jsonrpc":"2.0","method":"notifications/initialized"})
    )
    .unwrap();
    for (i, (name, arguments)) in calls.iter().enumerate() {
        let call = json!({"jsonrpc":"2.0","id":i + 1,"method":"tools/call",
                          "params":{"name":name,"arguments":arguments}});
        writeln!(input, "{call}").unwrap();
    }
    drop(input);
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let replies: Vec<Value> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .skip(1)
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    assert_eq!(replies.len(), calls.len());
    replies.into_iter().map(|r| r["result"].clone()).collect()
}

fn text(result: &Value) -> &str {
    result["content"][0]["text"].as_str().unwrap()
}

#[test]
fn without_the_modeler_the_refusal_explains_and_nothing_is_written() {
    let scratch = Scratch::new("objects-absent");
    let absent = scratch.0.join("absent").join("blender.exe");
    let results = drive(
        &scratch,
        absent.to_str(),
        &[
            ("world_create", json!({"name":"Essai","template":"prairie"})),
            ("object_guide", json!({})),
            ("object_preview", json!({"object": door()})),
            ("object_create", json!({"project":"Essai","object":door()})),
            ("object_create", json!({"project":"Autre","object":door()})),
        ],
    );
    let guide = &results[1]["structuredContent"];
    assert_eq!(guide["modeler"]["ready"], false);
    assert_eq!(guide["projects"], json!(["Essai"]));
    let summary = &results[2]["structuredContent"];
    assert_eq!(summary["valid"], true, "a plan is checked without it");
    assert_eq!(results[3]["isError"], true);
    assert!(
        text(&results[3]).contains("EXTREM_BLENDER"),
        "{}",
        text(&results[3])
    );
    assert_eq!(results[4]["isError"], true);
    assert!(text(&results[4]).contains("Essai"), "{}", text(&results[4]));
    let assets = scratch.project().join("Assets");
    assert!(!assets.exists() || std::fs::read_dir(assets).unwrap().next().is_none());
    assert_eq!(scratch.scenes().len(), 1);
}

/// Run by the `Objects On Demand` workflow, which installs the modeler.
#[test]
#[ignore = "needs the modelling application installed on this machine"]
fn a_requested_object_reaches_the_scene_animated() {
    let scratch = Scratch::new("objects");
    let mill = example(include_str!("../forge/exemples/moulin.json"));
    let results = drive(
        &scratch,
        None,
        &[
            ("world_create", json!({"name":"Essai","template":"prairie"})),
            ("object_guide", json!({})),
            (
                "object_create",
                json!({"project":"Essai","object":door(),"place":{"x":0,"z":2}}),
            ),
            (
                "object_create",
                json!({"project":"Essai","object":mill,"place":{"x":-4,"z":-2,"rotation":20}}),
            ),
        ],
    );
    let guide = &results[1]["structuredContent"];
    assert_eq!(guide["modeler"]["ready"], true, "{}", guide["modeler"]);
    println!("{}", guide["modeler"]["detail"]);
    for result in &results[2..] {
        assert_ne!(result["isError"], true, "{}", text(result));
        let value = &result["structuredContent"];
        println!("{value}");
        assert_eq!(value["placed"]["error"], Value::Null);
        assert_eq!(value["animations"].as_array().unwrap().len(), 1);
        let file = value["file"].as_str().unwrap();
        let glb = std::fs::read(scratch.project().join("Assets").join(file)).unwrap();
        let model = extrem_engine::animated_object::ObjectModel::from_glb(&glb).unwrap();
        assert!(model.is_described());
        assert_eq!(model.asset().clips.len(), 1);
        assert!(value["source"].is_string(), "editable source kept");
        let pictures = result["content"].as_array().unwrap();
        assert!(pictures.iter().any(|c| c["mimeType"] == "image/png"));
    }
    let scenes = scratch.scenes();
    assert_eq!(scenes.len(), 3, "one new version per placed object");
    if let Ok(folder) = std::env::var("EXTREM_OBJECT_EVIDENCE") {
        for (i, result) in results[2..].iter().enumerate() {
            let file = result["structuredContent"]["file"].as_str().unwrap();
            let from = scratch.project().join("Assets").join(file);
            std::fs::copy(from, PathBuf::from(&folder).join(format!("objet-{i}.glb"))).unwrap();
        }
    }
}
