//! What a game says about itself: title, product code and region from its own header.
//!
//! This is weak evidence. Hacks and translations keep the original's header, titles are
//! often cut short, and codes can be plain wrong (Silpheed (USA) carries Double Switch's).
use crate::readers::{self, Disc};
use regex::Regex;
use std::sync::LazyLock;

#[derive(Default, Debug, Clone, PartialEq)]
pub struct Header {
    pub title: Option<String>,
    pub code: Option<String>,
    pub region: Option<String>,
}

fn letter(c: u8) -> Option<&'static str> {
    Some(match c {
        b'E' => "USA", b'J' => "Japan", b'P' => "Europe", b'D' => "Germany", b'F' => "France", b'S' => "Spain",
        b'I' => "Italy", b'K' => "Korea", b'U' => "Australia", b'H' => "Netherlands", b'C' => "China",
        _ => return None,
    })
}

fn snes_country(c: u8) -> Option<&'static str> {
    Some(match c {
        0 => "Japan", 1 => "USA", 2 => "Europe", 3 => "Scandinavia", 6 => "France", 7 => "Netherlands", 8 => "Spain",
        9 => "Germany", 10 => "Italy", 11 => "China", 13 => "Korea", 15 => "Canada", 16 => "Brazil", 17 => "Australia",
        _ => return None,
    })
}

fn sega_letter(c: char) -> Option<&'static str> {
    Some(match c { 'J' => "Japan", 'U' => "USA", 'E' => "Europe", _ => return None })
}

fn sony(prefix: &str) -> Option<&'static str> {
    Some(match prefix {
        "SLUS" | "SCUS" | "ULUS" | "UCUS" => "USA",
        "SLES" | "SCES" | "ULES" | "UCES" => "Europe",
        "SLPS" | "SLPM" | "SCPS" | "PAPX" | "ULJM" | "ULJS" | "UCJS" => "Japan",
        "SCAJ" => "Asia",
        "SLKA" | "SCKA" => "Korea",
        _ => return None,
    })
}

static SPACES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").unwrap());

fn get(b: &[u8], start: usize, end: usize) -> &[u8] {
    let end = end.min(b.len());
    if start >= end { &[] } else { &b[start..end] }
}

/// Header text: Shift JIS (ASCII for most), up to the first NUL, without placeholders.
pub fn text(b: &[u8]) -> Option<String> {
    let b = b.split(|&c| c == 0).next().unwrap_or(&[]);
    let (s, _, _) = encoding_rs::SHIFT_JIS.decode(b);
    let s: String = s.chars().filter(|&c| c != '\u{FFFD}' && (c == ' ' || !(c.is_control() || c.is_whitespace()))).collect();
    let s = SPACES.replace_all(&s, " ").trim().to_string();
    let placeholder = ["sample program", "game title", "no name", "untitled"].contains(&s.to_lowercase().as_str());
    (s.chars().count() >= 2 && !placeholder).then_some(s)
}

fn latin1(b: &[u8]) -> String {
    b.iter().map(|&c| c as char).collect()
}

/// 'JUE'-style letters, or the later single hex digit (bit 0 Japan, 2 USA, 3 Europe).
fn sega_regions(b: &[u8]) -> Option<String> {
    let s = latin1(b);
    let s = s.trim_matches([' ', '\0']);
    let got: Vec<&str> = if s.len() == 1 && "0123456789ABCDF".contains(s) {
        let n = u8::from_str_radix(s, 16).unwrap();
        [(1, "Japan"), (4, "USA"), (8, "Europe")].iter().filter(|(bit, _)| n & bit != 0).map(|(_, r)| *r).collect()
    } else {
        s.chars().filter_map(sega_letter).collect()
    };
    let mut out: Vec<&str> = Vec::new();
    for r in got {
        if !out.contains(&r) {
            out.push(r);
        }
    }
    (!out.is_empty()).then(|| out.join(", "))
}

