//! Uniform read access to ROM files, archive members and optical-disc tracks.
//!
//! Discs: .cue (multi-FILE ok), .gdi, bare .iso/.bin/.img (2048 or raw 2352 bytes per sector)
//! and .chd (CD, GD-ROM or DVD). Archives: .zip and .7z. Everything is read in-process.
use regex::Regex;
use std::cell::RefCell;
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, LazyLock};

pub const SYNC: [u8; 12] = [0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0];
const CHUNK: usize = 1 << 20;
/// Files that are never ROMs or disc images (saves, screenshots, docs, ...).
pub const SKIP_EXTS: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "bmp", "webp", "ico", "svg", "txt", "html", "htm", "pdf", "log", "csv", "json", "xml",
    "state", "srm", "sav", "sta", "bp", "rtc", "nv", "eep", "fla", "wav", "mp3", "ogg", "flac", "mid", "ips", "ups",
    "bps", "ppf", "xdelta", "cht", "cfg", "ini", "py", "sh", "lua", "c", "h", "asm", "inc", "s", "bat",
    "cdl", "nl", "mpk", // emulator code logs, name lists, controller paks
    "dll", "exe", "m3u", "lpl", "db", "nfo", "url", "ds_store",
    "sub", "toc", // CloneCD subchannel data, cdrdao tables of contents
];
pub const DISC_EXTS: &[&str] = &["cue", "ccd", "iso", "img", "bin", "mdf", "chd", "gcm", "gdi"];
/// Files that describe a disc rather than hold it whole.
pub const SHEET_EXTS: &[&str] = &["cue", "ccd", "gdi", "chd"];

/// Lower-case extension without the dot ("" if none), as Python's os.path.splitext sees it.
pub fn ext_of(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let trimmed = base.trim_start_matches('.');
    match trimmed.rfind('.') {
        Some(i) => trimmed[i + 1..].to_lowercase(),
        None => String::new(),
    }
}

/// Feed `n` bytes from `r` to `f` in pieces; stops early at the end of the data.
fn drain(r: &mut dyn Read, mut n: u64, f: &mut dyn FnMut(&[u8])) -> std::io::Result<()> {
    let mut buf = vec![0u8; CHUNK];
    while n > 0 {
        let want = (n as usize).min(CHUNK);
        let got = r.read(&mut buf[..want])?;
        if got == 0 {
            break;
        }
        f(&buf[..got]);
        n -= got as u64;
    }
    Ok(())
}

fn read_up_to(r: &mut dyn Read, n: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let _ = r.take(n as u64).read_to_end(&mut out);
    out
}

/// Something bytes can be read from at an offset: a file, a CHD, an archive member.
pub trait Source {
    /// Up to `n` bytes from `off`; fewer at the end of the data or on a read error.
    fn read_at(&self, off: u64, n: usize) -> Vec<u8>;
    /// The bytes [off, off+n), piecewise.
    fn chunks(&self, off: u64, n: u64, f: &mut dyn FnMut(&[u8])) -> std::io::Result<()>;
}

pub struct FileSrc(pub PathBuf);

impl Source for FileSrc {
    fn read_at(&self, off: u64, n: usize) -> Vec<u8> {
        let Ok(mut f) = File::open(&self.0) else { return Vec::new() };
        if f.seek(SeekFrom::Start(off)).is_err() {
            return Vec::new();
        }
        read_up_to(&mut f, n)
    }

    fn chunks(&self, off: u64, n: u64, f: &mut dyn FnMut(&[u8])) -> std::io::Result<()> {
        let mut file = File::open(&self.0)?;
        file.seek(SeekFrom::Start(off))?;
        drain(&mut file, n, f)
    }
}

/// Where the bytes of a file are: on the disk, or somewhere they are only read from when needed,
/// such as on a server, with how many there are.
#[derive(Clone)]
pub enum Place {
    File(PathBuf),
    Far(Arc<dyn Source + Send + Sync>, u64),
}

impl Place {
    pub fn size(&self) -> u64 {
        match self {
            Place::File(p) => std::fs::metadata(p).map(|m| m.len()).unwrap_or(0),
            Place::Far(_, size) => *size,
        }
    }

    pub fn source(&self) -> Rc<dyn Source> {
        Rc::new(self.clone())
    }

    pub fn reader(&self) -> std::io::Result<Reader> {
        let file = match self {
            Place::File(p) => Some(File::open(p)?),
            Place::Far(..) => None,
        };
        Ok(Reader { place: self.clone(), file, at: 0 })
    }
}

impl Source for Place {
    fn read_at(&self, off: u64, n: usize) -> Vec<u8> {
        match self {
            Place::File(p) => FileSrc(p.clone()).read_at(off, n),
            Place::Far(s, size) => s.read_at(off, n.min(size.saturating_sub(off) as usize)),
        }
    }

    fn chunks(&self, off: u64, n: u64, f: &mut dyn FnMut(&[u8])) -> std::io::Result<()> {
        match self {
            Place::File(p) => FileSrc(p.clone()).chunks(off, n, f),
            Place::Far(s, size) => s.chunks(off, n.min(size.saturating_sub(off)), f),
        }
    }
}

/// A [`Place`] read like a file.
pub struct Reader {
    place: Place,
    file: Option<File>,
    at: u64,
}

impl Clone for Reader {
    fn clone(&self) -> Reader {
        let mut r = self.place.reader().unwrap_or(Reader { place: self.place.clone(), file: None, at: 0 });
        let _ = r.seek(SeekFrom::Start(self.at));
        r
    }
}

