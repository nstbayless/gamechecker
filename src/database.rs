//! libretro's game database (No-Intro, Redump, TOSEC, MAME, FBNeo ...) as one SQLite index.
//!
//! `update` downloads libretro's prebuilt RDBs (~54 MB) and converts them into a ~210 MB index;
//! the download is deleted afterwards.
use crate::hashing::Hashes;
use crate::names;
use regex::Regex;
use rusqlite::{params, Connection, OpenFlags};
use serde_json::{Map, Value};
use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

pub const URL: &str = "https://buildbot.libretro.com/assets/frontend/database-rdb.zip";
const ARCADE: &[&str] = &["MAME", "FBNeo", "HBMAME", "Atomiswave", "Sega - Naomi", "Sega - Naomi 2"];
/// systems.json id -> database names
pub const SYSTEMS: &[(&str, &[&str])] = &[
    ("nes", &["Nintendo - Nintendo Entertainment System"]),
    ("fds", &["Nintendo - Family Computer Disk System"]),
    ("gb", &["Nintendo - Game Boy", "Nintendo - Game Boy Color"]),
    ("gba", &["Nintendo - Game Boy Advance"]),
    ("nds", &["Nintendo - Nintendo DS", "Nintendo - Nintendo DSi"]),
    ("snes", &["Nintendo - Super Nintendo Entertainment System", "Nintendo - Satellaview", "Nintendo - Sufami Turbo"]),
    ("n64", &["Nintendo - Nintendo 64", "Nintendo - Nintendo 64DD"]),
    ("vb", &["Nintendo - Virtual Boy"]),
    ("pokemini", &["Nintendo - Pokemon Mini"]),
    ("gc", &["Nintendo - GameCube"]),
    ("wii", &["Nintendo - Wii", "Nintendo - Wii (Digital)"]),
    ("32x", &["Sega - 32X"]),
    ("megadrive", &["Sega - Mega Drive - Genesis", "Sega - PICO"]),
    ("sms", &["Sega - Master System - Mark III"]),
    ("gg", &["Sega - Game Gear"]),
    ("sg1000", &["Sega - SG-1000"]),
    ("a2600", &["Atari - 2600"]),
    ("a7800", &["Atari - 7800"]),
    ("lynx", &["Atari - Lynx"]),
    ("jaguar", &["Atari - Jaguar"]),
    ("ws", &["Bandai - WonderSwan", "Bandai - WonderSwan Color"]),
    ("ngp", &["SNK - Neo Geo Pocket", "SNK - Neo Geo Pocket Color"]),
    ("pce", &["NEC - PC Engine - TurboGrafx 16", "NEC - PC Engine SuperGrafx", "NEC - PC Engine CD - TurboGrafx-CD"]),
    ("psx", &["Sony - PlayStation"]),
    ("ps2", &["Sony - PlayStation 2"]),
    ("psp", &["Sony - PlayStation Portable", "Sony - PlayStation Portable (PSN)"]),
    ("saturn", &["Sega - Saturn"]),
    ("segacd", &["Sega - Mega-CD - Sega CD"]),
    ("dreamcast", &["Sega - Dreamcast"]),
    ("3do", &["The 3DO Company - 3DO"]),
    ("3ds", &["Nintendo - Nintendo 3DS"]),
    ("xbox", &["Microsoft - Xbox"]),
];
pub const SCHEMA: &str = "
PRAGMA journal_mode=OFF; PRAGMA synchronous=OFF;
CREATE TABLE sys(id INTEGER PRIMARY KEY, name TEXT);
CREATE TABLE rec(id INTEGER PRIMARY KEY, sys INTEGER, name TEXT, rom_name TEXT,
                 size INTEGER, serial TEXT, meta TEXT);
CREATE TABLE h(v BLOB, k INTEGER, rec INTEGER, PRIMARY KEY(v,k,rec)) WITHOUT ROWID;
CREATE TABLE ser(v TEXT, rec INTEGER, PRIMARY KEY(v,rec)) WITHOUT ROWID;
CREATE TABLE nm(v TEXT, rec INTEGER, PRIMARY KEY(v,rec)) WITHOUT ROWID;
"; // h.k: 0 CRC32, 1 MD5 (only if there is no SHA1), 2 SHA1