/// The 32-byte header at whichever of the standard places has a valid checksum pair
/// (also looked for 512 bytes further on, in case there is a copier header).
pub fn snes_header(rom: &[u8]) -> Option<&[u8]> {
    [0x7FC0usize, 0xFFC0, 0x40FFC0, 0x81C0, 0x101C0, 0x4101C0].into_iter().find_map(|at| {
        let h = rom.get(at..at + 32)?;
        (u16::from_le_bytes([h[28], h[29]]) ^ u16::from_le_bytes([h[30], h[31]]) == 0xFFFF).then_some(h)
    })
}

fn code(b: &[u8]) -> Option<String> {
    (b.len() == 4 && b.iter().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())).then(|| latin1(b))
}

fn nintendo(title: &[u8], c: &[u8]) -> Header {
    let code = code(c);
    let region = code.as_ref().and_then(|c| letter(c.as_bytes()[3])).map(String::from);
    Header { title: text(title), code, region }
}

static SEGA_CODE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:(?:GM|AI|OS|BR)\s+)?([A-Z0-9][A-Z0-9\-]*?)\s*(?:-(?:\d\d)?)?$").unwrap());

/// "GM MK-4419 -00" -> "MK-4419"
pub fn sega_code(b: &[u8]) -> Option<String> {
    let s = latin1(b);
    let s = s.split('\0').next().unwrap().split('\u{1}').next().unwrap().trim().to_string();
    SEGA_CODE.captures(&s).map(|m| m[1].to_string()).filter(|c| c.len() > 2)
}

/// Header of a cartridge image (already without copier header, native byte order).
pub fn of_rom(sid: &str, rom: &[u8]) -> Header {
    let n = rom.len();
    match sid {
        "gb" if n >= 0x150 => {
            let cgb = rom[0x143] & 0x80 != 0;
            // 0x14A says "Japan" or "elsewhere", but homebrew leaves it at 0 = Japan: no use.
            Header { title: text(&rom[0x134..if cgb { 0x13F } else { 0x144 }]), code: if cgb { code(&rom[0x13F..0x143]) } else { None }, region: None }
        }
        "gba" if n >= 0xC0 => nintendo(&rom[0xA0..0xAC], &rom[0xAC..0xB0]),
        "nds" if n >= 0x200 => nintendo(&rom[0..12], &rom[12..16]),
        "n64" if rom.first() == Some(&0x80) => nintendo(get(rom, 0x20, 0x34), get(rom, 0x3B, 0x3F)),
        "snes" => snes_header(rom).map(|h| Header { title: text(&h[..21]), code: None, region: snes_country(h[25]).map(String::from) }).unwrap_or_default(),
        "vb" if n >= 0x220 && code(&rom[n - 0x205..n - 0x201]).is_some() => nintendo(&rom[n - 0x220..n - 0x20C], &rom[n - 0x205..n - 0x201]),
        "pokemini" if get(rom, 0x21A4, 0x21AC) == b"NINTENDO" => nintendo(get(rom, 0x21B0, 0x21BC), get(rom, 0x21AC, 0x21B0)),
        "megadrive" | "32x" if get(rom, 0x100, 0x104) == b"SEGA" => Header {
            title: text(get(rom, 0x150, 0x180)).or_else(|| text(get(rom, 0x120, 0x150))),
            code: sega_code(get(rom, 0x180, 0x18E)),
            region: sega_regions(get(rom, 0x1F0, 0x1F3)),
        },
        "ngp" if get(rom, 0, 28).windows(6).any(|w| w == b"BY SNK") => Header { title: text(get(rom, 0x24, 0x30)), ..Default::default() },
        _ => Header::default(),
    }
}

/// GameCube/Wii disc header, also inside .rvz/.wia, .wbfs and .ciso. `head`: the first 0x8080 bytes.
pub fn of_gc_wii(head: &[u8]) -> Header {
    let at = if head.starts_with(b"RVZ") || head.starts_with(b"WIA") {
        0x58
    } else if head.starts_with(b"WBFS") {
        0x200
    } else if head.starts_with(b"CISO") && head.get(8) == Some(&1) {
        0x8000 // after the block map; the first block holds the disc header
    } else {
        0
    };
    of_gc_wii_disc(get(head, at, at + 0x80))
}

