//! Everything is synthetic: no ROMs, game database or network are needed.
use gamechecker::{art, database, downloads, hubs, readers, retroachievements as ra, Checker, Game};
use md5::{Digest, Md5};
use rusqlite::{params, Connection};
use serde_json::json;
use sha1::Sha1;
use std::io::Write;
use std::path::{Path, PathBuf};

fn noise(n: usize, seed: u64) -> Vec<u8> {
    let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    (0..n).map(|_| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x >> 24) as u8
    }).collect()
}

fn gba_with(title: &[u8], code: &[u8], seed: u64) -> Vec<u8> {
    let mut rom = noise(65536, seed);
    rom[4..12].copy_from_slice(b"\x24\xff\xae\x51\x69\x9a\xa2\x21");
    let mut t = title.to_vec();
    t.resize(12, 0);
    rom[0xA0..0xAC].copy_from_slice(&t);
    rom[0xAC..0xB0].copy_from_slice(code);
    rom
}

fn gba() -> Vec<u8> {
    gba_with(b"KIRBY DX", b"A7KE", 1)
}

fn sega_cd(title: &[u8], code: &[u8], region: &[u8], seed: u64) -> Vec<u8> {
    let mut d = noise(2048 * 300, seed);
    d[..0x200].fill(0);
    d[..16].copy_from_slice(b"SEGADISCSYSTEM  ");
    let pad = |s: &[u8], n: usize| { let mut v = s.to_vec(); v.resize(n, b' '); v };
    d[0x150..0x180].copy_from_slice(&pad(title, 48));
    d[0x180..0x190].copy_from_slice(&pad(code, 16));
    d[0x1F0..0x200].copy_from_slice(&pad(region, 16));
    d
}

fn nes(prg: &[u8], junk: &[u8]) -> Vec<u8> {
    let mut v = b"NES\x1a".to_vec();
    v.extend([(prg.len() / 16384) as u8, 0]);
    v.extend([0u8; 10]);
    v.extend(prg);
    v.extend(junk);
    v
}

fn nds(title: &[u8], code: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let mut rom = noise(0x8000, 1);
    let mut t = title.to_vec();
    t.resize(12, 0);
    rom[..12].copy_from_slice(&t);
    rom[12..16].copy_from_slice(code);
    rom[0x12] = 0;
    rom[0xC0..0xC8].copy_from_slice(b"\x24\xff\xae\x51\x69\x9a\xa2\x21");
    for (at, v) in [(0x20, 0x4000u32), (0x2C, 0x800), (0x30, 0x5000), (0x3C, 0x800), (0x68, 0x6000)] {
        rom[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }
    let startup = [&rom[..0x160], &rom[0x4000..0x4800], &rom[0x5000..0x5800], &rom[0x6000..0x6A00]].concat();
    (rom, startup)
}

struct T {
    dir: PathBuf,
    con: Connection,
    ra: Connection,
    systems: Vec<String>,
    n: i64,
}

#[derive(Default)]
struct Entry<'a> {
    data: Option<&'a [u8]>,
    serial: Option<&'a str>,
    crc_only: bool,
    rom_name: Option<&'a str>,
    meta: serde_json::Value,
}

impl T {
    fn new() -> T {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("gamechecker-test-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::SeqCst)));
        std::fs::create_dir_all(&dir).unwrap();
        let con = Connection::open(dir.join("db.sqlite")).unwrap();
        con.execute_batch(database::SCHEMA).unwrap();
        let ra = ra::create(&dir.join("ra.sqlite")).unwrap();
        T { dir, con, ra, systems: Vec::new(), n: 0 }
    }

    fn list_ra(&self, console: u32, title: &str, data: &[u8]) -> i64 {
        self.ra.execute("INSERT INTO game(console, title) VALUES(?,?)", params![console, title]).unwrap();
        let n = self.ra.last_insert_rowid();
        self.ra.execute("INSERT INTO hash VALUES(?,?)", params![Md5::digest(data).to_vec(), n]).unwrap();
        n
    }

    fn list(&mut self, system: &str, name: Option<&str>, e: Entry) {
        let sid = match self.systems.iter().position(|s| s == system) {
            Some(i) => i,
            None => {
                self.systems.push(system.into());
                self.systems.len() - 1
            }
        } as i64;
        self.con.execute("INSERT OR IGNORE INTO sys VALUES(?,?)", params![sid, system]).unwrap();
        self.n += 1;
        let size = e.data.filter(|_| !e.crc_only).map(|d| d.len() as i64);
        let meta = if e.meta.is_null() { "{}".to_string() } else { e.meta.to_string() };
        self.con.execute("INSERT INTO rec VALUES(?,?,?,?,?,?,?)", params![self.n, sid, name, e.rom_name, size, e.serial, meta]).unwrap();
        if let Some(d) = e.data {
            self.con.execute("INSERT INTO h VALUES(?,0,?)", params![crc32fast::hash(d).to_be_bytes().to_vec(), self.n]).unwrap();
            if !e.crc_only {
                self.con.execute("INSERT INTO h VALUES(?,2,?)", params![Sha1::digest(d).to_vec(), self.n]).unwrap();
            }
        }
        if let Some(r) = e.rom_name {
            self.con.execute("INSERT INTO nm VALUES(?,?)", params![r.to_lowercase(), self.n]).unwrap();
        }
    }

    fn checker(&self) -> Checker {
        Checker::open(&self.dir.join("db.sqlite"), &self.dir.join("ra.sqlite")).unwrap()
    }

    fn identify(&self, name: &str, data: &[u8]) -> Game {
        let p = self.dir.join(name);
        std::fs::write(&p, data).unwrap();
        self.identify_path(&p)
    }

    fn identify_path(&self, p: &Path) -> Game {
        self.checker().identify(p).unwrap()
    }

    fn zip(&self, name: &str, files: &[(&str, &[u8])]) -> PathBuf {
        let p = self.dir.join(name);
        let mut z = zip::ZipWriter::new(std::fs::File::create(&p).unwrap());
        for (n, d) in files {
            z.start_file(*n, zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated)).unwrap();
            z.write_all(d).unwrap();
        }
        z.finish().unwrap();
        p
    }

