//! Everything that a game's header says, field by field, for people to read.
//!
//! Only what is needed is read from the [`Source`], so this also does for files that are far away.
use crate::headers;
use crate::readers::{self, Disc, Source, Track};

/// The names are also looked for by programs that translate them.
macro_rules! mark {
    ($id:literal) => { $id };
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    pub name: &'static str,
    pub value: String,
}

#[derive(Default)]
struct Fields(Vec<Field>);

impl Fields {
    /// Nothing for an empty value
    fn add(&mut self, name: &'static str, value: impl Into<String>) {
        let value = value.into();
        if !value.is_empty() {
            self.0.push(Field { name, value });
        }
    }

    fn yes(&mut self, name: &'static str, is: bool) {
        self.add(name, if is { "yes" } else { "no" });
    }

    fn text(&mut self, name: &'static str, b: &[u8]) {
        self.add(name, words(b));
    }

    fn hex(&mut self, name: &'static str, value: u64, digits: usize) {
        self.add(name, format!("0x{value:0digits$X}"));
    }
}

fn le(b: &[u8], at: usize, n: usize) -> u64 {
    b.get(at..at + n).map_or(0, |b| b.iter().rev().fold(0, |v, c| v << 8 | *c as u64))
}

fn be(b: &[u8], at: usize, n: usize) -> u64 {
    b.get(at..at + n).map_or(0, |b| b.iter().fold(0, |v, c| v << 8 | *c as u64))
}

fn part(b: &[u8], at: usize, n: usize) -> &[u8] {
    b.get(at.min(b.len())..(at + n).min(b.len())).unwrap_or(&[])
}

/// Text as it is there, up to the first zero (Shift JIS, which ASCII is part of)
fn words(b: &[u8]) -> String {
    let b = b.split(|c| *c == 0).next().unwrap_or(&[]);
    let (text, ..) = encoding_rs::SHIFT_JIS.decode(b);
    let text: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn utf16(b: &[u8]) -> String {
    let units: Vec<u16> = b.chunks_exact(2).map(|p| u16::from_le_bytes([p[0], p[1]])).take_while(|u| *u != 0).collect();
    String::from_utf16_lossy(&units).lines().map(str::trim).collect::<Vec<_>>().join(" ")
}

fn size(bytes: u64) -> String {
    match bytes {
        0 => "none".into(),
        b if b % (1 << 20) == 0 => format!("{} MiB", b >> 20),
        b if b % 1024 == 0 => format!("{} KiB", b >> 10),
        b => format!("{b} bytes"),
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|c| format!("{c:02X}")).collect::<Vec<_>>().join(" ")
}

/// With its name, if there is one
fn named(number: impl std::fmt::Display, name: Option<&str>) -> String {
    name.map_or_else(|| number.to_string(), |n| format!("{number} ({n})"))
}

fn from(table: &[&'static str], at: usize) -> Option<&'static str> {
    table.get(at).copied().filter(|n| !n.is_empty())
}

/// Nintendo's two characters for whoever made a game, the same on all of its systems
fn maker(code: &str) -> Option<&'static str> {
    Some(match code {
        "01" | "31" => "Nintendo", "02" => "Rocket Games", "08" | "38" => "Capcom", "09" => "Hot-B", "0A" => "Jaleco", "0B" => "Coconuts Japan", "0C" => "Elite Systems",
        "13" | "69" => "Electronic Arts", "18" => "Hudson Soft", "19" => "ITC Entertainment", "1A" => "Yanoman", "1D" => "Japan Clary", "1F" => "Virgin Games",
        "20" => "KSS", "24" => "PCM Complete", "25" => "San-X", "28" => "Kemco", "29" => "SETA", "30" | "70" => "Infogrames", "32" | "B2" => "Bandai", "34" | "A4" => "Konami",
        "35" => "HectorSoft", "39" => "Banpresto", "3C" => "Entertainment i", "3E" => "Gremlin", "41" => "Ubisoft", "42" => "Atlus", "44" | "4D" => "Malibu", "46" => "Angel",
        "47" => "Bullet-Proof Software", "49" => "Irem", "4A" => "Virgin Interactive", "4F" => "U.S. Gold", "50" => "Absolute", "51" | "B0" => "Acclaim", "52" => "Activision",
        "53" => "American Sammy", "54" => "GameTek / Take-Two", "55" => "Park Place", "56" => "LJN", "57" => "Matchbox", "59" => "Milton Bradley", "5A" => "Mindscape", "5B" => "Romstar",
        "5C" => "Naxat Soft", "5D" => "Tradewest / Midway", "5G" => "Majesco", "60" => "Titus", "61" => "Virgin Games", "64" => "LucasArts", "67" => "Ocean", "6E" => "Elite Systems",
        "6F" => "Electro Brain", "71" => "Interplay", "72" | "AA" => "Broderbund", "73" => "Sculptured Software", "75" => "SCi", "78" => "THQ", "79" => "Accolade", "7A" => "Triffix",
        "7C" => "MicroProse", "7D" => "Vivendi", "7F" => "Kemco", "80" => "Misawa", "83" => "LOZC", "86" => "Tokuma Shoten", "8B" => "Bullet-Proof Software", "8C" => "Vic Tokai",
        "8E" => "Ape", "8F" => "I'Max", "8P" => "Sega", "91" => "Chunsoft", "92" => "Video System", "93" => "Tsuburava", "95" => "Varie", "96" => "Yonezawa / S'Pal", "97" => "Kaneko",
        "99" => "Arc / Marvelous", "9A" => "Nihon Bussan", "9B" => "Tecmo", "9C" => "Imagineer", "9D" => "Banpresto", "9F" => "Nova", "A1" => "Hori Electric", "A2" => "Bandai",
        "A6" => "Kawada", "A7" => "Takara", "A9" => "Technos Japan", "AC" => "Toei Animation", "AD" => "Toho", "AF" => "Namco", "B1" => "ASCII / Nexoft", "B4" => "Enix",
        "B6" => "HAL Laboratory", "B7" => "SNK", "B9" => "Pony Canyon", "BA" => "Culture Brain", "BB" => "Sunsoft", "BD" => "Sony Imagesoft", "BF" => "Sammy", "C0" => "Taito",
        "C2" => "Kemco", "C3" => "Square", "C4" => "Tokuma Shoten", "C5" => "Data East", "C6" => "Tonkin House", "C8" => "Koei", "C9" => "UFL", "CA" => "Ultra", "CB" => "Vap",
        "CC" => "Use Corporation", "CD" => "Meldac", "CE" => "Pony Canyon", "CF" => "Angel", "D0" => "Taito", "D1" => "Sofel", "D2" => "Quest", "D3" => "Sigma", "D4" => "Ask Kodansha",
        "D6" => "Naxat Soft", "D7" => "Copya System", "D9" => "Banpresto", "DA" => "Tomy", "DB" => "LJN", "DD" => "NCS", "DE" => "Human", "DF" => "Altron", "E0" => "Jaleco",
        "E1" => "Towa Chiki", "E2" => "Yutaka", "E3" => "Varie", "E5" => "Epoch", "E7" => "Athena", "E8" => "Asmik", "E9" => "Natsume", "EA" => "King Records", "EB" => "Atlus",
        "EC" => "Epic / Sony Records", "EE" => "IGS", "F0" => "A Wave", "F3" => "Extreme Entertainment", "FF" => "LJN", "GD" => "Square Enix",
        _ => return None,
    })
}

fn made_by(code: &[u8]) -> String {
    let code = words(code);
    if code.is_empty() { code } else { named(&code, maker(&code)) }
}

fn nintendo_region(code: &[u8]) -> Option<&'static str> {
    Some(match code.get(3)? {
        b'A' => "all regions", b'E' => "USA", b'J' => "Japan", b'P' | b'X' | b'Y' => "Europe", b'D' => "Germany", b'F' => "France", b'S' => "Spain", b'I' => "Italy", b'K' => "Korea",
        b'U' => "Australia", b'H' => "Netherlands", b'C' => "China", b'W' => "Taiwan", b'R' => "Russia", b'O' => "international",
        _ => return None,
    })
}

fn product(f: &mut Fields, code: &[u8]) {
    f.text(mark!("Product code"), code);
    f.add(mark!("Region"), nintendo_region(code).unwrap_or_default());
}

/// Whether a stored checksum is right
fn sum(stored: u64, digits: usize, computed: u64) -> String {
    if stored == computed { format!("0x{stored:0digits$X} (valid)") } else { format!("0x{stored:0digits$X} (invalid, expected 0x{computed:0digits$X})") }
}

/// Is there anything to show for games of this system?
pub fn has_header(system: &str) -> bool {
    ["nes", "fds", "gb", "gbc", "gba", "nds", "3ds", "n64", "snes", "vb", "pokemini", "megadrive", "32x", "sms", "gg", "lynx", "a7800", "ngp", "ngpc", "ws", "wsc", "gc", "wii", "xbox"].contains(&system)
        || is_disc(system)
}

/// Those whose games are on discs that [`disc`] is for
pub fn is_disc(system: &str) -> bool {
    ["segacd", "saturn", "dreamcast", "pce", "psx", "ps2", "psp", "3do", "pcfx", "neogeocd"].contains(&system)
}

/// The header of a game that is a single file: `size` bytes, in `src`. `ext`: its extension
pub fn rom(system: &str, ext: &str, src: &dyn Source, size: u64) -> Vec<Field> {
    let mut f = Fields::default();
    let at = |from: u64, n: usize| if from < size { src.read_at(from, n.min((size - from) as usize)) } else { Vec::new() };
    let head = at(0, 0x200);
    match system {
        _ if head.starts_with(b"NES\x1a") => nes(&mut f, &head, size),
        "fds" => fds(&mut f, &at(0, 16 + 0x38 + 2)),
        "gb" | "gbc" => gb(&mut f, &head, size, src),
        "gba" => gba(&mut f, &head),
        "nds" => nds(&mut f, &at(0, 0x400), &at),
        "3ds" => match crate::headers::Cia::of(src) {
            Some(c) => cia(&mut f, &c, src, &at),
            None => ctr(&mut f, &head, &at),
        },
        "n64" => n64(&mut f, at(0, 0x1000)),
        "snes" => snes(&mut f, ext, size, &at),
        "vb" if size >= 0x220 => vb(&mut f, &at(size - 0x220, 0x20)),
        "pokemini" => pokemini(&mut f, &at(0x2100, 0xD0)),
        "megadrive" | "32x" => megadrive(&mut f, ext, size, &at),
        "sms" | "gg" => sms(&mut f, size, &at),
        "lynx" => lynx(&mut f, &head),
        "a7800" => a7800(&mut f, &head),
        "ngp" | "ngpc" => ngp(&mut f, &head),
        "ws" | "wsc" if size >= 16 => ws(&mut f, &at(size - 16, 16), size, src),
        "wii" if ext == "wad" => wad(&mut f, &at),
        "gc" | "wii" => gc_wii(&mut f, &at),
        "xbox" => xbox(&mut f, src),
        _ => {}
    }
    f.0
}

// iNES and NES 2.0

fn nes_mapper(n: u64) -> Option<&'static str> {
    Some(match n {
        0 => "NROM", 1 => "MMC1", 2 => "UxROM", 3 => "CNROM", 4 => "MMC3, MMC6", 5 => "MMC5", 6 => "Front Fareast Magic Card 1M/2M", 7 => "AxROM", 8 => "Front Fareast Magic Card, GxROM", 9 => "MMC2",
        10 => "MMC4", 11 => "Color Dreams", 12 => "MMC3 variant, Dragon Ball Z 5", 13 => "CPROM", 15 => "K-1029, 100-in-1 Contra Function 16", 16 => "Bandai FCG", 17 => "Front Fareast Super Magic Card",
        18 => "Jaleco SS 88006", 19 => "Namco 129, 163", 20 => "Famicom Disk System", 21 => "Konami VRC4a, VRC4c", 22 => "Konami VRC2a", 23 => "Konami VRC2b, VRC4e, VRC4f", 24 => "Konami VRC6a",
        25 => "Konami VRC4b, VRC4d, VRC2c", 26 => "Konami VRC6b", 27 => "World Hero", 28 => "Action 53", 30 => "UNROM 512", 31 => "NSF player boards", 32 => "Irem G-101", 33 => "Taito TC0190", 34 => "BNROM, NINA-001",
        35 => "J.Y. Company", 36 => "TXC", 37 => "MMC3 multicart: Super Mario Bros. + Tetris + World Cup", 38 => "Bit Corp. UNL-PCI556", 40 => "NTDEC 2722", 41 => "Caltron 6-in-1", 42 => "FDS conversions", 44 => "MMC3 multicart",
        45 => "MMC3 multicart", 46 => "Rumble Station", 47 => "MMC3 multicart: Spike V'Ball + World Cup", 48 => "Taito TC0690", 49 => "MMC3 multicart", 52 => "MMC3 multicart", 64 => "Tengen RAMBO-1", 65 => "Irem H3001",
        66 => "GxROM, MHROM", 67 => "Sunsoft-3", 68 => "Sunsoft-4", 69 => "Sunsoft FME-7, 5A, 5B", 70 => "Bandai", 71 => "Camerica, Codemasters", 72 => "Jaleco JF-17", 73 => "Konami VRC3", 74 => "MMC3 variant, Waixing",
        75 => "Konami VRC1", 76 => "Namco 109 variant", 77 => "Irem", 78 => "Irem 74HC161, Jaleco", 79 => "AVE NINA-003, NINA-006", 80 => "Taito X1-005", 82 => "Taito X1-017", 85 => "Konami VRC7", 86 => "Jaleco JF-13",
        87 => "Jaleco J87", 88 => "Namco 118", 89 => "Sunsoft-2 (Sunsoft-3 board)", 90 => "J.Y. Company", 91 => "J.Y. Company", 92 => "Jaleco JF-19", 93 => "Sunsoft-2 (Sunsoft-3R board)", 94 => "UN1ROM", 95 => "NAMCOT-3425",
        96 => "Oeka Kids", 97 => "Irem TAM-S1", 99 => "Vs. System", 101 => "Jaleco JF-10", 105 => "NES-EVENT", 107 => "Magic Series", 111 => "GTROM", 112 => "NTDEC", 113 => "AVE NINA-006 multicart", 115 => "Kasheng MMC3",
        116 => "SOMARI-P", 118 => "TxSROM", 119 => "TQROM", 137 => "Sachen 8259D", 138 => "Sachen 8259B", 139 => "Sachen 8259C", 140 => "Jaleco JF-11, JF-14", 141 => "Sachen 8259A", 144 => "Death Race", 146 => "NINA-003, NINA-006",
        148 => "Sachen SA-008-A", 150 => "Sachen SA-015", 151 => "Konami VRC1 (Vs. System)", 152 => "Bandai", 153 => "Bandai FCG with SRAM", 154 => "Namco 118 variant", 155 => "MMC1A", 157 => "Bandai Datach", 158 => "Tengen RAMBO-1 variant",
        159 => "Bandai LZ93D50 with X24C01", 163 => "Nanjing", 164 => "Dongda", 165 => "MMC3 and MMC2, Fire Emblem", 166 | 167 => "Subor", 176 => "Waixing FK23C", 180 => "UNROM with a fixed first bank", 184 => "Sunsoft-1", 185 => "CNROM with copy protection",
        188 => "Bandai Karaoke Studio", 192 | 194 | 195 => "MMC3 variant, Waixing", 206 => "Namco 108, DxROM", 207 => "Taito X1-005 variant", 210 => "Namco 175, 340", 218 => "Magic Floor", 225 | 226 | 227 | 228 => "multicart", 232 => "Camerica Quattro", 234 => "Maxi 15",
        235 => "Golden Game multicart", 268 => "SMD132, SMD133", 
        _ => return None,
    })
}

