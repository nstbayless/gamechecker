//! What is on a disc: its tracks or partitions, the files in them, and the area before those. Only
//! what is asked for is read, so this also does for discs that are far away.
use crate::readers::{self, Disc, Place, Source, Track, TrackKind};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Data,
    Audio,
}

/// A track of a CD, a partition of a Wii disc, or all of any other disc
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub kind: Kind,
    /// How it is stored, such as "MODE1/2352", or what it is for
    pub mode: String,
    /// In bytes: of sound that is what can be played, as 44100 Hz, 16 bit, stereo
    pub size: u64,
    /// The address on the disc, if known
    pub lba: Option<i64>,
    /// "ISO 9660" and so on. "": there are no files that could be listed
    pub files: &'static str,
}

/// A file or folder. With it the same [`Contents`] finds it again.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub name: String,
    pub folder: bool,
    pub size: u64,
    at: u64,
    /// The first of those that are in this folder, in the table of a GameCube or Wii disc
    node: usize,
}

/// The size of the area before the file system
pub const SYSTEM_AREA: u64 = 16 * 2048;
/// No folder is larger.
const FOLDER: u64 = 4 << 20;
const XDVD: &[u8] = b"MICROSOFT*XBOX*MEDIA";

enum Files {
    None,
    /// The address that the file system calls 0
    Iso(i64),
    /// The byte that it begins at
    Xdvd(u64),
    Opera,
}

enum Inside {
    Tracks(Disc, Vec<Files>),
    #[cfg(feature = "gamecube-wii-files")]
    Nintendo(Vec<std::cell::RefCell<nintendo::Partition>>),
}

pub struct Contents {
    parts: Vec<Part>,
    inside: Inside,
}

fn le(b: &[u8], at: usize, n: usize) -> u64 {
    b.get(at..at + n).map_or(0, |b| b.iter().rev().fold(0, |v, c| v << 8 | *c as u64))
}

fn be(b: &[u8], at: usize, n: usize) -> u64 {
    b.get(at..at + n).map_or(0, |b| b.iter().fold(0, |v, c| v << 8 | *c as u64))
}

fn name(b: &[u8]) -> String {
    let b = b.split(|c| *c == 0).next().unwrap_or(&[]);
    encoding_rs::SHIFT_JIS.decode(b).0.chars().map(|c| if c.is_control() { '?' } else { c }).collect()
}

fn frames(track: &Track) -> u64 {
    // What is stored from INDEX 01 on
    track.frames.map_or(u64::MAX, |f| f.saturating_sub(track.start.saturating_sub(track.file_start) / track.stride.max(1)))
}

/// The address of its first sector, INDEX 01
fn address(track: &Track) -> Option<i64> {
    Some(track.lba? + track.pregap as i64 + (track.start.saturating_sub(track.file_start) / track.stride.max(1)) as i64)
}

/// The sound itself, without the subcode that some formats have after each sector, low bytes first
fn sound(track: &Track, from: u64, n: usize) -> Vec<u8> {
    let (first, skip) = (from / 2352, (from % 2352) as usize);
    let count = (skip + n).div_ceil(2352) as u64;
    let raw = track.src.read_at(track.start + first * track.stride, (count.min(frames(track).saturating_sub(first)) * track.stride) as usize);
    let mut out: Vec<u8> = raw.chunks(track.stride.max(1) as usize).flat_map(|s| &s[..s.len().min(2352)]).copied().collect();
    if track.big_endian {
        out.chunks_exact_mut(2).for_each(|s| s.swap(0, 1));
    }
    out.drain(..skip.min(out.len()));
    out.truncate(n);
    out
}

/// Bytes of the user's data of a track
fn cooked(track: &Track, from: u64, n: usize) -> Vec<u8> {
    let (first, skip) = (from / 2048, (from % 2048) as usize);
    let count = ((skip + n).div_ceil(2048) as u64).min(frames(track).saturating_sub(first));
    let mut out = track.sectors(first, count);
    out.drain(..skip.min(out.len()));
    out.truncate(n);
    out
}

