//! Which system is a file for? The rules are in systems.json.
//!
//! Every answer carries its strength: STRONG if the contents say so (a magic number, a disc
//! header, a boot file), WEAK if only the file extension does.
use crate::readers::{self, Disc};
use regex::bytes::Regex;
use serde_json::Value;
use std::sync::LazyLock;

pub const STRONG: u8 = 2;
pub const WEAK: u8 = 1;

pub struct Magic {
    offset: usize,
    pattern: Regex,
}

impl Magic {
    fn new(v: &Value) -> Option<Magic> {
        let data = v.get("data")?.as_str()?;
        let offset = v.get("offset").and_then(|o| o.as_u64().or_else(|| o.as_str()?.parse().ok())).unwrap_or(0) as usize;
        Some(Magic { offset, pattern: Regex::new(&format!(r"(?s-u)\A(?:{data})")).ok()? })
    }

    pub fn matches(&self, buf: &[u8]) -> bool {
        buf.len() >= self.offset && self.pattern.is_match(&buf[self.offset..])
    }
}

pub struct FileRule {
    globs: Vec<String>,
    magic: Option<Magic>,
}

pub struct System {
    pub id: String,
    pub name: String,
    files: Vec<FileRule>,
    iso_system: Option<Magic>,
    iso_files: Vec<(String, Option<Magic>)>,
    cdrom: Option<(u64, Magic)>,
}

pub static SYSTEMS: LazyLock<Vec<System>> = LazyLock::new(|| {
    let v: Value = serde_json::from_str(include_str!("systems.json")).expect("systems.json");
    v["systems"].as_object().unwrap().iter().map(|(id, s)| System {
        id: id.clone(),
        name: s["name"].as_str().unwrap_or(id).to_string(),
        files: s.get("files").and_then(|f| f.as_array()).into_iter().flatten().map(|r| FileRule {
            globs: r["name"].as_array().unwrap().iter().filter_map(|g| g.as_str()).map(str::to_lowercase).collect(),
            magic: r.get("magic").and_then(Magic::new),
        }).collect(),
        iso_system: s.get("iso").and_then(|i| i.get("system")).and_then(Magic::new),
        iso_files: s.get("iso").and_then(|i| i.get("files")).and_then(|f| f.as_array()).into_iter().flatten()
            .map(|f| (f["name"].as_str().unwrap_or("").to_string(), f.get("magic").and_then(Magic::new))).collect(),
        cdrom: s.get("cdrom").and_then(|c| Some((c.get("sector").and_then(|n| n.as_u64()).unwrap_or(0), Magic::new(c)?))),
    }).collect()
});

/// The system's display name; unknown ids are returned as they are.
pub fn name_of(sid: &str) -> String {
    SYSTEMS.iter().find(|s| s.id == sid).map(|s| s.name.clone()).unwrap_or_else(|| sid.to_string())
}

/// Shell-style match of `*` and `?` (the rules use nothing else).
fn glob(pat: &[u8], s: &[u8]) -> bool {
    match pat.split_first() {
        None => s.is_empty(),
        Some((b'*', rest)) => (0..=s.len()).any(|i| glob(rest, &s[i..])),
        Some((b'?', rest)) => !s.is_empty() && glob(rest, &s[1..]),
        Some((c, rest)) => s.first() == Some(c) && glob(rest, &s[1..]),
    }
}

/// (system id, strength) from the file rules, or (None, 0). `read(n)` gives the first n bytes.
pub fn by_file(name: &str, read: &mut dyn FnMut(usize) -> Vec<u8>) -> (Option<String>, u8) {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name).to_lowercase();
    let mut head = Vec::new();
    let mut weak: Option<&str> = None;
    for s in SYSTEMS.iter() {
        for rule in &s.files {
            if s.id == "arcade" || !rule.globs.iter().any(|g| glob(g.as_bytes(), base.as_bytes())) {
                continue;
            }
            let Some(magic) = &rule.magic else {
                weak = weak.or(Some(&s.id));
                continue;
            };
            let need = magic.offset + 4096;
            if head.len() < need {
                head = read(need);
            }
            if magic.matches(&head) {
                return (Some(s.id.clone()), STRONG);
            }
        }
    }
    match weak {
        None => (None, 0),
        Some(w) => (Some(w.to_string()), if self_check(w, read) { STRONG } else { WEAK }),
    }
}

/// Does the name of a file allow for it to be a game, whatever is in it?
pub fn could_be_game(name: &str) -> bool {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name).to_lowercase();
    SYSTEMS.iter().filter(|s| s.id != "arcade").flat_map(|s| &s.files).any(|r| r.globs.iter().any(|g| glob(g.as_bytes(), base.as_bytes())))
}

/// Systems whose header is recognisable, but not at one fixed offset.
fn self_check(sid: &str, read: &mut dyn FnMut(usize) -> Vec<u8>) -> bool {
    match sid {
        "snes" => crate::headers::snes_header(&read(0x410200)).is_some(),
        "sms" | "gg" => read(0x8000).get(0x7FF0..0x7FF8) == Some(b"TMR SEGA"),
        "pokemini" => read(0x21AC).get(0x21A4..) == Some(b"NINTENDO"),
        _ => false,
    }
}

pub fn by_disc(disc: &Disc) -> (Option<String>, u8) {
    let Some(trk) = disc.first_data() else { return (None, 0) };
    let area = trk.sectors(0, 16);
    for s in SYSTEMS.iter() {
        if s.iso_system.as_ref().is_some_and(|m| m.matches(&area)) {
            return (Some(s.id.clone()), STRONG);
        }
        for (name, magic) in &s.iso_files {
            if let Some(content) = readers::iso_read_file(trk, name, 1 << 20) {
                if magic.as_ref().is_none_or(|m| m.matches(&content)) {
                    return (Some(s.id.clone()), STRONG);
                }
            }
        }
        if let Some((sector, magic)) = &s.cdrom {
            if magic.matches(&trk.sectors(*sector, 1)) {
                return (Some(s.id.clone()), STRONG);
            }
        }
    }
    (None, 0)
}

#[cfg(test)]
mod tests {
    #[test]
    fn globs() {
        assert!(super::glob(b"*.nes", b"zelda # nes.nes"));
        assert!(!super::glob(b"*.nes", b"zelda.nes.bak"));
        assert!(super::could_be_game("a/Sonic.MD") && !super::could_be_game("film.mkv"));
        assert_eq!(super::name_of("snes"), "Super Nintendo");
        assert_eq!(super::SYSTEMS.first().map(|s| s.id.as_str()), Some("nes"));
    }
}
