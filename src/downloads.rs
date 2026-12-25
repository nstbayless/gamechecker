//! Where the databases come from, whether there are newer ones, and fetching them.
use crate::{database, hubs, retroachievements};
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Serialize, Clone, Debug)]
pub struct Source {
    pub id: String,
    pub name: String,
    /// What `update` downloads; for RetroAchievements one address per system.
    pub url: String,
    pub homepage: String,
    /// Where the converted database is kept.
    pub path: PathBuf,
    pub required: bool,
    /// Needs a RetroAchievements web API key (see `set_retroachievements_key`).
    pub needs_key: bool,
    /// Date of the installed copy, seconds since 1970; None if there is none.
    pub installed: Option<i64>,
}

fn mtime(p: &Path) -> Option<i64> {
    let t = std::fs::metadata(p).ok()?.modified().ok()?;
    Some(t.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs() as i64)
}

pub fn sources(db: &Path, ra: &Path) -> Vec<Source> {
    vec![
        Source {
            id: "libretro".into(), name: "libretro database (No-Intro, Redump, TOSEC, MAME, FBNeo)".into(), url: database::URL.into(),
            homepage: "https://github.com/libretro/libretro-database".into(), path: db.into(), required: true, needs_key: false,
            installed: mtime(db),
        },
        Source {
            id: "retroachievements".into(), name: "RetroAchievements hash library".into(), url: retroachievements::URL.into(),
            homepage: "https://retroachievements.org".into(), path: ra.into(), required: false, needs_key: false,
            installed: mtime(ra),
        },
        Source {
            id: "retroachievements-hubs".into(), name: "RetroAchievements hubs (series, genres, developers, publishers, licenses, hacks)".into(), url: hubs::API_URL.into(),
            homepage: "https://retroachievements.org".into(), path: hubs::default_path(ra), required: false, needs_key: true,
            installed: mtime(&hubs::default_path(ra)),
        },
    ]
}

impl Source {
    /// Asks the server. None if it does not say how new its copy is (RetroAchievements).
    #[cfg(feature = "download")]
    pub fn update_available(&self) -> crate::Result<Option<bool>> {
        let Some(installed) = self.installed else { return Ok(Some(true)) };
        if self.id != "libretro" {
            return Ok(None);
        }
        let h = crate::web::head(&self.url)?;
        Ok(h.last_modified.as_deref().and_then(crate::web::parse_http_date).map(|d| d > installed))
    }
}

/// Download and convert one source by id ("libretro", "retroachievements",
/// "retroachievements-hubs"), or all with None; all leaves out the hubs if no RetroAchievements
/// key is set. The old copy stays until the new one is complete.
#[cfg(feature = "download")]
pub fn update(source: Option<&str>, db: &Path, ra: &Path, log: &mut dyn FnMut(&str)) -> crate::Result<()> {
    let all = ["libretro", "retroachievements", "retroachievements-hubs"];
    if let Some(s) = source.filter(|s| !all.contains(s)) {
        return Err(crate::Error::Other(format!("unknown source {s:?}; there are: {}", all.join(", "))));
    }
    if source.is_none_or(|s| s == "libretro") {
        std::fs::create_dir_all(db.parent().unwrap_or(Path::new(".")))?;
        let archive = db.with_extension("sqlite.download");
        log(&format!("downloading {} ...", database::URL));
        let result = (|| {
            let date = crate::web::download(database::URL, &archive)?;
            log("converting ...");
            let n = database::build(&archive, db)?;
            log(&format!("{n} entries"));
            if let Some(t) = date.as_deref().and_then(crate::web::parse_http_date) {
                let when = std::time::UNIX_EPOCH + std::time::Duration::from_secs(t as u64);
                let _ = std::fs::File::options().write(true).open(db).and_then(|f| f.set_modified(when));
            }
            Ok::<_, crate::Error>(())
        })();
        let _ = std::fs::remove_file(&archive);
        result?;
    }
    if source.is_none_or(|s| s == "retroachievements") {
        let n = retroachievements::update(ra, &mut |i, n| log(&format!("RetroAchievements: system {i} of {n}")))?;
        log(&format!("{n} RetroAchievements hashes"));
    }
    if source == Some("retroachievements-hubs") || (source.is_none() && hubs::key().is_some()) {
        let n = hubs::update(&hubs::default_path(ra), &mut |i, n| {
            if i == 1 || i % 50 == 0 || i == n {
                log(&format!("RetroAchievements hubs: {i} of {n}"))
            }
        })?;
        log(&format!("{n} RetroAchievements hubs"));
    } else if source.is_none() {
        log("RetroAchievements hubs (series, genres, developers, publishers, licenses, hacks) left out: no RetroAchievements API key is set");
    }
    Ok(())
}