    fn boxart(&self, g: &Game) -> Vec<art::Art> {
        self.checker().artwork(g).into_iter().find(|(k, _)| k == "boxart").unwrap().1
    }
}

impl Drop for T {
    fn drop(&mut self) {
        // only the files this test made, one by one
        if let Ok(rd) = std::fs::read_dir(&self.dir) {
            for e in rd.flatten() {
                let _ = std::fs::remove_file(e.path());
            }
        }
        let _ = std::fs::remove_dir(&self.dir);
    }
}

const GBA: &str = "Nintendo - Game Boy Advance";
const SCD: &str = "Sega - Mega-CD - Sega CD";
const NES: &str = "Nintendo - Nintendo Entertainment System";
const NDS: &str = "Nintendo - Nintendo DS";

fn sha1hex(d: &[u8]) -> String {
    Sha1::digest(d).iter().map(|b| format!("{b:02x}")).collect()
}

fn s(v: &str) -> Option<String> {
    Some(v.to_string())
}

// ---------------------------------------------------------------- found
#[test]
fn whole_file() {
    let mut t = T::new();
    t.list(GBA, Some("Kirby (USA, Europe) (Rev 1)"), Entry { data: Some(&gba()), serial: Some("A7KE"), meta: json!({"developer": "HAL"}), ..Default::default() });
    let g = t.identify("whatever.gba", &gba());
    assert_eq!((g.certainty.as_str(), g.id.clone(), g.name.clone(), g.title.clone(), g.region.clone(), g.tags.clone(), g.serial.clone()),
               ("found", s("gba/kirby-usa-europe-rev-1"), s("Kirby (USA, Europe) (Rev 1)"), s("Kirby"), s("USA, Europe"), vec!["Rev 1".to_string()], s("A7KE")));
    assert_eq!((g.system.id.clone(), g.system.certainty.as_str(), g.matched_bytes), (s("gba"), "found", 65536));
    assert_eq!(serde_json::Value::Object(g.metadata), json!({"developer": "HAL"}));
    assert_eq!((g.sha1, g.notes.len()), (Some(sha1hex(&gba())), 0));
}

#[test]
fn hash_beats_header_file_name_and_extension() {
    let mut t = T::new();
    t.list(GBA, Some("Kirby (USA)"), Entry { data: Some(&gba()), ..Default::default() });
    t.list(GBA, Some("Metroid (USA)"), Entry { serial: Some("A7KE"), rom_name: Some("metroid (usa).zzz"), ..Default::default() });
    let g = t.identify("Metroid (USA).zzz", &gba());
    assert_eq!((g.certainty.as_str(), g.name, g.system.id, g.system.certainty.as_str()), ("found", s("Kirby (USA)"), s("gba"), "found"));
}

#[test]
fn wrong_product_code_is_noted() {
    let mut t = T::new();
    t.list(GBA, Some("Kirby (USA)"), Entry { data: Some(&gba()), ..Default::default() });
    t.list(GBA, Some("Metroid (USA)"), Entry { serial: Some("A7KE"), ..Default::default() });
    assert!(t.identify("a.gba", &gba()).notes[0].contains("Metroid"));
}

#[test]
fn header_and_trailing_junk_are_ignored() {
    let mut t = T::new();
    t.list(NES, Some("Golf (Europe)"), Entry { data: Some(&noise(16384, 1)), ..Default::default() });
    let g = t.identify("a.nes", &nes(&noise(16384, 1), &b"junk".repeat(32)));
    assert_eq!((g.certainty.as_str(), g.name, g.matched_bytes), ("found", s("Golf (Europe)"), 16384));
}

#[test]
fn inside_zip() {
    let mut t = T::new();
    t.list(GBA, Some("Kirby (USA)"), Entry { data: Some(&gba()), ..Default::default() });
    let p = t.zip("a.zip", &[("readme.txt", b"hi"), ("k.gba", &gba())]);
    assert_eq!(t.identify_path(&p).certainty, "found");
}