impl Read for Reader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if let Some(f) = &mut self.file {
            let n = f.read(buf)?;
            self.at += n as u64;
            return Ok(n);
        }
        let want = (buf.len() as u64).min(self.place.size().saturating_sub(self.at)) as usize;
        let got = self.place.read_at(self.at, want);
        if got.is_empty() && want > 0 {
            return Err(std::io::Error::other("it could not be read"));
        }
        buf[..got.len()].copy_from_slice(&got);
        self.at += got.len() as u64;
        Ok(got.len())
    }
}

impl Seek for Reader {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        self.at = match (&mut self.file, to) {
            (Some(f), to) => f.seek(to)?,
            (None, SeekFrom::Start(n)) => n,
            (None, SeekFrom::Current(n)) => self.at.checked_add_signed(n).ok_or(std::io::ErrorKind::InvalidInput)?,
            (None, SeekFrom::End(n)) => self.place.size().checked_add_signed(n).ok_or(std::io::ErrorKind::InvalidInput)?,
        };
        Ok(self.at)
    }
}

// --------------------------------------------------------------------------
// archives
// --------------------------------------------------------------------------
enum Kind {
    Zip(usize),
    SevenZ(usize),
}

/// A file inside a .zip or .7z.
pub struct Entry {
    pub name: String,
    pub size: u64,
    pub crc: Option<u32>,
    place: Place,
    kind: Kind,
    /// The longest start of the member read so far (solid 7z blocks are slow to seek in).
    prefix: RefCell<Vec<u8>>,
}

const PREFIX_CACHE: usize = 32 << 20;

impl Entry {
    fn with_reader(&self, f: &mut dyn FnMut(&mut dyn Read) -> std::io::Result<()>) -> std::io::Result<()> {
        match self.kind {
            Kind::Zip(i) => {
                let mut z = zip::ZipArchive::new(BufReader::new(self.place.reader()?)).map_err(std::io::Error::other)?;
                let mut m = z.by_index(i).map_err(std::io::Error::other)?;
                f(&mut m)
            }
            Kind::SevenZ(i) => {
                let mut z = sevenz_rust2::ArchiveReader::new(BufReader::new(self.place.reader()?), sevenz_rust2::Password::empty())
                    .map_err(std::io::Error::other)?;
                let mut index = 0usize;
                let mut result = Ok(());
                z.for_each_entries(|e, r| {
                    if e.is_directory() || !e.has_stream() {
                        return Ok(true);
                    }
                    index += 1;
                    if index - 1 != i {
                        return Ok(true);
                    }
                    result = f(r);
                    Ok(false)
                }).map_err(std::io::Error::other)?;
                result
            }
        }
    }

    /// The first `n` bytes.
    pub fn read(&self, n: usize) -> Vec<u8> {
        let n = n.min(self.size as usize);
        {
            let p = self.prefix.borrow();
            if p.len() >= n {
                return p[..n].to_vec();
            }
        }
        let mut out = Vec::new();
        let _ = self.with_reader(&mut |r| {
            out = read_up_to(r, n);
            Ok(())
        });
        if out.len() <= PREFIX_CACHE {
            *self.prefix.borrow_mut() = out.clone();
        }
        out
    }

    /// The whole member, piecewise.
    pub fn stream(&self, f: &mut dyn FnMut(&[u8])) -> std::io::Result<()> {
        self.chunks(0, self.size, f)
    }
}

impl Source for Entry {
    fn read_at(&self, off: u64, n: usize) -> Vec<u8> {
        let end = (off as usize).saturating_add(n);
        if end <= PREFIX_CACHE {
            let b = self.read(end);
            return b.get(off as usize..).map(<[u8]>::to_vec).unwrap_or_default();
        }
        let mut out = Vec::new();
        let _ = self.chunks(off, n as u64, &mut |b| out.extend_from_slice(b));
        out
    }

    fn chunks(&self, off: u64, n: u64, f: &mut dyn FnMut(&[u8])) -> std::io::Result<()> {
        self.with_reader(&mut |r| {
            std::io::copy(&mut r.take(off), &mut std::io::sink())?;
            drain(r, n, f)
        })
    }
}

/// Read the first `n` bytes of every member into its cache. In a solid .7z, reading a member
/// means decompressing all that come before it; this does it once for all of them.
pub fn prefetch(entries: &[Rc<Entry>], n: usize) {
    let Some(first) = entries.iter().find(|e| matches!(e.kind, Kind::SevenZ(_))) else { return };
    let Ok(file) = first.place.reader() else { return };
    let Ok(mut z) = sevenz_rust2::ArchiveReader::new(BufReader::new(file), sevenz_rust2::Password::empty()) else { return };
    let mut index = 0usize;
    let _ = z.for_each_entries(|e, r| {
        if e.is_directory() || !e.has_stream() {
            return Ok(true);
        }
        let i = index;
        index += 1;
        if let Some(entry) = entries.iter().find(|x| matches!(x.kind, Kind::SevenZ(k) if k == i)) {
            let want = n.min(entry.size as usize);
            if entry.prefix.borrow().len() < want {
                *entry.prefix.borrow_mut() = read_up_to(r, want);
            }
        }
        std::io::copy(r, &mut std::io::sink())?; // the decoder must pass the rest of it anyway
        Ok(true)
    });
}

