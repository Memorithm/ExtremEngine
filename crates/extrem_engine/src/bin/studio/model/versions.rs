//! Resolve scene revisions by their recorded name, never by a changing row number.
use std::io::{Error, Result, Write};
use std::path::Path;

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct Revision {
    stamp: u128,
    name: String,
}

fn visit(dir: &Path, mut accept: impl FnMut(Revision) -> Result<()>) -> Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let Ok(name) = entry?.file_name().into_string() else {
            continue;
        };
        let Some(stamp) = name
            .strip_prefix("studio-")
            .and_then(|s| s.strip_suffix(".ron"))
            .and_then(|s| s.parse::<u128>().ok())
        else {
            continue;
        };
        accept(Revision { stamp, name })?;
    }
    Ok(())
}

pub(crate) fn list(dir: &Path) -> Result<Vec<Revision>> {
    let mut items = Vec::new();
    visit(dir, |item| {
        if items.len() >= 16_384 {
            return Err(Error::other(
                "Historique trop long, archivez les anciennes versions",
            ));
        }
        items.push(item);
        Ok(())
    })?;
    items.sort_unstable_by(|a, b| b.cmp(a));
    Ok(items)
}

fn highest(dir: &Path) -> Result<Option<Revision>> {
    let mut best = None;
    visit(dir, |item| {
        if best.as_ref().is_none_or(|r| r < &item) {
            best = Some(item);
        }
        Ok(())
    })?;
    Ok(best)
}

pub(crate) fn latest(dir: &Path) -> Result<Revision> {
    highest(dir)?.ok_or_else(|| Error::other("Aucune version"))
}

// Keep the next save discoverable even if the clock goes backwards. The
// caller still creates the file exclusively to guard concurrent writers.
pub(crate) fn next_name(dir: &Path, now: u128) -> Result<String> {
    let stamp = match highest(dir)? {
        Some(previous) if previous.stamp >= now => previous
            .stamp
            .checked_add(1)
            .ok_or_else(|| Error::other("Identifiant de version épuisé"))?,
        _ => now,
    };
    Ok(format!("studio-{stamp}.ron"))
}

pub(crate) const MAX_BYTES: usize = 1_048_576;

pub(crate) fn publish(dir: &Path, now: u128, data: &[u8]) -> Result<String> {
    if data.len() > MAX_BYTES {
        return Err(Error::other("Scène trop grande pour être rechargée"));
    }
    publish_with(dir, now, |file| file.write_all(data))
}

fn publish_with(
    dir: &Path,
    now: u128,
    write: impl FnOnce(&mut std::fs::File) -> Result<()>,
) -> Result<String> {
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};
    static SERIAL: AtomicU64 = AtomicU64::new(0);

    let name = next_name(dir, now)?;
    let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
    let temp = dir.join(format!(".{name}.{}.{serial}.partial", std::process::id()));
    let mut file = fs::File::create_new(&temp)?;
    let written = write(&mut file).and_then(|_| file.sync_all());
    drop(file);
    // A rename can overwrite a concurrent save. Link only after closing the
    // complete file and never fall back to writing into the visible history.
    let published = written.and_then(|_| fs::hard_link(&temp, dir.join(&name)));
    let _ = fs::remove_file(temp);
    published?;
    Ok(name)
}

impl Revision {
    pub(super) fn filename(&self) -> &str {
        &self.name
    }

