//! What is this file? Evidence, strongest first:
//!   1. a SHA1/MD5 (or CRC32 and size) over all of the game's data        -> FOUND
//!      in libretro's database, else in RetroAchievements' list
//!   2. a hash of just its start-up parts, its header's title and product
//!      code, its file name, its size                                     -> UNSURE
//! The second kind is weighed together: the game most clues agree on wins.
use crate::database::{Database, Record};
use crate::hashing::{self, Hashes, CART_MAX};
use crate::headers::{self, Header};
use crate::readers::{self, Disc, Entry, FileSrc, Source};
use crate::retroachievements::{self as ra, RetroAchievements};
use crate::{names, systems};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::cell::OnceCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

pub const FOUND: &str = "found";
pub const UNSURE: &str = "unsure";
pub const NOT_FOUND: &str = "not found";
/// A match on less data than this proves little.
const MIN_HASHED: u64 = 1024;
/// Discs without a product code: worth trying the track size.
const NO_CODE: &[&str] = &["pce", "3do"];

/// A RetroAchievements hub a game is in.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct HubRef {
    pub id: i64,
    /// "Series", "Subgenre", "Developer", "Hacks" ...
    pub kind: String,
    pub name: String,
    /// Its page on retroachievements.org.
    pub url: String,
    /// Its badge picture, if known.
    pub badge: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct System {
    pub id: Option<String>,
    pub name: Option<String>,
    /// "found" if the contents show the system (or a hash matched), "unsure" if only the file
    /// extension does, "not found".
    pub certainty: String,
}

impl Default for System {
    fn default() -> Self {
        System { id: None, name: None, certainty: NOT_FOUND.into() }
    }
}