/// Reads these members from start to end, in one go: from a solid .7z each on its own would mean decompressing all that
/// come before it again. `f`: which of them, and its next bytes. An error of its own ends it.
pub fn stream_all(entries: &[Rc<Entry>], f: &mut dyn FnMut(usize, &[u8]) -> std::io::Result<()>) -> std::io::Result<()> {
    let mut left: Vec<usize> = Vec::new();
    for (i, entry) in entries.iter().enumerate() {
        if matches!(entry.kind, Kind::SevenZ(_)) {
            left.push(i);
            continue;
        }
        entry.with_reader(&mut |r| pass_on(r, &mut |b| f(i, b)))?;
    }
    let Some(first) = left.first() else { return Ok(()) };
    let mut z = sevenz_rust2::ArchiveReader::new(BufReader::new(entries[*first].place.reader()?), sevenz_rust2::Password::empty()).map_err(std::io::Error::other)?;
    let (mut index, mut result) = (0usize, Ok(()));
    z.for_each_entries(|e, r| {
        if e.is_directory() || !e.has_stream() {
            return Ok(true);
        }
        index += 1;
        match left.iter().position(|i| matches!(entries[*i].kind, Kind::SevenZ(k) if k == index - 1)) {
            Some(at) => {
                let i = left.remove(at);
                result = pass_on(r, &mut |b| f(i, b));
            }
            None => { std::io::copy(r, &mut std::io::sink())?; }
        }
        Ok(result.is_ok() && !left.is_empty())
    }).map_err(std::io::Error::other)?;
    result?;
    if left.is_empty() { Ok(()) } else { Err(std::io::ErrorKind::UnexpectedEof.into()) }
}