const NES_DEVICES: [&str; 0x40] = [
    "unspecified", "standard controllers", "NES Four Score", "Famicom four-player adapter", "Vs. System", "Vs. System, reversed inputs", "Vs. Pinball", "Vs. Zapper", "Zapper", "two Zappers", "Bandai Hyper Shot", "Power Pad, side A", "Power Pad, side B",
    "Family Trainer, side A", "Family Trainer, side B", "Arkanoid Vaus (NES)", "Arkanoid Vaus (Famicom)", "two Vaus and Data Recorder", "Konami Hyper Shot", "Coconuts Pachinko", "Exciting Boxing punching bag", "Jissen Mahjong", "Party Tap", "Oeka Kids tablet",
    "Sunsoft Barcode Battler", "Miracle Piano", "Pokkun Moguraa", "Top Rider", "Double-Fisted", "Famicom 3D System", "Doremikko keyboard", "R.O.B. Gyro Set", "Famicom Data Recorder", "ASCII Turbo File", "IGS Storage Battle Box", "Family BASIC keyboard and Data Recorder",
    "Dongda PEC-586 keyboard", "Bit Corp. Bit-79 keyboard", "Subor keyboard", "Subor keyboard and mouse", "Subor keyboard and mouse", "SNES mouse", "multicart", "two SNES controllers", "RacerMate bicycle", "U-Force", "R.O.B. Stack-Up", "City Patrolman lightgun", "Sharp C1 cassette",
    "standard controllers, swapped", "Excalibur Sudoku pad", "ABL Pinball", "Golden Nugget Casino", "", "", "", "", "", "", "", "", "", "", "",
];

fn nes(f: &mut Fields, h: &[u8], size_of_file: u64) {
    let b = |i: usize| h.get(i).copied().unwrap_or(0) as u64;
    let new = b(7) & 0x0C == 8;
    // DiskDude! and the like were written over the last bytes, which means that byte 7 is not to be trusted either.
    let junk = !new && h.get(12..16).is_some_and(|z| z.iter().any(|c| *c != 0));
    f.add(mark!("Format"), if new { "NES 2.0" } else if junk { "iNES (archaic, bytes 7-15 undefined)" } else { "iNES" });
    // With an exponent for sizes that are no multiple of a bank
    let rom = |low: u64, high: u64, bank: u64| if high == 15 { 1u64.checked_shl((low >> 2) as u32).unwrap_or(0).saturating_mul((low & 3) * 2 + 1) } else { (high << 8 | low) * bank };
    let (prg, chr) = if new { (rom(b(4), b(9) & 15, 16384), rom(b(5), b(9) >> 4, 8192)) } else { (if b(4) == 0 { 256 } else { b(4) } * 16384, b(5) * 8192) };
    f.add(mark!("PRG ROM"), size(prg));
    f.add(mark!("CHR ROM"), if chr == 0 { "none (CHR RAM)".into() } else { size(chr) });
    let mapper = b(6) >> 4 | if junk { 0 } else { b(7) & 0xF0 } | if new { (b(8) & 15) << 8 } else { 0 };
    f.add(mark!("Mapper"), named(mapper, nes_mapper(mapper)));
    if new {
        f.add(mark!("Submapper"), (b(8) >> 4).to_string());
    }
    f.add(mark!("Mirroring"), if b(6) & 8 != 0 { "four-screen / mapper-controlled" } else if b(6) & 1 != 0 { "vertical" } else { "horizontal / mapper-controlled" });
    f.yes(mark!("Battery"), b(6) & 2 != 0);
    f.yes(mark!("Trainer (512 bytes)"), b(6) & 4 != 0);
    let trainer = if b(6) & 4 != 0 { 512 } else { 0 };
    if new {
        let ram = |shift: u64| if shift == 0 { 0 } else { 64u64 << shift };
        for (name, shift) in [(mark!("PRG RAM"), b(10) & 15), (mark!("PRG NVRAM"), b(10) >> 4), (mark!("CHR RAM"), b(11) & 15), (mark!("CHR NVRAM"), b(11) >> 4)] {
            f.add(name, size(ram(shift)));
        }
        f.add(mark!("Timing"), ["NTSC", "PAL", "multi-region", "Dendy"][(b(12) & 3) as usize]);
        let kind = b(7) & 3;
        let extended = ["", "", "", "Famicom clone with decimal mode", "NES with EPSM", "V.R. Technology VT01", "VT02", "VT03", "VT09", "VT32", "VT369", "UMC UM6578", "Famicom Network System"];
        f.add(mark!("Console"), match kind {
            0 => "NES, Famicom".into(),
            1 => "Vs. System".into(),
            2 => "PlayChoice-10".into(),
            _ => named(b(13) & 15, from(&extended, (b(13) & 15) as usize)),
        });
        if kind == 1 {
            let ppus = ["RP2C03", "RP2C03G", "RP2C04-0001", "RP2C04-0002", "RP2C04-0003", "RP2C04-0004", "RC2C03B", "RC2C03C", "RC2C05-01", "RC2C05-02", "RC2C05-03", "RC2C05-04", "RC2C05-05"];
            let boards = ["Unisystem", "Unisystem, RBI Baseball protection", "Unisystem, TKO Boxing protection", "Unisystem, Super Xevious protection", "Unisystem, Ice Climber Japan protection", "Dual System", "Dual System, Raid on Bungeling Bay protection"];
            f.add(mark!("Vs. System PPU"), named(b(13) & 15, from(&ppus, (b(13) & 15) as usize)));
            f.add(mark!("Vs. System hardware"), named(b(13) >> 4, from(&boards, (b(13) >> 4) as usize)));
        }
        f.add(mark!("Other ROMs"), (b(14) & 3).to_string());
        f.add(mark!("Default expansion device"), named(b(15) & 0x3F, from(&NES_DEVICES, (b(15) & 0x3F) as usize)));
    } else if !junk {
        f.yes(mark!("Vs. System"), b(7) & 1 != 0);
        f.yes(mark!("PlayChoice-10"), b(7) & 2 != 0);
        f.add(mark!("PRG RAM"), if b(8) == 0 { "unspecified (8 KiB)".into() } else { size(b(8) * 8192) });
        f.add(mark!("TV system"), if b(9) & 1 != 0 { "PAL" } else { "NTSC or unspecified" });
        if b(10) != 0 {
            f.hex(mark!("Flags 10 (unofficial)"), b(10), 2);
        }
        if b(11) != 0 {
            f.hex(mark!("Byte 11 (unused)"), b(11), 2);
        }
    } else {
        f.add(mark!("Text in unused bytes"), h[7..16].iter().map(|c| if c.is_ascii_graphic() || *c == b' ' { *c as char } else { '.' }).collect::<String>());
    }
    let there = 16 + trainer + prg + chr;
    f.add(mark!("Trailing data"), match size_of_file {
        s if s < there => format!("file truncated by {}", size(there - s)),
        s if s > there => size(s - there),
        _ => String::new(),
    });
    f.add(mark!("Raw bytes"), hex(part(h, 0, 16)));
}

fn date_bcd(b: &[u8], base: u64) -> String {
    // The Famicom Disk System counts years by the emperor's.
    let n = |i: usize| b.get(i).map_or(0, |c| (c >> 4) as u64 * 10 + (c & 15) as u64);
    if b.len() < 3 || b[0] == 0xFF || n(1) == 0 || n(1) > 12 { String::new() } else { format!("{:04}-{:02}-{:02}", n(0) + if n(0) >= 83 { 1900 } else { base }, n(1), n(2)) }
}