/// Where the index is kept: $GAMECHECKER_DB, else the cache folder shared with oldversion/categorize.py.
pub fn default_path() -> PathBuf {
    if let Some(p) = std::env::var_os("GAMECHECKER_DB") {
        return p.into();
    }
    cache_dir().join("libretro.sqlite")
}

pub fn cache_dir() -> PathBuf {
    let base = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from)
        .or_else(|| std::env::var_os("LOCALAPPDATA").map(PathBuf::from))
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("rom-categorize")
}

/// One dump listed in the database.
#[derive(Clone, Debug)]
pub struct Record {
    pub id: i64,
    pub name: Option<String>,
    pub rom_name: Option<String>,
    pub size: Option<u64>,
    pub serial: Option<String>,
    pub meta: Map<String, Value>,
    pub database: String,
    pub system: String,
    pub regions: Vec<String>,
}

impl Record {
    pub fn name(&self) -> &str {
        self.name.as_deref().unwrap_or("")
    }
}

pub struct Database {
    con: Connection,
    sysnames: HashMap<i64, String>,
    system_of: HashMap<&'static str, &'static str>,
    sizes: OnceCell<HashMap<u64, u64>>,
    prints: OnceCell<HashMap<[u8; 4], Vec<i64>>>,
    codes: RefCell<HashMap<String, HashMap<String, Vec<i64>>>>,
    titles: RefCell<HashMap<String, HashMap<String, Vec<i64>>>>,
}

pub fn system_ids(database: &str) -> String {
    SYSTEMS.iter().find(|(_, dbs)| dbs.contains(&database)).map(|(s, _)| s.to_string())
        .unwrap_or_else(|| if ARCADE.iter().any(|a| database.starts_with(a)) { "arcade".into() } else { names::slug(database) })
}

impl Database {
    pub fn open(path: &Path) -> crate::Result<Database> {
        if !path.exists() {
            return Err(crate::Error::DatabaseMissing(path.to_path_buf()));
        }
        let con = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
        let sysnames = con.prepare("SELECT id, name FROM sys")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
        let system_of = SYSTEMS.iter().flat_map(|(s, dbs)| dbs.iter().map(move |d| (*d, *s))).collect();
        Ok(Database { con, sysnames, system_of, sizes: OnceCell::new(), prints: OnceCell::new(), codes: RefCell::default(), titles: RefCell::default() })
    }

