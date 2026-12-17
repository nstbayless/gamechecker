"""RetroAchievements' list of known files: strong on hacks, translations and homebrew, which
No-Intro and Redump leave out. It has a title for each, but no region or revision.

`python -m gamechecker --update retroachievements` fetches it (a few MB); without it gamechecker works as before.
The hashes follow rcheevos' rules (src/rhash): the MD5 of a whole cartridge, but for DS games
and discs only of the parts that start the game. Disc systems whose rules are not implemented
here (PlayStation, Dreamcast, GameCube ...) are left out, as is arcade, where it is just the
MD5 of the file name.
"""
import hashlib
import json
import os
import re
import sqlite3
import sys
import time
import urllib.request
from dataclasses import dataclass

from .database import PATH as _DB_PATH
from .web import HEADERS

URL = "https://retroachievements.org/dorequest.php?r={}&c={}"
PATH = os.environ.get("GAMECHECKER_RA_DB") or os.path.join(os.path.dirname(_DB_PATH), "retroachievements.sqlite")
CONSOLES = {  # RetroAchievements' number -> systems.json id
    1: "megadrive", 2: "n64", 3: "snes", 4: "gb", 5: "gba", 6: "gb", 7: "nes", 8: "pce", 9: "segacd", 10: "32x",
    11: "sms", 13: "lynx", 14: "ngp", 15: "gg", 17: "jaguar", 18: "nds", 24: "pokemini", 25: "a2600", 28: "vb",
    33: "sg1000", 39: "saturn", 51: "a7800", 53: "ws", 76: "pce", 78: "nds", 81: "fds",
}
CART_MAX = 64 << 20  # rcheevos hashes no more than this of a cartridge


@dataclass
class Entry:
    id: int
    system: str
    title: str          # "Mega Man X: Hard-Type"
    other_titles: list  # the same game's names elsewhere
    tags: list          # "Hack", "Homebrew", "Prototype", "Subset - Bonus" ...
    what: str           # what the hash covers
    size: int
    whole: bool         # all of the game's data, or just its start-up parts


class RetroAchievements:
    def __init__(self, path=None):
        path = path or PATH
        self.con = sqlite3.connect(f"file:{path}?mode=ro", uri=True) if os.path.exists(path) else None

    def lookup(self, md5, what, size, whole):
        row = self.con and self.con.execute(
            "SELECT game.id, console, title FROM hash JOIN game ON game.id = hash.game WHERE md5=?", (md5,)).fetchone()
        if not row:
            return None
        tags = re.findall(r"~([^~]+)~", row[2]) + re.findall(r"\[([^\]]+)\]", row[2])
        titles = [t.strip() for t in re.sub(r"~[^~]+~|\[[^\]]+\]", "", row[2]).split(" | ")]
        return Entry(row[0], CONSOLES[row[1]], titles[0], titles[1:], tags, what, size, whole)


def rom_hashes(data):
    """[(md5, what, size)] of a cartridge, where rcheevos strips more or less than hashing.payload."""
    if len(data) > CART_MAX:
        return []
    return [(hashlib.md5(data[n:]).digest(), "whole ROM, without its header", len(data) - n)
            for n, yes in ((16, data[:4] == b"NES\x1a"), (512, len(data) % 0x2000 == 512)) if yes]


def startup_hash(system, read, disc):
    """(md5, what, size) over the parts that start a DS or disc game, or None.
    read(offset, n) -> bytes of the cartridge."""
    parts, what = [], "program code and header"
    if system == "nds":
        head = read(0, 0x200)
        if len(head) < 0x200:
            return None
        at = [int.from_bytes(head[i:i + 4], "little") for i in (0x20, 0x2C, 0x30, 0x3C, 0x68)]
        if at[1] + at[3] > 16 << 20:
            return None
        parts = [head[:0x160], read(at[0], at[1]), read(at[2], at[3]), read(at[4], 0xA00).ljust(0xA00, b"\0")]
    elif disc and disc.first("data"):
        trk = disc.first("data")
        if system in ("segacd", "saturn"):
            parts, what = [trk.sectors(0, 1)[:512]], "disc header"
        elif system == "pce":
            head = trk.sectors(1, 1)
            if head[32:55] == b"PC Engine CD-ROM SYSTEM":
                parts = [head[106:128], trk.sectors(int.from_bytes(head[:3], "big"), head[3])]
    data = b"".join(parts)
    return (hashlib.md5(data).digest(), what, len(data)) if data else None


def update(path=None):
    path = path or PATH
    os.makedirs(os.path.dirname(path), exist_ok=True)
    part = path + ".part"

    def get(what, console):
        req = urllib.request.Request(URL.format(what, console), headers=HEADERS)
        with urllib.request.urlopen(req, timeout=60) as r:
            return json.load(r)
    try:
        if os.path.exists(part):
            os.remove(part)
        con = sqlite3.connect(part)
        con.executescript("CREATE TABLE game(id INTEGER PRIMARY KEY, console INTEGER, title TEXT);"
                          "CREATE TABLE hash(md5 BLOB PRIMARY KEY, game INTEGER) WITHOUT ROWID;")
        for n, console in enumerate(CONSOLES, 1):
            print(f"\rRetroAchievements: system {n} of {len(CONSOLES)}", end="", file=sys.stderr)
            titles, hashes = get("gameslist", console)["Response"], get("hashlibrary", console)["MD5List"]
            titles = {int(i): t for i, t in titles.items() if not t.startswith("~Z~")} if titles else {}  # ~Z~: withdrawn
            con.executemany("INSERT OR IGNORE INTO game VALUES(?,?,?)", ((i, console, t) for i, t in titles.items()))
            con.executemany("INSERT OR IGNORE INTO hash VALUES(?,?)",
                            ((bytes.fromhex(h), g) for h, g in (hashes or {}).items() if g in titles))
            time.sleep(0.5)  # their server is a volunteer project
        count = con.execute("SELECT count(*) FROM hash").fetchone()[0]
        con.commit()
        con.close()
        os.replace(part, path)
    finally:
        if os.path.exists(part):
            os.remove(part)
    print(f"\n{count} files, {os.path.getsize(path) / 1e6:.0f} MB at {path}", file=sys.stderr)