fn fds(f: &mut Fields, all: &[u8]) {
    let header = all.starts_with(b"FDS\x1a");
    f.add(mark!("Format"), if header { "fwNES (.fds)" } else { "headerless" });
    if header {
        f.add(mark!("Disk sides"), all[4].to_string());
    }
    let b = if header { &all[16..] } else { all };
    if part(b, 1, 14) != b"*NINTENDO-HVC*" {
        return;
    }
    let maker_code = format!("{:02X}", b[15]);
    f.add(mark!("Maker"), named(&maker_code, maker(&maker_code)));
    f.text(mark!("Game name"), part(b, 16, 3));
    f.add(mark!("Kind"), match b[19] { b' ' => "normal", b'E' => "event", b'R' => "reduced price", _ => "" });
    f.add(mark!("Version"), b[20].to_string());
    f.add(mark!("Side"), if b[21] == 0 { "A" } else { "B" });
    f.add(mark!("Disk number"), (b[22] as u32 + 1).to_string());
    f.add(mark!("Disk type"), match b[23] { 0 => "FMC (standard)", 1 => "FSC (shutter)", _ => "" });
    f.add(mark!("Boot file ID"), b[25].to_string());
    f.add(mark!("Manufacturing date"), date_bcd(part(b, 31, 3), 1925));
    f.add(mark!("Country"), if b[34] == 0x49 { "Japan" } else { "" });
    f.add(mark!("Rewrite date"), date_bcd(part(b, 44, 3), 1925));
    f.hex(mark!("Disk Writer serial number"), be(b, 49, 2), 4);
    f.add(mark!("Rewrite count"), format!("{:x}", b.get(52).copied().unwrap_or(0)));
}

fn gb(f: &mut Fields, h: &[u8], size_of_file: u64, src: &dyn Source) {
    if h.len() < 0x150 {
        return;
    }
    let colour = h[0x143];
    let new = colour & 0x80 != 0;
    // Later games have the code in what were the last letters of the title.
    let code = new && h[0x13F..0x143].iter().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit());
    f.text(mark!("Title"), &h[0x134..if code { 0x13F } else if new { 0x143 } else { 0x144 }]);
    if code {
        product(f, &h[0x13F..0x143]);
    }
    f.add(mark!("Game Boy Color"), match colour { 0xC0 => "required (0xC0)".into(), 0x80 => "supported (0x80)".into(), c if c & 0x80 != 0 => format!("0x{c:02X}"), _ => "unsupported".to_string() });
    f.add(mark!("Super Game Boy"), if h[0x146] == 3 && h[0x14B] == 0x33 { "supported" } else { "unsupported" });
    let kinds = [
        (0x00, "ROM only"), (0x01, "MBC1"), (0x02, "MBC1, RAM"), (0x03, "MBC1, RAM, battery"), (0x05, "MBC2"), (0x06, "MBC2, battery"), (0x08, "ROM, RAM"), (0x09, "ROM, RAM, battery"), (0x0B, "MMM01"), (0x0C, "MMM01, RAM"),
        (0x0D, "MMM01, RAM, battery"), (0x0F, "MBC3, clock, battery"), (0x10, "MBC3, clock, RAM, battery"), (0x11, "MBC3"), (0x12, "MBC3, RAM"), (0x13, "MBC3, RAM, battery"), (0x19, "MBC5"), (0x1A, "MBC5, RAM"), (0x1B, "MBC5, RAM, battery"),
        (0x1C, "MBC5, rumble"), (0x1D, "MBC5, rumble, RAM"), (0x1E, "MBC5, rumble, RAM, battery"), (0x20, "MBC6"), (0x22, "MBC7, motion sensor, rumble, RAM, battery"), (0xFC, "Pocket Camera"), (0xFD, "Bandai TAMA5"), (0xFE, "HuC3"), (0xFF, "HuC1, RAM, battery"),
    ];
    f.add(mark!("Cartridge type"), named(format!("0x{:02X}", h[0x147]), kinds.iter().find(|k| k.0 == h[0x147]).map(|k| k.1)));
    let rom = match h[0x148] { n @ 0..=8 => 32768u64 << n, 0x52 => 72 * 16384, 0x53 => 80 * 16384, 0x54 => 96 * 16384, _ => 0 };
    f.add(mark!("ROM"), if rom > 0 { size(rom) } else { format!("0x{:02X}", h[0x148]) });
    let ram = match h[0x149] { 0 => 0, 1 => 2048, 2 => 8192, 3 => 32768, 4 => 131072, 5 => 65536, _ => u64::MAX };
    f.add(mark!("RAM"), if [5, 6].contains(&h[0x147]) { "512 x 4 bits (MBC2)".into() } else if ram < u64::MAX { size(ram) } else { format!("0x{:02X}", h[0x149]) });
    f.add(mark!("Destination"), if h[0x14A] == 0 { "Japan" } else { "overseas only" });
    if h[0x14B] == 0x33 {
        f.add(mark!("Licensee"), made_by(&h[0x144..0x146]));
    } else {
        let old = format!("{:02X}", h[0x14B]);
        f.add(mark!("Licensee (old code)"), if h[0x14B] == 0 { "00 (none)".into() } else { named(&old, maker(&old)) });
    }
    f.add(mark!("Version"), h[0x14C].to_string());
    let header = h[0x134..0x14D].iter().fold(0u8, |s, c| s.wrapping_sub(*c).wrapping_sub(1));
    f.add(mark!("Header checksum"), sum(h[0x14D] as u64, 2, header as u64));
    f.add(mark!("Global checksum"), checked(be(h, 0x14E, 2), size_of_file, src, |all| {
        let whole = all.iter().fold(0u16, |s, c| s.wrapping_add(*c as u16));
        whole.wrapping_sub(h[0x14E] as u16).wrapping_sub(h[0x14F] as u16) as u64
    }));
    f.yes(mark!("Nintendo logo valid"), crc32fast::hash(&h[0x104..0x134]) == 0x4619_5417);
    f.add(mark!("Entry point"), hex(&h[0x100..0x104]));
}

/// Checksums over all of a file are only looked at if it is small, as it may be far away.
fn checked(stored: u64, size_of_file: u64, src: &dyn Source, compute: impl Fn(&[u8]) -> u64) -> String {
    if size_of_file > 8 << 20 {
        return format!("0x{stored:04X}");
    }
    let all = src.read_at(0, size_of_file as usize);
    if all.len() as u64 == size_of_file { sum(stored, 4, compute(&all)) } else { format!("0x{stored:04X}") }
}

fn gba(f: &mut Fields, h: &[u8]) {
    if h.len() < 0xC0 {
        return;
    }
    f.text(mark!("Title"), &h[0xA0..0xAC]);
    product(f, &h[0xAC..0xB0]);
    f.add(mark!("Kind"), match h[0xAC] {
        b'A' | b'B' | b'C' => "normal", b'F' => "Famicom Mini, Classic NES Series", b'K' => "motion sensor", b'P' => "e-Reader", b'R' => "rumble and gyro sensor", b'U' => "clock and solar sensor", b'V' => "rumble", b'M' => "GBA Video", _ => "",
    });
    f.add(mark!("Maker"), made_by(&h[0xB0..0xB2]));
    f.hex(mark!("Unit code"), h[0xB3] as u64, 2);
    f.hex(mark!("Device type"), h[0xB4] as u64, 2);
    f.add(mark!("Version"), h[0xBC].to_string());
    let header = h[0xA0..0xBD].iter().fold(0u8, |s, c| s.wrapping_sub(*c)).wrapping_sub(0x19);
    f.add(mark!("Header checksum"), sum(h[0xBD] as u64, 2, header as u64));
    f.yes(mark!("Fixed byte valid (0x96)"), h[0xB2] == 0x96);
    f.add(mark!("Entry point"), hex(&h[..4]));
}

type At<'a> = &'a dyn Fn(u64, usize) -> Vec<u8>;

fn crc16(b: &[u8]) -> u64 {
    b.iter().fold(0xFFFFu16, |mut c, x| {
        c ^= *x as u16;
        for _ in 0..8 {
            c = if c & 1 != 0 { c >> 1 ^ 0xA001 } else { c >> 1 };
        }
        c
    }) as u64
}

fn nds(f: &mut Fields, h: &[u8], at: At) {
    if h.len() < 0x200 {
        return;
    }
    f.text(mark!("Title"), &h[..12]);
    let banner = le(h, 0x68, 4);
    if banner != 0 {
        let b = at(banner, 0x840);
        for (i, name) in [mark!("Title in the menu (Japanese)"), mark!("Title in the menu (English)"), mark!("Title in the menu (French)"), mark!("Title in the menu (German)"), mark!("Title in the menu (Italian)"), mark!("Title in the menu (Spanish)")].into_iter().enumerate() {
            f.add(name, utf16(part(&b, 0x240 + i * 0x100, 0x100)).split_whitespace().collect::<Vec<_>>().join(" "));
        }
    }
    product(f, &h[12..16]);
    f.add(mark!("Maker"), made_by(&h[16..18]));
    f.add(mark!("Console"), match h[0x12] { 0 => "Nintendo DS", 2 => "Nintendo DS and DSi", 3 => "Nintendo DSi", _ => "" });
    f.add(mark!("Cartridge size"), size(1u64.checked_shl(17 + h[0x14] as u32).unwrap_or(0)));
    f.add(mark!("Region lock"), match h[0x1D] { 0 => "none".into(), 0x40 => "Korea".into(), 0x80 => "China".into(), n => format!("0x{n:02X}") });
    f.add(mark!("Version"), h[0x1E].to_string());
    f.yes(mark!("Autostart"), h[0x1F] & 4 != 0);
    f.add(mark!("Encryption seed"), h[0x13].to_string());
    for (name, i) in [(mark!("ARM9 program"), 0x20), (mark!("ARM7 program"), 0x30)] {
        f.add(name, format!("{} bytes at 0x{:X}, load 0x{:08X}, entry 0x{:08X}", le(h, i + 12, 4), le(h, i, 4), le(h, i + 8, 4), le(h, i + 4, 4)));
    }
    for (name, i) in [(mark!("File names"), 0x40), (mark!("File table"), 0x48), (mark!("ARM9 overlays"), 0x50), (mark!("ARM7 overlays"), 0x58)] {
        f.add(name, if le(h, i + 4, 4) == 0 { "none".into() } else { format!("{} bytes at 0x{:X}", le(h, i + 4, 4), le(h, i, 4)) });
    }
    f.hex(mark!("Icon/title offset"), banner, 1);
    f.add(mark!("Used ROM size"), size(le(h, 0x80, 4)));
    f.hex(mark!("Secure area checksum"), le(h, 0x6C, 2), 4);
    f.add(mark!("Logo checksum"), sum(le(h, 0x15C, 2), 4, crc16(&h[0xC0..0x15C])));
    f.add(mark!("Header checksum"), sum(le(h, 0x15E, 2), 4, crc16(&h[..0x15E])));
}

fn ctr(f: &mut Fields, h: &[u8], at: At) {
    if part(h, 0x100, 4) == b"NCCH" {
        return ncch(f, h);
    }
    if part(h, 0x100, 4) != b"NCSD" {
        return;
    }
    f.add(mark!("Format"), "NCSD (cartridge)");
    f.add(mark!("Cartridge size"), size(le(h, 0x104, 4) * 512));
    f.hex(mark!("Media id"), le(h, 0x108, 8), 16);
    let names = ["game", "manual", "download play", "", "", "", "New 3DS update", "update"];
    let mut first = 0;
    for (i, name) in names.iter().enumerate() {
        let (start, long) = (le(h, 0x120 + i * 8, 4) * 512, le(h, 0x124 + i * 8, 4) * 512);
        if long > 0 {
            f.add(mark!("Partition"), format!("{}: {} at 0x{start:X}", named(i, Some(name).copied().filter(|n| !n.is_empty())), size(long)));
            first = if first == 0 { start } else { first };
        }
    }
    if first > 0 {
        ncch(f, &at(first, 0x200));
    }
}