impl Contents {
    /// `path` and `place` as for [`readers::open_disc_from`]
    pub fn open(system: &str, path: &Path, place: &dyn Fn(&Path) -> Place) -> Option<Contents> {
        #[cfg(feature = "gamecube-wii-files")]
        if ["gc", "wii"].contains(&system) {
            let (parts, inside) = nintendo::open(&place(path))?;
            return Some(Contents { parts, inside: Inside::Nintendo(inside) });
        }
        let _ = system;
        Contents::of(readers::open_disc_from(path, place)?)
    }

    pub fn of(disc: Disc) -> Option<Contents> {
        let files: Vec<Files> = disc.tracks.iter().map(|t| if t.kind == TrackKind::Data { file_system(t) } else { Files::None }).collect();
        let parts = disc.tracks.iter().zip(&files).map(|(t, f)| {
            let kind = if t.kind == TrackKind::Audio { Kind::Audio } else { Kind::Data };
            let sector = if kind == Kind::Audio { 2352 } else { 2048 };
            let mode = if t.mode.contains('/') || kind == Kind::Audio || t.mode == "DVD" { t.mode.clone() } else { format!("{}/{}", t.mode, t.stride.min(2352)) };
            let files = match f { Files::None => "", Files::Iso(_) => "ISO 9660", Files::Xdvd(_) => "XDVDFS", Files::Opera => "Opera" };
            Part { kind, mode, size: t.frames.map_or(0, |_| frames(t) * sector), lba: address(t), files }
        }).collect::<Vec<_>>();
        (!parts.is_empty()).then_some(Contents { parts, inside: Inside::Tracks(disc, files) })
    }

    pub fn parts(&self) -> &[Part] {
        &self.parts
    }

    /// For [`crate::inspect`], if it is a disc with tracks
    pub fn disc(&self) -> Option<&Disc> {
        match &self.inside {
            Inside::Tracks(disc, _) => Some(disc),
            #[cfg(feature = "gamecube-wii-files")]
            _ => None,
        }
    }

    /// What is in a folder, or in the first one of a part, folders first
    pub fn list(&self, part: usize, folder: Option<&Item>) -> Vec<Item> {
        let mut all = match &self.inside {
            Inside::Tracks(disc, files) => match (disc.tracks.get(part), files.get(part)) {
                (Some(t), Some(Files::Iso(base))) => self.list_iso(t, *base, folder),
                (Some(t), Some(Files::Xdvd(start))) => list_xdvd(&*t.src, *start, folder.map(|f| (f.at, f.size))),
                (Some(t), Some(Files::Opera)) => list_opera(t, folder),
                _ => Vec::new(),
            },
            #[cfg(feature = "gamecube-wii-files")]
            Inside::Nintendo(parts) => parts.get(part).map_or(Vec::new(), |p| p.borrow().list(folder)),
        };
        all.sort_by_cached_key(|i| (!i.folder, i.name.to_lowercase()));
        all
    }

    /// Up to `n` bytes of a file from `from` on
    pub fn read(&self, part: usize, file: &Item, from: u64, n: usize) -> Vec<u8> {
        let n = (n as u64).min(file.size.saturating_sub(from)) as usize;
        match &self.inside {
            Inside::Tracks(disc, files) => {
                let Some(t) = disc.tracks.get(part) else { return Vec::new() };
                match files.get(part) {
                    Some(Files::Iso(base)) => {
                        let (track, first) = self.locate(t, *base, file.at);
                        if track.kind == TrackKind::Audio { sound(track, first * 2352 + from, n) } else { cooked(track, first * 2048 + from, n) }
                    }
                    Some(Files::Xdvd(_)) => t.src.read_at(file.at + from, n),
                    Some(Files::Opera) => cooked(t, file.at * 2048 + from, n),
                    _ => Vec::new(),
                }
            }
            #[cfg(feature = "gamecube-wii-files")]
            Inside::Nintendo(parts) => parts.get(part).map_or(Vec::new(), |p| p.borrow_mut().read(file, from, n)),
        }
    }