    fn records(&self, sql: &str, p: impl rusqlite::Params) -> Vec<Record> {
        let q = format!("SELECT id, sys, name, rom_name, size, serial, meta FROM rec WHERE id IN ({sql})");
        let Ok(mut st) = self.con.prepare_cached(&q) else { return Vec::new() };
        let rows = st.query_map(p, |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, Option<String>>(2)?, r.get::<_, Option<String>>(3)?,
                r.get::<_, Option<i64>>(4)?, r.get::<_, Option<String>>(5)?, r.get::<_, Option<String>>(6)?))
        });
        let Ok(rows) = rows else { return Vec::new() };
        rows.flatten().map(|(id, sid, name, rom_name, size, serial, meta)| {
            let database = self.sysnames.get(&sid).cloned().unwrap_or_default();
            let system = self.system_of.get(database.as_str()).map(|s| s.to_string()).unwrap_or_else(|| system_ids(&database));
            let meta = meta.and_then(|m| serde_json::from_str::<Map<String, Value>>(&m).ok()).unwrap_or_default();
            let regions = names::regions(name.as_deref().unwrap_or(""));
            Record { id, name, rom_name, size: size.map(|s| s as u64), serial, meta, database, system, regions }
        }).collect()
    }

    fn by_id(&self, id: i64) -> Vec<Record> {
        self.records("?", [id])
    }

    /// (records, "sha1" | "md5" | "crc32")
    pub fn by_hash(&self, h: &Hashes) -> (Vec<Record>, &'static str) {
        for (kind, value, how) in [(2, &h.sha1[..], "sha1"), (1, &h.md5[..], "md5")] {
            let recs = self.records("SELECT rec FROM h WHERE k=? AND v=?", params![kind, value]);
            if !recs.is_empty() {
                return (recs, how);
            }
        }
        (self.by_crc(&h.crc, h.size).into_iter().filter(|r| !self.has_strong_hash(r)).collect(), "crc32")
    }

    /// The CRC32 agrees but the record's own SHA1/MD5 was not found: a different file.
    fn has_strong_hash(&self, rec: &Record) -> bool {
        self.con.query_row("SELECT 1 FROM h WHERE k>0 AND rec=? LIMIT 1", [rec.id], |_| Ok(())).is_ok()
    }

    pub fn by_crc(&self, crc: &[u8; 4], size: u64) -> Vec<Record> {
        self.records("SELECT rec FROM h WHERE k=0 AND v=?", [&crc[..]]).into_iter().filter(|r| r.size.is_none_or(|s| s == size)).collect()
    }

    pub fn by_filename(&self, filename: &str) -> Vec<Record> {
        let recs = self.records("SELECT rec FROM nm WHERE v=?", [filename.to_lowercase()]);
        if !recs.is_empty() {
            return recs;
        }
        let stem = match filename.rfind('.') { Some(i) if i > 0 => &filename[..i], _ => filename };
        self.records("SELECT id FROM rec WHERE name=?", [stem])
    }

    /// Arcade set whose chips all match (see hashing::romset_fingerprint).
    pub fn by_fingerprint(&self, fp: Option<[u8; 4]>) -> Vec<Record> {
        let Some(fp) = fp else { return Vec::new() };
        let prints = self.prints.get_or_init(|| {
            let mut out: HashMap<[u8; 4], Vec<i64>> = HashMap::new();
            if let Ok(mut st) = self.con.prepare("SELECT id, meta FROM rec WHERE meta LIKE '%\"set_fp1\"%'") {
                if let Ok(rows) = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))) {
                    for (id, meta) in rows.flatten() {
                        let Some(v) = serde_json::from_str::<Value>(&meta).ok().and_then(|m| m["set_fp1"].as_str().map(String::from)) else { continue };
                        let bytes: Vec<u8> = v.chars().map(|c| if (c as u32) < 256 { c as u8 } else { b'?' }).collect();
                        if let Ok(k) = <[u8; 4]>::try_from(bytes.as_slice()) {
                            out.entry(k).or_default().push(id);
                        }
                    }
                }
            }
            out
        });
        prints.get(&fp).into_iter().flatten().flat_map(|i| self.by_id(*i)).collect()
    }

    /// {size in bytes: number of dumps}: lets huge files skip hashing when it is hopeless.
    pub fn sizes(&self) -> &HashMap<u64, u64> {
        self.sizes.get_or_init(|| {
            let mut out = HashMap::new();
            if let Ok(mut st) = self.con.prepare("SELECT size, count(*) FROM rec WHERE size IS NOT NULL GROUP BY size") {
                if let Ok(rows) = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))) {
                    out.extend(rows.flatten().map(|(s, n)| (s as u64, n as u64)));
                }
            }
            out
        })
    }

    pub fn by_size(&self, size: u64, sid: &str) -> Vec<Record> {
        self.records("SELECT id FROM rec WHERE size=?", [size as i64]).into_iter().filter(|r| r.system == sid).collect()
    }

    fn load(&self, sid: &str) {
        if self.codes.borrow().contains_key(sid) {
            return;
        }
        let dbs = SYSTEMS.iter().find(|(s, _)| *s == sid).map(|(_, d)| *d).unwrap_or(&[]);
        let ids: Vec<i64> = self.sysnames.iter().filter(|(_, n)| dbs.contains(&n.as_str())).map(|(i, _)| *i).collect();
        let (mut codes, mut titles): (HashMap<String, Vec<i64>>, HashMap<String, Vec<i64>>) = Default::default();
        if !ids.is_empty() {
            let q = format!("SELECT id, name, serial FROM rec WHERE sys IN ({}) ORDER BY id", vec!["?"; ids.len()].join(","));
            if let Ok(mut st) = self.con.prepare(&q) {
                if let Ok(rows) = st.query_map(rusqlite::params_from_iter(&ids), |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, Option<String>>(2)?))) {
                    for (rid, name, serial) in rows.flatten() {
                        for c in code_keys(serial.as_deref()) {
                            codes.entry(c).or_default().push(rid);
                        }
                        if let Some(name) = name.filter(|n| !n.is_empty() && !names::is_unofficial(n)) {
                            titles.entry(names::key(&name)).or_default().push(rid); // fan-made titles imitate the real game's
                        }
                    }
                }
            }
        }
        self.codes.borrow_mut().insert(sid.into(), codes);
        self.titles.borrow_mut().insert(sid.into(), titles);
    }

    pub fn by_code(&self, code: &str, sid: &str) -> Vec<Record> {
        self.load(sid);
        let codes = self.codes.borrow();
        let table = &codes[sid];
        for c in code_keys(Some(code)) {
            if let Some(ids) = table.get(&c) {
                return ids.iter().flat_map(|i| self.by_id(*i)).collect();
            }
        }
        Vec::new()
    }

    /// Same title; or, as headers cut titles short, the only title that starts with it.
    pub fn by_title(&self, title: &str, sid: &str) -> Vec<Record> {
        self.load(sid);
        let titles = self.titles.borrow();
        let table = &titles[sid];
        let mut k = names::key(title);
        if k.len() < 3 {
            return Vec::new();
        }
        if !table.contains_key(&k) {
            let longer: Vec<&String> = if k.len() >= 7 { table.keys().filter(|t| t.starts_with(&k)).collect() } else { Vec::new() };
            if longer.len() != 1 {
                return Vec::new();
            }
            k = longer[0].clone();
        }
        table[&k].iter().flat_map(|i| self.by_id(*i)).collect()
    }
}