fn cia(f: &mut Fields, c: &crate::headers::Cia, src: &dyn Source, at: At) {
    if let Some((short, long)) = c.title(src) {
        f.add(mark!("Title"), if long.is_empty() { short } else { long });
    }
    f.add(mark!("Format"), "CIA");
    let t = at(c.tmd, 0xB04 + 0x30 * 64);
    let id = part(&t, 0x18C, 8);
    if id.len() == 8 && t.len() >= 0xB04 {
        f.hex(mark!("Title id"), be(id, 0, 8), 16);
        f.add(mark!("Kind"), match be(id, 0, 4) { 0x40000 => "game", 0x40001 => "download play", 0x40002 => "demo", 0x4000E => "update", 0x4008C => "downloadable content", k if k & 0x10 != 0 => "system", _ => "" });
        let v = be(&t, 0x1DC, 2);
        f.add(mark!("Version"), format!("{}.{}.{}", v >> 10, v >> 4 & 63, v & 15));
        let contents: Vec<&[u8]> = part(&t, 0xB04, 0x30 * be(&t, 0x1DE, 2).min(64) as usize).chunks_exact(0x30).collect();
        if contents.iter().any(|c| be(c, 6, 2) & 1 != 0) {
            f.add(mark!("Encryption"), "encrypted");
            return;
        }
    }
    ncch(f, &at(c.content, 0x200));
}

fn ncch(f: &mut Fields, h: &[u8]) {
    if part(h, 0x100, 4) != b"NCCH" {
        return;
    }
    let code = words(part(h, 0x150, 16));
    f.add(mark!("Product code"), code.clone());
    f.add(mark!("Region"), code.len().checked_sub(4).and_then(|i| nintendo_region(code.as_bytes().get(i..)?)).unwrap_or_default());
    f.add(mark!("Maker"), made_by(part(h, 0x110, 2)));
    f.hex(mark!("Program id"), le(h, 0x118, 8), 16);
    f.add(mark!("Format version"), le(h, 0x112, 2).to_string());
    f.add(mark!("Console"), match h.get(0x18C) { Some(1) => "Nintendo 3DS", Some(2) => "New Nintendo 3DS", _ => "" });
    f.add(mark!("Encryption"), if h.get(0x18F).is_some_and(|x| x & 4 != 0) { "none" } else { "encrypted" });
}

fn n64(f: &mut Fields, mut h: Vec<u8>) {
    if h.len() < 0x40 {
        return;
    }
    f.add(mark!("Byte order"), match h[0] {
        0x37 => {
            h.chunks_exact_mut(2).for_each(|w| w.swap(0, 1));
            "pairs swapped (.v64)"
        }
        0x40 => {
            h.chunks_exact_mut(4).for_each(|w| w.reverse());
            "little-endian (.n64)"
        }
        0x80 => "big-endian (.z64)",
        _ => return,
    });
    f.text(mark!("Title"), &h[0x20..0x34]);
    f.add(mark!("Medium"), match h[0x3B] { b'N' => "cartridge", b'D' => "64DD disk", b'C' => "cartridge, 64DD expandable", b'E' => "64DD expansion disk", b'Z' => "Aleck64", _ => "" });
    f.text(mark!("Product code"), &h[0x3B..0x3F]);
    let region = match h[0x3E] { b'7' => Some("beta"), b'B' => Some("Brazil"), b'N' => Some("Canada"), b'G' => Some("Gateway 64, NTSC"), b'L' => Some("Gateway 64, PAL"), b'A' => Some("Asia"), _ => nintendo_region(&h[0x3B..0x3F]) };
    f.add(mark!("Region"), region.unwrap_or_default());
    f.add(mark!("Version"), format!("1.{}", h[0x3F]));
    f.add(mark!("Checksums"), format!("0x{:08X}, 0x{:08X}", be(&h, 0x10, 4), be(&h, 0x14, 4)));
    let chip = match (h.len() >= 0x1000).then(|| crc32fast::hash(&h[0x40..0x1000])) {
        Some(0x6170_A4A1) => "6101", Some(0x90BB_6CB5) => "6102, 7101", Some(0x0B05_0EE0) => "6103, 7103", Some(0x98BC_2C86) => "6105, 7105", Some(0xACC8_580A) => "6106, 7106", Some(0x009E_9EA3) => "7102", _ => "unknown",
    };
    f.add(mark!("Copy protection chip (CIC)"), chip);
    f.hex(mark!("Entry point"), be(&h, 8, 4), 8);
    f.add(mark!("Library version"), format!("{}.{}{}", h[14] / 10, h[14] % 10, if h[15].is_ascii_graphic() { (h[15] as char).to_string() } else { String::new() }));
    f.hex(mark!("Clock rate"), be(&h, 4, 4), 8);
    f.hex(mark!("Bus settings"), be(&h, 0, 4), 8);
}

fn snes(f: &mut Fields, ext: &str, size_of_file: u64, at: At) {
    let copier = if ["smc", "sfc", "swc", "fig"].contains(&ext) && size_of_file % 1024 == 512 { 512 } else { 0 };
    // With the 16 bytes before it, which later games use
    let places = [0x7FC0u64, 0xFFC0, 0x40_FFC0, 0x40_7FC0].map(|p| (p, at(p + copier - 16, 0x50)));
    let valid = |h: &[u8]| h.len() == 0x50 && le(h, 16 + 28, 2) ^ le(h, 16 + 30, 2) == 0xFFFF;
    let likely = |p: &(u64, Vec<u8>)| {
        let mode = p.1.get(16 + 21).copied().unwrap_or(0);
        // A program starts in the upper half of a bank.
        valid(&p.1) as u32 * 4 + (mode & 0xE0 == 0x20 && (mode & 1 == 1) == (p.0 & 0x8000 != 0)) as u32 * 2 + (le(&p.1, 0x4C, 2) >= 0x8000) as u32
    };
    let Some((place, h)) = places.iter().rev().max_by_key(|p| likely(p)).filter(|p| likely(p) > 2) else { return };
    let b = |i: usize| h.get(16 + i).copied().unwrap_or(0);
    f.text(mark!("Title"), part(h, 16, 21));
    let new = b(26) == 0x33;
    if new {
        product(f, part(h, 2, 4));
    }
    let countries = ["Japan", "USA, Canada", "Europe", "Sweden, Scandinavia", "Finland", "Denmark", "France", "Netherlands", "Spain", "Germany", "Italy", "China", "Indonesia", "Korea", "international", "Canada", "Brazil", "Australia"];
    f.add(mark!("Country"), named(b(25), from(&countries, b(25) as usize)));
    if new {
        f.add(mark!("Maker"), made_by(part(h, 0, 2)));
    } else {
        let code = format!("{:02X}", b(26));
        f.add(mark!("Licensee"), named(&code, maker(&code)));
    }
    f.add(mark!("Version"), format!("1.{}", b(27)));
    let mapping = ["LoROM", "HiROM", "LoROM with S-DD1", "LoROM with SA-1", "", "ExHiROM", "", "", "", "", "HiROM with SPC7110"];
    f.add(mark!("Memory map"), named(format!("0x{:02X}", b(21)), from(&mapping, (b(21) & 15) as usize)));
    f.add(mark!("Speed"), if b(21) & 16 != 0 { "fast (120 ns)" } else { "slow (200 ns)" });
    let chip = match b(22) >> 4 {
        0 => "DSP", 1 => "Super FX", 2 => "OBC1", 3 => "SA-1", 4 => "S-DD1", 5 => "S-RTC", 14 => "Super Game Boy, Satellaview or another", 15 => match b(0).min(0) as usize + part(h, 15, 1).first().copied().unwrap_or(0) as usize {
            0 => "SPC7110", 1 => "ST010, ST011", 2 => "ST018", 16 => "CX4", _ => "special chip",
        },
        _ => "unknown chip",
    };
    let set = match b(22) & 15 { 0 => "ROM".into(), 1 => "ROM, RAM".into(), 2 => "ROM, RAM, battery".into(), 3 => format!("ROM, {chip}"), 4 => format!("ROM, {chip}, RAM"), 5 => format!("ROM, {chip}, RAM, battery"), 6 => format!("ROM, {chip}, battery"), 9 => format!("ROM, {chip}, RAM, battery, clock"), 10 => format!("ROM, {chip}, RAM, battery, overclocked"), _ => String::new() };
    f.add(mark!("Chips"), named(format!("0x{:02X}", b(22)), Some(set.as_str()).filter(|s| !s.is_empty())));
    let kib = |n: u8| if n == 0 { 0 } else { 1024u64.checked_shl(n as u32).filter(|_| n < 16).unwrap_or(0) };
    f.add(mark!("ROM"), size(kib(b(23))));
    f.add(mark!("RAM"), size(kib(b(24))));
    if new {
        f.add(mark!("Expansion RAM"), size(kib(part(h, 13, 1).first().copied().unwrap_or(0))));
        f.hex(mark!("Special version"), part(h, 14, 1).first().copied().unwrap_or(0) as u64, 2);
    }
    f.hex(mark!("Checksum"), le(h, 16 + 30, 2), 4);
    f.add(mark!("Checksum complement"), format!("0x{:04X} ({})", le(h, 16 + 28, 2), if valid(h) { "valid" } else { "invalid" }));
    f.hex(mark!("Entry point"), le(h, 0x4C, 2), 4);
    f.hex(mark!("Header offset"), place + copier, 1);
    f.yes(mark!("Copier header (512 bytes)"), copier > 0);
}

fn vb(f: &mut Fields, h: &[u8]) {
    f.text(mark!("Title"), part(h, 0, 20));
    f.add(mark!("Maker"), made_by(part(h, 25, 2)));
    product(f, part(h, 27, 4));
    f.add(mark!("Version"), format!("1.{}", h.get(31).copied().unwrap_or(0)));
}

fn pokemini(f: &mut Fields, h: &[u8]) {
    f.text(mark!("Title"), part(h, 0xB0, 12));
    product(f, part(h, 0xAC, 4));
    f.add(mark!("Maker mark"), words(part(h, 0xA4, 8)));
    f.text(mark!("Start of the header"), part(h, 0, 2));
}

fn sega_devices(b: &[u8]) -> String {
    let names: Vec<String> = b.iter().filter(|c| c.is_ascii_graphic()).map(|c| match c {
        b'J' => "3-button pad".into(), b'6' => "6-button pad".into(), b'0' => "Master System pad".into(), b'A' => "analog joystick".into(), b'4' => "Team Player".into(), b'G' => "Menacer".into(), b'L' => "Activator".into(), b'M' => "mouse".into(),
        b'B' => "trackball".into(), b'T' => "tablet".into(), b'V' => "paddle".into(), b'K' => "keyboard".into(), b'R' => "RS-232".into(), b'P' => "printer".into(), b'C' => "CD-ROM".into(), b'F' => "floppy drive".into(), b'D' => "download".to_string(),
        c => (*c as char).to_string(),
    }).collect();
    names.join(", ")
}

fn sega_regions(b: &[u8]) -> String {
    let text = words(b);
    let names: Vec<&str> = match text.as_bytes() {
        [c] if c.is_ascii_hexdigit() && !b"E".contains(c) => {
            let n = u8::from_str_radix(&text, 16).unwrap_or(0);
            [(1, "Japan"), (2, "Asia (PAL)"), (4, "USA"), (8, "Europe")].iter().filter(|r| n & r.0 != 0).map(|r| r.1).collect()
        }
        all => all.iter().filter_map(|c| Some(match c { b'J' => "Japan", b'U' => "USA", b'E' => "Europe", b'A' => "Asia", b'B' => "Brazil", b'T' => "Taiwan", b'K' => "Korea", _ => return None })).collect(),
    };
    if names.is_empty() { text } else { format!("{text} ({})", names.join(", ")) }
}

/// What cartridges and CDs for the Mega Drive have in common: `h` is from 0x100 on.
fn sega_header(f: &mut Fields, h: &[u8]) {
    f.text(mark!("System"), part(h, 0, 16));
    f.text(mark!("Copyright and date"), part(h, 0x10, 16));
    f.text(mark!("Domestic title"), part(h, 0x20, 48));
    f.text(mark!("Overseas title"), part(h, 0x50, 48));
    f.text(mark!("Serial number"), part(h, 0x80, 14));
    f.add(mark!("Devices"), sega_devices(part(h, 0x90, 16)));
    f.add(mark!("Regions"), sega_regions(part(h, 0xF0, 3)));
}