/// From the first bytes of the disc itself.
pub fn of_gc_wii_disc(h: &[u8]) -> Header {
    if h.len() < 6 || !h[..6].iter().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()) {
        return Header::default();
    }
    Header { title: text(get(h, 0x20, 0x80)), code: Some(latin1(&h[..6])), region: letter(h[3]).map(String::from) }
}

static SYSTEM_CNF: LazyLock<regex::bytes::Regex> =
    LazyLock::new(|| regex::bytes::Regex::new(r"([A-Z]{4})[_\-](\d{3})\.(\d{2})").unwrap());

pub fn of_disc(sid: &str, disc: &Disc) -> Header {
    let Some(trk) = disc.first_data() else { return Header::default() };
    let area = trk.sectors(0, 1);
    match sid {
        "saturn" => Header {
            title: text(get(&area, 0x60, 0xD0)),
            code: sega_code(get(&area, 0x20, 0x2A)),
            region: {
                let r: Vec<&str> = latin1(get(&area, 0x40, 0x50)).chars().filter_map(sega_letter).collect();
                (!r.is_empty()).then(|| r.join(", "))
            },
        },
        "dreamcast" => Header { title: text(get(&area, 0x80, 0x100)), code: sega_code(get(&area, 0x40, 0x4A)), region: sega_regions(get(&area, 0x30, 0x38)) },
        "segacd" => Header {
            title: text(get(&area, 0x150, 0x180)).or_else(|| text(get(&area, 0x120, 0x150))),
            code: sega_code(get(&area, 0x180, 0x18E)),
            region: sega_regions(get(&area, 0x1F0, 0x1F3)),
        },
        "pce" => Header { title: text(get(&trk.sectors(1, 1), 106, 128)), ..Default::default() },
        "psx" | "ps2" => {
            let cnf = readers::iso_read_file(trk, "SYSTEM.CNF", 4096).unwrap_or_default();
            SYSTEM_CNF.captures(&cnf).map(|m| {
                let prefix = latin1(&m[1]);
                Header { title: None, code: Some(format!("{prefix}-{}{}", latin1(&m[2]), latin1(&m[3]))), region: sony(&prefix).map(String::from) }
            }).unwrap_or_default()
        }
        "psp" => {
            let sfo = sfo(&readers::iso_read_file(trk, "PSP_GAME/PARAM.SFO", 1 << 16).unwrap_or_default());
            let id = sfo.iter().find(|(k, _)| k == "DISC_ID").map(|(_, v)| v.clone()).unwrap_or_default();
            let code = if id.len() == 9 && id[..4].bytes().all(|c| c.is_ascii_uppercase()) && id[4..].bytes().all(|c| c.is_ascii_digit()) {
                Some(format!("{}-{}", &id[..4], &id[4..]))
            } else {
                (!id.is_empty()).then_some(id)
            };
            let region = code.as_ref().and_then(|c| sony(c.get(..4)?)).map(String::from);
            Header { title: sfo.into_iter().find(|(k, _)| k == "TITLE").map(|(_, v)| v), code, region }
        }
        _ => Header::default(),
    }
}

