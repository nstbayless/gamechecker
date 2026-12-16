"""Hashes of the data that the databases hash, whatever it is wrapped in."""
import hashlib
import struct
import zlib
from collections import namedtuple

from . import readers

# label: what was hashed; crc/sha1/md5: raw bytes; size: how many bytes went in
Hashes = namedtuple("Hashes", "label crc sha1 md5 size")
CART_MAX = 128 << 20
HEADERED_EXTS = (".nes", ".fds", ".smc", ".sfc", ".swc", ".fig", ".lnx", ".a78", ".n64", ".v64")


def of_chunks(label, chunks):
    crc, sha1, md5, n = 0, hashlib.sha1(), hashlib.md5(), 0
    for c in chunks:
        crc = zlib.crc32(c, crc)
        sha1.update(c)
        md5.update(c)
        n += len(c)
    return Hashes(label, struct.pack(">I", crc), sha1.digest(), md5.digest(), n)


def payload(data, ext):
    """The ROM proper: without a copier/emulator header or junk after the end, and with
    N64 images in their native byte order."""
    head, size = data[:16], len(data)
    if head[:4] == b"NES\x1a":
        start = 16 + (512 if head[6] & 4 else 0)  # trainer
        end = start + head[4] * 16384 + head[5] * 8192
        return data[start:end if head[4] and head[7] & 0x0C != 8 and end <= size else size]
    if head[:4] == b"FDS\x1a":
        return data[16:]
    if head[:4] == b"LYNX":
        return data[64:]
    if head[1:10] == b"ATARI7800":
        return data[128:]
    if ext in (".smc", ".sfc", ".swc", ".fig") and size % 1024 == 512:
        return data[512:]
    if head[:4] in (b"\x37\x80\x40\x12", b"\x40\x12\x37\x80") and size % 4 == 0:
        d = bytearray(data)
        if head[:1] == b"\x37":  # .v64: 16-bit byte-swapped
            d[0::2], d[1::2] = d[1::2], d[0::2]
        else:  # .n64: 32-bit little-endian
            d[0::4], d[1::4], d[2::4], d[3::4] = d[3::4], d[2::4], d[1::4], d[0::4]
        return bytes(d)
    return data


def of_rom(data, ext):
    """The file as it is, then (if different) its payload."""
    out, rom = [of_chunks("whole file", [data])], payload(data, ext)
    if rom is not data:
        out.append(of_chunks("whole ROM, without its header", [rom]))
    return out


def romset_fingerprint(entries):
    """libretro's set_fp1: CRC32 over the sorted, distinct CRC32s of all chips of a set."""
    crcs = sorted({e.crc for e in entries if e.size and e.crc is not None})
    return struct.pack(">I", zlib.crc32(b"".join(struct.pack(">I", c) for c in crcs))) if crcs else None


def _rechunk(chunks, step):
    buf = bytearray()
    for c in chunks:
        buf += c
        while len(buf) >= step:
            yield bytes(buf[:step])
            del buf[:step]
    if buf:
        yield bytes(buf)


def of_track(trk, wanted):
    """A data track as Redump's 'Track N.bin' (2352 bytes/sector, pregap included), for each
    plausible pregap that gives a size in `wanted` - so usually nothing is hashed at all."""
    if not trk.frames:
        return
    body = trk.frames * trk.stride
    if trk.mode == "DVD":
        if body in wanted:
            yield of_chunks("whole disc", trk.src.chunks(0, body))
        return
    raw = trk.stride in (2352, 2448) and trk.src.read(trk.start, 12) == readers.SYNC
    if not raw and (trk.stride == 2336 or not trk.mode.startswith("MODE1")):
        return  # MODE2 sectors cannot be rebuilt from their user data
    for size, gap in track_sizes(trk):
        if size not in wanted or (trk.lba is None and (gap or not raw)):
            continue
        yield of_chunks("whole data track" if raw else "whole data track, rebuilt",
                        _track_bytes(trk, raw, gap, body))


def track_sizes(trk):
    """[(size, pregap)]: rips often drop the pregap; 2 s and 3 s (PC Engine) are standard."""
    return [((g + trk.frames) * 2352, g) for g in dict.fromkeys((trk.pregap, 0, 150, 225))] if trk.frames else []


def _track_bytes(trk, raw, gap, body):
    if gap:
        silent = max(0, gap - 150)  # after audio, only the last 2 s of a longer pregap are data
        yield bytes(silent * 2352)
        yield readers.encode_mode1(bytes((gap - silent) * 2048), trk.lba + silent)
    lba = (trk.lba or 0) + gap
    for part in _rechunk(trk.src.chunks(trk.file_start, body), 2048 * trk.stride):
        if not raw:
            yield readers.encode_mode1(readers.cook(part, trk.stride), lba)
            lba += len(part) // trk.stride
        elif trk.stride == 2352:
            yield part
        else:  # CHD: drop the 96 subcode bytes
            yield b"".join(part[i:i + 2352] for i in range(0, len(part), trk.stride))