fn megadrive(f: &mut Fields, ext: &str, size_of_file: u64, at: At) {
    // .smd: a header of 512 bytes, then blocks with the odd bytes before the even ones
    let probe = at(0x100, 4);
    let smd = size_of_file % 1024 == 512 && !probe.starts_with(b"SEGA") && (ext == "smd" || at(8, 2) == [0xAA, 0xBB]);
    let block = if smd { at(512, 16384) } else { Vec::new() };
    let read = |from: usize, n: usize| -> Vec<u8> {
        if !smd {
            return at(from as u64, n);
        }
        (from..from + n).filter_map(|i| block.get(i / 2 + if i % 2 == 0 { 8192 } else { 0 }).copied()).collect()
    };
    let h = read(0x100, 0x100);
    if !words(part(&h, 0, 16)).contains("SEGA") {
        return;
    }
    if smd {
        f.add(mark!("Format"), "Super Magic Drive (.smd)");
    }
    sega_header(f, &h);
    let checksum = be(&h, 0x8E, 2);
    let compute = || {
        if smd || size_of_file > 8 << 20 {
            return None;
        }
        let all = at(0, size_of_file as usize);
        (all.len() as u64 == size_of_file).then(|| all[0x200..].chunks(2).fold(0u16, |s, w| s.wrapping_add(be(&[w[0], w.get(1).copied().unwrap_or(0)], 0, 2) as u16)) as u64)
    };
    f.add(mark!("Checksum"), compute().map_or_else(|| format!("0x{checksum:04X}"), |c| sum(checksum, 4, c)));
    f.add(mark!("ROM"), format!("0x{:06X} to 0x{:06X}", be(&h, 0xA0, 4), be(&h, 0xA4, 4)));
    f.add(mark!("RAM"), format!("0x{:06X} to 0x{:06X}", be(&h, 0xA8, 4), be(&h, 0xAC, 4)));
    if part(&h, 0xB0, 2) == b"RA" {
        let kind = h[0xB2];
        let what = if kind == 0xE8 { "EEPROM" } else { match kind >> 3 & 3 { 2 => "even addresses", 3 => "odd addresses", _ => "all addresses" } };
        f.add(mark!("Extra RAM"), format!("0x{:06X} to 0x{:06X}, {what}, {}", be(&h, 0xB4, 4), be(&h, 0xB8, 4), if kind & 0x40 != 0 { "battery-backed" } else { "volatile" }));
    }
    f.text(mark!("Modem"), part(&h, 0xBC, 12));
    f.text(mark!("Notes"), part(&h, 0xC8, 40));
    f.hex(mark!("Entry point"), be(&read(4, 4), 0, 4), 6);
    // The 32X has one of its own after that.
    let mars = read(0x3C0, 0x30);
    if part(&mars, 0, 4) == b"MARS" {
        f.text(mark!("32X module name"), part(&mars, 0, 16));
        f.hex(mark!("32X module version"), be(&mars, 16, 4), 8);
        f.add(mark!("32X program"), format!("{} bytes at 0x{:X}, load 0x{:X}", be(&mars, 28, 4), be(&mars, 20, 4), be(&mars, 24, 4)));
        f.add(mark!("SH-2 entry points"), format!("0x{:08X} (master), 0x{:08X} (slave)", be(&mars, 32, 4), be(&mars, 36, 4)));
    }
}

fn sms(f: &mut Fields, size_of_file: u64, at: At) {
    let copier = if size_of_file % 1024 == 512 { 512 } else { 0 };
    let found = [0x7FF0u64, 0x3FF0, 0x1FF0].into_iter().map(|p| (p, at(p + copier, 16))).find(|(_, h)| h.starts_with(b"TMR SEGA"));
    let Some((place, h)) = found.filter(|f| f.1.len() == 16) else { return };
    f.text(mark!("Mark"), &h[..8]);
    f.add(mark!("Product code"), format!("{}{:02X}{:02X}", if h[14] >> 4 > 0 { (h[14] >> 4).to_string() } else { String::new() }, h[13], h[12]));
    f.add(mark!("Version"), (h[14] & 15).to_string());
    f.add(mark!("System and region"), named(h[15] >> 4, match h[15] >> 4 { 3 => Some("Master System, Japan"), 4 => Some("Master System, export"), 5 => Some("Game Gear, Japan"), 6 => Some("Game Gear, export"), 7 => Some("Game Gear, international"), _ => None }));
    f.add(mark!("ROM"), match h[15] & 15 { 0 => "256 KiB", 1 => "512 KiB", 2 => "1 MiB", 10 => "8 KiB", 11 => "16 KiB", 12 => "32 KiB", 13 => "48 KiB", 14 => "64 KiB", 15 => "128 KiB", _ => "" });
    f.hex(mark!("Checksum"), le(&h, 10, 2), 4);
    f.hex(mark!("Header offset"), place + copier, 1);
    // Homebrew's
    let own = at(0x7FE0 + copier, 16);
    if own.starts_with(b"SDSC") {
        let bcd = |c: u8| (c >> 4) as u32 * 10 + (c & 15) as u32;
        f.add(mark!("SDSC version"), format!("{}.{:02}", bcd(own[4]), bcd(own[5])));
        f.add(mark!("SDSC date"), format!("{:02}{:02}-{:02}-{:02}", bcd(own[9]), bcd(own[8]), bcd(own[7]), bcd(own[6])));
        for (name, i) in [(mark!("SDSC author"), 10), (mark!("SDSC name"), 12), (mark!("SDSC notes"), 14)] {
            let place = le(&own, i, 2);
            if place != 0 && place != 0xFFFF {
                f.text(name, &at(place + copier, 128));
            }
        }
    }
}

fn lynx(f: &mut Fields, h: &[u8]) {
    if !h.starts_with(b"LYNX") || h.len() < 64 {
        return;
    }
    f.text(mark!("Title"), &h[10..42]);
    f.text(mark!("Maker"), &h[42..58]);
    f.add(mark!("Bank 0"), size(le(h, 4, 2) * 256));
    f.add(mark!("Bank 1"), size(le(h, 6, 2) * 256));
    f.add(mark!("Format version"), le(h, 8, 2).to_string());
    f.add(mark!("Orientation"), match h[58] { 0 => "normal", 1 => "rotated left", 2 => "rotated right", _ => "" });
    f.yes(mark!("AUDIN"), h[59] & 1 != 0);
    f.add(mark!("EEPROM"), match h[60] & 7 { 0 => "none", 1 => "93C46", 2 => "93C56", 3 => "93C66", 4 => "93C76", 5 => "93C86", _ => "unknown" });
}

fn a7800(f: &mut Fields, h: &[u8]) {
    if part(h, 1, 9) != b"ATARI7800" || h.len() < 128 {
        return;
    }
    f.text(mark!("Title"), &h[17..49]);
    f.add(mark!("Format version"), h[0].to_string());
    f.add(mark!("ROM"), size(be(h, 49, 4)));
    let kind = be(h, 53, 2);
    let parts = ["POKEY at $4000", "SuperGame banks", "SuperGame RAM at $4000", "ROM at $4000", "bank 6 at $4000", "banked RAM", "POKEY at $450", "mirrored RAM at $4000", "Activision banks", "Absolute banks", "POKEY at $440", "YM2151 at $460", "Souper", "Bankset", "halt banked RAM", "POKEY at $800"];
    let all: Vec<&str> = parts.iter().enumerate().filter(|p| kind >> p.0 & 1 != 0).map(|p| *p.1).collect();
    f.add(mark!("Cartridge type"), named(format!("0x{kind:04X}"), Some(if all.is_empty() { "no extras".to_string() } else { all.join(", ") }).as_deref()));
    let devices = ["none", "7800 joystick", "light gun", "paddle", "trak-ball", "2600 joystick", "2600 driving", "2600 keypad", "ST mouse", "Amiga mouse", "AtariVox / SaveKey", "SNES2Atari", "Mega7800"];
    f.add(mark!("Port 1"), named(h[55], from(&devices, h[55] as usize)));
    f.add(mark!("Port 2"), named(h[56], from(&devices, h[56] as usize)));
    f.add(mark!("TV system"), if h[57] & 1 != 0 { "PAL" } else { "NTSC" });
    f.add(mark!("Save device"), match h[58] & 3 { 0 => "nothing", 1 => "High Score Cartridge", 2 => "SaveKey, AtariVox", _ => "High Score Cartridge, SaveKey" });
    f.yes(mark!("Expansion module"), h[63] & 1 != 0);
}

fn ngp(f: &mut Fields, h: &[u8]) {
    if h.len() < 0x30 || !h[..28].windows(6).any(|w| w == b"BY SNK") {
        return;
    }
    f.text(mark!("Title"), &h[0x24..0x30]);
    f.text(mark!("License"), &h[..28]);
    f.add(mark!("Product code"), format!("NEOP{:04X}", le(h, 0x20, 2)));
    f.add(mark!("Version"), h[0x22].to_string());
    f.add(mark!("Console"), if h[0x23] == 0x10 { "Neo Geo Pocket Color" } else { "Neo Geo Pocket" });
    f.hex(mark!("Entry point"), le(h, 0x1C, 4), 8);
}

fn ws(f: &mut Fields, h: &[u8], size_of_file: u64, src: &dyn Source) {
    if h.len() < 16 {
        return;
    }
    let makers = [
        "", "Bandai", "Taito", "Tomy", "Koei", "Data East", "Asmik Ace", "Media Entertainment", "Nichibutsu", "", "Coconuts Japan", "Sammy", "Sunsoft", "Mebius", "Banpresto", "", "Jaleco", "Imagineer", "Konami", "", "", "", "Kobunsha", "Bottom Up", "Kaga Tech", "Sunrise", "Cyberfront",
        "Mega House", "", "Interbec", "Nihon Application", "Emotion", "Athena", "KID", "HAL Corporation", "Yuki Enterprise", "Omega Micott", "Layup", "Kadokawa Shoten", "Shall Luck", "Squaresoft", "", "NTT DoCoMo", "TOM Create", "", "Namco", "Movic", "E3 Staff", "", "Vanguard", "Megatron", "Wiz", "", "", "Capcom",
    ];
    f.add(mark!("Maker"), named(format!("0x{:02X}", h[6]), from(&makers, h[6] as usize)));
    f.add(mark!("Console"), if h[7] & 1 != 0 { "WonderSwan Color" } else { "WonderSwan" });
    f.add(mark!("Game number"), format!("{:02X}", h[8]));
    f.add(mark!("Version"), (h[9] & 0x7F).to_string());
    let rom = [("128 KiB", 0), ("256 KiB", 1), ("512 KiB", 2), ("1 MiB", 3), ("2 MiB", 4), ("3 MiB", 5), ("4 MiB", 6), ("6 MiB", 7), ("8 MiB", 8), ("16 MiB", 9)];
    f.add(mark!("ROM"), named(h[10], rom.iter().find(|r| r.1 == h[10]).map(|r| r.0)));
    f.add(mark!("Save memory"), named(format!("0x{:02X}", h[11]), Some(match h[11] { 0 => "none", 1 | 2 => "32 KiB SRAM", 3 => "128 KiB SRAM", 4 => "256 KiB SRAM", 5 => "512 KiB SRAM", 0x10 => "128 bytes EEPROM", 0x20 => "2 KiB EEPROM", 0x50 => "1 KiB EEPROM", _ => "unknown" })));
    f.add(mark!("Orientation"), if h[12] & 1 != 0 { "vertical" } else { "horizontal" });
    f.yes(mark!("Clock"), h[13] & 1 != 0);
    f.add(mark!("Checksum"), checked(le(h, 14, 2), size_of_file, src, |all| all[..all.len() - 2].iter().fold(0u16, |s, c| s.wrapping_add(*c as u16)) as u64));
    f.add(mark!("Entry point"), hex(&h[..5]));
}