static NINTENDO_CODE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:DMG|CGB|AGB|NTR|TWL|NUS|SNS|SNSP|SHVC|RVL|(?:DL-)?DOL|[CK]TR-[A-Z])-([A-Z0-9]{4})(?:-|$)").unwrap());
static DISC_ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Z0-9]{4}\d[A-Z0-9]$").unwrap());
static SUFFIX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"-\d\d$").unwrap());
static MK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^MK-?").unwrap());

/// Forms under which a product code is looked up, most specific first. Databases vary:
/// 'MK-4419-00', '4419'; 'CGB-BXTJ-JPN', 'BXTJ'; 'RVL-RMCE-USA', 'RMCE01'.
pub fn code_keys(code: Option<&str>) -> Vec<String> {
    let Some(code) = code else { return Vec::new() };
    let code = code.to_uppercase().trim().to_string();
    if code.is_empty() {
        return Vec::new();
    }
    let mut out = vec![code.clone()];
    if let Some(m) = NINTENDO_CODE.captures(&code) {
        out.push(m[1].to_string());
    } else if DISC_ID.is_match(&code) {
        out.push(code[..4].to_string()); // GameCube/Wii disc ID: game code + publisher
    }
    out.push(SUFFIX.replace(&code, "").into_owned());
    out.push(SUFFIX.replace(&MK.replace(&code, ""), "").into_owned());
    let mut seen = Vec::new();
    for c in out {
        if !seen.contains(&c) {
            seen.push(c);
        }
    }
    seen
}