/// PARAM.SFO: [(key, text value)].
pub(crate) fn sfo(b: &[u8]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if !b.starts_with(b"\0PSF") || b.len() < 20 {
        return out;
    }
    let u32at = |o: usize| get(b, o, o + 4).try_into().map(u32::from_le_bytes).unwrap_or(0) as usize;
    let (keys, data, n) = (u32at(8), u32at(12), u32at(16));
    for i in 0..n.min(64) {
        let e = get(b, 20 + i * 16, 36 + i * 16);
        if e.len() < 16 {
            break;
        }
        let ko = u16::from_le_bytes([e[0], e[1]]) as usize;
        let fmt = u16::from_le_bytes([e[2], e[3]]);
        let len = u32::from_le_bytes(e[4..8].try_into().unwrap()) as usize;
        let off = u32::from_le_bytes(e[12..16].try_into().unwrap()) as usize;
        if fmt == 0x0204 {
            let key = latin1(get(b, keys + ko, b.len()).split(|&c| c == 0).next().unwrap_or(&[]));
            let val = get(b, data + off, data + off + len).split(|&c| c == 0).next().unwrap_or(&[]);
            out.push((key, String::from_utf8_lossy(val).trim().to_string()));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sega_codes() {
        assert_eq!(sega_code(b"GM MK-4419-00 \x01\0").as_deref(), Some("MK-4419"));
        assert_eq!(sega_code(b"GM T-95035 -00").as_deref(), Some("T-95035"));
        assert_eq!(sega_regions(b"JUE").as_deref(), Some("Japan, USA, Europe"));
        assert_eq!(sega_regions(b"4  ").as_deref(), Some("USA"));
        assert_eq!(text(b"  KIRBY\xb0\0junk").as_deref(), Some("KIRBYｰ"));
        assert_eq!(text(b"UNTITLED"), None);
    }
}

/// Where the parts of a CIA are, the archive that 3DS titles are installed from
pub struct Cia {
    pub tmd: u64,
    pub content: u64,
    pub content_size: u64,
    /// Not in all: what the console shows before it is installed. The icon with the title is 0x400 in.
    pub meta: Option<u64>,
}

impl Cia {
    pub fn of(src: &dyn readers::Source) -> Option<Cia> {
        let h = src.read_at(0, 0x20);
        let le = |at: usize| h.get(at..at + 4).and_then(|b| b.try_into().ok()).map(u32::from_le_bytes).map(u64::from);
        if le(0)? != 0x2020 || le(4)? != 0 {
            return None;
        }
        let round = |n: u64| n.div_ceil(64) * 64;
        let ticket = round(0x2020) + round(le(8)?);
        let tmd = ticket + round(le(12)?);
        let content = tmd + round(le(16)?);
        let content_size = le(0x18)? | le(0x1C)? << 32;
        if content_size > 1 << 40 {
            return None;
        }
        Some(Cia { tmd, content, content_size, meta: (le(20)? >= 0x400 + 0x2008).then(|| round(content + content_size)) })
    }

    /// The title in English, else the first one there is: "short", and the long one that may have several lines
    pub fn title(&self, src: &dyn readers::Source) -> Option<(String, String)> {
        let icon = src.read_at(self.meta? + 0x400, 0x2008);
        if !icon.starts_with(b"SMDH") {
            return None;
        }
        let text = |at: usize, n: usize| {
            let units: Vec<u16> = get(&icon, at, at + n).chunks_exact(2).map(|p| u16::from_le_bytes([p[0], p[1]])).take_while(|u| *u != 0).collect();
            String::from_utf16_lossy(&units).split_whitespace().collect::<Vec<_>>().join(" ")
        };
        // Sixteen languages, of which the second is English
        [1].into_iter().chain(0..16).map(|i| 8 + i * 0x200).map(|at| (text(at, 0x80), text(at + 0x80, 0x100))).find(|t| !t.0.is_empty())
    }
}

/// "Name (CTR-P-AJRE)": what a 3DS file's name says, for one whose contents are encrypted
pub fn of_3ds_name(name: &str) -> Header {
    static CODE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b[CK]TR-[A-Z]-[A-Z0-9]{4}\b").unwrap());
    let code = CODE.find(name).map(|m| m.as_str().to_string());
    Header { title: None, region: code.as_ref().and_then(|c| letter(*c.as_bytes().last()?)).map(String::from), code }
}

/// Nintendo 3DS: the product code of the game, e.g. CTR-P-BRCE, in a cartridge image (NCSD) of its first
/// partition, in a CIA of its first content, or in that alone (NCCH). A CIA may also have the title.
pub fn of_3ds(src: &dyn readers::Source) -> Header {
    let cia = Cia::of(src);
    let start = match &cia {
        Some(cia) => cia.content,
        None if src.read_at(0x100, 4) == b"NCSD" => 0x4000,
        None => 0,
    };
    let title = cia.and_then(|c| c.title(src)).map(|t| t.0);
    let h = src.read_at(start + 0x100, 0x60);
    let code = latin1(get(&h, 0x50, 0x60).split(|&c| c == 0).next().unwrap_or(&[]));
    // The contents of a CIA may be encrypted as a whole.
    if get(&h, 0, 4) != b"NCCH" || !(code.starts_with("CTR-") || code.starts_with("KTR-")) {
        return Header { title, ..Default::default() };
    }
    let region = code.as_bytes().last().and_then(|&c| letter(c)).map(String::from);
    Header { title, code: Some(code), region }
}

/// Xbox game partition (XDVDFS, as in an .xiso): the certificate of /default.xbe gives the title,
/// the title ID as Redump writes it (0x4D530004 -> MS-004) and the regions.
pub fn of_xbox(src: &dyn readers::Source) -> Header {
    let le = |b: &[u8], at: usize| get(b, at, at + 4).try_into().map(u32::from_le_bytes).unwrap_or(0) as u64;
    let vd = src.read_at(0x10000, 0x800);
    if get(&vd, 0, 20) != b"MICROSOFT*XBOX*MEDIA" {
        return Header::default();
    }
    let dir = src.read_at(le(&vd, 20) * 2048, le(&vd, 24).min(1 << 20) as usize);
    // The directory is a binary tree of entries: left, right (u16, in 4-byte units), sector, size,
    // attributes, name length, name.
    let (mut at, mut steps, mut xbe) = (0usize, 0, None);
    while steps < 64 && at + 14 <= dir.len() {
        let name = get(&dir, at + 14, at + 14 + dir[at + 13] as usize).to_ascii_lowercase();
        let next = match name.as_slice().cmp(b"default.xbe") {
            std::cmp::Ordering::Equal => { xbe = Some((le(&dir, at + 4), le(&dir, at + 8))); break }
            std::cmp::Ordering::Greater => u16::from_le_bytes([dir[at], dir[at + 1]]),
            std::cmp::Ordering::Less => u16::from_le_bytes([dir[at + 2], dir[at + 3]]),
        };
        if next == 0 || next == 0xFFFF {
            break;
        }
        (at, steps) = (next as usize * 4, steps + 1);
    }
    let Some((sector, size)) = xbe else { return Header::default() };
    let x = src.read_at(sector * 2048, size.min(0x10000) as usize);
    if get(&x, 0, 4) != b"XBEH" {
        return Header::default();
    }
    let cert = get(&x, 0x118, 0x11C).try_into().map(u32::from_le_bytes).unwrap_or(0).wrapping_sub(le(&x, 0x104) as u32) as usize;
    let c = get(&x, cert, cert + 0xA4);
    if c.len() < 0xA4 {
        return Header::default();
    }
    let id = le(c, 8) as u32;
    let units: Vec<u16> = get(c, 0x0C, 0x5C).chunks(2).map(|p| u16::from_le_bytes([p[0], p[1]])).take_while(|&u| u != 0).collect();
    let title = String::from_utf16_lossy(&units).trim().to_string();
    let (a, b) = ((id >> 24) as u8, (id >> 16) as u8);
    let code = (a.is_ascii_uppercase() && b.is_ascii_uppercase()).then(|| format!("{}{}-{:03}", a as char, b as char, id & 0xFFFF));
    let flags = le(c, 0xA0);
    let region: Vec<&str> = [(1, "USA"), (2, "Japan"), (4, "Europe")].iter().filter(|(f, _)| flags & f != 0).map(|(_, r)| *r).collect();
    Header { title: (!title.is_empty()).then_some(title), code, region: (!region.is_empty()).then(|| region.join(", ")) }
}