/// A channel, a WiiWare or Virtual Console game, or downloadable content, as installed on a Wii. Layout as
/// in Dolphin (VolumeWad.cpp, Formats.h): certificates, ticket, TMD, contents and a banner, each
/// from a multiple of 64. Only the contents are encrypted.
fn wad(f: &mut Fields, at: At) {
    let h = at(0, 32);
    if h.len() < 32 || be(&h, 0, 4) != 32 {
        return;
    }
    let round = |n: u64| n.div_ceil(64) * 64;
    let [certs, ticket, tmd, data, banner] = [8, 16, 20, 24, 28].map(|i| be(&h, i, 4));
    let ticket_at = 64 + round(certs);
    let tmd_at = ticket_at + round(ticket);
    let data_at = tmd_at + round(tmd);
    let b = at(data_at + round(data), banner.min(0x700) as usize);
    // The name comes first, though it is the last in the file.
    wad_names(f, &b);
    f.add(mark!("Format"), format!("WAD, type {}", words(&h[4..6])));
    let t = at(tmd_at, 0x1E4 + 36 * 512);
    let id = part(&t, 0x18C, 8);
    if id.len() == 8 && t.len() >= 0x1E4 {
        f.hex(mark!("Title id"), be(id, 0, 8), 16);
        product(f, &id[4..8]);
        f.add(mark!("Kind"), match be(id, 0, 4) { 1 => "system", 0x10000 => "disc game", 0x10001 => "channel", 0x10002 => "system channel", 0x10004 => "disc-installed game", 0x10005 => "downloadable content", 0x10008 => "hidden channel", _ => "" });
        f.add(mark!("Maker"), made_by(part(&t, 0x198, 2)));
        let region = be(&t, 0x19C, 2) as usize;
        f.add(mark!("Region lock"), ["Japan", "USA", "Europe", "none", "Korea"].get(region).copied().unwrap_or(""));
        f.add(mark!("Age rating"), wii_rating(id[7], region, part(&t, 0x19E, 16)));
        f.add(mark!("Version"), be(&t, 0x1DC, 2).to_string());
        f.add(mark!("Required IOS"), if be(&t, 0x184, 4) == 1 { format!("IOS{}", be(&t, 0x188, 4)) } else { String::new() });
        f.add(mark!("Console"), if t[0x183] == 1 { "Wii U (vWii)" } else { "Wii" });
        let access = be(&t, 0x1D8, 4);
        f.add(mark!("Hardware access"), [(1, "all hardware"), (2, "DVD video")].iter().filter(|a| access & a.0 != 0).map(|a| a.1).collect::<Vec<_>>().join(", "));
        let contents: Vec<&[u8]> = part(&t, 0x1E4, 36 * be(&t, 0x1DE, 2) as usize).chunks_exact(36).collect();
        let of_type = |bit: u64| contents.iter().filter(|c| be(c, 6, 2) & bit != 0).count();
        let kinds: Vec<String> = [(of_type(0x8000), "shared"), (of_type(0x4000), "optional")].iter().filter(|k| k.0 > 0).map(|k| format!("{} {}", k.0, k.1)).collect();
        let count = be(&t, 0x1DE, 2);
        f.add(mark!("Contents"), if kinds.is_empty() { count.to_string() } else { format!("{count} ({})", kinds.join(", ")) });
        f.add(mark!("Installed size"), size(contents.iter().map(|c| be(c, 8, 8)).fold(0, u64::saturating_add)));
        f.add(mark!("Boot content"), be(&t, 0x1E0, 2).to_string());
        f.add(mark!("TMD signature"), signature(&t));
    }
    let k = at(ticket_at, 0x2A4);
    if k.len() == 0x2A4 {
        f.add(mark!("Ticket signature"), signature(&k));
        f.hex(mark!("Ticket id"), be(&k, 0x1D0, 8), 16);
        f.add(mark!("Bound to console"), match be(&k, 0x1D8, 4) { 0 => "no".into(), id => format!("0x{id:08X}") });
        // Eight limits. Type 1 is in seconds, 4 how often it can be started.
        let limits = part(&k, 0x264, 64).chunks_exact(8).filter_map(|l| match be(l, 0, 4) { 1 => Some(format!("{} min", be(l, 4, 4) / 60)), 4 => Some(format!("{} launches", be(l, 4, 4))), _ => None });
        f.add(mark!("Trial limit"), limits.collect::<Vec<_>>().join(", "));
    }
    f.add(mark!("Certificates"), size(certs));
    f.add(mark!("Data"), size(data));
}

/// From the start of a WAD's banner: a channel's has names in ten languages, that of downloadable content one
fn wad_names(f: &mut Fields, b: &[u8]) {
    let text = |b: &[u8]| {
        let units: Vec<u16> = b.chunks_exact(2).map(|p| u16::from_be_bytes([p[0], p[1]])).collect();
        // Two lines, with a zero or a line feed between
        String::from_utf16_lossy(&units).split(['\0', '\n']).map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ")
    };
    if part(b, 0x80, 4) == b"IMET" {
        const LANGUAGES: [&str; 10] = [
            mark!("Title (Japanese)"), mark!("Title (English)"), mark!("Title (German)"), mark!("Title (French)"), mark!("Title (Spanish)"), mark!("Title (Italian)"), mark!("Title (Dutch)"),
            mark!("Title (Simplified Chinese)"), mark!("Title (Traditional Chinese)"), mark!("Title (Korean)"),
        ];
        let names: Vec<String> = (0..10).map(|i| text(part(b, 0x9C + 84 * i, 84))).collect();
        let main = [1, 0].iter().map(|i| &names[*i]).chain(&names).find(|n| !n.is_empty()).cloned().unwrap_or_default();
        f.add(mark!("Title"), main.clone());
        for (name, language) in names.into_iter().zip(LANGUAGES).filter(|n| n.0 != main) {
            f.add(language, name);
        }
        f.text(mark!("Build"), part(b, 0, 0x40));
        f.add(mark!("Icon"), size(be(b, 0x8C, 4)));
        f.add(mark!("Banner"), size(be(b, 0x90, 4)));
        f.add(mark!("Banner sound"), size(be(b, 0x94, 4)));
    } else if let Some(from) = [0x40, 0].into_iter().find(|i| part(b, *i, 4) == b"WIBN") {
        f.add(mark!("Title"), text(part(b, from + 0x20, 64)));
        f.add(mark!("Description"), text(part(b, from + 0x60, 64)));
        if from > 0 {
            f.text(mark!("Build"), part(b, 0, 0x40));
        }
    }
}

/// Of the sixteen boards' ages, that of the one where it was sold. The top bit: not rated
fn wii_rating(country: u8, region: usize, ratings: &[u8]) -> String {
    let (at, board) = match (country, region) {
        (b'D', _) => (3, "USK"),
        (_, 0) => (0, "CERO"),
        (_, 1) => (1, "ESRB"),
        (_, 2) => (4, "PEGI"),
        (_, 4) => (9, "GRB"),
        _ => return String::new(),
    };
    match ratings.get(at) {
        Some(r) if r & 0x80 == 0 && board == "ESRB" => named(format!("ESRB {}", r & 0x1F), match r & 0x1F { 3 => Some("EC"), 6 => Some("E"), 10 => Some("E10+"), 13 => Some("T"), 17 => Some("M"), _ => None }),
        Some(r) if r & 0x80 == 0 => format!("{board} {}", r & 0x1F),
        _ => String::new(),
    }
}

/// Of a ticket or TMD: only whether there is one, as checking it takes Nintendo's keys
fn signature(b: &[u8]) -> &'static str {
    if part(b, 4, 256).iter().all(|c| *c == 0) { "none (fakesigned)" } else { "present" }
}

fn gc_wii(f: &mut Fields, at: At) {
    let head = at(0, 0x8080);
    let (format, from) = match () {
        _ if head.starts_with(b"RVZ\x01") => ("RVZ", 0x58),
        _ if head.starts_with(b"WIA\x01") => ("WIA", 0x58),
        _ if head.starts_with(b"WBFS") => ("WBFS", 1usize << head.get(8).copied().unwrap_or(9).min(14)),
        _ if head.starts_with(b"CISO") => ("CISO", 0x8000),
        _ if le(&head, 0, 4) == 0xB10B_C001 => ("GCZ", usize::MAX),
        _ => ("ISO, GCM", 0),
    };
    f.add(mark!("Format"), format);
    if from != usize::MAX {
        gc_wii_disc(f, part(&head, from, 0x80));
    }
}

/// From the first 0x440 bytes of the disc itself, or as many as are known
fn gc_wii_disc(f: &mut Fields, h: &[u8]) {
    if h.len() < 0x60 {
        return;
    }
    f.text(mark!("Title"), part(h, 0x20, 0x40));
    product(f, &h[..4]);
    f.add(mark!("Maker"), made_by(&h[4..6]));
    f.add(mark!("Console"), if be(h, 0x18, 4) == 0x5D1C_9EA3 { "Wii" } else if be(h, 0x1C, 4) == 0xC233_9F3D { "GameCube" } else { "" });
    f.add(mark!("Disc"), (h[6] as u32 + 1).to_string());
    f.add(mark!("Version"), format!("1.{:02}", h[7]));
    f.add(mark!("Audio streaming"), if h[8] != 0 { format!("yes, buffer {}", h[9]) } else { "no".into() });
}

/// The fields of a GameCube or Wii disc that something else has unpacked: at least its first 0x60 bytes
pub fn of_gc_wii(h: &[u8]) -> Vec<Field> {
    let mut f = Fields::default();
    gc_wii_disc(&mut f, h);
    f.0
}

fn unix_date(seconds: u64) -> String {
    if seconds == 0 {
        return String::new();
    }
    // Howard Hinnant's way from days to a date
    let days = (seconds / 86400) as i64 + 719468;
    let (era, day) = (days.div_euclid(146097), days.rem_euclid(146097));
    let year = (day - day / 1460 + day / 36524 - day / 146096) / 365;
    let rest = day - (365 * year + year / 4 - year / 100);
    let m = (5 * rest + 2) / 153;
    let (d, m) = (rest - (153 * m + 2) / 5 + 1, if m < 10 { m + 3 } else { m - 9 });
    format!("{:04}-{m:02}-{d:02}", year + era * 400 + (m <= 2) as i64)
}

fn xbox(f: &mut Fields, src: &dyn Source) {
    // Alone, or behind the video part of a whole disc
    let volume = |at: u64| src.read_at(at + 0x10000, 0x800);
    let Some(start) = [0, 0x1830_0000].into_iter().find(|p| volume(*p).starts_with(b"MICROSOFT*XBOX*MEDIA")) else { return };
    let v = volume(start);
    f.add(mark!("Mastering date"), le(&v, 28, 8).checked_div(10_000_000).and_then(|s| s.checked_sub(11_644_473_600)).map(unix_date).unwrap_or_default());
    f.add(mark!("Game partition offset"), format!("0x{start:X}"));
    let Some((place, long)) = crate::contents::xdvd_find(src, start, "default.xbe") else { return };
    let x = src.read_at(place, long.min(0x10000) as usize);
    if !x.starts_with(b"XBEH") {
        return;
    }
    let base = le(&x, 0x104, 4);
    let c = part(&x, le(&x, 0x118, 4).wrapping_sub(base) as usize, 0x1D0);
    if c.len() < 0xB0 {
        return;
    }
    f.add(mark!("Title"), utf16(part(c, 0x0C, 80)));
    let id = le(c, 8, 4);
    let maker: String = [id >> 24, id >> 16].iter().map(|b| (*b as u8) as char).filter(char::is_ascii_alphanumeric).collect();
    f.add(mark!("Title id"), format!("0x{id:08X} ({maker}-{:03})", id & 0xFFFF));
    f.add(mark!("Date"), unix_date(le(c, 4, 4)));
    let list = |bits: u64, names: &[(u64, &str)]| names.iter().filter(|n| bits & n.0 != 0).map(|n| n.1).collect::<Vec<_>>().join(", ");
    f.add(mark!("Regions"), list(le(c, 0xA0, 4), &[(1, "North America"), (2, "Japan"), (4, "rest of the world"), (0x8000_0000, "manufacturing")]));
    f.add(mark!("Allowed media"), list(le(c, 0x9C, 4), &[(1, "hard disk"), (2, "Xbox disc"), (4, "DVD"), (8, "CD"), (0x10, "DVD-R"), (0x20, "DVD-RW")]));
    f.add(mark!("Rating"), match le(c, 0xA4, 4) { 0 => "pending", 1 => "adults only", 2 => "mature", 3 => "teen", 4 => "everyone", 5 => "early childhood", 6 => "everyone 10+", _ => "" });
    f.add(mark!("Disc"), (le(c, 0xA8, 4) + 1).to_string());
    f.add(mark!("Version"), format!("0x{:X}", le(c, 0xAC, 4)));
}

