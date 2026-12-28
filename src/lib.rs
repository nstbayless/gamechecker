//! Identify game ROMs and disc images: which game, system and region, and how sure that is.
//!
//! ```no_run
//! let checker = gamechecker::Checker::open_default().unwrap();
//! let game = checker.identify("Super Mario Land (World).gb".as_ref()).unwrap();
//! println!("{} {:?} {:?}", game.certainty, game.system.id, game.name);
//! ```
pub mod art;
pub mod bundle;
pub mod contents;
pub mod database;
pub mod downloads;
pub mod hashing;
pub mod headers;
pub mod hubs;
pub mod identify;
pub mod inspect;
pub mod multitap;
pub mod names;
pub mod readers;
pub mod retroachievements;
pub mod systems;
#[cfg(feature = "download")]
pub mod web;
mod ffi;
mod jni;

pub use art::Art;
pub use identify::{Game, HubRef, System, FOUND, NOT_FOUND, UNSURE};
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub enum Error {
    DatabaseMissing(PathBuf),
    Io(std::io::Error),
    Sqlite(rusqlite::Error),
    Json(serde_json::Error),
    Network(String),
    Other(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Error::DatabaseMissing(p) => write!(f, "no game database at {}: run `gamechecker --update libretro` first", p.display()),
            Error::Io(e) => write!(f, "{e}"),
            Error::Sqlite(e) => write!(f, "database: {e}"),
            Error::Json(e) => write!(f, "JSON: {e}"),
            Error::Network(e) | Error::Other(e) => f.write_str(e),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}
impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        Error::Sqlite(e)
    }
}
impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::Json(e)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Set the RetroAchievements web API key (from the settings page of a RetroAchievements account)
/// for this process. Only downloading the hubs, which give series, genres, developers and the like, needs it. None or ""
/// forgets it; $GAMECHECKER_RA_KEY is used when none is set. It is never written to disk.
pub fn set_retroachievements_key(key: Option<&str>) {
    hubs::set_key(key)
}

/// Whether a RetroAchievements key is set, by [`set_retroachievements_key`] or $GAMECHECKER_RA_KEY.
pub fn has_retroachievements_key() -> bool {
    hubs::key().is_some()
}

/// The databases, open. Not shared between threads: open one per thread.
pub struct Checker {
    pub db: database::Database,
    pub ra: retroachievements::RetroAchievements,
    pub hubs: hubs::Hubs,
    db_path: PathBuf,
    ra_path: PathBuf,
}

impl Checker {
    /// `db`: libretro's index (required); `ra`: RetroAchievements' list (used if present; its
    /// hubs, for series, genres and the like, are looked for next to it).
    pub fn open(db: &Path, ra: &Path) -> Result<Checker> {
        Self::open_with_hubs(db, ra, &hubs::default_path(ra))
    }

    /// As [`open`](Self::open), with the hubs somewhere else.
    pub fn open_with_hubs(db: &Path, ra: &Path, hubs: &Path) -> Result<Checker> {
        Ok(Checker {
            db: database::Database::open(db)?, ra: retroachievements::RetroAchievements::open(ra),
            hubs: hubs::Hubs::open(hubs), db_path: db.into(), ra_path: ra.into(),
        })
    }

    /// The databases at their default places ($GAMECHECKER_DB, $GAMECHECKER_RA_DB, else the cache folder).
    pub fn open_default() -> Result<Checker> {
        Self::open(&database::default_path(), &retroachievements::default_path())
    }

    pub fn identify(&self, path: &Path) -> Result<Game> {
        let mut game = identify::identify(path, &self.db, &self.ra).map_err(|e| Error::Io(std::io::Error::new(e.kind(), format!("{}: {e}", path.display()))))?;
        self.hubs.annotate(&mut game);
        Ok(game)
    }

    /// Fast, but never certain: see [`identify::identify_quick`].
    pub fn identify_quick(&self, path: &Path) -> Result<Game> {
        let mut game = identify::identify_quick(path, &self.db, &self.ra).map_err(|e| Error::Io(std::io::Error::new(e.kind(), format!("{}: {e}", path.display()))))?;
        self.hubs.annotate(&mut game);
        Ok(game)
    }

    /// For a file of which only the start and the end are there: see [`identify::identify_part`].
    pub fn identify_part(&self, path: &Path) -> Result<Game> {
        let mut game = identify::identify_part(path, &self.db, &self.ra)?;
        self.hubs.annotate(&mut game);
        Ok(game)
    }

    pub fn artwork(&self, game: &Game) -> Vec<(String, Vec<Art>)> {
        art::artwork(game, &self.db)
    }

    #[cfg(feature = "download")]
    pub fn find_artwork(&self, game: &Game) -> Result<Vec<(String, Option<Art>)>> {
        art::find_artwork(game, &self.db)
    }

    pub fn sources(&self) -> Vec<downloads::Source> {
        downloads::sources(&self.db_path, &self.ra_path)
    }
}