    /// The same of a whole part: its sound, or its sectors' data
    pub fn read_part(&self, part: usize, from: u64, n: usize) -> Vec<u8> {
        match &self.inside {
            Inside::Tracks(disc, _) => match disc.tracks.get(part) {
                Some(t) if t.kind == TrackKind::Audio => sound(t, from, n),
                Some(t) => cooked(t, from, n),
                None => Vec::new(),
            },
            #[cfg(feature = "gamecube-wii-files")]
            Inside::Nintendo(parts) => parts.get(part).map_or(Vec::new(), |p| p.borrow_mut().read_all(from, n)),
        }
    }

    /// The track that has this address, and the sector in it. Files may be in another track than the
    /// file system, sound above all.
    fn locate<'a>(&'a self, own: &'a Track, base: i64, at: u64) -> (&'a Track, u64) {
        let inside = at as i64 - base;
        if inside >= 0 && (inside as u64) < frames(own) {
            return (own, inside as u64);
        }
        let Inside::Tracks(disc, _) = &self.inside else { return (own, 0) };
        // The address of the file system's track, if its own are not the disc's
        let shift = address(own).unwrap_or(0) - base;
        let there = |t: &&Track| address(t).is_some_and(|a| (a..a.saturating_add_unsigned(frames(t))).contains(&(at as i64 + shift)));
        disc.tracks.iter().find(there).map_or((own, u64::MAX / 4096), |t| (t, (at as i64 + shift - address(t).unwrap_or(0)) as u64))
    }

    fn list_iso(&self, own: &Track, base: i64, folder: Option<&Item>) -> Vec<Item> {
        let (at, size) = folder.map_or_else(|| {
            let v = own.sectors(16, 1);
            (le(&v, 156 + 2, 4), le(&v, 156 + 10, 4))
        }, |f| (f.at, f.size));
        let (track, first) = self.locate(own, base, at);
        let data = cooked(track, first * 2048, size.min(FOLDER) as usize);
        let mut all: Vec<Item> = Vec::new();
        for sector in data.chunks(2048) {
            let mut rest = sector;
            // Records do not cross sectors, and a length of 0 ends one.
            while let Some(record) = rest.first().filter(|n| **n >= 34).and_then(|n| rest.get(..*n as usize)) {
                rest = &rest[record.len()..];
                let Some(id) = record.get(33..33 + record[32] as usize).filter(|id| !matches!(id, [0] | [1] | [])) else { continue };
                let text = name(id);
                let text = text.rsplit_once(';').map_or(text.as_str(), |t| t.0).trim_end_matches('.').to_string();
                let (at, mut size, folder) = (le(record, 2, 4) + record[1] as u64, le(record, 10, 4), record[25] & 2 != 0);
                let (track, _) = self.locate(own, base, at);
                if track.kind == TrackKind::Audio {
                    size = size.div_ceil(2048) * 2352;
                }
                match all.last_mut().filter(|l| !l.folder && l.name == text) {
                    // A file in several pieces, which follow each other
                    Some(last) => last.size += size,
                    None => all.push(Item { name: text, folder, size, at, node: 0 }),
                }
            }
        }
        all
    }
}

fn file_system(track: &Track) -> Files {
    let v = track.sectors(16, 1);
    if v.len() == 2048 && v[0] == 1 && &v[1..6] == b"CD001" {
        let root = le(&v, 156 + 2, 4) as i64;
        // Those of a later track or session count from the start of the disc.
        let is = |base: &i64| {
            let Ok(first) = u64::try_from(root - base) else { return false };
            let folder = track.sectors(first, 1);
            folder.first().is_some_and(|n| *n >= 34) && folder[32] == 1 && folder[33] == 0 && le(&folder, 2, 4) as i64 == root
        };
        return Files::Iso([0].into_iter().chain(address(track)).find(is).unwrap_or(0));
    }
    if track.sectors(0, 1).starts_with(b"\x01ZZZZZ") {
        return Files::Opera;
    }
    // Alone, or behind the video part of a whole disc
    [0, 0x1830_0000].into_iter().find(|p| track.stride == 2048 && track.src.read_at(p + 0x10000, 20) == XDVD).map_or(Files::None, Files::Xdvd)
}