// Discs

/// The date of an ISO 9660 volume: digits as text
fn iso_date(b: &[u8]) -> String {
    let digits = b.len() >= 12 && b[..12].iter().all(u8::is_ascii_digit) && !b.starts_with(b"0000");
    let t = |a: usize, b2: usize| String::from_utf8_lossy(&b[a..b2]).into_owned();
    if digits { format!("{}-{}-{} {}:{}", t(0, 4), t(4, 6), t(6, 8), t(8, 10), t(10, 12)) } else { String::new() }
}

/// What the ISO 9660 file system says about itself, if the track has one
pub fn volume(track: &Track) -> Vec<Field> {
    let mut f = Fields::default();
    let v = track.sectors(16, 1);
    if v.len() < 2048 || part(&v, 1, 5) != b"CD001" || v[0] != 1 {
        return f.0;
    }
    f.text(mark!("System identifier"), &v[8..40]);
    f.text(mark!("Volume identifier"), &v[40..72]);
    f.add(mark!("Volume size"), format!("{} sectors", le(&v, 80, 4)));
    f.add(mark!("Disc number"), format!("{} of {}", le(&v, 124, 2), le(&v, 120, 2)));
    for (name, from, n) in [
        (mark!("Volume set"), 190, 128), (mark!("Publisher"), 318, 128), (mark!("Data preparer"), 446, 128), (mark!("Application"), 574, 128), (mark!("Copyright file"), 702, 37), (mark!("Abstract file"), 739, 37), (mark!("Bibliography file"), 776, 37),
    ] {
        f.text(name, &v[from..from + n]);
    }
    for (name, from) in [(mark!("Created"), 813), (mark!("Modified"), 830), (mark!("Expires"), 847), (mark!("Effective"), 864)] {
        f.add(name, iso_date(&v[from..from + 17]));
    }
    f.0
}

/// What the area before the file system says, and the system's own files that take its place
pub fn disc(system: &str, disc: &Disc) -> Vec<Field> {
    let mut f = Fields::default();
    let Some(track) = disc.first_data() else { return f.0 };
    let area = track.sectors(0, 1);
    match system {
        "segacd" => {
            f.text(mark!("Mark"), part(&area, 0, 16));
            f.text(mark!("Volume identifier"), part(&area, 16, 11));
            f.text(mark!("System name"), part(&area, 32, 11));
            f.add(mark!("Main program"), format!("0x{:X} bytes at 0x{:X}", be(&area, 0x34, 4), be(&area, 0x30, 4)));
            f.add(mark!("Sub program"), format!("0x{:X} bytes at 0x{:X}", be(&area, 0x44, 4), be(&area, 0x40, 4)));
            f.add(mark!("Build date"), { let d = words(part(&area, 0x50, 8)); if d.len() == 8 && d.bytes().all(|c| c.is_ascii_digit()) { format!("{}-{}-{}", &d[4..], &d[..2], &d[2..4]) } else { d } });
            sega_header(&mut f, part(&area, 0x100, 0x100));
            f.text(mark!("Notes"), part(&area, 0x1C8, 40));
        }
        "saturn" => {
            f.text(mark!("Hardware"), part(&area, 0, 16));
            f.text(mark!("Title"), part(&area, 0x60, 112));
            f.text(mark!("Maker"), part(&area, 0x10, 16));
            f.text(mark!("Product code"), part(&area, 0x20, 10));
            f.text(mark!("Version"), part(&area, 0x2A, 6));
            f.add(mark!("Date"), day(part(&area, 0x30, 8)));
            f.text(mark!("Disc"), part(&area, 0x38, 8));
            f.add(mark!("Regions"), sega_regions(part(&area, 0x40, 10)));
            f.add(mark!("Devices"), part(&area, 0x50, 16).iter().filter_map(|c| Some(match c {
                b'J' => "control pad", b'A' => "analog pad", b'M' => "mouse", b'K' => "keyboard", b'S' => "steering wheel", b'T' => "multitap", b'G' => "light gun", b'W' => "RAM cartridge", b'E' => "analog pad (3D)", b'C' => "link cable", b'D' => "direct link", b'X' => "X-Band modem", b'Q' => "pachinko", b'F' => "floppy drive", b'R' => "ROM cartridge", b'P' => "Video CD card",
                _ => return None,
            })).collect::<Vec<_>>().join(", "));
            f.hex(mark!("Boot code"), be(&area, 0xE0, 4), 1);
            f.hex(mark!("Master SH-2 stack"), be(&area, 0xE8, 4), 8);
            f.hex(mark!("First program load address"), be(&area, 0xF0, 4), 8);
        }
        "dreamcast" => {
            f.text(mark!("Hardware"), part(&area, 0, 16));
            f.text(mark!("Title"), part(&area, 0x80, 128));
            f.text(mark!("Maker"), part(&area, 0x70, 16));
            f.text(mark!("Rights"), part(&area, 0x10, 16));
            f.text(mark!("Product code"), part(&area, 0x40, 10));
            f.text(mark!("Version"), part(&area, 0x4A, 6));
            f.add(mark!("Date"), day(part(&area, 0x50, 16)));
            f.text(mark!("Disc"), part(&area, 0x25, 11));
            f.add(mark!("Regions"), sega_regions(part(&area, 0x30, 8)));
            let flags = u64::from_str_radix(&words(part(&area, 0x38, 8)), 16).unwrap_or(0);
            let can = [(0, "Windows CE"), (4, "VGA"), (8, "other expansions"), (9, "vibration pack"), (10, "microphone"), (11, "memory card"), (25, "light gun"), (26, "keyboard"), (27, "mouse")];
            f.add(mark!("Devices"), can.iter().filter(|c| flags >> c.0 & 1 != 0).map(|c| c.1).collect::<Vec<_>>().join(", "));
            f.text(mark!("First program"), part(&area, 0x60, 16));
        }
        "pce" => {
            let boot = track.sectors(1, 1);
            f.text(mark!("Title"), part(&boot, 106, 22));
            f.text(mark!("System"), part(&boot, 32, 24));
            f.text(mark!("Copyright and date"), part(&boot, 56, 50));
            f.add(mark!("Program"), format!("{} sectors at {}, load 0x{:04X}, entry 0x{:04X}", boot.get(3).copied().unwrap_or(0), be(&boot, 0, 3), le(&boot, 4, 2), le(&boot, 6, 2)));
        }
        "psx" | "ps2" => {
            let text = readers::iso_read_file(track, "SYSTEM.CNF", 4096).unwrap_or_default();
            for line in String::from_utf8_lossy(&text).lines() {
                let Some((key, value)) = line.split_once('=') else { continue };
                let name = match key.trim().to_ascii_uppercase().as_str() {
                    "BOOT" | "BOOT2" => mark!("Program"), "VER" => mark!("Version"), "VMODE" => mark!("TV system"), "TCB" => mark!("Threads (TCB)"), "EVENT" => mark!("Events"), "STACK" => mark!("Stack"), "HDDUNITPOWER" => mark!("Hard disk"), _ => continue,
                };
                f.add(name, value.trim_matches(|c: char| c.is_whitespace() || c == '\0'));
            }
            let short = headers::of_disc(system, disc);
            f.add(mark!("Product code"), short.code.unwrap_or_default());
            f.add(mark!("Region"), short.region.unwrap_or_default());
            if system == "psx" {
                // Which console's logo it shows
                f.text(mark!("License"), &track.sectors(4, 1).iter().map(|c| if *c < 32 { b' ' } else { *c }).take(128).collect::<Vec<_>>());
            }
        }
        "psp" => {
            for (key, value) in headers::sfo(&readers::iso_read_file(track, "PSP_GAME/PARAM.SFO", 1 << 16).unwrap_or_default()) {
                let name = match key.as_str() {
                    "TITLE" => mark!("Title"), "DISC_ID" => mark!("Product code"), "DISC_VERSION" => mark!("Version"), "PSP_SYSTEM_VER" => mark!("Required firmware"), "CATEGORY" => mark!("Kind"), "DISC_NUMBER" => mark!("Disc"), "DISC_TOTAL" => mark!("Discs"), "PARENTAL_LEVEL" => mark!("Parental level"), "REGION" => mark!("Regions"), "BOOTABLE" => mark!("Bootable"), _ => continue,
                };
                f.add(name, value);
            }
            f.text(mark!("UMD data"), &readers::iso_read_file(track, "UMD_DATA.BIN", 256).unwrap_or_default());
        }
        "3do" if area.starts_with(b"\x01ZZZZZ") => {
            f.text(mark!("Volume identifier"), part(&area, 40, 32));
            f.text(mark!("Notes"), part(&area, 8, 32));
            f.hex(mark!("Volume number"), be(&area, 72, 4), 8);
            f.add(mark!("Block size"), size(be(&area, 76, 4)));
            f.add(mark!("Volume size"), format!("{} blocks", be(&area, 80, 4)));
        }
        "pcfx" => {
            f.text(mark!("Mark"), part(&area, 0, 16));
            f.text(mark!("Title"), part(&track.sectors(1, 1), 0, 32));
        }
        "neogeocd" => {
            let title = readers::iso_read_file(track, "IPL.TXT", 4096).unwrap_or_default();
            f.add(mark!("Boot file ID"), String::from_utf8_lossy(&title).lines().filter_map(|l| l.split(',').next()).map(str::trim).filter(|l| l.contains('.')).collect::<Vec<_>>().join(", "));
        }
        _ => {}
    }
    f.0
}

