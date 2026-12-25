//! RetroAchievements' list of known files: strong on hacks, translations and homebrew, which
//! No-Intro and Redump leave out. It has a title for each, but no region or revision.
//!
//! The hashes follow rcheevos' rules (src/rhash): the MD5 of a whole cartridge, but for DS games
//! and discs only of the parts that start the game. Disc systems whose rules are not implemented
//! here (PlayStation, Dreamcast, GameCube ...) are left out, as is arcade, where it is just the
//! MD5 of the file name.
use crate::readers::Disc;
use md5::{Digest, Md5};
use regex::Regex;
use rusqlite::{Connection, OpenFlags};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

pub const URL: &str = "https://retroachievements.org/dorequest.php?r={what}&c={console}";
/// RetroAchievements' number -> systems.json id
pub const CONSOLES: &[(u32, &str)] = &[
    (1, "megadrive"), (2, "n64"), (3, "snes"), (4, "gb"), (5, "gba"), (6, "gb"), (7, "nes"), (8, "pce"), (9, "segacd"),
    (10, "32x"), (11, "sms"), (13, "lynx"), (14, "ngp"), (15, "gg"), (17, "jaguar"), (18, "nds"), (24, "pokemini"),
    (25, "a2600"), (28, "vb"), (33, "sg1000"), (39, "saturn"), (51, "a7800"), (53, "ws"), (76, "pce"), (78, "nds"),
    (81, "fds"),
];
const CART_MAX: usize = 64 << 20; // rcheevos hashes no more than this of a cartridge
pub(crate) const SCHEMA: &str = "CREATE TABLE game(id INTEGER PRIMARY KEY, console INTEGER, title TEXT);
                      CREATE TABLE hash(md5 BLOB PRIMARY KEY, game INTEGER) WITHOUT ROWID;";

pub fn default_path() -> PathBuf {
    if let Some(p) = std::env::var_os("GAMECHECKER_RA_DB") {
        return p.into();
    }
    crate::database::default_path().with_file_name("retroachievements.sqlite")
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub id: i64,
    pub system: String,
    /// "Mega Man X: Hard-Type"
    pub title: String,
    /// The same game's names elsewhere.
    pub other_titles: Vec<String>,
    /// "Hack", "Homebrew", "Prototype", "Subset - Bonus" ...
    pub tags: Vec<String>,
    /// What the hash covers.
    pub what: String,
    pub size: u64,
    /// All of the game's data, or just its start-up parts.
    pub whole: bool,
}

/// The list; works, finding nothing, when it has not been downloaded.
pub struct RetroAchievements {
    con: Option<Connection>,
}

static TILDE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"~([^~]+)~").unwrap());
static BRACKET: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[([^\]]+)\]").unwrap());
static ANY_TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"~[^~]+~|\[[^\]]+\]").unwrap());

impl RetroAchievements {
    pub fn open(path: &Path) -> RetroAchievements {
        let con = path.exists().then(|| Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX).ok()).flatten();
        RetroAchievements { con }
    }

    pub fn lookup(&self, md5: &[u8], what: &str, size: u64, whole: bool) -> Option<Entry> {
        let con = self.con.as_ref()?;
        let (id, console, title): (i64, u32, String) = con.query_row(
            "SELECT game.id, console, title FROM hash JOIN game ON game.id = hash.game WHERE md5=?", [md5],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).ok()?;
        let tags = TILDE.captures_iter(&title).chain(BRACKET.captures_iter(&title)).map(|c| c[1].to_string()).collect();
        let bare = ANY_TAG.replace_all(&title, "");
        let titles: Vec<String> = bare.split(" | ").map(|t| t.trim().to_string()).collect();
        Some(Entry {
            id, system: CONSOLES.iter().find(|(n, _)| *n == console).map(|(_, s)| s.to_string()).unwrap_or_default(),
            title: titles[0].clone(), other_titles: titles[1..].to_vec(), tags, what: what.into(), size, whole,
        })
    }
}

/// [(md5, what, size)] of a cartridge, where rcheevos strips more or less than hashing::payload.
pub fn rom_hashes(data: &[u8]) -> Vec<([u8; 16], String, u64)> {
    if data.len() > CART_MAX {
        return Vec::new();
    }
    [(16usize, data.starts_with(b"NES\x1a")), (512, data.len() % 0x2000 == 512)].into_iter()
        .filter(|(n, yes)| *yes && data.len() >= *n)
        .map(|(n, _)| (Md5::digest(&data[n..]).into(), "whole ROM, without its header".to_string(), (data.len() - n) as u64))
        .collect()
}