fn pass_on(r: &mut dyn Read, f: &mut dyn FnMut(&[u8]) -> std::io::Result<()>) -> std::io::Result<()> {
    let mut buf = vec![0u8; 1 << 20];
    loop {
        match r.read(&mut buf) {
            Ok(0) => return Ok(()),
            Ok(n) => f(&buf[..n])?,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
}

/// Members of a .zip/.7z (directories left out); None if it is not an archive that opens.
pub fn archive_entries(path: &Path) -> Option<Vec<Rc<Entry>>> {
    archive_entries_from(path, &Place::File(path.to_path_buf()))
}

/// The same for one that is somewhere else; `path` is only its name.
pub fn archive_entries_from(path: &Path, place: &Place) -> Option<Vec<Rc<Entry>>> {
    let ext = ext_of(&path.to_string_lossy());
    let entry = |name: String, size, crc, kind| Rc::new(Entry { name, size, crc, place: place.clone(), kind, prefix: RefCell::new(Vec::new()) });
    match ext.as_str() {
        "zip" => {
            let mut z = zip::ZipArchive::new(BufReader::new(place.reader().ok()?)).ok()?;
            let mut out = Vec::new();
            for i in 0..z.len() {
                let Ok(m) = z.by_index_raw(i) else { continue };
                if m.is_dir() {
                    continue;
                }
                out.push(entry(m.name().map(|n| n.into_owned()).unwrap_or_else(|_| String::from_utf8_lossy(m.name_raw()).into_owned()), m.size(), Some(m.crc32()), Kind::Zip(i)));
            }
            Some(out)
        }
        "7z" => {
            let a = sevenz_rust2::ArchiveReader::new(BufReader::new(place.reader().ok()?), sevenz_rust2::Password::empty()).ok()?.archive().clone();
            let mut out = Vec::new();
            for e in a.files.iter().filter(|e| !e.is_directory() && e.has_stream()) {
                let crc = e.has_crc.then_some(e.crc as u32);
                out.push(entry(e.name().to_string(), e.size(), crc, Kind::SevenZ(out.len())));
            }
            Some(out)
        }
        _ => None,
    }
}

// --------------------------------------------------------------------------
// optical discs: sectors
// --------------------------------------------------------------------------
/// Raw sector(s) of `stride` bytes -> 2048-byte user data each.
pub fn cook(raw: &[u8], stride: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw.len() / stride.max(1) * 2048);
    for sec in raw.chunks_exact(stride) {
        if (stride == 2352 || stride == 2448) && sec[..12] == SYNC {
            let off = if sec[15] == 2 { 24 } else { 16 }; // MODE2 form 1 has an 8-byte subheader
            out.extend_from_slice(&sec[off..off + 2048]);
        } else if stride == 2336 {
            out.extend_from_slice(&sec[8..8 + 2048]);
        } else {
            out.extend_from_slice(&sec[..2048.min(sec.len())]);
        }
    }
    out
}

struct Tables {
    f: [u8; 256],
    b: [u8; 256],
    edc: [u32; 256],
}

static TABLES: LazyLock<Tables> = LazyLock::new(|| {
    let mut t = Tables { f: [0; 256], b: [0; 256], edc: [0; 256] };
    for i in 0..256u32 {
        let j = (i << 1) ^ if i & 0x80 != 0 { 0x11D } else { 0 };
        t.f[i as usize] = j as u8;
        t.b[(i ^ j) as usize & 0xFF] = i as u8;
        let mut e = i;
        for _ in 0..8 {
            e = (e >> 1) ^ if e & 1 != 0 { 0xD801_8001 } else { 0 };
        }
        t.edc[i as usize] = e;
    }
    t
});

fn ecc_block(sector: &mut [u8], majors: usize, minors: usize, mult: usize, inc: usize, dest: usize) {
    let t = &*TABLES;
    let size = majors * minors;
    for major in 0..majors {
        let mut index = (major >> 1) * mult + (major & 1);
        let (mut a, mut b) = (0u8, 0u8);
        for _ in 0..minors {
            let v = sector[12 + index];
            index = (index + inc) % size;
            a = t.f[(a ^ v) as usize];
            b ^= v;
        }
        a = t.b[(t.f[a as usize] ^ b) as usize];
        sector[dest + major] = a;
        sector[dest + major + majors] = a ^ b;
    }
}

/// Inverse of cook() for MODE1: 2048-byte sectors -> raw 2352-byte sectors (sync, header, EDC,
/// ECC), the form Redump hashes. `lba` is the first sector's address.
pub fn encode_mode1(data: &[u8], lba: i64) -> Vec<u8> {
    let t = &*TABLES;
    let n = data.len() / 2048;
    let mut out = vec![0u8; n * 2352];
    let bcd = |v: i64| (((v / 10) << 4) | (v % 10)) as u8;
    for (i, sector) in out.chunks_exact_mut(2352).enumerate() {
        let (s, f) = ((lba + 150 + i as i64) / 75, (lba + 150 + i as i64) % 75);
        sector[..12].copy_from_slice(&SYNC);
        sector[12..16].copy_from_slice(&[bcd(s / 60), bcd(s % 60), bcd(f), 1]);
        sector[16..2064].copy_from_slice(&data[i * 2048..(i + 1) * 2048]);
        let edc = sector[..2064].iter().fold(0u32, |e, &c| (e >> 8) ^ t.edc[((e ^ c as u32) & 0xFF) as usize]);
        sector[2064..2068].copy_from_slice(&edc.to_le_bytes());
        ecc_block(sector, 86, 24, 2, 86, 0x81C);
        ecc_block(sector, 52, 43, 86, 88, 0x8C8);
    }
    out
}

// --------------------------------------------------------------------------
// optical discs: tracks
// --------------------------------------------------------------------------
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum TrackKind {
    Data,
    Audio,
}

/// `start` is the byte offset of logical sector 0 (INDEX 01). The rest describes the track as
/// dumped, for hashing: `frames` stored from byte `file_start` (INDEX 00 if it is in the file),
/// preceded by `pregap` frames that are not stored; `lba` is the disc address of the first
/// frame, stored or not (None = unknown).
pub struct Track {
    pub kind: TrackKind,
    pub src: Rc<dyn Source>,
    pub start: u64,
    pub stride: u64,
    pub frames: Option<u64>,
    pub file_start: u64,
    pub pregap: u64,
    pub lba: Option<i64>,
    pub mode: String,
    /// Its samples have their high bytes first, if it is sound.
    pub big_endian: bool,
}

impl Track {
    /// Cooked (2048-byte) logical sectors; empty if unreadable.
    pub fn sectors(&self, lsn: u64, count: u64) -> Vec<u8> {
        cook(&self.src.read_at(self.start + lsn * self.stride, (count * self.stride) as usize), self.stride as usize)
    }
}

pub struct Disc {
    pub tracks: Vec<Track>,
    /// Data track holding the game, when it is not the first (GD-ROM).
    pub main: Option<usize>,
}

impl Disc {
    pub fn first_data(&self) -> Option<&Track> {
        match self.main {
            Some(i) => self.tracks.get(i),
            None => self.tracks.iter().find(|t| t.kind == TrackKind::Data),
        }
    }
}

/// Cue FILE names are often wrongly cased or use backslashes.
pub fn resolve_ci(base: &Path, name: &str) -> PathBuf {
    let name = name.replace('\\', "/");
    let p = base.join(&name);
    if p.exists() {
        return p;
    }
    if let (Some(dir), Some(want)) = (p.parent(), p.file_name()) {
        let want = want.to_string_lossy().to_lowercase();
        if let Ok(rd) = std::fs::read_dir(if dir.as_os_str().is_empty() { Path::new(".") } else { dir }) {
            for e in rd.flatten() {
                if e.file_name().to_string_lossy().to_lowercase() == want {
                    return dir.join(e.file_name());
                }
            }
        }
    }
    p
}

/// The cue sheet of a .cue or CloneCD .ccd file, with FILE lines that can be followed. A .ccd's
/// layout is rewritten as a cue sheet for its .img. A cue sheet naming one file that is not there
/// (often renamed with the sheet) is pointed at the .bin or .img named like the sheet.
pub fn sheet(path: &Path) -> Option<String> {
    let mut f = File::open(path).ok()?;
    let text = String::from_utf8_lossy(&read_up_to(&mut f, 1 << 20)).into_owned();
    let base = path.parent().unwrap_or(Path::new(""));
    let stem = path.file_stem()?.to_string_lossy().into_owned();
    let image = |exts: &[&str]| exts.iter().map(|e| resolve_ci(base, &format!("{stem}.{e}"))).find(|p| p.exists());
    if ext_of(&path.to_string_lossy()) == "ccd" {
        let img = image(&["img"])?;
        return Some(ccd_to_cue(&text, &img.file_name()?.to_string_lossy()));
    }
    let files: Vec<_> = text.lines().filter_map(|l| CUE_FILE.captures(l)).collect();
    if let [m] = files.as_slice() {
        let named = m.get(1).or(m.get(2)).unwrap().as_str();
        if !resolve_ci(base, named).exists() {
            if let Some(img) = image(&["bin", "img", "iso"]) {
                let line = m.get(0).unwrap().as_str();
                let fixed = format!("FILE \"{}\" {}", img.file_name()?.to_string_lossy(), &m[3]);
                return Some(text.replacen(line, &fixed, 1));
            }
        }
    }
    Some(text)
}

/// CloneCD's [TRACK n] sections (MODE=0 audio, 1, 2; INDEX n=lba) as a cue sheet for `img`.
fn ccd_to_cue(ccd: &str, img: &str) -> String {
    let mut out = format!("FILE \"{img}\" BINARY\n");
    for section in ccd.split('[').skip(1) {
        let Some((head, body)) = section.split_once(']') else { continue };
        let Some(n) = head.trim().strip_prefix("TRACK ").and_then(|n| n.trim().parse::<u32>().ok()) else { continue };
        let field = |k: &str| body.lines().find_map(|l| {
            let (a, b) = l.split_once('=')?;
            (a.trim().eq_ignore_ascii_case(k)).then(|| b.trim().to_string())
        });
        let mode = match field("MODE").as_deref() {
            Some("0") => "AUDIO",
            Some("1") => "MODE1/2352",
            _ => "MODE2/2352",
        };
        out += &format!("  TRACK {n:02} {mode}\n");
        for i in 0..100 {
            if let Some(lba) = field(&format!("INDEX {i}")).and_then(|v| v.parse::<u64>().ok()) {
                out += &format!("    INDEX {i:02} {:02}:{:02}:{:02}\n", lba / 4500, lba / 75 % 60, lba % 75);
            }
        }
    }
    out
}

/// One track of a cue sheet, with the byte positions worked out.
pub struct CueTrack<T> {
    pub kind: TrackKind,
    pub file: Option<T>,
    pub ftype: String,
    pub mode: String,
    pub stride: u64,
    pub start: u64,
    pub file_start: Option<u64>,
    pub end: Option<u64>,
    pub pregap: u64,
    pub postgap: u64,
}

static CUE_FILE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)^\s*FILE\s+(?:"([^"]+)"|(\S+))\s*(\S*)"#).unwrap());
static CUE_TRACK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^\s*TRACK\s+\d+\s+(\S+)").unwrap());
static CUE_GAP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^\s*(PREGAP|POSTGAP)\s+(\d+):(\d+):(\d+)").unwrap());
static CUE_INDEX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^\s*INDEX\s+(\d+)\s+(\d+):(\d+):(\d+)").unwrap());