/// 19951231
fn day(b: &[u8]) -> String {
    let d = words(b);
    if d.len() == 8 && d.bytes().all(|c| c.is_ascii_digit()) { format!("{}-{}-{}", &d[..4], &d[4..6], &d[6..]) } else { d }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Bytes(Vec<u8>);

    impl Source for Bytes {
        fn read_at(&self, off: u64, n: usize) -> Vec<u8> {
            part(&self.0, off as usize, n).to_vec()
        }

        fn chunks(&self, off: u64, n: u64, f: &mut dyn FnMut(&[u8])) -> std::io::Result<()> {
            f(&self.read_at(off, n as usize));
            Ok(())
        }
    }

    fn of(system: &str, ext: &str, b: Vec<u8>) -> impl Fn(&str) -> String {
        let n = b.len() as u64;
        let all = rom(system, ext, &Bytes(b), n);
        move |name| all.iter().find(|f| f.name == name).map(|f| f.value.clone()).unwrap_or_default()
    }

    #[test]
    fn ines() {
        // As the hack of Castlevania III has it
        let mut b = b"NES\x1a\x10\x10\x80\x10\0\0\0\0\0\0\0\0".to_vec();
        b.resize(16 + 256 * 1024 + 128 * 1024, 0);
        let f = of("nes", "nes", b);
        assert_eq!([f("Format"), f("PRG ROM"), f("CHR ROM"), f("Mapper"), f("Battery"), f("Trailing data")], ["iNES", "256 KiB", "128 KiB", "24 (Konami VRC6a)", "no", ""]);
        let f = of("nes", "nes", b"NES\x1a\x08\0\x21DiskDude!".to_vec());
        assert_eq!([f("Mapper"), f("CHR ROM"), f("Text in unused bytes")], ["2 (UxROM)", "none (CHR RAM)", "DiskDude!"]);
    }

    #[test]
    fn nes_2() {
        let f = of("nes", "nes", b"NES\x1a\x02\x15\x12\x09\x31\xF0\x70\x07\x01\x02\x01\x08".to_vec());
        // Submapper 3 of mapper 257; CHR ROM of 2^5 * 3 bytes; 8 KiB each kept by the battery, and of CHR RAM
        assert_eq!([f("Format"), f("Mapper"), f("Submapper"), f("CHR ROM"), f("PRG ROM")], ["NES 2.0", "257", "3", "96 bytes", "32 KiB"]);
        assert_eq!([f("PRG RAM"), f("PRG NVRAM"), f("CHR RAM"), f("Timing")], ["none", "8 KiB", "8 KiB", "PAL"]);
        assert_eq!([f("Console"), f("Vs. System PPU"), f("Default expansion device")], ["Vs. System", "2 (RP2C04-0001)", "8 (Zapper)"]);
    }

    #[test]
    fn wii_channels() {
        let put = |b: &mut Vec<u8>, at: usize, what: &[u8]| {
            b.resize(b.len().max(at + what.len()), 0);
            b[at..at + what.len()].copy_from_slice(what);
        };
        let wide = |t: &str| t.encode_utf16().flat_map(u16::to_be_bytes).collect::<Vec<u8>>();
        let whole = |kind: u8, banner: &[u8]| {
            let mut b = Vec::new();
            for (i, n) in [32u32, 0x4973_0000, 0x40, 0, 0x2A4, 0x1E4 + 72, 0x80, banner.len() as u32].iter().enumerate() {
                put(&mut b, i * 4, &n.to_be_bytes());
            }
            let (ticket, tmd) = (0x80, 0x80 + 0x2C0);
            put(&mut b, ticket + 0x1D8, &0x0123_4567u32.to_be_bytes());
            put(&mut b, ticket + 0x264, &[0, 0, 0, 4, 0, 0, 0, 10]);
            put(&mut b, ticket + 0x2A3, &[0]);
            put(&mut b, tmd + 4, &[1]);
            put(&mut b, tmd + 0x184, &[0, 0, 0, 1, 0, 0, 0, 37, 0, 1, 0, kind]);
            put(&mut b, tmd + 0x190, b"WR9E\0\0\0\x0108\0\0\0\x01\x80\x06");
            put(&mut b, tmd + 0x1DC, &[0, 2, 0, 2, 0, 1]);
            put(&mut b, tmd + 0x1E4 + 6, &[0x80, 1, 0, 0, 0, 0, 0, 0, 4, 0]);
            put(&mut b, tmd + 0x1E4 + 36 + 6, &[0, 1, 0, 0, 0, 0, 0, 0, 4, 0]);
            let data = (tmd + 0x1E4 + 72).next_multiple_of(64);
            put(&mut b, data + 0x80, banner);
            b
        };
        let mut banner = Vec::new();
        put(&mut banner, 0, b"rm9 100910");
        put(&mut banner, 0x80, b"IMET");
        put(&mut banner, 0x9C, &wide("ロックマン９"));
        put(&mut banner, 0x9C + 84, &wide("MEGA MAN 9"));
        put(&mut banner, 0x9C + 84 * 2, &wide("MEGA MAN 9"));
        put(&mut banner, 0x9C + 840, &[0]);
        let f = of("wii", "wad", whole(1, &banner));
        assert_eq!([f("Title"), f("Title (Japanese)"), f("Title (German)"), f("Build"), f("Product code"), f("Kind"), f("Maker")], ["MEGA MAN 9", "ロックマン９", "", "rm9 100910", "WR9E", "channel", "08 (Capcom)"]);
        assert_eq!([f("Region lock"), f("Age rating"), f("Version"), f("Required IOS"), f("Contents"), f("Installed size")], ["USA", "ESRB 6 (E)", "2", "IOS37", "2 (1 shared)", "2 KiB"]);
        assert_eq!([f("Ticket signature"), f("TMD signature"), f("Bound to console"), f("Trial limit")], ["none (fakesigned)", "present", "0x01234567", "10 launches"]);
        let mut banner = Vec::new();
        put(&mut banner, 0x40, b"WIBN");
        put(&mut banner, 0x60, &wide("ＤＬＣ"));
        put(&mut banner, 0xE0, &[0]);
        let f = of("wii", "wad", whole(5, &banner));
        assert_eq!([f("Title"), f("Kind")], ["ＤＬＣ", "downloadable content"]);
        // Cut off anywhere, it is still no reason to fail.
        let all = whole(1, &banner);
        (0..all.len()).step_by(7).for_each(|n| drop(of("wii", "wad", all[..n].to_vec())));
    }

    #[test]
    fn handhelds() {
        let mut b = vec![0u8; 0x8000];
        b[0x134..0x13D].copy_from_slice(b"POCKETMON");
        (b[0x143], b[0x144], b[0x145], b[0x146], b[0x147], b[0x148], b[0x149], b[0x14B]) = (0x80, b'0', b'1', 3, 0x10, 5, 3, 0x33);
        b[0x14D] = b[0x134..0x14D].iter().fold(0u8, |s, c| s.wrapping_sub(*c).wrapping_sub(1));
        let f = of("gb", "gbc", b);
        assert_eq!([f("Title"), f("Cartridge type"), f("ROM"), f("RAM"), f("Licensee")], ["POCKETMON", "0x10 (MBC3, clock, RAM, battery)", "1 MiB", "32 KiB", "01 (Nintendo)"]);
        assert!(f("Header checksum").ends_with("(valid)") && f("Global checksum").contains("invalid") && f("Nintendo logo valid") == "no");
        let mut b = vec![0u8; 0xC0];
        b[0xA0..0xB3].copy_from_slice(b"METROID4USA\0AMTE01\x96");
        let f = of("gba", "gba", b);
        assert_eq!([f("Title"), f("Product code"), f("Region"), f("Maker")], ["METROID4USA", "AMTE", "USA", "01 (Nintendo)"]);
    }

    #[test]
    fn consoles() {
        let mut b = vec![0u8; 0x10000];
        b[0x7FC0..0x7FD5].copy_from_slice(b"SUPER THING          ");
        b[0x7FD5..0x7FE0].copy_from_slice(&[0x30, 0x02, 9, 3, 1, 1, 0, 0xFF, 0x0F, 0x00, 0xF0]);
        b[0x7FFD] = 0x80;
        let f = of("snes", "sfc", b.clone());
        assert_eq!([f("Title"), f("Memory map"), f("Speed"), f("Chips"), f("ROM"), f("RAM"), f("Header offset")], ["SUPER THING", "0x30 (LoROM)", "fast (120 ns)", "0x02 (ROM, RAM, battery)", "512 KiB", "8 KiB", "0x7FC0"]);
        // With a copier's header
        let f = of("snes", "smc", [vec![0; 512], b].concat());
        assert_eq!([f("Title"), f("Header offset")], ["SUPER THING", "0x81C0"]);
        let mut b = vec![0u8; 0x400];
        b[0x100..0x110].copy_from_slice(b"SEGA GENESIS    ");
        b[0x150..0x15A].copy_from_slice(b"SOME  GAME");
        b[0x190..0x192].copy_from_slice(b"J6");
        b[0x1F0..0x1F3].copy_from_slice(b"JUE");
        let f = of("megadrive", "md", b);
        assert_eq!([f("Overseas title"), f("Devices"), f("Regions"), f("Checksum")], ["SOME GAME", "3-button pad, 6-button pad", "JUE (Japan, USA, Europe)", "0x0000 (valid)"]);
        // A pair-swapped N64 game
        let mut b = vec![0u8; 0x1000];
        b[..4].copy_from_slice(&[0x80, 0x37, 0x12, 0x40]);
        b[0x20..0x34].copy_from_slice(b"SUPER MARIO 64      ");
        b[0x3B..0x3F].copy_from_slice(b"NSME");
        b.chunks_exact_mut(2).for_each(|w| w.swap(0, 1));
        let f = of("n64", "v64", b);
        assert_eq!([f("Title"), f("Product code"), f("Region"), f("Medium"), f("Byte order")], ["SUPER MARIO 64", "NSME", "USA", "cartridge", "pairs swapped (.v64)"]);
    }

    #[test]
    fn cia_file() {
        let of = |encrypted: bool| {
            let mut b = vec![0u8; 0x8000];
            let mut put = |at: usize, d: &[u8]| b[at..at + d.len()].copy_from_slice(d);
            // Certificates at 0x2040, ticket at 0x2A40, title metadata at 0x2DC0, content at 0x3900, icon at 0x4100 + 0x400
            for (at, n) in [(0, 0x2020u32), (8, 0xA00), (12, 0x350), (16, 0xB34), (20, 0x3AC0), (24, 0x800)] {
                put(at, &n.to_le_bytes());
            }
            put(0x2DC0 + 0x18C, &0x0004_0000_0012_5500u64.to_be_bytes());
            put(0x2DC0 + 0x1DC, &[4, 0x10, 0, 1]);
            put(0x2DC0 + 0xB04 + 7, &[encrypted as u8]);
            if !encrypted {
                put(0x3900 + 0x100, b"NCCH");
                put(0x3900 + 0x150, b"CTR-P-AJRE");
            }
            put(0x4500, b"SMDH");
            put(0x4508 + 0x200, &"Majora".encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>());
            put(0x4508 + 0x280, &"Majora's\nMask".encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>());
            let size = b.len() as u64;
            let all = rom("3ds", "cia", &Bytes(b), size);
            move |name: &str| all.iter().find(|f| f.name == name).map_or(String::new(), |f| f.value.clone())
        };
        let f = of(false);
        assert_eq!([f("Title"), f("Format"), f("Title id"), f("Kind"), f("Version"), f("Product code"), f("Region")], ["Majora's Mask", "CIA", "0x0004000000125500", "game", "1.1.0", "CTR-P-AJRE", "USA"]);
        let f = of(true);
        assert_eq!([f("Title"), f("Encryption"), f("Product code")], ["Majora's Mask", "encrypted", ""]);
    }

    #[test]
    fn dates() {
        assert_eq!([unix_date(1), unix_date(951_782_400), unix_date(1_005_782_400)], ["1970-01-01", "2000-02-29", "2001-11-15"]);
        assert_eq!((day(b"19960103").as_str(), iso_date(b"1996010312304500\0").as_str(), iso_date(b"0000000000000000\0").as_str()), ("1996-01-03", "1996-01-03 12:30", ""));
        assert_eq!((date_bcd(&[0x61, 0x02, 0x21], 1925).as_str(), date_bcd(&[0x86, 0x02, 0x21], 1925).as_str()), ("1986-02-21", "1986-02-21"));
    }

    /// Whatever is in a file, looking at it does no harm.
    #[test]
    fn broken_ones() {
        for system in crate::systems::SYSTEMS.iter().map(|s| s.id.as_str()) {
            for ext in ["bin", "wad", "smd", "smc"] {
                for n in [0usize, 1, 15, 16, 100, 0x150, 0x200, 0x7FFF, 0x10200] {
                    for fill in [0u8, 0xFF, 0x33] {
                        rom(system, ext, &Bytes(vec![fill; n]), n as u64);
                    }
                }
            }
        }
        for magic in [&b"NES\x1a"[..], b"FDS\x1a", b"LYNX", b"\x01ATARI7800", b"CISO", b"WBFS\0\0\0\0\xFF", b"\x80\x37", b"\0\0\0\x20Is"] {
            for n in [16usize, 64, 130, 0x9000] {
                let mut b = magic.to_vec();
                b.resize(n, 0xFF);
                for system in ["nes", "fds", "lynx", "a7800", "gc", "wii", "n64"] {
                    rom(system, if magic[0] == 0 { "wad" } else { "bin" }, &Bytes(b.clone()), n as u64);
                }
            }
        }
    }
}
