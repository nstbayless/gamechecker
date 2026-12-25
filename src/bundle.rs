//! A small stand-in for the downloaded databases, for programs to ship with: the libretro records
//! of the consoles in [`database::SYSTEMS`] (no arcade sets, CRC32s only, a few metadata fields),
//! RetroAchievements' hashes and its hubs, as tab-separated text in one .xz file of about 4 MB.
//! [`unpack`] turns it back into the three databases, which then work as the downloaded ones do,
//! only knowing less: a match is by CRC32 and size, never SHA1, and arcade sets go unrecognized.
//!
//! The text, one section after another, each a "#name" line and then its rows:
//! `#sys` id, name; `#rec` sys, name, file name ("*" standing for the name), size, serial, CRC32s
//! (hex, ","), metadata (JSON); `#ra-game` id, console, title; `#ra-hash` md5, game; `#hub` id,
//! kind, name, badge; `#hub-game` hub, game, title key; `#hub-link` hub, other.
use crate::{database, hubs, retroachievements, Error, Result};
use rusqlite::{params, Connection, OpenFlags};
use std::io::{BufRead, Read, Write};
use std::path::Path;

const MAGIC: &str = "#gamechecker bundle 1";
/// The metadata kept of libretro's.
const META: &[&str] = &["region", "developer", "publisher", "genre", "franchise", "releaseyear", "releasemonth"];

fn clean(s: &str) -> String {
    s.replace(['\t', '\n', '\r'], " ")
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    (s.len() % 2 == 0).then(|| (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()).flatten()
}

fn read_only(p: &Path) -> Result<Connection> {
    Ok(Connection::open_with_flags(p, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)?)
}

/// The bundle's text from the databases; `ra` and `hubs` may be missing.
pub fn text(db: &Path, ra: &Path, hubs: &Path) -> Result<String> {
    let mut out = String::from(MAGIC);
    out.push('\n');
    let con = read_only(db)?;
    let wanted: Vec<&str> = database::SYSTEMS.iter().flat_map(|(_, names)| names.iter().copied()).collect();
    let systems: Vec<(i64, String)> = con.prepare("SELECT id, name FROM sys ORDER BY id")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<std::result::Result<Vec<_>, _>>()?
        .into_iter().filter(|(_, n): &(i64, String)| wanted.contains(&n.as_str())).collect();
    out += "#sys\n";
    for (id, name) in &systems {
        out += &format!("{id}\t{}\n", clean(name));
    }
    out += "#rec\n";
    // (h has no index by record: one pass over it)
    let mut crcs: std::collections::HashMap<i64, Vec<Vec<u8>>> = std::collections::HashMap::new();
    for row in con.prepare("SELECT rec, v FROM h WHERE k = 0")?.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Vec<u8>>(1)?)))? {
        let (rec, v) = row?;
        crcs.entry(rec).or_default().push(v);
    }
    let ids: std::collections::HashSet<i64> = systems.iter().map(|s| s.0).collect();
    let mut st = con.prepare("SELECT sys, id, name, rom_name, size, serial, meta FROM rec ORDER BY sys, name, id")?;
    let rows = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, Option<String>>(2)?, r.get::<_, Option<String>>(3)?,
        r.get::<_, Option<i64>>(4)?, r.get::<_, Option<String>>(5)?, r.get::<_, Option<String>>(6)?)))?;
    {
        for row in rows {
            let (sys, id, name, rom, size, serial, meta) = row?;
            if !ids.contains(&sys) {
                continue;
            }
            let name = name.unwrap_or_default();
            let rom = match rom {
                Some(r) if !name.is_empty() && r.starts_with(&name) => format!("*{}", &r[name.len()..]),
                Some(r) => r,
                None => String::new(),
            };
            let mut crc: Vec<String> = crcs.get(&id).into_iter().flatten().map(|v| hex(v)).collect();
            crc.sort();
            let meta = meta.and_then(|m| serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&m).ok()).map(|m| {
                m.into_iter().filter(|(k, _)| META.contains(&k.as_str())).collect::<serde_json::Map<_, _>>()
            }).filter(|m| !m.is_empty()).map(|m| serde_json::to_string(&m).unwrap()).unwrap_or_default();
            out += &format!("{sys}\t{}\t{}\t{}\t{}\t{}\t{meta}\n", clean(&name), clean(&rom), size.map(|s| s.to_string()).unwrap_or_default(),
                clean(serial.as_deref().unwrap_or("")), crc.join(","));
        }
    }
    if ra.exists() {
        let con = read_only(ra)?;
        out += "#ra-game\n";
        for row in con.prepare("SELECT id, console, title FROM game ORDER BY id")?.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, Option<String>>(2)?)))? {
            let (id, console, title) = row?;
            out += &format!("{id}\t{console}\t{}\n", clean(title.as_deref().unwrap_or("")));
        }
        out += "#ra-hash\n";
        for row in con.prepare("SELECT md5, game FROM hash ORDER BY game, md5")?.query_map([], |r| Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, i64>(1)?)))? {
            let (md5, game) = row?;
            out += &format!("{}\t{game}\n", hex(&md5));
        }
    }
    if hubs.exists() {
        let con = read_only(hubs)?;
        let has_badge = con.prepare("SELECT badge FROM hub LIMIT 0").is_ok();
        out += "#hub\n";
        let sql = if has_badge { "SELECT id, kind, name, badge FROM hub ORDER BY id" } else { "SELECT id, kind, name, NULL FROM hub ORDER BY id" };
        for row in con.prepare(sql)?.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, Option<String>>(3)?)))? {
            let (id, kind, name, badge) = row?;
            out += &format!("{id}\t{}\t{}\t{}\n", clean(&kind), clean(&name), clean(badge.as_deref().unwrap_or("")));
        }
        out += "#hub-game\n";
        for row in con.prepare("SELECT hub, game, key FROM hub_game ORDER BY hub, game")?.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, Option<String>>(2)?)))? {
            let (hub, game, key) = row?;
            out += &format!("{hub}\t{game}\t{}\n", clean(key.as_deref().unwrap_or("")));
        }
        out += "#hub-link\n";
        for row in con.prepare("SELECT hub, other FROM hub_link ORDER BY hub, other")?.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))? {
            let (hub, other) = row?;
            out += &format!("{hub}\t{other}\n");
        }
    }
    Ok(out)
}