fn msf(c: &regex::Captures, at: usize) -> u64 {
    let n = |i: usize| c[i].parse::<u64>().unwrap_or(0);
    (n(at) * 60 + n(at + 1)) * 75 + n(at + 2)
}

/// Tracks of a cue sheet. Byte offsets accumulate with the stride of what precedes them, as one
/// file may mix 2048-byte data and 2352-byte audio sectors.
pub fn cue_tracks<T: Clone + PartialEq>(text: &str, resolve: &dyn Fn(&str) -> Option<T>) -> Vec<CueTrack<T>> {
    let mut tracks: Vec<CueTrack<T>> = Vec::new();
    let (mut file, mut ftype): (Option<T>, String) = (None, String::new());
    let (mut frame, mut byte, mut stride): (u64, u64, Option<u64>) = (0, 0, None);
    for line in text.lines() {
        if let Some(m) = CUE_FILE.captures(line) {
            file = resolve(m.get(1).or(m.get(2)).unwrap().as_str());
            ftype = m[3].to_uppercase();
            (frame, byte, stride) = (0, 0, None);
            continue;
        }
        if let Some(m) = CUE_TRACK.captures(line) {
            let mode = m[1].to_uppercase();
            let st = if mode.contains("2352") || mode == "AUDIO" { 2352 } else if mode.contains("2336") { 2336 } else { 2048 };
            tracks.push(CueTrack {
                kind: if mode == "AUDIO" { TrackKind::Audio } else { TrackKind::Data },
                file: file.clone(), ftype: ftype.clone(), mode, stride: st,
                start: 0, file_start: None, end: None, pregap: 0, postgap: 0,
            });
            continue;
        }
        let n = tracks.len();
        if n == 0 {
            continue;
        }
        if let Some(m) = CUE_GAP.captures(line) {
            let v = msf(&m, 2);
            if m[1].eq_ignore_ascii_case("PREGAP") { tracks[n - 1].pregap = v } else { tracks[n - 1].postgap = v }
            continue;
        }
        if let Some(m) = CUE_INDEX.captures(line) {
            let at = msf(&m, 2);
            byte = (byte as i64 + (at as i64 - frame as i64) * stride.unwrap_or(tracks[n - 1].stride) as i64).max(0) as u64;
            frame = at;
            stride = Some(tracks[n - 1].stride);
            if tracks[n - 1].file_start.is_none() {
                tracks[n - 1].file_start = Some(byte);
                if n > 1 && tracks[n - 2].file == file && tracks[n - 2].end.is_none() {
                    tracks[n - 2].end = Some(byte);
                }
            }
            if m[1].parse::<u32>() == Ok(1) {
                tracks[n - 1].start = byte;
            }
        }
    }
    tracks
}

/// cue_tracks() -> [Track], working out lengths and disc addresses.
pub fn build_tracks<T>(specs: Vec<CueTrack<T>>, source: &dyn Fn(&T) -> Rc<dyn Source>, size_of: &dyn Fn(&T) -> u64) -> Vec<Track> {
    let mut out = Vec::new();
    let mut lba = Some(0i64);
    for t in specs {
        let Some(file) = &t.file else { continue };
        let begin = t.file_start.unwrap_or(0);
        let mut n = None;
        if ["BINARY", "WAVE", "MOTOROLA", ""].contains(&t.ftype.as_str()) {
            // MP3/OGG lengths are unknown
            let end = t.end.unwrap_or_else(|| size_of(file).saturating_sub(if t.ftype == "WAVE" { 44 } else { 0 }));
            n = Some(end.saturating_sub(begin) / t.stride);
        }
        out.push(Track { kind: t.kind, src: source(file), start: t.start, stride: t.stride, frames: n, file_start: begin, pregap: t.pregap, lba, mode: t.mode.clone(), big_endian: t.ftype == "MOTOROLA" });
        lba = match (lba, n) {
            (Some(l), Some(n)) => Some(l + (t.pregap + n + t.postgap) as i64),
            _ => None,
        };
    }
    out
}

