"""What a game says about itself: title, product code and region from its own header.

This is weak evidence. Hacks and translations keep the original's header, titles are
often cut short, and codes can be plain wrong (Silpheed (USA) carries Double Switch's).
"""
import re
import struct
from collections import namedtuple

from . import readers

Header = namedtuple("Header", "title code region")  # each may be None
_LETTER = {"E": "USA", "J": "Japan", "P": "Europe", "D": "Germany", "F": "France", "S": "Spain", "I": "Italy",
           "K": "Korea", "U": "Australia", "H": "Netherlands", "C": "China"}
_SNES = {0: "Japan", 1: "USA", 2: "Europe", 3: "Scandinavia", 6: "France", 7: "Netherlands", 8: "Spain",
         9: "Germany", 10: "Italy", 11: "China", 13: "Korea", 15: "Canada", 16: "Brazil", 17: "Australia"}
_SEGA = {"J": "Japan", "U": "USA", "E": "Europe"}
_SONY = {"SLUS": "USA", "SCUS": "USA", "SLES": "Europe", "SCES": "Europe", "SLPS": "Japan", "SLPM": "Japan",
         "SCPS": "Japan", "PAPX": "Japan", "SCAJ": "Asia", "SLKA": "Korea", "SCKA": "Korea", "ULUS": "USA",
         "UCUS": "USA", "ULES": "Europe", "UCES": "Europe", "ULJM": "Japan", "ULJS": "Japan", "UCJS": "Japan"}
_PLACEHOLDERS = {"sample program", "game title", "no name", "untitled"}


def _text(b, encoding="shift_jis"):
    s = b.split(b"\0")[0].decode(encoding, "ignore")
    s = re.sub(r"\s+", " ", "".join(c for c in s if c.isprintable())).strip()
    return None if len(s) < 2 or s.lower() in _PLACEHOLDERS else s


def _sega_regions(b):
    """'JUE'-style letters, or the later single hex digit (bit 0 Japan, 2 USA, 3 Europe)."""
    s = b.decode("latin-1").strip(" \0")
    if re.fullmatch(r"[0-9A-DF]", s):
        n = int(s, 16)
        got = [r for bit, r in ((1, "Japan"), (4, "USA"), (8, "Europe")) if n & bit]
    else:
        got = [_SEGA[c] for c in s if c in _SEGA]
    return ", ".join(dict.fromkeys(got)) or None


def snes_header(rom):
    """The 32-byte header at whichever of the standard places has a valid checksum pair
    (also looked for 512 bytes further on, in case there is a copier header)."""
    for at in (0x7FC0, 0xFFC0, 0x40FFC0, 0x81C0, 0x101C0, 0x4101C0):
        h = rom[at:at + 32]
        if len(h) == 32 and struct.unpack("<H", h[28:30])[0] ^ struct.unpack("<H", h[30:32])[0] == 0xFFFF:
            return h
    return None


def of_rom(sid, rom):
    """Header of a cartridge image (already without copier header, native byte order)."""
    none = Header(None, None, None)
    if sid == "gb" and len(rom) >= 0x150:
        cgb = rom[0x143] & 0x80
        # 0x14A says "Japan" or "elsewhere", but homebrew leaves it at 0 = Japan: no use.
        return Header(_text(rom[0x134:0x13F if cgb else 0x144]), _code(rom[0x13F:0x143]) if cgb else None, None)
    if sid == "gba" and len(rom) >= 0xC0:
        return _nintendo(rom[0xA0:0xAC], rom[0xAC:0xB0])
    if sid == "nds" and len(rom) >= 0x200:
        return _nintendo(rom[0:12], rom[12:16])
    if sid == "n64" and rom[:1] == b"\x80":
        return _nintendo(rom[0x20:0x34], rom[0x3B:0x3F])
    if sid == "snes":
        h = snes_header(rom)
        return Header(_text(h[:21]), None, _SNES.get(h[25])) if h else none
    if sid == "vb" and len(rom) >= 0x220 and _code(rom[-0x205:-0x201]):
        return _nintendo(rom[-0x220:-0x20C], rom[-0x205:-0x201])
    if sid == "pokemini" and rom[0x21A4:0x21AC] == b"NINTENDO":
        return _nintendo(rom[0x21B0:0x21BC], rom[0x21AC:0x21B0])
    if sid in ("megadrive", "32x") and rom[0x100:0x104] == b"SEGA":
        return Header(_text(rom[0x150:0x180]) or _text(rom[0x120:0x150]), _sega_code(rom[0x180:0x18E]),
                      _sega_regions(rom[0x1F0:0x1F3]))
    if sid == "ngp" and b"BY SNK" in rom[:28]:
        return Header(_text(rom[0x24:0x30]), None, None)
    return none