#[test]
fn disc_without_error_correction_is_rebuilt() {
    let mut t = T::new();
    let data = sega_cd(b"SILPHEED", b"GM MK-4419-00", b"U", 1);
    t.list(SCD, Some("Silpheed (USA)"), Entry { data: Some(&readers::encode_mode1(&data, 0)), serial: Some("4423"), ..Default::default() });
    let g = t.identify("a.iso", &data);
    assert_eq!((g.certainty.as_str(), g.id, g.matched_by), ("found", s("segacd/silpheed-usa"), vec!["sha1 of the whole data track, rebuilt".to_string()]));
}

#[test]
fn arcade_set_by_its_chips() {
    let mut t = T::new();
    let chips = [noise(2048, 5), noise(2048, 6)];
    let mut crcs: Vec<u32> = chips.iter().map(|c| crc32fast::hash(c)).collect();
    crcs.sort();
    let fp = crc32fast::hash(&crcs.iter().flat_map(|c| c.to_be_bytes()).collect::<Vec<u8>>()).to_be_bytes();
    let fp: String = fp.iter().map(|&b| b as char).collect(); // stored as latin-1 text
    t.list("FBNeo - Arcade Games", Some("Boogie Wings (Euro v1.5)"), Entry { meta: json!({"set_fp1": fp}), ..Default::default() });
    let p = t.zip("renamed.zip", &[("0.bin", &chips[0]), ("1.bin", &chips[1])]);
    let g = t.identify_path(&p);
    assert_eq!((g.certainty.as_str(), g.system.id, g.region, g.metadata.len()), ("found", s("arcade"), s("Europe"), 0));
}

// ---------------------------------------------------------------- RetroAchievements
#[test]
fn exact_hack() {
    let mut t = T::new();
    t.list(GBA, Some("Kirby (USA)"), Entry { data: Some(&gba()), serial: Some("A7KE"), meta: json!({"genre": "Platform"}), ..Default::default() });
    let n = t.list_ra(5, "~Hack~ Kirby: Hard-Type", &gba_with(b"KIRBY DX", b"A7KE", 2));
    let g = t.identify("a.gba", &gba_with(b"KIRBY DX", b"A7KE", 2));
    assert_eq!((g.certainty.as_str(), g.id, g.name, g.tags, g.region, g.matched_bytes),
               ("found", Some(format!("gba/ra-{n}")), s("Kirby: Hard-Type"), vec!["Hack".to_string()], s("USA"), 65536));
    assert_eq!(serde_json::Value::Object(g.metadata), json!({"retroachievements_id": n}));
    assert_eq!(g.notes, vec!["its header says Kirby (USA)".to_string()]);
}

#[test]
fn translation() {
    let mut t = T::new();
    t.list(GBA, Some("Kirby (Japan)"), Entry { data: Some(&gba_with(b"KIRBY DX", b"A7KJ", 1)), serial: Some("A7KJ"), meta: json!({"genre": "Platform"}), ..Default::default() });
    let n = t.list_ra(5, "Hoshi no Kirby | Kirby", &gba_with(b"KIRBY DX", b"A7KJ", 2));
    let g = t.identify("a.gba", &gba_with(b"KIRBY DX", b"A7KJ", 2));
    assert_eq!((g.certainty.as_str(), g.name, g.region), ("found", s("Hoshi no Kirby"), s("Japan")));
    assert_eq!(serde_json::Value::Object(g.metadata), json!({"genre": "Platform", "retroachievements_id": n}));
    assert!(g.notes[0].contains("translation"));
}

#[test]
fn libretro_comes_first() {
    let mut t = T::new();
    t.list(GBA, Some("Kirby (USA)"), Entry { data: Some(&gba()), ..Default::default() });
    let n = t.list_ra(5, "Kirby's Other Name", &gba());
    let g = t.identify("a.gba", &gba());
    assert_eq!((g.id, g.name), (s("gba/kirby-usa"), s("Kirby (USA)")));
    assert_eq!(serde_json::Value::Object(g.metadata), json!({"retroachievements_id": n}));
}

#[test]
fn n64_file_listed_in_both_byte_orders() {
    let mut t = T::new();
    let z64 = [&b"\x80\x37\x12\x40"[..], &noise(4092, 1)].concat();
    let n64: Vec<u8> = z64.chunks(4).flat_map(|w| w.iter().rev().copied().collect::<Vec<_>>()).collect();
    t.list("Nintendo - Nintendo 64", Some("Golf (USA)"), Entry { data: Some(&n64), ..Default::default() });
    let n = t.list_ra(2, "Golf", &z64);
    let g = t.identify("a.n64", &n64);
    assert_eq!(g.id, s("n64/golf-usa"));
    assert_eq!(serde_json::Value::Object(g.metadata), json!({"retroachievements_id": n}));
}