pub struct GdiTrack {
    pub lba: i64,
    pub kind: TrackKind,
    pub stride: u64,
    pub file: PathBuf,
    pub offset: u64,
}

static GDI_LINE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?m)^\s*\d+\s+(\d+)\s+([04])\s+(\d+)\s+(?:"([^"]+)"|(\S+))\s+(\d+)\s*$"#).unwrap());

/// Dreamcast .gdi: "number lba type sector_size file offset" lines.
pub fn parse_gdi(path: &Path) -> Vec<GdiTrack> {
    let Ok(mut f) = File::open(path) else { return Vec::new() };
    let text = String::from_utf8_lossy(&read_up_to(&mut f, 1 << 16)).into_owned();
    let base = path.parent().unwrap_or(Path::new(""));
    GDI_LINE.captures_iter(&text).filter_map(|m| Some(GdiTrack {
        lba: m[1].parse().ok()?,
        kind: if &m[2] == "4" { TrackKind::Data } else { TrackKind::Audio },
        stride: m[3].parse().ok()?,
        file: resolve_ci(base, m.get(4).or(m.get(5))?.as_str()),
        offset: m[6].parse().ok()?,
    })).collect()
}

/// A GD-ROM's game is in the high-density area: its first data track from LBA 45000.
fn gd_disc(tracks: Vec<Track>) -> Disc {
    let data: Vec<usize> = tracks.iter().enumerate().filter(|(_, t)| t.kind == TrackKind::Data).map(|(i, _)| i).collect();
    Disc { main: data.get(1).copied(), tracks }
}

// --------------------------------------------------------------------------
// CHD
// --------------------------------------------------------------------------
type ChdFile = chd::read::ChdReader<BufReader<Reader>>;

/// The logical data of a CHD (for CDs: 2448-byte frames, 2352 bytes of sector + 96 of subcode).
pub struct ChdSrc {
    place: Place,
    size: u64,
    reader: RefCell<Option<ChdFile>>,
}

impl ChdSrc {
    fn open(place: &Place) -> Option<ChdFile> {
        let chd = chd::Chd::open(BufReader::new(place.reader().ok()?), None).ok()?;
        Some(chd::read::ChdReader::new(chd))
    }
}

impl Source for ChdSrc {
    fn read_at(&self, off: u64, n: usize) -> Vec<u8> {
        let mut slot = self.reader.borrow_mut();
        if slot.is_none() {
            *slot = Self::open(&self.place);
        }
        let Some(r) = slot.as_mut() else { return Vec::new() };
        if off >= self.size || r.seek(SeekFrom::Start(off)).is_err() {
            return Vec::new();
        }
        read_up_to(r, n.min((self.size - off) as usize))
    }

    fn chunks(&self, off: u64, n: u64, f: &mut dyn FnMut(&[u8])) -> std::io::Result<()> {
        let mut r = Self::open(&self.place).ok_or_else(|| std::io::Error::other("the CHD could not be opened"))?;
        r.seek(SeekFrom::Start(off))?;
        drain(&mut r, n.min(self.size.saturating_sub(off)), f)
    }
}

static CHD_TRACK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"TRACK:(\d+) TYPE:(\S+) SUBTYPE:\S+ FRAMES:(\d+)(?: PAD:\d+)?(?: PREGAP:(\d+) PGTYPE:(\S+))?").unwrap());

pub fn open_chd(path: &Path) -> Option<Disc> {
    open_chd_from(&Place::File(path.to_path_buf()))
}

pub fn open_chd_from(place: &Place) -> Option<Disc> {
    let mut chd = chd::Chd::open(BufReader::new(place.reader().ok()?), None).ok()?;
    let (unit, size) = (chd.header().unit_bytes(), chd.header().logical_bytes());
    let mut meta = Vec::new();
    {
        let refs: Vec<_> = chd.metadata_refs().filter_map(Result::ok).collect();
        for r in refs {
            if let Ok(m) = r.read(chd.inner()) {
                meta.push(m);
            }
        }
    }
    let tag = |t: &[u8; 4]| u32::from_be_bytes(*t);
    let gd = meta.iter().any(|m| m.metatag == tag(b"CHGD") || m.metatag == tag(b"CHGT"));
    let src: Rc<dyn Source> = Rc::new(ChdSrc { place: place.clone(), size, reader: RefCell::new(None) });
    let (mut out, mut frame, mut lba) = (Vec::new(), 0u64, 0i64);
    for m in meta.iter().filter(|m| [tag(b"CHTR"), tag(b"CHT2"), tag(b"CHGD")].contains(&m.metatag)) {
        let text = String::from_utf8_lossy(&m.value).trim_end_matches('\0').to_string();
        let Some(c) = CHD_TRACK.captures(&text) else { continue };
        let typ = c[2].to_string();
        let frames: u64 = c[3].parse().ok()?;
        let pregap: u64 = c.get(4).and_then(|g| g.as_str().parse().ok()).unwrap_or(0);
        let pgtype = c.get(5).map(|g| g.as_str()).unwrap_or("");
        // PGTYPE V*: the pregap is stored and counted in FRAMES, so sector 0 (INDEX 01) is
        // `pregap` frames after where the track starts. Otherwise it is not in the CHD at all.
        let stored = if pgtype.starts_with('V') { pregap } else { 0 };
        out.push(Track {
            kind: if typ == "AUDIO" { TrackKind::Audio } else { TrackKind::Data },
            src: src.clone(), start: (frame + stored) * 2448, stride: 2448, frames: Some(frames),
            file_start: frame * 2448, pregap: pregap - stored, lba: Some(lba), mode: typ, big_endian: true,
        });
        lba += (frames + pregap - stored) as i64;
        frame += frames.div_ceil(4) * 4; // CHD pads every track to a multiple of 4 frames
    }
    if !out.is_empty() {
        return Some(if gd { gd_disc(out) } else { Disc { tracks: out, main: None } });
    }
    if unit == 2048 {
        // DVD image (PS2, PSP)
        return Some(Disc { tracks: vec![Track { kind: TrackKind::Data, src, start: 0, stride: 2048, frames: Some(size / 2048), file_start: 0, pregap: 0, lba: Some(0), mode: "DVD".into(), big_endian: false }], main: None });
    }
    None
}