/// Build an index at `path` from libretro's RDB archive at `archive` (a zip of .rdb files).
pub fn build(archive: &Path, path: &Path) -> crate::Result<usize> {
    let part = path.with_extension("sqlite.part");
    let _ = std::fs::remove_file(&part);
    let result = (|| -> crate::Result<usize> {
        let mut con = Connection::open(&part)?;
        con.execute_batch(SCHEMA)?;
        let mut zip = zip::ZipArchive::new(std::fs::File::open(archive)?).map_err(|e| crate::Error::Other(e.to_string()))?;
        let tx = con.transaction()?;
        let mut rid = 0i64;
        let skip = ["name", "rom_name", "size", "crc", "md5", "sha1", "serial"];
        let mut sid = 0i64;
        for i in 0..zip.len() {
            let mut f = zip.by_index(i).map_err(|e| crate::Error::Other(e.to_string()))?;
            let name = f.name().map(|n| n.into_owned()).unwrap_or_default();
            if !name.ends_with(".rdb") {
                continue;
            }
            let stem = Path::new(&name).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            tx.execute("INSERT INTO sys VALUES(?,?)", params![sid, stem])?;
            let mut data = Vec::new();
            std::io::Read::read_to_end(&mut f, &mut data)?;
            // 'RARCHDB\0', u64 big-endian offset of the trailer, then msgpack maps
            let end = data.get(8..16).map(|b| u64::from_be_bytes(b.try_into().unwrap()) as usize).unwrap_or(0).min(data.len());
            let mut cur = std::io::Cursor::new(&data[16.min(end)..end]);
            while (cur.position() as usize) < cur.get_ref().len() {
                let Ok(v) = rmpv::decode::read_value(&mut cur) else { break };
                let rmpv::Value::Map(entries) = v else { continue };
                rid += 1;
                let get = |k: &str| entries.iter().find(|(key, _)| key.as_str() == Some(k)).map(|(_, v)| v);
                let text = |v: &rmpv::Value| -> Option<String> {
                    match v {
                        rmpv::Value::String(s) => Some(s.as_str().map(String::from).unwrap_or_else(|| String::from_utf8_lossy(s.as_bytes()).into_owned())),
                        rmpv::Value::Binary(b) => Some(b.iter().map(|&c| c as char).collect()), // latin-1, as the Python version
                        _ => None,
                    }
                };
                let mut meta = Map::new();
                for (k, v) in &entries {
                    let Some(k) = k.as_str() else { continue };
                    if skip.contains(&k) {
                        continue;
                    }
                    let value = match v {
                        rmpv::Value::Integer(n) => n.as_i64().map(Value::from).or_else(|| n.as_u64().map(Value::from)).unwrap_or(Value::Null),
                        rmpv::Value::Boolean(b) => Value::Bool(*b),
                        rmpv::Value::F64(f) => Value::from(*f),
                        other => text(other).map(Value::String).unwrap_or(Value::Null),
                    };
                    meta.insert(k.to_string(), value);
                }
                let name = get("name").and_then(text);
                if meta.get("description").and_then(|d| d.as_str()) == name.as_deref() && name.is_some() {
                    meta.shift_remove("description");
                }
                let serial = get("serial").and_then(text);
                let rom_name = get("rom_name").and_then(text);
                let size = get("size").and_then(|s| s.as_u64());
                let meta_json = (!meta.is_empty()).then(|| serde_json::to_string(&meta).unwrap());
                tx.execute("INSERT INTO rec VALUES(?,?,?,?,?,?,?)", params![rid, sid, name, rom_name, size.map(|s| s as i64), serial, meta_json])?;
                let bin = |k: &str| get(k).and_then(|v| match v { rmpv::Value::Binary(b) => Some(b.clone()), rmpv::Value::String(s) => Some(s.as_bytes().to_vec()), _ => None }).filter(|b| !b.is_empty());
                let sha1 = bin("sha1");
                for (kind, v) in [(0, bin("crc")), (2, sha1.clone()), (1, if sha1.is_none() { bin("md5") } else { None })] {
                    if let Some(v) = v {
                        tx.execute("INSERT OR IGNORE INTO h VALUES(?,?,?)", params![v, kind, rid])?;
                    }
                }
                if let Some(s) = &serial {
                    tx.execute("INSERT OR IGNORE INTO ser VALUES(?,?)", params![s.to_uppercase(), rid])?;
                }
                if let Some(r) = &rom_name {
                    tx.execute("INSERT OR IGNORE INTO nm VALUES(?,?)", params![r.to_lowercase(), rid])?;
                }
            }
            sid += 1;
        }
        tx.commit()?;
        Ok(rid as usize)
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

#[cfg(test)]
mod tests {
    #[test]
    fn codes() {
        let k = |c| super::code_keys(Some(c));
        assert!(k("MK-4419-00").contains(&"4419".to_string()));
        assert!(k("CGB-BXTJ-JPN").contains(&"BXTJ".to_string()));
        assert!(k("RMCE01").contains(&"RMCE".to_string()));
    }
}