impl System {
    fn new(id: &str, certainty: &str) -> System {
        System { id: Some(id.into()), name: Some(systems::name_of(id)), certainty: certainty.into() }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Game {
    pub path: String,
    /// "found", "unsure" or "not found".
    pub certainty: String,
    /// "system/name-slug" of the database entry ("system/ra-1234" if only RetroAchievements has
    /// it); None if there is no exact entry.
    pub id: Option<String>,
    pub system: System,
    /// Full name as listed: "Silpheed (USA)".
    pub name: Option<String>,
    /// Without tags: "Silpheed".
    pub title: Option<String>,
    /// "USA", "USA, Europe", ...
    pub region: Option<String>,
    /// Other tags: "Rev 1", "Disc 2", "Beta".
    pub tags: Vec<String>,
    pub serial: Option<String>,
    /// The evidence.
    pub matched_by: Vec<String>,
    /// Of the game's data without any added header; None if not worked out.
    pub sha1: Option<String>,
    /// How much data a matching hash covers; 0 if there is none.
    pub matched_bytes: u64,
    /// The original game, if this is a modified version with a name of its own.
    pub based_on: Option<String>,
    pub database: Option<String>,
    /// Genre, developer, release year ...
    pub metadata: Map<String, Value>,
    /// Series it belongs to, from RetroAchievements' hubs: ["Mario", "Paper Mario"]. Empty if
    /// unknown or the hubs are not downloaded.
    #[serde(default)]
    pub series: Vec<String>,
    /// Genres and subgenres, from the same hubs: ["Role-Playing Game", "Turn-based RPG"].
    #[serde(default)]
    pub genres: Vec<String>,
    /// Licensed property it is based on, from the same hubs: ["Disney"], ["Marvel Comics"].
    #[serde(default)]
    pub licenses: Vec<String>,
    /// Developers and publishers, from the same hubs (only those listing this very game).
    #[serde(default)]
    pub developers: Vec<String>,
    #[serde(default)]
    pub publishers: Vec<String>,
    /// Other hubs, as "kind - name": hacks ("Hacks - Super Metroid", "Hacker - Kaze Emanuar",
    /// "Mario Hacks - Kaizo 2D"), "Homebrew - Made with GB Studio", "Fangames - Touhou",
    /// "Unlicensed Games - Mario", "Clones - Pac-Man".
    #[serde(default)]
    pub hubs: Vec<String>,
    /// Every hub above, with its page and its badge picture (96x96).
    #[serde(default)]
    pub hub_links: Vec<HubRef>,
    /// Other entries the evidence fits.
    pub also_matches: Vec<String>,
    pub notes: Vec<String>,
}

impl Game {
    /// Does anything in the file say which game it is, and not only its name or size?
    pub fn is_by_contents(&self) -> bool {
        self.matched_by.iter().any(|m| !m.starts_with("file name") && !m.starts_with("size of"))
    }

    fn new(path: &str) -> Game {
        Game {
            path: path.into(), certainty: NOT_FOUND.into(), id: None, system: System::default(), name: None, title: None,
            region: None, tags: Vec::new(), serial: None, matched_by: Vec::new(), sha1: None, matched_bytes: 0,
            based_on: None, database: None, metadata: Map::new(), series: Vec::new(), genres: Vec::new(),
            licenses: Vec::new(), developers: Vec::new(), publishers: Vec::new(), hubs: Vec::new(), hub_links: Vec::new(), also_matches: Vec::new(), notes: Vec::new(),
        }
    }
}

/// What is inside a path: a cartridge ROM, a disc, an arcade set, or something unknown.
struct File {
    path: PathBuf,
    path_str: String,
    name: String,
    stem: String,
    ext: String,
    size: u64,
    entries: Option<Vec<Rc<Entry>>>,
    disc: Option<Disc>,
    rom: Option<Vec<u8>>,
    system: Option<String>,
    member: Option<usize>,
    strength: u8,
    notes: Vec<String>,
    partial: Option<(Hashes, Vec<Record>, String)>,
    sha1: Option<String>,
    ra: Option<ra::Entry>,
    /// Only its start and end are there, so hashes of all of it say nothing.
    part: bool,
    header: OnceCell<Header>,
    #[cfg(feature = "gamecube-wii")]
    nod: OnceCell<Option<std::cell::RefCell<nod::Disc>>>,
}

impl File {
    /// `quick`: only the ends of a file that is not in an archive are read, with zeros between.
    fn open(path: &Path, quick: bool) -> std::io::Result<File> {
        let size = std::fs::metadata(path)?.len();
        let path_str = path.to_string_lossy().into_owned();
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let ext = readers::ext_of(&name);
        let stem = if ext.is_empty() { name.clone() } else { name[..name.len() - ext.len() - 1].to_string() };
        // "Game (USA).nkit.iso", "Game (USA).xiso.iso": the inner extension says how it was made
        let stem = [".nkit", ".xiso"].iter().find_map(|x| stem.len().checked_sub(x.len())
            .filter(|&n| stem.is_char_boundary(n) && stem[n..].eq_ignore_ascii_case(x)).map(|n| stem[..n].to_string())).unwrap_or(stem);
        let mut f = File {
            path: path.to_path_buf(), path_str, name, stem, ext, size, entries: None, disc: None, rom: None, system: None,
            member: None, strength: 0, notes: Vec::new(), partial: None, sha1: None, ra: None, part: false, header: OnceCell::new(),
            #[cfg(feature = "gamecube-wii")]
            nod: OnceCell::new(),
        };
        if f.ext == "zip" || f.ext == "7z" {
            f.open_archive();
        } else {
            f.open_plain(quick)?;
        }
        Ok(f)
    }

    fn head(&self, n: usize) -> Vec<u8> {
        match (self.member, &self.entries) {
            (Some(i), Some(e)) => e[i].read(n),
            _ => FileSrc(self.path.clone()).read_at(0, n),
        }
    }

    fn open_archive(&mut self) {
        let Some(found) = readers::archive_entries(&self.path) else {
            self.notes.push("the archive could not be read".into());
            self.entries = Some(Vec::new());
            return;
        };
        let entries: Vec<Rc<Entry>> = found.into_iter().filter(|e| e.size > 0).collect();
        readers::prefetch(&entries[..entries.len().min(200)], 0x10200); // what by_file and disc detection look at
        for (i, e) in entries.iter().enumerate().take(200) {
            let (sid, strength) = systems::by_file(&e.name, &mut |n| e.read(n));
            if strength > self.strength {
                (self.system, self.strength, self.member) = (sid, strength, Some(i));
            }
        }
        if let Some(i) = self.member {
            if entries[i].size <= CART_MAX {
                self.rom = Some(entries[i].read(entries[i].size as usize));
            }
            self.entries = Some(entries);
        } else {
            let disc = readers::open_archive_disc(&entries);
            self.entries = Some(entries);
            self.open_disc(disc);
        }
    }

    fn open_plain(&mut self, quick: bool) -> std::io::Result<()> {
        let path = self.path.clone();
        let (sid, strength) = systems::by_file(&self.path_str, &mut |n| FileSrc(path.clone()).read_at(0, n));
        (self.system, self.strength) = (sid, strength);
        if self.strength < systems::STRONG && readers::DISC_EXTS.contains(&self.ext.as_str()) {
            self.open_disc(readers::open_disc(&self.path));
        }
        // GameCube/Wii images, however small, are read as discs (they may be compressed)
        if !readers::SHEET_EXTS.contains(&self.ext.as_str()) && self.size <= CART_MAX && !self.is_gc_wii() {
            let (head, tail) = QUICK;
            self.rom = Some(if quick && self.size > head + tail {
                let source = FileSrc(self.path.clone());
                let mut rom = source.read_at(0, head as usize);
                rom.resize((self.size - tail) as usize, 0);
                rom.extend(source.read_at(self.size - tail, tail as usize));
                rom
            } else {
                std::fs::read(&self.path)?
            });
        }
        Ok(())
    }

    fn open_disc(&mut self, disc: Option<Disc>) {
        let (sid, strength) = disc.as_ref().map(systems::by_disc).unwrap_or((None, 0));
        self.disc = disc;
        if strength > self.strength {
            (self.system, self.strength) = (sid, strength);
        }
    }

    fn rom_ext(&self) -> String {
        match (self.member, &self.entries) {
            (Some(i), Some(e)) => readers::ext_of(&e[i].name),
            _ => self.ext.clone(),
        }
    }

    fn is_gc_wii(&self) -> bool {
        matches!(self.system.as_deref(), Some("gc") | Some("wii")) && self.ext != "wad" && self.entries.is_none()
    }

    /// The GameCube/Wii disc in any of its formats, decompressed (and re-encrypted, for Wii).
    #[cfg(feature = "gamecube-wii")]
    fn nod(&self) -> Option<&std::cell::RefCell<nod::Disc>> {
        self.nod.get_or_init(|| {
            if !self.is_gc_wii() {
                return None;
            }
            let options = nod::OpenOptions { rebuild_encryption: true, validate_hashes: false };
            nod::Disc::new_with_options(&self.path, &options).ok().map(std::cell::RefCell::new)
        }).as_ref()
    }

    fn header(&self) -> &Header {
        self.header.get_or_init(|| {
            if matches!(self.system.as_deref(), Some("gc") | Some("wii")) {
                #[cfg(feature = "gamecube-wii")]
                if let Some(d) = self.nod() {
                    use std::io::{Read, Seek};
                    let mut d = d.borrow_mut();
                    let mut head = vec![0u8; 0x80];
                    if d.seek(std::io::SeekFrom::Start(0)).is_ok() && d.read_exact(&mut head).is_ok() {
                        return headers::of_gc_wii_disc(&head);
                    }
                }
                return headers::of_gc_wii(&self.head(0x8080));
            }
            match (self.system.as_deref(), self.member) {
                (Some("3ds"), None) => return headers::of_3ds(&FileSrc(self.path.clone())),
                (Some("3ds"), Some(i)) => return self.entries.as_ref().map(|e| headers::of_3ds(&*e[i])).unwrap_or_default(),
                (Some("xbox"), None) => return headers::of_xbox(&FileSrc(self.path.clone())),
                (Some("xbox"), Some(i)) => return self.entries.as_ref().map(|e| headers::of_xbox(&*e[i])).unwrap_or_default(),
                _ => {}
            }
            if let (Some(disc), Some(sid)) = (&self.disc, &self.system) {
                if disc.first_data().is_some() {
                    return headers::of_disc(sid, disc);
                }
            }
            if let (Some(rom), Some(sid)) = (&self.rom, &self.system) {
                return headers::of_rom(sid, &hashing::payload(rom, &self.rom_ext()));
            }
            Header::default()
        })
    }
}

enum Job {
    Ready(Hashes),
    WholeFile,
    Track(usize, u64, bool),
    Member(usize),
    #[cfg(feature = "gamecube-wii")]
    Nod,
}

impl File {
    /// Every hash worth working out, best first. Large files are only hashed when the database
    /// has something of that size.
    fn jobs(&self, db: &Database) -> Vec<Job> {
        let mut jobs = Vec::new();
        let sizes = db.sizes();
        if let Some(rom) = &self.rom {
            jobs.extend(hashing::of_rom(rom, &self.rom_ext()).into_iter().map(Job::Ready));
        } else if self.entries.is_none() && !readers::SHEET_EXTS.contains(&self.ext.as_str()) {
            #[cfg(feature = "gamecube-wii")]
            if self.ext != "iso" && self.ext != "gcm" {
                if let Some(d) = self.nod() {
                    if sizes.contains_key(&d.borrow().disc_size()) {
                        jobs.push(Job::Nod);
                    }
                }
            }
            if jobs.is_empty() && sizes.contains_key(&self.size) {
                jobs.push(Job::WholeFile);
            }
        }
        if let Some(disc) = &self.disc {
            for (i, trk) in disc.tracks.iter().enumerate() {
                if trk.kind == readers::TrackKind::Data {
                    jobs.extend(hashing::track_plans(trk, sizes).into_iter().map(|(gap, raw)| Job::Track(i, gap, raw)));
                }
            }
        }
        for (i, e) in self.entries.iter().flatten().enumerate() {
            // e.g. a ROM with an unfamiliar extension; or a disc image too big to keep in memory
            let usable = Some(i) != self.member || self.rom.is_none();
            if usable && e.crc.is_some() && (e.size <= CART_MAX || sizes.contains_key(&e.size))
                && db.by_crc(&e.crc.unwrap().to_be_bytes(), e.size).iter().any(|r| r.system != "arcade") {
                jobs.push(Job::Member(i));
            }
        }
        jobs
    }

    fn run(&self, job: Job) -> Option<Hashes> {
        match job {
            Job::Ready(h) => Some(h),
            Job::WholeFile => {
                let mut h = hashing::Hasher::default();
                FileSrc(self.path.clone()).chunks(0, self.size, &mut |b| h.update(b)).ok()?;
                Some(h.finish("whole file"))
            }
            Job::Track(i, gap, raw) => hashing::of_track(&self.disc.as_ref()?.tracks[i], gap, raw).ok(),
            Job::Member(i) => {
                let mut h = hashing::Hasher::default();
                self.entries.as_ref()?[i].stream(&mut |b| h.update(b)).ok()?;
                Some(h.finish("whole file"))
            }
            #[cfg(feature = "gamecube-wii")]
            Job::Nod => {
                use std::io::{Read, Seek};
                let mut d = self.nod()?.borrow_mut();
                let meta = d.meta();
                if let (Some(sha1), Some(md5), Some(crc)) = (meta.sha1, meta.md5, meta.crc32) {
                    return Some(Hashes { label: "whole disc (as recorded in the image)".into(), crc: crc.to_be_bytes(), sha1, md5, size: d.disc_size() });
                }
                // Read exactly the disc: past its end, nod reports an error rather than end of file.
                d.seek(std::io::SeekFrom::Start(0)).ok()?;
                let mut h = hashing::Hasher::default();
                let mut buf = vec![0u8; 1 << 20];
                let mut left = d.disc_size();
                while left > 0 {
                    let n = d.read(&mut buf[..left.min(1 << 20) as usize]).ok()?;
                    if n == 0 {
                        break;
                    }
                    h.update(&buf[..n]);
                    left -= n as u64;
                }
                Some(h.finish("whole disc"))
            }
        }
    }
}

/// Identify one file. Fails only if it cannot be read at all.
pub fn identify(path: &Path, db: &Database, ra: &RetroAchievements) -> std::io::Result<Game> {
    identify_as(path, db, ra, false, false)
}

/// How much [`identify_quick`] reads of the start and of the end of a cartridge. All headers that say
/// which game it is are in there.
pub const QUICK: (u64, u64) = (66 << 10, 1 << 10);

/// Without reading all of the file: by what its header, its name and its size say. That is never more
/// than "unsure", except for archives, which list their files' checksums. A header that names the game
/// is not in every format: see [`Game::is_by_contents`].
pub fn identify_quick(path: &Path, db: &Database, ra: &RetroAchievements) -> std::io::Result<Game> {
    identify_as(path, db, ra, true, true)
}

/// The same for a file (or a disc's files) of the right size and name, but of which only the start
/// and the end are there, and zeros between.
pub fn identify_part(path: &Path, db: &Database, ra: &RetroAchievements) -> std::io::Result<Game> {
    identify_as(path, db, ra, true, false)
}

fn identify_as(path: &Path, db: &Database, ra: &RetroAchievements, part: bool, quick: bool) -> std::io::Result<Game> {
    let mut f = File::open(path, quick)?;
    f.part = part;
    let mut game = by_contents(&mut f, db, ra);
    if let Some(g) = game.as_mut() {
        fill_gaps(g, db);
    }
    if f.ra.is_none() {
        f.ra = achievements(&f, ra);
    }
    let mut game = match game {
        Some(g) => g,
        None => {
            let mut g = by_clues(&f, db);
            fill_gaps(&mut g, db);
            match &f.ra {
                Some(e) if e.whole => g = listed_by_ra(&f, g),
                Some(e) if !g.matched_by.iter().any(|m| m.contains("RetroAchievements")) => {
                    // The titles differ ("999: Nine Hours ..." / "Nine Hours ..."), so it could not vote.
                    g.notes.push(format!("RetroAchievements lists its {} as {}", e.what, e.title));
                }
                _ => {}
            }
            g
        }
    };
    if let Some(e) = &f.ra {
        game.metadata.insert("retroachievements_id".into(), Value::from(e.id));
    }
    let adapter = match f.system.as_deref() {
        Some("segacd") => f.header().code.as_ref().and_then(|c| crate::multitap::of_code(c)),
        _ => f.rom.as_ref().and_then(|rom| crate::multitap::of_rom(rom, &f.rom_ext())),
    };
    if let Some(adapter) = adapter {
        game.metadata.insert("multitap".into(), adapter.into());
    }
    let mut notes = std::mem::take(&mut f.notes);
    notes.append(&mut game.notes);
    game.notes = notes;
    Ok(game)
}

// --------------------------------------------------------------------------
// strong evidence
// --------------------------------------------------------------------------
fn by_contents(f: &mut File, db: &Database, ra: &RetroAchievements) -> Option<Game> {
    if let Some(entries) = f.entries.as_ref().filter(|e| !e.is_empty()) {
        let recs = db.by_fingerprint(hashing::romset_fingerprint(entries.iter().filter_map(|e| e.crc)));
        if !recs.is_empty() {
            let bytes = entries.iter().map(|e| e.size).sum();
            let mut g = game_from(f, recs, FOUND, vec!["crc32 of every chip in the set".into()], None);
            g.matched_bytes = bytes;
            return Some(g);
        }
    }
    f.partial = None;
    f.sha1 = None;
    if f.part {
        return None;
    }
    for job in f.jobs(db) {
        let Some(h) = f.run(job) else { continue };
        f.sha1 = Some(hashing::hex(&h.sha1));
        if f.rom.is_some() && h.size >= MIN_HASHED && f.ra.is_none() {
            f.ra = ra.lookup(&h.md5, &h.label, h.size, true);
        }
        let (recs, how) = db.by_hash(&h);
        let (mut recs, mut how) = (recs, how.to_string());
        if how == "crc32" {
            let (nosize, sized): (Vec<Record>, Vec<Record>) = recs.into_iter().partition(|r| r.size.is_none());
            recs = sized;
            how = "crc32 and size".into();
            if !nosize.is_empty() && recs.is_empty() && f.partial.is_none() {
                f.partial = Some((h.clone(), nosize, "crc32".into()));
            }
        }
        if !recs.is_empty() && h.size < MIN_HASHED {
            f.partial = Some((h.clone(), recs, how.clone()));
            recs = Vec::new();
        }
        if !recs.is_empty() {
            let files: Vec<_> = recs.iter().map(|r| (r.name.clone(), r.rom_name.clone())).collect();
            let mut g = game_from(f, recs, FOUND, vec![format!("{how} of the {}", h.label)], None);
            let files = files.into_iter().filter(|r| r.0 == g.name).filter_map(|r| r.1).collect();
            find_original(&mut g, files, db);
            g.sha1 = Some(hashing::hex(&h.sha1));
            g.matched_bytes = h.size;
            let code = if f.system.is_some() { f.header().code.clone() } else { None };
            if let Some(code) = code {
                let owners = db.by_code(&code, g.system.id.as_deref().unwrap_or(""));
                note_code_conflict(&mut g, &code, &owners);
            }
            return Some(g);
        }
    }
    None
}

fn achievements(f: &File, ra: &RetroAchievements) -> Option<ra::Entry> {
    if let Some(rom) = f.rom.as_ref().filter(|_| !f.part) {
        let ours = hashing::of_rom(rom, &f.rom_ext()).into_iter().filter(|h| h.size >= MIN_HASHED).map(|h| (h.md5, h.label, h.size));
        for (md5, what, size) in ours.chain(ra::rom_hashes(rom)) {
            if let Some(hit) = ra.lookup(&md5, &what, size, true) {
                return Some(hit);
            }
        }
    }
    let read = |off: u64, n: usize| -> Vec<u8> {
        match &f.rom {
            Some(rom) => rom.get(off as usize..).map(|r| r[..n.min(r.len())].to_vec()).unwrap_or_default(),
            None => FileSrc(f.path.clone()).read_at(off, n),
        }
    };
    if f.rom.is_some() || f.entries.is_none() || f.disc.is_some() {
        let (md5, what, size) = ra::startup_hash(f.system.as_deref(), &read, f.disc.as_ref())?;
        return ra.lookup(&md5, &what, size, false);
    }
    None
}

/// RetroAchievements knows this exact file. Its list has only a title, so the region and the
/// rest come from the game that the header points to (`guess`).
fn listed_by_ra(f: &File, guess: Game) -> Game {
    let e = f.ra.as_ref().unwrap();
    let same = guess.name.as_ref().is_some_and(|n| {
        let k = names::key(n);
        std::iter::once(&e.title).chain(&e.other_titles).any(|t| names::key(t) == k)
    });
    let mut g = Game::new(&f.path_str);
    g.certainty = FOUND.into();
    g.id = Some(format!("{}/ra-{}", e.system, e.id));
    g.system = System::new(&e.system, FOUND);
    (g.name, g.title, g.region, g.tags, g.serial) = (Some(e.title.clone()), Some(e.title.clone()), guess.region.clone(), e.tags.clone(), guess.serial.clone());
    g.matched_by = vec![format!("md5 of the {}", e.what)];
    (g.sha1, g.matched_bytes, g.database) = (f.sha1.clone(), e.size, Some("RetroAchievements".into()));
    if same {
        g.metadata = guess.metadata.clone();
    }
    if same && e.tags.is_empty() {
        g.notes.push("RetroAchievements knows this exact file but libretro does not: possibly a translation or other modified version".into());
    } else if guess.id.is_some() && !same {
        g.based_on = guess.name.clone();
        g.notes.push(format!("its header says {}", guess.name.unwrap_or_default()));
    }
    g
}

fn note_code_conflict(g: &mut Game, code: &str, owners: &[Record]) {
    let mine = names::key(g.name.as_deref().unwrap_or(""));
    if !owners.is_empty() && !owners.iter().any(|r| names::key(r.name()) == mine) {
        g.notes.push(format!("the header's product code {code} is listed for another game: {}", names::title(owners[0].name())));
    }
}

// --------------------------------------------------------------------------
// weak evidence
// --------------------------------------------------------------------------
fn by_clues(f: &File, db: &Database) -> Game {
    let mut header = f.header().clone();
    let sid = f.system.as_deref();
    let mut place = "header";
    if sid == Some("3ds") && header.code.is_none() {
        let named = headers::of_3ds_name(&f.stem);
        (header.code, header.region, place) = (named.code, named.region, "file name");
    }
    let mut clues: Vec<(u32, String, Vec<Record>)> = Vec::new();
    if let Some(sid) = sid {
        // On a tie the first wins: the title, as a wrong product code goes unnoticed for longer.
        if let Some(t) = &header.title {
            clues.push((3, format!("title in the header ({t})"), db.by_title(t, sid)));
        }
        if let Some(c) = &header.code {
            clues.push((3, format!("product code in the {place} ({c})"), db.by_code(c, sid)));
        }
        let mut by_name: Vec<Record> = db.by_filename(&f.name).into_iter().filter(|r| r.system == sid).collect();
        if by_name.is_empty() {
            by_name = db.by_title(&names::of_file(&f.stem), sid);
        }
        clues.push((2, "file name".into(), by_name));
        if NO_CODE.contains(&sid) {
            if let Some(trk) = f.disc.as_ref().and_then(|d| d.first_data()) {
                let recs: Vec<Record> = hashing::track_sizes(trk).into_iter().flat_map(|(size, _)| db.by_size(size, sid)).collect();
                let distinct: std::collections::HashSet<_> = recs.iter().map(|r| r.name.clone()).collect();
                if distinct.len() == 1 {
                    clues.push((1, "size of the data track".into(), recs));
                }
            }
        }
    } else if f.entries.is_some() {
        if f.disc.is_none() {
            clues.push((1, "file name of the arcade set".into(), db.by_filename(&format!("{}.zip", f.stem)).into_iter().filter(|r| r.system == "arcade").collect()));
        }
    } else {
        let recs = db.by_filename(&f.name);
        let distinct: std::collections::HashSet<_> = recs.iter().map(|r| (r.system.clone(), r.name.clone())).collect();
        clues.push((1, "file name".into(), if distinct.len() == 1 { recs } else { Vec::new() }));
    }
    // A header that states its region speaks for the titles released there, if there are any:
    // an Xbox title ID is shared by every region's release, including differently named ones.
    let stated: Vec<String> = header.region.iter().flat_map(|r| r.split(", ").map(String::from)).collect();
    if !stated.is_empty() {
        for (_, _, recs) in clues.iter_mut().filter(|c| c.0 == 3) {
            let keys: Vec<String> = recs.iter().filter(|x| x.name.is_some() && names::compatible(&x.regions, &stated))
                .map(|x| names::key(x.name())).collect();
            if !keys.is_empty() {
                recs.retain(|x| x.name.is_some() && keys.contains(&names::key(x.name())));
            }
        }
    }
    if let Some((h, recs, how)) = &f.partial {
        clues.insert(0, (5, format!("{how} only, of {} bytes", h.size), recs.clone()));
    }
    if let Some(e) = &f.ra {
        let recs = std::iter::once(&e.title).chain(&e.other_titles).map(|t| db.by_title(t, sid.unwrap_or(""))).find(|r| !r.is_empty()).unwrap_or_default();
        clues.insert(0, (4, format!("md5 of the {} (RetroAchievements: {})", e.what, e.title), recs));
    }

    // title key -> (weight, descriptions, records), in order of first appearance
    let mut votes: Vec<(String, u32, Vec<String>, Vec<Record>)> = Vec::new();
    for (weight, what, recs) in &clues {
        let mut keys: Vec<String> = Vec::new();
        for r in recs.iter().filter(|r| r.name.is_some()) {
            let k = names::key(r.name());
            if !keys.contains(&k) {
                keys.push(k);
            }
        }
        for k in keys {
            let pos = votes.iter().position(|v| v.0 == k).unwrap_or_else(|| {
                votes.push((k.clone(), 0, Vec::new(), Vec::new()));
                votes.len() - 1
            });
            let v = &mut votes[pos];
            v.1 += weight;
            v.2.push(what.clone());
            v.3.extend(recs.iter().filter(|r| r.name.is_some() && names::key(r.name()) == k).cloned());
        }
    }
    let want: Vec<String> = match &header.region {
        Some(r) => r.split(", ").map(String::from).collect(),
        None => names::regions(&f.name),
    };
    let (extra_sha1, extra_bytes) = match &f.partial {
        Some((h, _, _)) => (Some(hashing::hex(&h.sha1)), h.size),
        None => (f.sha1.clone(), 0),
    };
    let mut g;
    if !votes.is_empty() {
        let rank = ranking(f, &want);
        let order: Vec<&String> = clues.iter().map(|c| &c.1).collect();
        // on a tie, a title released in the region the header states
        let score = |v: &(String, u32, Vec<String>, Vec<Record>)| {
            let here = !stated.is_empty() && v.3.iter().any(|r| names::compatible(&r.regions, &stated));
            (v.1, here, -(order.iter().position(|o| **o == v.2[0]).unwrap_or(0) as i64), v.3.iter().map(&rank).max())
        };
        let mut best = 0;
        for i in 1..votes.len() {
            if score(&votes[i]) > score(&votes[best]) {
                best = i;
            }
        }
        let (_, _, reasons, recs) = votes.swap_remove(best);
        g = game_from(f, recs, UNSURE, reasons, Some(want.clone()));
        g.sha1 = extra_sha1;
        g.matched_bytes = extra_bytes;
        if let (Some(code), Some(sid)) = (&header.code, sid) {
            note_code_conflict(&mut g, code, &db.by_code(code, sid));
        }
    } else if let Some(e) = &f.ra {
        g = Game::new(&f.path_str);
        g.certainty = UNSURE.into();
        g.id = Some(format!("{}/ra-{}", e.system, e.id));
        g.system = system_of(f);
        (g.name, g.title, g.region, g.tags, g.serial) = (Some(e.title.clone()), Some(e.title.clone()), header.region.clone(), e.tags.clone(), header.code.clone());
        g.matched_by = vec![clues[0].1.clone()];
        g.sha1 = f.sha1.clone();
        g.database = Some("RetroAchievements".into());
    } else if header.title.is_some() || f.partial.is_some() {
        g = Game::new(&f.path_str);
        g.certainty = UNSURE.into();
        (g.region, g.serial, g.sha1, g.matched_bytes) = (header.region.clone(), header.code.clone(), extra_sha1, extra_bytes);
        let name = header.title.clone().unwrap_or_else(|| names::title(&f.stem));
        (g.name, g.title) = (Some(name.clone()), Some(name));
        if let Some(t) = &header.title {
            g.matched_by = vec![format!("title in the header ({t})")];
        }
        g.notes.push("the database has no game with this title".into());
        g.system = system_of(f);
    } else {
        let mut g = Game::new(&f.path_str);
        g.system = system_of(f);
        g.sha1 = f.sha1.clone();
        return g;
    }
    if f.partial.is_some() && !g.matched_by.contains(&clues[0].1) {
        g.matched_by.insert(0, clues[0].1.clone());
    }
    if let Some((_, recs, _)) = &f.partial {
        // an entry that lists a CRC32 and facts about the game, but not its name
        if g.metadata.is_empty() {
            g.metadata = metadata(&recs[0]);
        }
        if g.database.is_none() {
            g.database = Some(recs[0].database.clone());
        }
    } else if f.system.as_deref() == Some("xbox") && f.size < 7_825_162_240 {
        g.notes.push("this is the game partition alone (as in an .xiso); the database has hashes of whole discs only".into());
    } else if f.system.is_some() {
        g.notes.push("the contents match no known dump: possibly a hack, translation, bad dump or unlisted version".into());
    }
    g
}

// --------------------------------------------------------------------------
// results
// --------------------------------------------------------------------------
fn system_of(f: &File) -> System {
    match &f.system {
        None => System::default(),
        Some(s) => System::new(s, if f.strength == systems::STRONG { FOUND } else { UNSURE }),
    }
}

fn metadata(rec: &Record) -> Map<String, Value> {
    rec.meta.iter().filter(|(k, _)| !["region", "set_fp1", "set_fpm1", "rom_name"].contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect()
}

fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64() != Some(0.0),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Object(o)) => !o.is_empty(),
    }
}