    pub(crate) fn date(&self) -> String {
        let seconds = self.stamp / 1_000_000_000;
        if seconds >= 253_402_300_800 {
            return "Date hors plage".into();
        }
        let mut days = (seconds / 86_400) as u32;
        let mut year = 1970u32;
        let leap =
            |y: u32| y.is_multiple_of(4) && (!y.is_multiple_of(100) || y.is_multiple_of(400));
        loop {
            let duration = 365 + u32::from(leap(year));
            if days < duration {
                break;
            }
            days -= duration;
            year += 1;
        }
        let mut month = 1;
        for duration in [
            31,
            28 + u32::from(leap(year)),
            31,
            30,
            31,
            30,
            31,
            31,
            30,
            31,
            30,
            31,
        ] {
            if days < duration {
                break;
            }
            days -= duration;
            month += 1;
        }
        format!(
            "{:02}/{month:02}/{year}    {:02}:{:02}:{:02} UTC",
            days + 1,
            seconds / 3600 % 24,
            seconds / 60 % 60,
            seconds % 60
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn revision_dates_include_leap_days_and_bound_extreme_stamps() {
        let date = |s: u128| {
            Revision {
                stamp: s * 1_000_000_000,
                name: String::new(),
            }
            .date()
        };
        assert_eq!(date(0), "01/01/1970    00:00:00 UTC");
        assert_eq!(date(951_782_400), "29/02/2000    00:00:00 UTC");
        assert_eq!(date(4_107_542_400), "01/03/2100    00:00:00 UTC");
        assert_eq!(date(253_402_300_799), "31/12/9999    23:59:59 UTC");
        assert_eq!(date(253_402_300_800), "Date hors plage");
    }
    fn scratch() -> Result<std::path::PathBuf> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(Error::other)?
            .as_nanos();
        for _ in 0..32 {
            let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "extrem-revisions-{}-{stamp}-{sequence}",
                std::process::id(),
            ));
            match std::fs::create_dir(&dir) {
                Ok(()) => return Ok(dir),
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => (),
                Err(err) => return Err(err),
            }
        }
        Err(Error::other("dossier de test unique indisponible"))
    }

    #[test]
    fn interrupted_save_never_becomes_latest() -> Result<()> {
        let dir = scratch()?;
        let original = publish(&dir, 1, b"original")?;
        let failed = publish_with(&dir, 2, |file| {
            file.write_all(b"partial")?;
            assert_eq!(latest(&dir)?.filename(), original);
            assert_eq!(list(&dir)?.len(), 1);
            Err(Error::other("interrupted"))
        });
        assert!(failed.is_err());
        assert_eq!(std::fs::read_dir(&dir)?.count(), 1);
        assert_eq!(std::fs::read(dir.join(original))?, b"original");
        std::fs::remove_dir_all(dir)
    }

    #[test]
    fn competing_save_cannot_replace_the_first_published_copy() -> Result<()> {
        let dir = scratch()?;
        let late = publish_with(&dir, 5, |file| {
            file.write_all(b"late")?;
            publish(&dir, 5, b"first")?;
            Ok(())
        });
        assert_eq!(late.unwrap_err().kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read_dir(&dir)?.count(), 1);
        assert_eq!(std::fs::read(dir.join(latest(&dir)?.filename()))?, b"first");
        assert_eq!(publish(&dir, 5, b"retry")?, "studio-6.ron");
        std::fs::remove_dir_all(dir)
    }

    #[test]
    fn save_respects_the_reader_byte_limit() -> Result<()> {
        let dir = scratch()?;
        publish(&dir, 1, &vec![0; MAX_BYTES])?;
        assert!(publish(&dir, 2, &vec![0; MAX_BYTES + 1]).is_err());
        assert_eq!(latest(&dir)?.filename(), "studio-1.ron");
        std::fs::remove_dir_all(dir)
    }

    #[test]
    fn history_uses_numeric_order_and_preserves_every_original() -> Result<()> {
        let dir = scratch()?;
        for name in [
            "studio-9.ron",
            "studio-100.ron",
            "draft.ron",
            "studio-a.ron",
            "studio-21.ron.partial",
        ] {
            std::fs::write(dir.join(name), name)?;
        }
        let items = list(&dir)?;
        assert_eq!(items.len(), 2);
        assert_eq!(items[0], latest(&dir)?);
        assert_eq!(items[1].filename(), "studio-9.ron");
        assert_eq!(next_name(&dir, 90)?, "studio-101.ron");
        assert_eq!(next_name(&dir, 190)?, "studio-190.ron");
        std::fs::write(dir.join(format!("studio-{}.ron", u128::MAX)), "")?;
        assert!(next_name(&dir, 100).is_err());
        assert_eq!(std::fs::read_dir(&dir)?.count(), 6);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }
}