#[test]
fn nes_with_trailing_data() {
    let t = T::new();
    t.list_ra(7, "~Homebrew~ Golf", &[noise(16384, 1), b"junk".repeat(32)].concat());
    assert_eq!(t.identify("a.nes", &nes(&noise(16384, 1), &b"junk".repeat(32))).certainty, "found");
}

#[test]
fn startup_parts_are_only_a_clue() {
    let mut t = T::new();
    let (rom, startup) = nds(b"KIRBY", b"AKWE");
    t.list(NDS, Some("Kirby (USA)"), Entry { serial: Some("AKWE"), ..Default::default() });
    t.list_ra(18, "Kirby", &startup);
    let g = t.identify("a.nds", &rom);
    assert_eq!((g.certainty.as_str(), g.id, g.matched_bytes), ("unsure", s("nds/kirby-usa"), 0));
    assert!(g.matched_by[0].contains("RetroAchievements: Kirby"));
}

#[test]
fn startup_parts_under_another_title() {
    let mut t = T::new();
    let (rom, startup) = nds(b"999HRPERDOOR", b"BSKE");
    t.list(NDS, Some("Nine Hours (USA)"), Entry { serial: Some("BSKE"), ..Default::default() });
    t.list_ra(18, "999: Nine Hours", &startup);
    let g = t.identify("a.nds", &rom);
    assert_eq!((g.certainty.as_str(), g.name), ("unsure", s("Nine Hours (USA)")));
    assert!(g.notes.join(" ").contains("999: Nine Hours"));
}

#[test]
fn works_without_the_list() {
    let t = T::new();
    assert!(ra::RetroAchievements::open(&t.dir.join("nope")).lookup(b"", "", 0, true).is_none());
}

// ---------------------------------------------------------------- unsure
#[test]
fn hack_is_named_after_its_header() {
    let mut t = T::new();
    t.list(GBA, Some("Kirby (USA)"), Entry { data: Some(&gba()), serial: Some("A7KE"), ..Default::default() });
    let g = t.identify("my hack.gba", &gba_with(b"KIRBY DX", b"A7KE", 2));
    assert_eq!((g.certainty.as_str(), g.id, g.region, g.matched_bytes), ("unsure", s("gba/kirby-usa"), s("USA"), 0));
    assert_eq!(g.system.certainty, "found");
    assert!(g.notes[0].contains("hack"));
}

#[test]
fn title_outvotes_a_wrong_product_code() {
    let mut t = T::new();
    t.list(SCD, Some("Double Switch (USA)"), Entry { serial: Some("4419"), ..Default::default() });
    t.list(SCD, Some("Silpheed (USA)"), Entry { serial: Some("4423"), ..Default::default() });
    let g = t.identify("a.iso", &sega_cd(b"SILPHEED", b"GM MK-4419-00 \x01", b"U", 1));
    assert_eq!((g.certainty.as_str(), g.name), ("unsure", s("Silpheed (USA)")));
    assert!(g.notes.join(" ").contains("Double Switch"));
}

#[test]
fn unlisted_region_gets_no_id() {
    let mut t = T::new();
    t.list(SCD, Some("Sonic CD (Europe)"), Entry { serial: Some("4407"), ..Default::default() });
    let g = t.identify("a.iso", &sega_cd(b"SONIC CD", b"GM MK-4407 -00", b"U", 1));
    assert_eq!((g.certainty.as_str(), g.id, g.serial, g.name, g.region), ("unsure", None, None, s("Sonic CD"), s("USA")));
}

#[test]
fn region_chooses_between_releases() {
    let mut t = T::new();
    for r in ["Europe", "USA", "Japan"] {
        t.list(SCD, Some(&format!("Sonic CD ({r})")), Entry::default());
    }
    assert_eq!(t.identify("a.iso", &sega_cd(b"SONIC CD", b"", b"J", 1)).name, s("Sonic CD (Japan)"));
}

#[test]
fn title_the_database_does_not_have() {
    let mut t = T::new();
    t.list(GBA, Some("Kirby (USA)"), Entry::default());
    let g = t.identify("a.gba", &gba_with(b"HOMEBREW", b"ZZZZ", 1));
    assert_eq!((g.certainty.as_str(), g.id, g.name), ("unsure", None, s("HOMEBREW")));
}

#[test]
fn file_name_alone() {
    let mut t = T::new();
    t.list("Atari - 2600", Some("Frogger (USA)"), Entry { data: Some(&noise(4096, 1)), ..Default::default() });
    let g = t.identify("Frogger (USA).a26", &noise(4096, 9));
    assert_eq!((g.certainty.as_str(), g.id, g.matched_by), ("unsure", s("a2600/frogger-usa"), vec!["file name".to_string()]));
    assert_eq!(g.system.certainty, "unsure"); // nothing but the extension says 2600
}

#[test]
fn hash_of_very_little_data() {
    let mut t = T::new();
    t.list("Atari - 2600", Some("Tiny (USA)"), Entry { data: Some(&noise(64, 1)), ..Default::default() });
    assert_eq!(t.identify("a.a26", &noise(64, 1)).certainty, "unsure");
}