/// Hacks are listed by their own name, but some with the file name of the game that they are made from:
/// "Super Mario Land 2 DX [Hack by toruzz]", "Super Mario Land 2 - 6 Golden Coins (USA, Europe).gb"
fn find_original(g: &mut Game, files: Vec<String>, db: &Database) {
    let Some(sid) = g.system.id.clone().filter(|_| g.tags.iter().any(|t| t == "Hack" || t.starts_with("Hack "))) else { return };
    let mine = names::key(g.name.as_deref().unwrap_or(""));
    for file in files {
        let stem = file.rsplit_once('.').map_or(file.as_str(), |f| f.0);
        let key = names::key(stem);
        // It may just as well be the hack's own file name.
        let games: Vec<Record> = db.by_title(stem, &sid).into_iter().filter(|r| key != mine && r.name.is_some() && names::key(r.name()) == key).collect();
        if let Some(original) = games.iter().find(|r| r.name() == stem).or(games.first()) {
            g.based_on = Some(original.name().to_string());
            if g.region.is_none() {
                g.region = Some(names::regions(stem).join(", ")).filter(|r| !r.is_empty());
            }
            return;
        }
    }
}

/// Entries are uneven: take what is the same for every release of a game from its other
/// releases, if they agree. Not dates, which differ between regions.
fn fill_gaps(g: &mut Game, db: &Database) {
    let (Some(_), Some(_), Some(name)) = (&g.id, &g.database, &g.name) else { return };
    let k = names::key(name);
    let others: Vec<Record> = db.by_title(name, g.system.id.as_deref().unwrap_or("")).into_iter().filter(|r| names::key(r.name()) == k).collect();
    for what in ["developer", "publisher", "franchise", "genre"] {
        let mut values: Vec<(String, Value)> = Vec::new();
        for r in others.iter().filter(|r| truthy(r.meta.get(what))) {
            let v = &r.meta[what];
            let vk = names::key(&match v { Value::String(s) => s.clone(), other => other.to_string() });
            match values.iter_mut().find(|(k, _)| *k == vk) {
                Some(slot) => slot.1 = v.clone(),
                None => values.push((vk, v.clone())),
            }
        }
        if !truthy(g.metadata.get(what)) && values.len() == 1 {
            g.metadata.insert(what.into(), values.remove(0).1);
        }
    }
}