// --------------------------------------------------------------------------
// opening discs
// --------------------------------------------------------------------------
/// A disc image without a cue sheet, taken as one data track starting at LBA 0.
pub fn bare_track(src: Rc<dyn Source>, head: &[u8], size: u64) -> Track {
    let stride = if head.len() >= 12 && head[..12] == SYNC { 2352 } else { 2048 };
    Track { kind: TrackKind::Data, src, start: 0, stride, frames: Some(size / stride), file_start: 0, pregap: 0, lba: Some(0), mode: "MODE1".into(), big_endian: false }
}

pub fn open_disc(path: &Path) -> Option<Disc> {
    open_disc_from(path, &|p| Place::File(p.to_path_buf()))
}

/// The same for a disc whose files are somewhere else. Files of the right names and sizes have to be
/// here too, but only sheets (.cue, .ccd, .gdi) need their contents.
pub fn open_disc_from(path: &Path, place: &dyn Fn(&Path) -> Place) -> Option<Disc> {
    let base = path.parent().unwrap_or(Path::new("")).to_path_buf();
    match ext_of(&path.to_string_lossy()).as_str() {
        "cue" | "ccd" => {
            let text = sheet(path)?;
            let specs = cue_tracks(&text, &|n| Some(resolve_ci(&base, n)));
            let missing = specs.iter().any(|t| t.file.as_ref().is_none_or(|p| !p.exists()));
            let present: Vec<_> = specs.into_iter().filter(|t| t.file.as_ref().is_some_and(|p| p.exists())).collect();
            let mut tr = build_tracks(present, &|p: &PathBuf| place(p).source(), &|p| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0));
            if missing {
                tr.iter_mut().for_each(|t| t.lba = None); // addresses depend on every preceding track
            }
            (!tr.is_empty()).then_some(Disc { tracks: tr, main: None })
        }
        "gdi" => {
            let tr: Vec<Track> = parse_gdi(path).into_iter().filter(|t| t.file.exists()).map(|t| {
                let size = std::fs::metadata(&t.file).map(|m| m.len()).unwrap_or(0);
                Track { kind: t.kind, src: place(&t.file).source(), start: t.offset, stride: t.stride, frames: Some(size.saturating_sub(t.offset) / t.stride.max(1)), file_start: t.offset, pregap: 0, lba: Some(t.lba), mode: "MODE1".into(), big_endian: false }
            }).collect();
            (!tr.is_empty()).then(|| gd_disc(tr))
        }
        "chd" => open_chd_from(&place(path)),
        _ => {
            let src = place(path).source();
            let head = src.read_at(0, 16);
            if head.len() < 16 {
                return None;
            }
            let size = std::fs::metadata(path).ok()?.len();
            Some(Disc { tracks: vec![bare_track(src, &head, size)], main: None })
        }
    }
}

/// Raw sectors, an ISO-9660 volume descriptor, or a 3DO volume header.
pub fn looks_like_disc(head: &[u8]) -> bool {
    head.starts_with(&SYNC) || head.get(0x8001..0x8006) == Some(b"CD001") || head.starts_with(b"\x01ZZZZZ\x01")
}

/// Disc image stored inside an archive: a .cue (+ its tracks) or a bare .iso/.bin.
pub fn open_archive_disc(entries: &[Rc<Entry>]) -> Option<Disc> {
    let norm = |n: &str| n.replace('\\', "/").to_lowercase();
    let find = |n: &str| -> Option<usize> {
        let n = norm(n);
        let base = n.rsplit('/').next().unwrap_or(&n).to_string();
        entries.iter().position(|e| norm(&e.name) == n)
            .or_else(|| entries.iter().position(|e| norm(&e.name).rsplit('/').next() == Some(&base)))
    };
    for e in entries {
        if e.name.to_lowercase().ends_with(".cue") {
            let text = String::from_utf8_lossy(&e.read(1 << 20)).into_owned();
            let specs = cue_tracks(&text, &find);
            let total = specs.len();
            let found: Vec<_> = specs.into_iter().filter(|t| t.file.is_some()).collect();
            let missing = found.len() < total;
            let mut tr = build_tracks(found, &|i: &usize| entries[*i].clone() as Rc<dyn Source>, &|i| entries[*i].size);
            if missing {
                tr.iter_mut().for_each(|t| t.lba = None);
            }
            if !tr.is_empty() {
                return Some(Disc { tracks: tr, main: None });
            }
        }
    }
    for e in entries {
        let ext = ext_of(&e.name);
        if ["iso", "bin", "img"].contains(&ext.as_str()) && e.size >= 32768 {
            let head = e.read(0x8006);
            if ext == "bin" && !looks_like_disc(&head) {
                continue; // arcade chips and cartridge dumps are called .bin too
            }
            return Some(Disc { tracks: vec![bare_track(e.clone(), &head, e.size)], main: None });
        }
    }
    None
}