#[test]
fn crc32_without_a_known_size() {
    let mut t = T::new();
    t.list(GBA, None, Entry { data: Some(&gba()), crc_only: true, meta: json!({"genre": "Action"}), ..Default::default() });
    let g = t.identify("a.gba", &gba());
    assert_eq!((g.certainty.as_str(), g.name), ("unsure", s("KIRBY DX")));
    assert_eq!(serde_json::Value::Object(g.metadata), json!({"genre": "Action"}));
}

#[test]
fn fan_made_entries_do_not_claim_a_title() {
    let mut t = T::new();
    t.list(GBA, Some("Kirby DX (World) (Pirate)"), Entry::default());
    assert_eq!(t.identify("a.gba", &gba()).id, None);
}

// ---------------------------------------------------------------- not found
#[test]
fn unknown_game_of_a_known_system() {
    let t = T::new();
    let g = t.identify("a.nes", &nes(&noise(16384, 1), b""));
    assert_eq!((g.certainty.as_str(), g.id, g.name, g.system.id, g.system.certainty.as_str()), ("not found", None, None, s("nes"), "found"));
}

#[test]
fn not_a_game() {
    let t = T::new();
    let g = t.identify("a.dat", b"hello");
    assert_eq!((g.certainty.as_str(), g.system.id, g.system.certainty.as_str()), ("not found", None, "not found"));
}

#[test]
fn broken_files_do_not_fail() {
    let t = T::new();
    for name in ["a.zip", "a.7z", "a.iso", "a.cue", "a.gdi", "a.chd", "a.gba", "a.sfc", "a.md", "a.rvz", "a.min", "a.vb", "a.ngp", "a.nds"] {
        for data in [&b""[..], b"\0", &noise(700, 1)] {
            assert_eq!(t.identify(name, data).certainty, "not found", "{name} {}", data.len());
        }
    }
}

#[test]
fn missing_file_and_missing_database() {
    let t = T::new();
    assert!(matches!(t.checker().identify(&t.dir.join("nope.gba")), Err(gamechecker::Error::Io(_))));
    assert!(matches!(database::Database::open(&t.dir.join("nope.sqlite")), Err(gamechecker::Error::DatabaseMissing(_))));
}

// ---------------------------------------------------------------- extras
#[test]
fn gaps_are_filled_from_other_releases() {
    let mut t = T::new();
    t.list(GBA, Some("Kirby (USA)"), Entry { data: Some(&gba()), meta: json!({"releaseyear": 2002}), ..Default::default() });
    t.list(GBA, Some("Kirby (Europe)"), Entry { meta: json!({"franchise": "Kirby", "publisher": "Nintendo", "releasemonth": 3}), ..Default::default() });
    t.list(GBA, Some("Kirby (Japan)"), Entry { meta: json!({"franchise": "Kirby", "publisher": "HAL"}), ..Default::default() });
    let g = t.identify("a.gba", &gba());
    assert_eq!(serde_json::Value::Object(g.metadata), json!({"releaseyear": 2002, "franchise": "Kirby"})); // publishers disagree
}

#[test]
fn collectors_file_names() {
    let mut t = T::new();
    t.list(NES, Some("Zelda II - The Adventure of Link (USA)"), Entry::default());
    for name in ["Zelda 2 - the Adventure of Link # NES.NES", "0123 - Zelda II - The Adventure of Link.nes"] {
        assert_eq!(t.identify(name, &nes(&noise(16384, 1), b"")).id, s("nes/zelda-ii-the-adventure-of-link-usa"), "{name}");
    }
}

#[test]
fn artwork_addresses() {
    let mut t = T::new();
    t.list(GBA, Some("Kirby & Co: 1 (USA)"), Entry { data: Some(&gba()), ..Default::default() });
    t.list(GBA, Some("Kirby & Co: 1 (Japan)"), Entry::default());
    let arts = t.boxart(&t.identify("a.gba", &gba()));
    assert_eq!(arts.iter().map(|a| a.release.as_str()).collect::<Vec<_>>(), ["Kirby & Co: 1 (USA)", "Kirby & Co: 1 (Japan)"]);
    assert_eq!(arts[0].url, "https://raw.githubusercontent.com/libretro-thumbnails/Nintendo_-_Game_Boy_Advance/master/Named_Boxarts/Kirby%20_%20Co_%201%20%28USA%29.png");
}

#[test]
fn hack_uses_the_original_games_art() {
    let mut t = T::new();
    t.list(GBA, Some("Kirby (USA)"), Entry { data: Some(&gba()), serial: Some("A7KE"), ..Default::default() });
    t.list_ra(5, "~Hack~ Kirby: Hard-Type", &gba_with(b"KIRBY DX", b"A7KE", 2));
    let g = t.identify("a.gba", &gba_with(b"KIRBY DX", b"A7KE", 2));
    assert_eq!(g.based_on, s("Kirby (USA)"));
    assert_eq!(t.boxart(&g).iter().map(|a| a.release.as_str()).collect::<Vec<_>>(), ["Kirby (USA)"]);
}