def of_gc_wii(head):
    """GameCube/Wii disc header, also inside .rvz/.wia and .wbfs. head: first 0x400 bytes."""
    at = 0x58 if head[:3] in (b"RVZ", b"WIA") else 0x200 if head[:4] == b"WBFS" else 0
    h = head[at:at + 0x80]
    if not re.match(rb"[A-Z0-9]{6}", h):
        return Header(None, None, None)
    return Header(_text(h[0x20:]), h[:6].decode(), _LETTER.get(chr(h[3])))


def of_disc(sid, disc):
    trk = disc.first("data")
    area = trk.sectors(0, 1) if trk else b""
    if sid == "saturn":
        return Header(_text(area[0x60:0xD0]), _sega_code(area[0x20:0x2A]),
                      ", ".join(_SEGA[c] for c in area[0x40:0x50].decode("latin-1") if c in _SEGA) or None)
    if sid == "dreamcast":
        return Header(_text(area[0x80:0x100]), _sega_code(area[0x40:0x4A]), _sega_regions(area[0x30:0x38]))
    if sid == "segacd":
        return Header(_text(area[0x150:0x180]) or _text(area[0x120:0x150]), _sega_code(area[0x180:0x18E]),
                      _sega_regions(area[0x1F0:0x1F3]))
    if sid == "pce":
        return Header(_text(trk.sectors(1, 1)[106:128]), None, None)
    if sid in ("psx", "ps2"):
        m = re.search(rb"([A-Z]{4})[_\-](\d{3})\.(\d{2})", readers.iso_read_file(trk, "SYSTEM.CNF", 4096) or b"")
        return Header(None, (m[1] + b"-" + m[2] + m[3]).decode(), _SONY.get(m[1].decode())) if m \
            else Header(None, None, None)
    if sid == "psp":
        sfo = _sfo(readers.iso_read_file(trk, "PSP_GAME/PARAM.SFO", 1 << 16) or b"")
        code = re.sub(r"^([A-Z]{4})(\d{5})$", r"\1-\2", sfo.get("DISC_ID", "")) or None
        return Header(sfo.get("TITLE"), code, _SONY.get((code or "")[:4]))
    return Header(None, None, None)


def _code(b):
    return b.decode() if re.fullmatch(rb"[A-Z0-9]{4}", b) else None


def _nintendo(title, code):
    code = _code(code)
    return Header(_text(title), code, _LETTER.get(code[3]) if code else None)


def _sega_code(b):
    """'GM MK-4419 -00' -> 'MK-4419'"""
    m = re.match(r"(?:(?:GM|AI|OS|BR)\s+)?([A-Z0-9][A-Z0-9\-]*?)\s*(?:-(?:\d\d)?)?$",
                 b.decode("latin-1").split("\0")[0].split("\1")[0].strip())
    return m[1] if m and len(m[1]) > 2 else None


def _sfo(sfo):
    out = {}
    if sfo[:4] == b"\x00PSF" and len(sfo) >= 20:
        keys, data, n = struct.unpack("<III", sfo[8:20])
        for i in range(min(n, 64)):
            e = sfo[20 + i * 16:36 + i * 16]
            if len(e) < 16:
                break
            ko, fmt, ln, _, do = struct.unpack("<HHIII", e)
            if fmt == 0x0204:
                out[sfo[keys + ko:].split(b"\0")[0].decode("latin-1")] = \
                    sfo[data + do:data + do + ln].split(b"\0")[0].decode("utf-8", "replace").strip()
    return out
