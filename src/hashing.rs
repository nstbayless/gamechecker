//! Hashes of the data that the databases hash, whatever it is wrapped in.
use crate::readers::{self, Track};
use md5::Md5;
use sha1::{Digest, Sha1};
use std::borrow::Cow;
use std::collections::HashMap;

pub const CART_MAX: u64 = 128 << 20;

/// `label`: what was hashed; `size`: how many bytes went in.
#[derive(Clone, Debug)]
pub struct Hashes {
    pub label: String,
    pub crc: [u8; 4],
    pub sha1: [u8; 20],
    pub md5: [u8; 16],
    pub size: u64,
}

pub struct Hasher {
    crc: crc32fast::Hasher,
    sha1: Sha1,
    md5: Md5,
    n: u64,
}

impl Default for Hasher {
    fn default() -> Self {
        Hasher { crc: crc32fast::Hasher::new(), sha1: Sha1::new(), md5: Md5::new(), n: 0 }
    }
}

impl Hasher {
    pub fn update(&mut self, b: &[u8]) {
        self.crc.update(b);
        self.sha1.update(b);
        self.md5.update(b);
        self.n += b.len() as u64;
    }

    pub fn finish(self, label: &str) -> Hashes {
        Hashes {
            label: label.into(),
            crc: self.crc.finalize().to_be_bytes(),
            sha1: self.sha1.finalize().into(),
            md5: self.md5.finalize().into(),
            size: self.n,
        }
    }
}

pub fn of_bytes(label: &str, b: &[u8]) -> Hashes {
    let mut h = Hasher::default();
    h.update(b);
    h.finish(label)
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|c| format!("{c:02x}")).collect()
}

/// The ROM proper: without a copier/emulator header or junk after the end, and with N64 images
/// in their native byte order. Borrowed when nothing had to change.
pub fn payload<'a>(data: &'a [u8], ext: &str) -> Cow<'a, [u8]> {
    let size = data.len();
    let head = &data[..16.min(size)];
    if head.starts_with(b"NES\x1a") && head.len() >= 8 {
        let start = 16 + if head[6] & 4 != 0 { 512 } else { 0 }; // trainer
        let end = start + head[4] as usize * 16384 + head[5] as usize * 8192;
        let whole = head[4] != 0 && head[7] & 0x0C != 8 && end <= size;
        return Cow::Owned(data.get(start..if whole { end } else { size }).unwrap_or(&[]).to_vec());
    }
    if head.starts_with(b"FDS\x1a") {
        return Cow::Owned(data[16.min(size)..].to_vec());
    }
    if head.starts_with(b"LYNX") {
        return Cow::Owned(data[64.min(size)..].to_vec());
    }
    if head.get(1..10) == Some(b"ATARI7800") {
        return Cow::Owned(data[128.min(size)..].to_vec());
    }
    if ["smc", "sfc", "swc", "fig", "pce"].contains(&ext) && size % 1024 == 512 {
        return Cow::Owned(data[512..].to_vec());
    }
    if (head.starts_with(b"\x37\x80\x40\x12") || head.starts_with(b"\x40\x12\x37\x80")) && size % 4 == 0 {
        let mut d = data.to_vec();
        if head[0] == 0x37 {
            d.chunks_exact_mut(2).for_each(|w| w.swap(0, 1)); // .v64: 16-bit byte-swapped
        } else {
            d.chunks_exact_mut(4).for_each(|w| w.reverse()); // .n64: 32-bit little-endian
        }
        return Cow::Owned(d);
    }
    Cow::Borrowed(data)
}

/// The file as it is, then (if different) its payload.
pub fn of_rom(data: &[u8], ext: &str) -> Vec<Hashes> {
    let mut out = vec![of_bytes("whole file", data)];
    if let Cow::Owned(rom) = payload(data, ext) {
        out.push(of_bytes("whole ROM, without its header", &rom));
    }
    out
}

/// libretro's set_fp1: CRC32 over the sorted, distinct CRC32s of all chips of a set.
pub fn romset_fingerprint(crcs: impl Iterator<Item = u32>) -> Option<[u8; 4]> {
    let mut c: Vec<u32> = crcs.collect();
    c.sort_unstable();
    c.dedup();
    if c.is_empty() {
        return None;
    }
    let bytes: Vec<u8> = c.iter().flat_map(|v| v.to_be_bytes()).collect();
    Some(crc32fast::hash(&bytes).to_be_bytes())
}