/// `folder`: where it is, and its size
fn list_xdvd(src: &dyn Source, start: u64, folder: Option<(u64, u64)>) -> Vec<Item> {
    let (at, size) = folder.unwrap_or_else(|| {
        let v = src.read_at(start + 0x10000, 0x20);
        (start + le(&v, 0x14, 4) * 2048, le(&v, 0x18, 4))
    });
    let data = src.read_at(at, size.min(FOLDER) as usize);
    // A tree, of which each entry says where its two branches are
    let (mut all, mut seen, mut to_do) = (Vec::new(), std::collections::HashSet::new(), vec![0usize]);
    while let Some(at) = to_do.pop() {
        let Some(e) = data.get(at..at + 14).filter(|e| e[..4] != [0xFF; 4]) else { continue };
        if !seen.insert(at) {
            continue;
        }
        to_do.extend([le(e, 0, 2), le(e, 2, 2)].into_iter().filter(|n| *n != 0 && *n != 0xFFFF).map(|n| n as usize * 4));
        if let Some(id) = data.get(at + 14..at + 14 + e[13] as usize).filter(|id| !id.is_empty()) {
            all.push(Item { name: name(id), folder: e[12] & 0x10 != 0, size: le(e, 8, 4), at: start + le(e, 4, 4) * 2048, node: 0 });
        }
    }
    all
}

/// Where a file in the first folder of an Xbox disc is, in bytes, and its size
pub fn xdvd_find(src: &dyn Source, start: u64, file: &str) -> Option<(u64, u64)> {
    list_xdvd(src, start, None).into_iter().find(|i| !i.folder && i.name.eq_ignore_ascii_case(file)).map(|i| (i.at, i.size))
}

fn list_opera(track: &Track, folder: Option<&Item>) -> Vec<Item> {
    let at = folder.map_or_else(|| be(&track.sectors(0, 1), 100, 4), |f| f.at);
    let mut all = Vec::new();
    let mut block = 0;
    // Each block says which one is next, counted from the first.
    for _ in 0..1024 {
        let b = track.sectors(at + block, 1);
        let mut e = be(&b, 16, 4) as usize;
        while let Some(entry) = b.get(e..).filter(|r| r.len() >= 72) {
            let flags = be(entry, 0, 4);
            let kind = flags & 0xFF;
            // 6: the system's own, such as the disc's label
            if kind == 2 || kind == 7 || kind == 6 {
                all.push(Item { name: name(&entry[32..64]), folder: kind == 7, size: be(entry, 16, 4), at: be(entry, 68, 4), node: 0 });
            }
            if flags & 0xC000_0000 != 0 {
                break;
            }
            e += 68 + 4 * (be(entry, 64, 4) as usize).min(64) + 4;
        }
        let next = be(&b, 0, 4);
        if next == 0 || next >= 0xFFFF_FFFF || b.is_empty() {
            break;
        }
        block = next;
    }
    all
}

#[cfg(feature = "gamecube-wii-files")]
mod nintendo {
    use super::{Item, Kind, Part, Place};
    use nod::{Disc, Fst, PartitionBase, PartitionKind, PartitionMeta};
    use std::io::{Read, Seek, SeekFrom};

    #[derive(Clone)]
    struct Stream {
        place: Place,
        at: u64,
    }