/// (md5, what, size) over the parts that start a DS or disc game. `read(offset, n)` reads the cartridge.
pub fn startup_hash(system: Option<&str>, read: &dyn Fn(u64, usize) -> Vec<u8>, disc: Option<&Disc>) -> Option<([u8; 16], String, u64)> {
    let mut parts: Vec<Vec<u8>> = Vec::new();
    let mut what = "program code and header";
    if system == Some("nds") {
        let head = read(0, 0x200);
        if head.len() < 0x200 {
            return None;
        }
        let at = |o: usize| u32::from_le_bytes(head[o..o + 4].try_into().unwrap()) as u64;
        let (arm9, arm9_len, arm7, arm7_len, icon) = (at(0x20), at(0x2C), at(0x30), at(0x3C), at(0x68));
        if arm9_len + arm7_len > 16 << 20 {
            return None;
        }
        let mut icon_data = read(icon, 0xA00);
        icon_data.resize(0xA00, 0);
        parts = vec![head[..0x160].to_vec(), read(arm9, arm9_len as usize), read(arm7, arm7_len as usize), icon_data];
    } else if let Some(trk) = disc.and_then(|d| d.first_data()) {
        match system {
            Some("segacd") | Some("saturn") => {
                let mut s = trk.sectors(0, 1);
                s.truncate(512);
                parts = vec![s];
                what = "disc header";
            }
            Some("pce") => {
                let head = trk.sectors(1, 1);
                if head.get(32..55) == Some(b"PC Engine CD-ROM SYSTEM") {
                    let start = u32::from_be_bytes([0, head[0], head[1], head[2]]) as u64;
                    parts = vec![head[106..128].to_vec(), trk.sectors(start, head[3] as u64)];
                }
            }
            _ => {}
        }
    }
    let data: Vec<u8> = parts.concat();
    (!data.is_empty()).then(|| (Md5::digest(&data).into(), what.to_string(), data.len() as u64))
}

/// Download the list for every system in CONSOLES into a new database at `path`.
#[cfg(feature = "download")]
pub fn update(path: &Path, progress: &mut dyn FnMut(usize, usize)) -> crate::Result<usize> {
    std::fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))?;
    let part = path.with_extension("sqlite.part");
    let _ = std::fs::remove_file(&part);
    let result = (|| -> crate::Result<usize> {
        let mut con = Connection::open(&part)?;
        con.execute_batch(SCHEMA)?;
        let tx = con.transaction()?;
        let mut consoles: Vec<u32> = Vec::new();
        for (n, _) in CONSOLES {
            if !consoles.contains(n) {
                consoles.push(*n);
            }
        }
        for (i, c) in consoles.iter().enumerate() {
            progress(i + 1, consoles.len());
            let get = |what: &str| -> crate::Result<serde_json::Value> {
                let url = URL.replace("{what}", what).replace("{console}", &c.to_string());
                Ok(serde_json::from_str(&crate::web::get_text(&url)?)?)
            };
            let titles = get("gameslist")?;
            let hashes = get("hashlibrary")?;
            let mut kept = std::collections::HashSet::new();
            if let Some(t) = titles["Response"].as_object() {
                for (id, title) in t {
                    let (Ok(id), Some(title)) = (id.parse::<i64>(), title.as_str()) else { continue };
                    if title.starts_with("~Z~") {
                        continue; // withdrawn
                    }
                    tx.execute("INSERT OR IGNORE INTO game VALUES(?,?,?)", rusqlite::params![id, c, title])?;
                    kept.insert(id);
                }
            }
            if let Some(h) = hashes["MD5List"].as_object() {
                for (md5, game) in h {
                    let (Some(game), Some(md5)) = (game.as_i64(), hex_bytes(md5)) else { continue };
                    if kept.contains(&game) {
                        tx.execute("INSERT OR IGNORE INTO hash VALUES(?,?)", rusqlite::params![md5, game])?;
                    }
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(500)); // their server is a volunteer project
        }
        tx.commit()?;
        Ok(con.query_row("SELECT count(*) FROM hash", [], |r| r.get::<_, i64>(0))? as usize)
    })();
    match result {
        Ok(n) => {
            std::fs::rename(&part, path)?;
            Ok(n)
        }
        Err(e) => {
            let _ = std::fs::remove_file(&part);
            Err(e)
        }
    }
}

#[cfg(feature = "download")]
fn hex_bytes(s: &str) -> Option<Vec<u8>> {
    (s.len() % 2 == 0).then(|| (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect::<Option<Vec<u8>>>()).flatten()
}

/// Create an empty list (for tests and tools).
pub fn create(path: &Path) -> crate::Result<Connection> {
    let con = Connection::open(path)?;
    con.execute_batch(SCHEMA)?;
    Ok(con)
}