#[test]
fn listed_hacks_name_their_original() {
    let mut t = T::new();
    let hacked = |n| gba_with(b"KIRBY DX", b"A7KE", n);
    t.list(GBA, Some("Kirby (USA)"), Entry { data: Some(&gba()), rom_name: Some("Kirby (USA).gba"), ..Default::default() });
    t.list(GBA, Some("Kirby Deluxe [Hack by Someone]"), Entry { data: Some(&hacked(2)), rom_name: Some("Kirby (USA).gba"), ..Default::default() });
    t.list(GBA, Some("Kirby Alone [Hack by Someone]"), Entry { data: Some(&hacked(3)), rom_name: Some("KirbyAlone_v1.gba"), ..Default::default() });
    let g = t.identify("a.gba", &hacked(2));
    assert_eq!((g.title, g.based_on, g.region), (s("Kirby Deluxe"), s("Kirby (USA)"), s("USA")));
    assert_eq!((t.identify("a.gba", &hacked(3)).based_on, t.identify("a.gba", &gba()).based_on), (None, None));
}

#[test]
fn no_game_no_art() {
    let t = T::new();
    assert!(t.boxart(&t.identify("a.dat", b"hello")).is_empty());
    assert!(art::system_icons("nope", "monochrome").is_empty());
    assert!(art::system_icons("snes", "monochrome")[1].1.ends_with("System-content.png"));
}

#[test]
fn sources() {
    let t = T::new();
    assert_eq!(t.checker().sources().iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["libretro", "retroachievements", "retroachievements-hubs"]);
    #[cfg(feature = "download")]
    {
        assert!(downloads::update(Some("nope"), &t.dir.join("x"), &t.dir.join("y"), &mut |_| {}).is_err());
        // the hubs need a key, and say so before going online
        if std::env::var_os("GAMECHECKER_RA_KEY").is_none() {
            gamechecker::set_retroachievements_key(None);
            assert!(!gamechecker::has_retroachievements_key());
            let e = downloads::update(Some("retroachievements-hubs"), &t.dir.join("x"), &t.dir.join("y"), &mut |_| {}).unwrap_err();
            assert!(e.to_string().contains("API key"));
        }
    }
}

#[test]
fn cue_sheet_with_two_files() {
    // a data track rebuilt from 2048-byte sectors, plus an audio track in a file of its own
    let mut t = T::new();
    let data = sega_cd(b"SILPHEED", b"GM MK-4419-00", b"U", 1);
    t.list(SCD, Some("Silpheed (USA) (Track 1)"), Entry { data: Some(&readers::encode_mode1(&data, 0)), ..Default::default() });
    std::fs::write(t.dir.join("Track 1.iso"), &data).unwrap();
    std::fs::write(t.dir.join("TRACK 2.BIN"), noise(2352 * 20, 3)).unwrap();
    std::fs::write(t.dir.join("game.cue"), "FILE \"Track 1.iso\" BINARY\n  TRACK 01 MODE1/2048\n    INDEX 01 00:00:00\nFILE \"track 2.bin\" BINARY\n  TRACK 02 AUDIO\n    INDEX 01 00:00:00\n").unwrap();
    let g = t.identify_path(&t.dir.join("game.cue"));
    assert_eq!((g.certainty.as_str(), g.system.id), ("found", s("segacd")));
    let roms = readers::walk_roms(&t.dir, &[]);
    assert!(roms.contains(&PathBuf::from("game.cue")) && !roms.contains(&PathBuf::from("Track 1.iso")) && !roms.contains(&PathBuf::from("TRACK 2.BIN")));
}

#[test]
fn clonecd_image() {
    let mut t = T::new();
    let raw = readers::encode_mode1(&sega_cd(b"SILPHEED", b"GM MK-4419-00", b"U", 1), 0);
    t.list(SCD, Some("Silpheed (USA)"), Entry { data: Some(&raw), ..Default::default() });
    std::fs::write(t.dir.join("game.img"), &raw).unwrap();
    std::fs::write(t.dir.join("game.sub"), vec![0u8; 96 * 300]).unwrap();
    std::fs::write(t.dir.join("game.ccd"), "[CloneCD]\nVersion=3\n[TRACK 1]\nMODE=1\nINDEX 1=0\n").unwrap();
    let g = t.identify_path(&t.dir.join("game.ccd"));
    assert_eq!((g.certainty.as_str(), g.name), ("found", s("Silpheed (USA)")));
    assert_eq!(readers::walk_roms(&t.dir, &[]).iter().filter(|p| p.to_string_lossy().starts_with("game.")).collect::<Vec<_>>(), [&PathBuf::from("game.ccd")]);
}