/// Write the bundle of the databases to `out`, xz-compressed.
pub fn write(db: &Path, ra: &Path, hubs: &Path, out: &Path) -> Result<u64> {
    let text = text(db, ra, hubs)?;
    let mut options = lzma_rust2::XzOptions::with_preset(9);
    // a dictionary no bigger than the text, so unpacking needs no more memory than that
    options.lzma_options.dict_size = (text.len() as u32).clamp(1 << 20, 64 << 20);
    let file = std::fs::File::create(out)?;
    let mut w = lzma_rust2::XzWriter::new(std::io::BufWriter::new(file), options)?;
    w.write_all(text.as_bytes())?;
    w.finish()?.flush()?;
    Ok(std::fs::metadata(out)?.len())
}

/// Make the databases at `db`, `ra` and `hubs` from a bundle (as [`write`] made it), replacing
/// what is there. Returns how many game records.
pub fn unpack(bundle: impl Read, db: &Path, ra: &Path, hubs: &Path) -> Result<usize> {
    let mut lines = std::io::BufReader::new(lzma_rust2::XzReader::new(bundle, false)).lines();
    if lines.next().transpose()?.as_deref() != Some(MAGIC) {
        return Err(Error::Other("not a gamechecker database bundle".into()));
    }
    let part = |p: &Path| p.with_extension("sqlite.part");
    for p in [db, ra, hubs] {
        if let Some(dir) = p.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let _ = std::fs::remove_file(part(p));
    }
    let result = (|| -> Result<usize> {
        let mut d = Connection::open(part(db))?;
        d.execute_batch(database::SCHEMA)?;
        let mut r = Connection::open(part(ra))?;
        r.execute_batch(retroachievements::SCHEMA)?;
        let mut h = Connection::open(part(hubs))?;
        h.execute_batch(hubs::SCHEMA)?;
        let (dt, rt, ht) = (d.transaction()?, r.transaction()?, h.transaction()?);
        let mut section = String::new();
        let mut recs = 0usize;
        for line in lines {
            let line = line?;
            if let Some(name) = line.strip_prefix('#') {
                section = name.to_string();
                continue;
            }
            let f: Vec<&str> = line.split('\t').collect();
            let get = |i: usize| f.get(i).copied().unwrap_or("");
            let opt = |i: usize| Some(get(i)).filter(|s| !s.is_empty());
            let num = |i: usize| get(i).parse::<i64>().ok();
            match section.as_str() {
                "sys" => { dt.execute("INSERT INTO sys VALUES(?,?)", params![num(0), get(1)])?; }
                "rec" => {
                    recs += 1;
                    let id = recs as i64;
                    let name = opt(1);
                    let rom = opt(2).map(|r| match r.strip_prefix('*') { Some(ext) => format!("{}{ext}", name.unwrap_or("")), None => r.to_string() });
                    dt.execute("INSERT INTO rec VALUES(?,?,?,?,?,?,?)", params![id, num(0), name, rom, num(3), opt(4), opt(6)])?;
                    for crc in get(5).split(',').filter_map(unhex) {
                        dt.execute("INSERT OR IGNORE INTO h VALUES(?,0,?)", params![crc, id])?;
                    }
                    if let Some(s) = opt(4) {
                        dt.execute("INSERT OR IGNORE INTO ser VALUES(?,?)", params![s.to_uppercase(), id])?;
                    }
                    if let Some(r) = &rom {
                        dt.execute("INSERT OR IGNORE INTO nm VALUES(?,?)", params![r.to_lowercase(), id])?;
                    }
                }
                "ra-game" => { rt.execute("INSERT INTO game VALUES(?,?,?)", params![num(0), num(1), get(2)])?; }
                "ra-hash" => { rt.execute("INSERT OR IGNORE INTO hash VALUES(?,?)", params![unhex(get(0)), num(1)])?; }
                "hub" => { ht.execute("INSERT INTO hub VALUES(?,?,?,?)", params![num(0), get(1), get(2), opt(3)])?; }
                "hub-game" => { ht.execute("INSERT OR IGNORE INTO hub_game VALUES(?,?,?)", params![num(0), num(1), get(2)])?; }
                "hub-link" => { ht.execute("INSERT OR IGNORE INTO hub_link VALUES(?,?)", params![num(0), num(1)])?; }
                _ => {}
            }
        }
        dt.commit()?;
        rt.commit()?;
        ht.commit()?;
        Ok(recs)
    })();
    match result {
        Ok(n) => {
            for p in [db, ra, hubs] {
                std::fs::rename(part(p), p)?;
            }
            Ok(n)
        }
        Err(e) => {
            for p in [db, ra, hubs] {
                let _ = std::fs::remove_file(part(p));
            }
            Err(e)
        }
    }
}