    impl Read for Stream {
        fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
            use crate::readers::Source;
            let got = self.place.read_at(self.at, out.len());
            out[..got.len()].copy_from_slice(&got);
            self.at += got.len() as u64;
            Ok(got.len())
        }
    }

    impl Seek for Stream {
        fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
            let (base, by) = match to {
                SeekFrom::Start(at) => (at, 0),
                SeekFrom::Current(by) => (self.at, by),
                SeekFrom::End(by) => (self.place.size(), by),
            };
            self.at = base.checked_add_signed(by).ok_or(std::io::ErrorKind::InvalidInput)?;
            Ok(self.at)
        }
    }

    pub struct Partition {
        data: Box<dyn PartitionBase>,
        meta: Box<PartitionMeta>,
        wii: bool,
    }

    /// The parts of the disc that no file table lists, in a folder that is not on it either
    const SYSTEM: usize = usize::MAX;

    pub fn open(place: &Place) -> Option<(Vec<Part>, Vec<std::cell::RefCell<Partition>>)> {
        let disc = Disc::new_stream(Box::new(Stream { place: place.clone(), at: 0 })).ok()?;
        let wii = disc.header().is_wii();
        let all: Vec<(usize, String)> = if wii {
            disc.partitions().iter().enumerate().map(|(i, p)| (i, match p.kind { PartitionKind::Data => "game".into(), PartitionKind::Update => "update".into(), PartitionKind::Channel => "channel".into(), other => format!("{other:?}") })).collect()
        } else {
            vec![(0, "GameCube".into())]
        };
        let mut out = (Vec::new(), Vec::new());
        for (i, mode) in all {
            let size = if wii { disc.partitions()[i].header.data_size() } else { disc.disc_size() };
            let Ok(mut data) = disc.open_partition(i) else { continue };
            let Ok(meta) = data.meta() else { continue };
            out.0.push(Part { kind: Kind::Data, mode, size, lba: None, files: "FST" });
            out.1.push(std::cell::RefCell::new(Partition { data, meta, wii }));
        }
        (!out.0.is_empty()).then_some(out)
    }

    impl Partition {
        fn system(&self) -> [(&'static str, &[u8]); 5] {
            [("boot.bin", &self.meta.raw_boot[..]), ("bi2.bin", &self.meta.raw_bi2[..]), ("apploader.img", &self.meta.raw_apploader[..]), ("fst.bin", &self.meta.raw_fst[..]), ("main.dol", &self.meta.raw_dol[..])]
        }

        pub fn list(&self, folder: Option<&Item>) -> Vec<Item> {
            if folder.is_some_and(|f| f.node == SYSTEM) {
                return self.system().into_iter().enumerate().map(|(i, (name, data))| Item { name: name.into(), folder: false, size: data.len() as u64, at: i as u64, node: SYSTEM }).collect();
            }
            let mut all = Vec::new();
            if folder.is_none() {
                all.push(Item { name: "(system)".into(), folder: true, size: 0, at: 0, node: SYSTEM });
            }
            let Ok(fst) = Fst::new(&self.meta.raw_fst) else { return all };
            let mut i = folder.map_or(0, |f| f.node);
            let end = fst.nodes.get(i).map_or(0, |n| n.length() as usize).min(fst.nodes.len());
            i += 1;
            while i < end {
                let node = fst.nodes[i];
                let name = fst.get_name(node).unwrap_or_default().into_owned();
                all.push(Item { name, folder: node.is_dir(), size: if node.is_dir() { 0 } else { node.length() }, at: node.offset(self.wii), node: i });
                // A folder's entry says where what comes after it begins.
                i = if node.is_dir() { (node.length() as usize).max(i + 1) } else { i + 1 };
            }
            all
        }

        pub fn read(&mut self, file: &Item, from: u64, n: usize) -> Vec<u8> {
            if file.node == SYSTEM {
                return self.system().get(file.at as usize).map_or(Vec::new(), |(_, d)| d.iter().skip(from as usize).take(n).copied().collect());
            }
            self.read_all(file.at + from, n)
        }

        pub fn read_all(&mut self, from: u64, n: usize) -> Vec<u8> {
            let mut out = Vec::new();
            if self.data.seek(SeekFrom::Start(from)).is_ok() {
                let _ = (&mut self.data).take(n as u64).read_to_end(&mut out);
            }
            out
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;

    struct Bytes(Vec<u8>);

    impl Source for Bytes {
        fn read_at(&self, off: u64, n: usize) -> Vec<u8> {
            self.0.iter().skip(off as usize).take(n).copied().collect()
        }

        fn chunks(&self, off: u64, n: u64, f: &mut dyn FnMut(&[u8])) -> std::io::Result<()> {
            f(&self.read_at(off, n as usize));
            Ok(())
        }
    }

    fn track(kind: TrackKind, bytes: Vec<u8>, stride: u64, lba: i64) -> Track {
        let frames = Some(bytes.len() as u64 / stride);
        Track { kind, src: Rc::new(Bytes(bytes)), start: 0, stride, frames, file_start: 0, pregap: 0, lba: Some(lba), mode: "MODE1".into(), big_endian: false }
    }

    fn record(id: &[u8], at: u32, size: u32, folder: bool) -> Vec<u8> {
        let mut r = vec![0; (33 + id.len()).next_multiple_of(2)];
        (r[0], r[25], r[32]) = (r.len() as u8, if folder { 2 } else { 0 }, id.len() as u8);
        r[2..6].copy_from_slice(&at.to_le_bytes());
        r[10..14].copy_from_slice(&size.to_le_bytes());
        r[33..33 + id.len()].copy_from_slice(id);
        r
    }

    /// 24 sectors, the first of which has this address
    fn iso(base: u32) -> Vec<u8> {
        let mut d = vec![0; 24 * 2048];
        let mut put = |sector: usize, b: &[u8]| d[sector * 2048..sector * 2048 + b.len()].copy_from_slice(b);
        put(0, b"SEGA");
        put(16, b"\x01CD001");
        put(18, &[record(&[0], base + 18, 2048, true), record(&[1], base + 18, 2048, true), record(b"READ.ME;1", base + 20, 3000, false), record(b"DATA", base + 19, 2048, true), record(b"MUSIC.DA;1", base + 26, 4096, false)].concat());
        put(19, &[record(&[0], base + 19, 2048, true), record(&[1], base + 18, 2048, true), record(b"A.BIN;1", base + 22, 5, false)].concat());
        put(20, b"hello");
        put(21, b"more");
        put(22, b"12345678");
        let root = record(&[0], base + 18, 2048, true);
        d[16 * 2048 + 156..][..root.len()].copy_from_slice(&root);
        d
    }

    #[test]
    fn iso_files() {
        // Addresses that count from the start of the track, and from that of the disc
        for (base, lba) in [(0, 0), (0, 500), (45000, 45000)] {
            let music: Vec<u8> = (0..4 * 2352u32).map(|i| i as u8).collect();
            let c = Contents::of(Disc { tracks: vec![track(TrackKind::Data, iso(base), 2048, lba), track(TrackKind::Audio, music.clone(), 2352, lba + 24)], main: None }).unwrap();
            assert_eq!(c.parts().iter().map(|p| (p.kind, p.files, p.size)).collect::<Vec<_>>(), [(Kind::Data, "ISO 9660", 24 * 2048), (Kind::Audio, "", 4 * 2352)]);
            let top = c.list(0, None);
            assert_eq!(top.iter().map(|i| (i.name.as_str(), i.folder, i.size)).collect::<Vec<_>>(), [("DATA", true, 2048), ("MUSIC.DA", false, 4704), ("READ.ME", false, 3000)]);
            assert_eq!((c.read(0, &top[2], 0, 5), c.read(0, &top[2], 2046, 6), c.read(0, &top[2], 2998, 100).len()), (b"hello".to_vec(), b"\0\0more".to_vec(), 2));
            // Its sound is in the other track.
            assert_eq!(c.read(0, &top[1], 3, 9000), music[2 * 2352 + 3..]);
            let inner = c.list(0, Some(&top[0]));
            assert_eq!((inner.len(), c.read(0, &inner[0], 1, 100)), (1, b"2345".to_vec()));
            assert_eq!((c.read_part(0, 0, 4), c.read_part(1, 2350, 5)), (b"SEGA".to_vec(), music[2350..2355].to_vec()));
            assert!(c.read_part(1, 1 << 40, 5).is_empty());
        }
    }

    #[test]
    fn sound_of_a_chd() {
        // Frames with subcode after them, high bytes first, behind a stored gap of one frame
        let raw: Vec<u8> = (0..3 * 2448u32).map(|i| if i % 2448 < 2352 { (i / 2448 * 16 + i % 2) as u8 } else { 0xFF }).collect();
        let mut t = track(TrackKind::Audio, raw, 2448, 0);
        (t.start, t.big_endian) = (2448, true);
        let c = Contents::of(Disc { tracks: vec![t], main: None }).unwrap();
        assert_eq!((c.parts()[0].size, c.parts()[0].lba), (2 * 2352, Some(1)));
        assert_eq!(c.read_part(0, 2350, 100)[..4], [0x11, 0x10, 0x21, 0x20]);
    }

    #[test]
    fn xbox_files() {
        let mut d = vec![0u8; 40 * 2048];
        d[0x10000..0x10014].copy_from_slice(XDVD);
        d[0x10014..0x10018].copy_from_slice(&33u32.to_le_bytes());
        d[0x10018..0x1001C].copy_from_slice(&2048u32.to_le_bytes());
        let mut entry = |at: usize, left: u16, right: u16, sector: u32, size: u32, attributes: u8, id: &[u8]| {
            let e = &mut d[33 * 2048 + at * 4..];
            e[..2].copy_from_slice(&left.to_le_bytes());
            e[2..4].copy_from_slice(&right.to_le_bytes());
            e[4..8].copy_from_slice(&sector.to_le_bytes());
            e[8..12].copy_from_slice(&size.to_le_bytes());
            (e[12], e[13]) = (attributes, id.len() as u8);
            e[14..14 + id.len()].copy_from_slice(id);
        };
        // One branch leads back to the start.
        entry(0, 8, 16, 34, 3, 0x20, b"default.xbe");
        entry(8, 0, 0, 35, 2048, 0x10, b"data");
        entry(16, 8, 0, 36, 9, 0x20, b"z.txt");
        d[34 * 2048..][..3].copy_from_slice(b"XBE");
        assert_eq!(xdvd_find(&Bytes(d.clone()), 0, "Default.XBE"), Some((34 * 2048, 3)));
        let c = Contents::of(Disc { tracks: vec![track(TrackKind::Data, d, 2048, 0)], main: None }).unwrap();
        let all = c.list(0, None);
        assert_eq!((c.parts()[0].files, all.iter().map(|i| i.name.as_str()).collect::<Vec<_>>()), ("XDVDFS", vec!["data", "default.xbe", "z.txt"]));
        assert_eq!((c.read(0, &all[1], 0, 10), c.list(0, Some(&all[0])).len()), (b"XBE".to_vec(), 0));
    }

    #[test]
    fn opera_files() {
        let mut d = vec![0u8; 8 * 2048];
        d[..6].copy_from_slice(b"\x01ZZZZZ");
        d[100..104].copy_from_slice(&2u32.to_be_bytes());
        let mut block = |at: usize, next: u32, entries: &[(u32, u32, u32, &[u8])]| {
            let b = &mut d[at * 2048..];
            b[..4].copy_from_slice(&next.to_be_bytes());
            b[16..20].copy_from_slice(&20u32.to_be_bytes());
            for (i, (flags, size, place, id)) in entries.iter().enumerate() {
                let e = &mut b[20 + i * 72..];
                e[..4].copy_from_slice(&flags.to_be_bytes());
                e[16..20].copy_from_slice(&size.to_be_bytes());
                e[32..32 + id.len()].copy_from_slice(id);
                e[68..72].copy_from_slice(&place.to_be_bytes());
            }
        };
        block(2, 1, &[(2, 4, 5, b"LaunchMe"), (0x4000_0007, 2048, 4, b"System")]);
        block(3, u32::MAX, &[(0xC000_0002, 1, 6, b"last")]);
        block(4, u32::MAX, &[(0xC000_0002, 1, 6, b"inner")]);
        d[5 * 2048..][..4].copy_from_slice(b"code");
        let c = Contents::of(Disc { tracks: vec![track(TrackKind::Data, d, 2048, 0)], main: None }).unwrap();
        let all = c.list(0, None);
        assert_eq!(all.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(), ["System", "last", "LaunchMe"]);
        assert_eq!((c.read(0, &all[2], 0, 9), c.list(0, Some(&all[0]))[0].name.as_str()), (b"code".to_vec(), "inner"));
    }
}