#[test]
fn cue_sheet_naming_a_missing_file() {
    // renamed along with its sheet, which still names the old file
    let mut t = T::new();
    let raw = readers::encode_mode1(&sega_cd(b"SILPHEED", b"GM MK-4419-00", b"U", 1), 0);
    t.list(SCD, Some("Silpheed (USA)"), Entry { data: Some(&raw), ..Default::default() });
    std::fs::write(t.dir.join("Silpheed.bin"), &raw).unwrap();
    std::fs::write(t.dir.join("Silpheed.cue"), "FILE \"_MK_4419.BIN\" BINARY\n  TRACK 01 MODE1/2352\n    INDEX 01 00:00:00\n").unwrap();
    assert_eq!(t.identify_path(&t.dir.join("Silpheed.cue")).certainty, "found");
}

/// An Xbox game partition (XDVDFS) whose /default.xbe has the given title ID, title and regions.
fn xiso(title_id: u32, title: &str, regions: u32) -> Vec<u8> {
    let mut d = vec![0u8; 0x22000];
    d[0x10000..0x10014].copy_from_slice(b"MICROSOFT*XBOX*MEDIA");
    d[0x10014..0x10018].copy_from_slice(&0x30u32.to_le_bytes()); // root directory: sector 0x30
    d[0x10018..0x1001C].copy_from_slice(&0x800u32.to_le_bytes());
    let dir = 0x30 * 2048;
    for (i, name) in [(0usize, "a.dat"), (16, "default.xbe")] {
        // "a.dat" < "default.xbe": the root's right child
        if i == 0 {
            d[dir + 2..dir + 4].copy_from_slice(&4u16.to_le_bytes());
        }
        d[dir + i + 4..dir + i + 8].copy_from_slice(&0x40u32.to_le_bytes());
        d[dir + i + 8..dir + i + 12].copy_from_slice(&0x1000u32.to_le_bytes());
        d[dir + i + 13] = name.len() as u8;
        d[dir + i + 14..dir + i + 14 + name.len()].copy_from_slice(name.as_bytes());
    }
    let x = 0x40 * 2048;
    d[x..x + 4].copy_from_slice(b"XBEH");
    d[x + 0x104..x + 0x108].copy_from_slice(&0x10000u32.to_le_bytes());
    d[x + 0x118..x + 0x11C].copy_from_slice(&0x10200u32.to_le_bytes());
    let c = x + 0x200;
    d[c + 8..c + 12].copy_from_slice(&title_id.to_le_bytes());
    for (i, u) in title.encode_utf16().enumerate() {
        d[c + 0x0C + 2 * i..c + 0x0E + 2 * i].copy_from_slice(&u.to_le_bytes());
    }
    d[c + 0xA0..c + 0xA4].copy_from_slice(&regions.to_le_bytes());
    d
}

#[test]
fn xbox_title_id_and_region() {
    // every region's release shares the title ID; Japan's has the short title the disc carries
    let mut t = T::new();
    for name in ["Halo (Japan)", "Halo - Combat Evolved (USA)", "Halo - Combat Evolved (Europe)"] {
        t.list("Microsoft - Xbox", Some(name), Entry { serial: Some("MS-004"), ..Default::default() });
    }
    let g = t.identify("x.iso", &xiso(0x4D53_0004, "Halo", 1));
    assert_eq!((g.certainty.as_str(), g.system.id.clone(), g.system.certainty.as_str()), ("unsure", s("xbox"), "found"));
    assert_eq!((g.name, g.serial, g.region), (s("Halo - Combat Evolved (USA)"), s("MS-004"), s("USA")));
    assert!(g.notes.join(" ").contains("partition"));
    assert_eq!(t.identify("j.iso", &xiso(0x4D53_0004, "Halo", 2)).name, s("Halo (Japan)"));
}

/// A 3DS title as it is installed: with a product code unless its content is encrypted, and with an icon if it has a title
fn cia(code: &str, title: &str) -> Vec<u8> {
    let mut d = vec![0u8; 0x8000];
    for (at, n) in [(0, 0x2020u32), (8, 0xA00), (12, 0x350), (16, 0xB34), (20, if title.is_empty() { 0 } else { 0x3AC0 }), (24, 0x800)] {
        d[at..at + 4].copy_from_slice(&n.to_le_bytes());
    }
    if !code.is_empty() {
        d[0x3A00..0x3A04].copy_from_slice(b"NCCH");
        d[0x3A50..0x3A50 + code.len()].copy_from_slice(code.as_bytes());
    }
    if !title.is_empty() {
        d[0x4500..0x4504].copy_from_slice(b"SMDH");
        for (i, u) in title.encode_utf16().enumerate() {
            d[0x4708 + 2 * i..0x470A + 2 * i].copy_from_slice(&u.to_le_bytes());
        }
    }
    d
}