type Rank = (bool, bool, bool, bool, bool, usize, i64);

/// How well an entry fits a file, among entries the evidence fits equally.
fn ranking<'a>(f: &'a File, want: &'a [String]) -> impl Fn(&Record) -> Rank + 'a {
    move |r: &Record| {
        let mut a = r.regions.clone();
        let mut b = want.to_vec();
        a.sort();
        a.dedup();
        b.sort();
        b.dedup();
        (
            Some(&r.system) == f.system.as_ref(),
            names::compatible(&r.regions, want),
            r.name.as_deref() == Some(f.stem.as_str()),
            !names::is_variant(r.name()),
            !want.is_empty() && a == b,
            r.meta.len(),
            -(names::tags(r.name()).len() as i64),
        )
    }
}

fn game_from(f: &File, recs: Vec<Record>, certainty: &str, matched_by: Vec<String>, want: Option<Vec<String>>) -> Game {
    let want = want.unwrap_or_else(|| names::regions(&f.name));
    let mut unique: Vec<Record> = Vec::new();
    for r in recs.into_iter().filter(|r| r.name.is_some() || certainty == UNSURE) {
        if !unique.iter().any(|u| u.id == r.id) {
            unique.push(r);
        }
    }
    let rank = ranking(f, &want);
    unique.sort_by_key(|r| std::cmp::Reverse(rank(r)));
    let rec = &unique[0];
    let mut region = if rec.regions.is_empty() {
        names::regions(&format!("({})", rec.meta.get("region").and_then(|v| v.as_str()).unwrap_or("")))
    } else {
        rec.regions.clone()
    };
    let mut g = Game::new(&f.path_str);
    g.certainty = certainty.into();
    g.id = Some(format!("{}/{}", rec.system, names::slug(rec.name())));
    g.name = rec.name.clone();
    g.title = Some(names::title(rec.name()));
    g.serial = rec.serial.clone();
    g.matched_by = matched_by;
    g.database = Some(rec.database.clone());
    g.metadata = metadata(rec);
    if certainty == FOUND {
        g.system = System::new(&rec.system, FOUND);
        if f.strength == systems::STRONG && f.system.as_ref() != Some(&rec.system) {
            g.notes.push(format!("the header looks like {}", systems::name_of(f.system.as_deref().unwrap_or(""))));
        }
    } else {
        g.system = system_of(f);
        if f.system.is_none() {
            g.system = System::new(&rec.system, UNSURE);
        }
        if !names::compatible(&region, &want) {
            // right game, but this release is not listed
            g.notes.push(format!("closest entry is {}, but this one is for {}", rec.name(), want.join(", ")));
            (g.id, g.serial) = (None, None);
            g.name = g.title.clone();
            region = want.clone();
        }
    }
    // Differently written names of one release (DATs vary) are not worth listing.
    let me = (names::key(rec.name()), rec.regions.clone());
    let mut also: Vec<((String, Vec<String>), String)> = Vec::new();
    for r in unique.iter().rev() {
        let k = (names::key(r.name()), r.regions.clone());
        if k == me {
            continue;
        }
        match also.iter_mut().find(|(x, _)| *x == k) {
            Some(slot) => slot.1 = r.name().to_string(),
            None => also.push((k, r.name().to_string())),
        }
    }
    g.also_matches = also.into_iter().map(|(_, n)| n).take(5).collect();
    g.region = (!region.is_empty()).then(|| region.join(", "));
    g.tags = names::tags(g.name.as_deref().unwrap_or("")).into_iter().filter(|t| names::regions(&format!("({t})")).is_empty()).collect();
    g
}