/// [(size, pregap)]: rips often drop the pregap; 2 s and 3 s (PC Engine) are standard.
pub fn track_sizes(trk: &Track) -> Vec<(u64, u64)> {
    let Some(frames) = trk.frames.filter(|f| *f > 0) else { return Vec::new() };
    let mut gaps = Vec::new();
    for g in [trk.pregap, 0, 150, 225] {
        if !gaps.contains(&g) {
            gaps.push(g);
        }
    }
    gaps.into_iter().map(|g| ((g + frames) * 2352, g)).collect()
}

/// Ways to hash a data track as Redump's "Track N.bin" (2352 bytes a sector, pregap included),
/// one for each plausible pregap that gives a size in `wanted`: usually none at all.
pub fn track_plans(trk: &Track, wanted: &HashMap<u64, u64>) -> Vec<(u64, bool)> {
    let Some(frames) = trk.frames.filter(|f| *f > 0) else { return Vec::new() };
    let body = frames * trk.stride;
    if trk.mode == "DVD" {
        return if wanted.contains_key(&body) { vec![(u64::MAX, true)] } else { Vec::new() };
    }
    let raw = (trk.stride == 2352 || trk.stride == 2448) && trk.src.read_at(trk.start, 12) == readers::SYNC;
    if !raw && (trk.stride == 2336 || !trk.mode.starts_with("MODE1")) {
        return Vec::new(); // MODE2 sectors cannot be rebuilt from their user data
    }
    track_sizes(trk).into_iter()
        .filter(|(size, gap)| wanted.contains_key(size) && !(trk.lba.is_none() && (*gap != 0 || !raw)))
        .map(|(_, gap)| (gap, raw))
        .collect()
}

/// Carry out one of track_plans().
pub fn of_track(trk: &Track, gap: u64, raw: bool) -> std::io::Result<Hashes> {
    let frames = trk.frames.unwrap_or(0);
    let body = frames * trk.stride;
    let mut h = Hasher::default();
    if gap == u64::MAX {
        trk.src.chunks(0, body, &mut |b| h.update(b))?;
        return Ok(h.finish("whole disc"));
    }
    if gap > 0 {
        let silent = gap.saturating_sub(150); // after audio, only the last 2 s of a longer pregap are data
        h.update(&vec![0u8; (silent * 2352) as usize]);
        h.update(&readers::encode_mode1(&vec![0u8; ((gap - silent) * 2048) as usize], trk.lba.unwrap_or(0) + silent as i64));
    }
    let mut lba = trk.lba.unwrap_or(0) + gap as i64;
    let stride = trk.stride as usize;
    let mut buf: Vec<u8> = Vec::with_capacity(stride * 2048);
    let emit = |part: &[u8], h: &mut Hasher, lba: &mut i64| {
        if !raw {
            h.update(&readers::encode_mode1(&readers::cook(part, stride), *lba));
            *lba += (part.len() / stride) as i64;
        } else if stride == 2352 {
            h.update(part);
        } else {
            part.chunks(stride).for_each(|s| h.update(&s[..2352.min(s.len())])); // CHD: drop the 96 subcode bytes
        }
    };
    trk.src.chunks(trk.file_start, body, &mut |b| {
        buf.extend_from_slice(b);
        let whole = buf.len() / stride * stride;
        if whole > 0 {
            emit(&buf[..whole], &mut h, &mut lba);
            buf.drain(..whole);
        }
    })?;
    if !buf.is_empty() {
        emit(&buf, &mut h, &mut lba);
    }
    Ok(h.finish(if raw { "whole data track" } else { "whole data track, rebuilt" }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn n64_byte_orders() {
        let z64: Vec<u8> = [0x80u8, 0x37, 0x12, 0x40].into_iter().chain((0..60u8).map(|i| i * 3)).collect();
        let v64: Vec<u8> = z64.chunks(2).flat_map(|w| [w[1], w[0]]).collect();
        let n64: Vec<u8> = z64.chunks(4).flat_map(|w| [w[3], w[2], w[1], w[0]]).collect();
        for d in [&z64, &v64, &n64] {
            assert_eq!(payload(d, "n64").as_ref(), z64.as_slice());
        }
        assert!(matches!(payload(&z64, "z64"), Cow::Borrowed(_)));
    }

    #[test]
    fn nes_header_and_junk() {
        let mut rom = b"NES\x1a\x01\x00".to_vec();
        rom.resize(16, 0);
        rom.extend(vec![7u8; 16384]);
        rom.extend(b"junk");
        assert_eq!(payload(&rom, "nes").len(), 16384);
    }
}
