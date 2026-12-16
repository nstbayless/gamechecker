"""Which system is a file for? Rules live in systems.json.

Every answer carries its strength: STRONG if the contents say so (a magic number, a disc
header, a boot file), WEAK if only the file extension does.
"""
import fnmatch
import json
import os
import re

from . import readers

STRONG, WEAK = 2, 1
_rules = None


def rules():
    global _rules
    if _rules is None:
        with open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "systems.json"), encoding="utf-8") as f:
            text = re.sub(r"^\s*//.*$", "", f.read(), flags=re.M)
        _rules = json.loads(text)["systems"]
    return _rules


def name_of(sid):
    return rules().get(sid, {}).get("name", sid)


def _magic(buf, rule):
    pat = rule["data"].encode("latin-1", "replace")
    return re.compile(pat, re.DOTALL).match(buf, int(rule.get("offset", 0))) is not None


def by_file(name, read):
    """(system id, strength) from the file rules, or (None, 0). read(n) -> first n bytes."""
    base, head, weak = os.path.basename(name).lower(), b"", None
    for sid, s in rules().items():
        for rule in s.get("files", []):
            if sid == "arcade" or not any(fnmatch.fnmatchcase(base, g) for g in rule["name"]):
                continue
            magic = rule.get("magic")
            if not magic:
                weak = weak or sid
                continue
            need = int(magic.get("offset", 0)) + 4096
            if len(head) < need:
                head = read(need)
            if _magic(head, magic):
                return sid, STRONG
    if not weak:
        return None, 0
    return weak, STRONG if _self_check(weak, read) else WEAK


def _self_check(sid, read):
    """Systems whose header is recognisable, but not at one fixed offset."""
    from . import headers
    if sid == "snes":
        return headers.snes_header(read(0x410200)) is not None
    if sid in ("sms", "gg"):
        return read(0x8000)[0x7FF0:0x7FF8] == b"TMR SEGA"
    if sid == "pokemini":
        return read(0x21AC)[0x21A4:] == b"NINTENDO"
    return False


def by_disc(disc):
    trk = disc.first("data")
    if not trk:
        return None, 0
    area = trk.sectors(0, 16)
    for sid, s in rules().items():
        iso, cd = s.get("iso", {}), s.get("cdrom")
        if "system" in iso and _magic(area, iso["system"]):
            return sid, STRONG
        for f in iso.get("files", []):
            content = readers.iso_read_file(trk, f["name"])
            if content is not None and ("magic" not in f or _magic(content, f["magic"])):
                return sid, STRONG
        if cd and _magic(trk.sectors(int(cd.get("sector", 0)), 1), cd):
            return sid, STRONG
    return None, 0