#[test]
fn cia_files() {
    let mut t = T::new();
    let system = "Nintendo - Nintendo 3DS";
    t.list(system, Some("Legend of Zelda, The - Majora's Mask 3D (USA)"), Entry { serial: Some("CTR-P-AJRE"), ..Default::default() });
    t.list(system, Some("Pushmo (USA)"), Entry { serial: Some("JCAE"), ..Default::default() });
    let zelda = "Legend of Zelda, The - Majora's Mask 3D (USA)";
    for (file, code, title, name) in [
        ("a.cia", "CTR-P-AJRE", "", zelda),
        ("b.cia", "", "The Legend of Zelda: Majora's Mask 3D", zelda),
        ("0004000000125500 The Legend of Zelda - Majora's Mask 3D (CTR-P-AJRE) (v0.0.0) (W).cia", "", "", zelda),
        // Those that were only sold online have another letter there.
        ("c.cia", "CTR-N-JCAE", "", "Pushmo (USA)"),
    ] {
        let g = t.identify(file, &cia(code, title));
        assert_eq!((g.name, g.system.id, g.system.certainty.as_str()), (s(name), s("3ds"), "found"), "{file}");
    }
    // Only its name says which of them it is.
    t.list(system, Some("Legend of Zelda, The - Majora's Mask 3D (Europe)"), Entry { serial: Some("CTR-P-AJRP"), ..Default::default() });
    let g = t.identify("The Legend of Zelda - Majora's Mask 3D (CTR-P-AJRP) (W).cia", &cia("", ""));
    assert_eq!((g.name, g.region), (s("Legend of Zelda, The - Majora's Mask 3D (Europe)"), s("Europe")));
    // The game of a CIA by itself
    let whole = cia("CTR-P-AJRE", "");
    assert_eq!(t.identify("a.cxi", &whole[0x3900..]).name, s(zelda));
}

#[test]
fn gamecube_ciso_header() {
    let mut t = T::new();
    t.list("Nintendo - GameCube", Some("Cubivore - Survival of the Fittest (USA)"), Entry { serial: Some("DL-DOL-GCVE-USA"), ..Default::default() });
    let mut d = vec![0u8; 0x8000 + 0x8000];
    d[..4].copy_from_slice(b"CISO");
    d[4..8].copy_from_slice(&0x8000u32.to_le_bytes());
    d[8] = 1;
    d[0x8000..0x8006].copy_from_slice(b"GCVEEB");
    d[0x801C..0x8020].copy_from_slice(b"\xC2\x33\x9F\x3D");
    d[0x8020..0x8028].copy_from_slice(b"Cubivore");
    let g = t.identify("x.ciso", &d);
    assert_eq!((g.certainty.as_str(), g.system.id, g.system.certainty.as_str()), ("unsure", s("gc"), "found"));
    assert_eq!(g.name, s("Cubivore - Survival of the Fittest (USA)"));
}

#[test]
fn series_and_genres_from_hubs() {
    let mut t = T::new();
    let rom = gba();
    t.list(GBA, Some("Kirby & The Amazing Mirror (USA)"), Entry { data: Some(&rom), ..Default::default() });
    let other = gba_with(b"ZELDA", b"BZME", 7);
    t.list(GBA, Some("Legend of Zelda, The - The Minish Cap (USA)"), Entry { data: Some(&other), ..Default::default() });
    let kirby = t.list_ra(5, "Kirby & The Amazing Mirror", &rom);
    hubs::create(&hubs::default_path(&t.dir.join("ra.sqlite")),
        &[(1, "Series", "Kirby"), (2, "Genre", "Platformer"), (3, "Series", "The Legend of Zelda"), (4, "Subseries", "Four Swords")],
        // Minish Cap is listed under another console's game id: found by its title
        &[(1, kirby, "Kirby & The Amazing Mirror"), (2, kirby, "Kirby & The Amazing Mirror"),
          (4, 900, "Legend of Zelda, The: The Minish Cap")],
        &[(4, 3)]).unwrap();
    let g = t.identify("k.gba", &rom);
    assert_eq!((g.series, g.genres), (vec!["Kirby".to_string()], vec!["Platformer".to_string()]));
    let g = t.identify("z.gba", &other);
    assert_eq!(g.series, ["The Legend of Zelda", "Four Swords"]);
    assert!(t.identify("x.bin", &noise(1000, 9)).series.is_empty());
    let s = t.checker().sources();
    assert!(s.iter().any(|s| s.id == "retroachievements-hubs" && s.needs_key && s.installed.is_some()));
}

#[test]
fn quick_goes_by_the_header() {
    let mut t = T::new();
    let mut big = gba();
    big.resize(300_000, 7);
    t.list(GBA, Some("Kirby (USA)"), Entry { data: Some(&big), serial: Some("A7KE"), ..Default::default() });
    let path = t.dir.join("x.gba");
    let quick = |data: &[u8]| {
        std::fs::write(&path, data).unwrap();
        t.checker().identify_quick(&path).unwrap()
    };
    let g = quick(&big);
    assert_eq!((g.certainty.as_str(), g.name.clone(), g.matched_bytes, g.is_by_contents()), ("unsure", s("Kirby (USA)"), 0, true));
    // What it did not read makes no difference.
    let mut other = big.clone();
    other[200_000] ^= 1;
    assert_eq!(quick(&other).name, g.name);
    // Without a header there is only the file's name.
    let blank = vec![0u8; 300_000];
    assert!(!quick(&blank).is_by_contents());
    assert_eq!(t.identify("x.gba", &big).certainty, "found");
}