// --------------------------------------------------------------------------
// ISO 9660
// --------------------------------------------------------------------------
fn le32(b: &[u8], at: usize) -> u64 {
    b.get(at..at + 4).map(|v| u32::from_le_bytes(v.try_into().unwrap()) as u64).unwrap_or(0)
}

/// (first sector, length) of a name in a directory extent; names compare without case or ";1".
fn iso_find(track: &Track, lsn: u64, len: u64, name: &str) -> Option<(u64, u64, bool)> {
    let data = track.sectors(lsn, len.div_ceil(2048).min(256));
    let mut at = 0usize;
    while at + 33 < data.len() {
        let n = data[at] as usize;
        if n == 0 {
            at = (at / 2048 + 1) * 2048; // records do not cross sectors
            continue;
        }
        let rec = data.get(at..at + n)?;
        let id = rec.get(33..33 + rec[32] as usize)?;
        let id = String::from_utf8_lossy(id);
        let id = id.split(';').next().unwrap_or("").trim_end_matches('.');
        if id.eq_ignore_ascii_case(name) {
            return Some((le32(rec, 2), le32(rec, 10), rec[25] & 2 != 0));
        }
        at += n;
    }
    None
}

/// Read a file (at most `cap` bytes) from the ISO 9660 file system of a data track.
pub fn iso_read_file(track: &Track, path: &str, cap: usize) -> Option<Vec<u8>> {
    let pvd = track.sectors(16, 1);
    if pvd.len() < 2048 || pvd[0] != 1 || &pvd[1..6] != b"CD001" {
        return None;
    }
    let (mut lsn, mut len, mut dir) = (le32(&pvd, 156 + 2), le32(&pvd, 156 + 10), true);
    for part in path.split(['/', '\\']).filter(|p| !p.is_empty()) {
        if !dir {
            return None;
        }
        (lsn, len, dir) = iso_find(track, lsn, len, part)?;
    }
    if dir {
        return None;
    }
    let mut out = track.sectors(lsn, (len.min(cap as u64)).div_ceil(2048));
    out.truncate(len.min(cap as u64) as usize);
    Some(out)
}

// --------------------------------------------------------------------------
// folders
// --------------------------------------------------------------------------
/// Paths (relative to `root`) of candidate ROMs. Skips saves, images and documents, files a
/// .cue/.gdi sheet refers to (its tracks are part of that disc) and the `exclude`d folders.
pub fn walk_roms(root: &Path, exclude: &[String]) -> Vec<PathBuf> {
    let skip: Vec<PathBuf> = exclude.iter().map(|e| root.join(e)).collect();
    let mut files = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            match e.file_type() {
                Ok(t) if t.is_dir() => {
                    if !skip.iter().any(|s| *s == p) {
                        stack.push(p);
                    }
                }
                Ok(_) => files.push(p),
                Err(_) => {}
            }
        }
    }
    let canon = |p: &Path| std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
    let mut owned = std::collections::HashSet::new();
    for p in &files {
        match ext_of(&p.to_string_lossy()).as_str() {
            "cue" | "ccd" => {
                let text = sheet(p).unwrap_or_default();
                let base = p.parent().unwrap_or(Path::new("")).to_path_buf();
                owned.extend(cue_tracks(&text, &|n| Some(resolve_ci(&base, n))).into_iter().filter_map(|t| t.file).map(|f| canon(&f)));
            }
            "gdi" => owned.extend(parse_gdi(p).into_iter().map(|t| canon(&t.file))),
            _ => {}
        }
    }
    files.sort();
    files.into_iter()
        .filter(|p| !SKIP_EXTS.contains(&ext_of(&p.to_string_lossy()).as_str()) && !owned.contains(&canon(p)))
        .map(|p| p.strip_prefix(root).map(Path::to_path_buf).unwrap_or(p))
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn ccd_as_cue() {
        let ccd = "[CloneCD]\nVersion=3\n[TRACK 1]\nMODE=2\nINDEX 1=0\n[TRACK 2]\nMODE=0\nINDEX 0=1000\nINDEX 1=1150\n";
        let cue = ccd_to_cue(ccd, "a.img");
        assert_eq!(cue, "FILE \"a.img\" BINARY\n  TRACK 01 MODE2/2352\n    INDEX 01 00:00:00\n  TRACK 02 AUDIO\n    INDEX 00 00:13:25\n    INDEX 01 00:15:25\n");
        let t = cue_tracks(&cue, &|n| Some(n.to_string()));
        assert_eq!((t[1].file_start, t[1].start), (Some(1000 * 2352), 1150 * 2352));
    }

    use super::*;

    #[test]
    fn cue_offsets() {
        let text = "FILE \"a.bin\" BINARY\n TRACK 01 MODE1/2352\n  INDEX 01 00:00:00\n TRACK 02 AUDIO\n  INDEX 00 00:02:00\n  INDEX 01 00:04:00\n";
        let t = cue_tracks(text, &|n| Some(n.to_string()));
        assert_eq!(t.len(), 2);
        assert_eq!((t[0].start, t[0].end), (0, Some(150 * 2352)));
        assert_eq!(t[1].file_start, Some(150 * 2352));
        assert_eq!(t[1].start, 300 * 2352);
        assert_eq!(ext_of("a/B.SFC"), "sfc");
        assert_eq!(ext_of(".bashrc"), "");
    }

    #[test]
    fn mode1_round_trip() {
        let data: Vec<u8> = (0..4096u32).map(|i| (i * 7) as u8).collect();
        let raw = encode_mode1(&data, 0);
        assert_eq!(raw.len(), 2 * 2352);
        assert_eq!(&raw[12..16], &[0x00, 0x02, 0x00, 0x01]);
        assert_eq!(cook(&raw, 2352), data);
    }
}
