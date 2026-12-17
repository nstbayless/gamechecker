"""libretro's game database (No-Intro, Redump, TOSEC, MAME, FBNeo ...) as one SQLite index.

`python -m gamechecker --update libretro` downloads libretro's prebuilt RDBs (~54 MB) and converts them
into a ~210 MB index; the download is deleted. The index is the one categorize.py uses, so
both share a single copy. $GAMECHECKER_DB overrides where it is.
"""
import email.utils
import json
import os
import re
import sqlite3
import sys
import urllib.request
import zipfile

from . import names
from .web import HEADERS

URL = "https://buildbot.libretro.com/assets/frontend/database-rdb.zip"
PATH = os.environ.get("GAMECHECKER_DB") or os.path.expanduser("~/.cache/rom-categorize/libretro.sqlite")
ARCADE = ("MAME", "FBNeo", "HBMAME", "Atomiswave", "Sega - Naomi", "Sega - Naomi 2")
SYSTEMS = {  # systems.json id -> database names
    "nes": ("Nintendo - Nintendo Entertainment System",),
    "fds": ("Nintendo - Family Computer Disk System",),
    "gb": ("Nintendo - Game Boy", "Nintendo - Game Boy Color"),
    "gba": ("Nintendo - Game Boy Advance",),
    "nds": ("Nintendo - Nintendo DS", "Nintendo - Nintendo DSi"),
    "snes": ("Nintendo - Super Nintendo Entertainment System", "Nintendo - Satellaview", "Nintendo - Sufami Turbo"),
    "n64": ("Nintendo - Nintendo 64", "Nintendo - Nintendo 64DD"),
    "vb": ("Nintendo - Virtual Boy",),
    "pokemini": ("Nintendo - Pokemon Mini",),
    "gc": ("Nintendo - GameCube",),
    "wii": ("Nintendo - Wii", "Nintendo - Wii (Digital)"),
    "32x": ("Sega - 32X",),
    "megadrive": ("Sega - Mega Drive - Genesis", "Sega - PICO"),
    "sms": ("Sega - Master System - Mark III",),
    "gg": ("Sega - Game Gear",),
    "sg1000": ("Sega - SG-1000",),
    "a2600": ("Atari - 2600",),
    "a7800": ("Atari - 7800",),
    "lynx": ("Atari - Lynx",),
    "jaguar": ("Atari - Jaguar",),
    "ws": ("Bandai - WonderSwan", "Bandai - WonderSwan Color"),
    "ngp": ("SNK - Neo Geo Pocket", "SNK - Neo Geo Pocket Color"),
    "pce": ("NEC - PC Engine - TurboGrafx 16", "NEC - PC Engine SuperGrafx", "NEC - PC Engine CD - TurboGrafx-CD"),
    "psx": ("Sony - PlayStation",),
    "ps2": ("Sony - PlayStation 2",),
    "psp": ("Sony - PlayStation Portable", "Sony - PlayStation Portable (PSN)"),
    "saturn": ("Sega - Saturn",),
    "segacd": ("Sega - Mega-CD - Sega CD",),
    "dreamcast": ("Sega - Dreamcast",),
    "3do": ("The 3DO Company - 3DO",),
}
_SKIP = {"name", "rom_name", "size", "crc", "md5", "sha1", "serial"}
_SCHEMA = """
PRAGMA journal_mode=OFF; PRAGMA synchronous=OFF;
CREATE TABLE sys(id INTEGER PRIMARY KEY, name TEXT);
CREATE TABLE rec(id INTEGER PRIMARY KEY, sys INTEGER, name TEXT, rom_name TEXT,
                 size INTEGER, serial TEXT, meta TEXT);
CREATE TABLE h(v BLOB, k INTEGER, rec INTEGER, PRIMARY KEY(v,k,rec)) WITHOUT ROWID;
CREATE TABLE ser(v TEXT, rec INTEGER, PRIMARY KEY(v,rec)) WITHOUT ROWID;
CREATE TABLE nm(v TEXT, rec INTEGER, PRIMARY KEY(v,rec)) WITHOUT ROWID;
"""  # h.k: 0 CRC32, 1 MD5 (only if there is no SHA1), 2 SHA1


class DatabaseMissing(Exception):
    pass


class Record:
    """One dump listed in the database."""

    def __init__(self, database, row):
        self.id, sid, self.name, self.rom_name, self.size, self.serial, meta = row
        self.database = database.sysnames[sid]
        self.meta = json.loads(meta) if meta else {}
        self.system = database.system_of.get(self.database) or (
            "arcade" if self.database.startswith(ARCADE) else names.slug(self.database))
        self.regions = names.regions(self.name)


class Database:
    def __init__(self, path=None):
        path = path or PATH
        if not os.path.exists(path):
            raise DatabaseMissing(f"no game database at {path}; run: uv run --with msgpack python -m gamechecker --update libretro")
        self.con = sqlite3.connect(f"file:{path}?mode=ro", uri=True)
        self.sysnames = dict(self.con.execute("SELECT id, name FROM sys"))
        self.system_of = {db: sid for sid, dbs in SYSTEMS.items() for db in dbs}
        self._sizes = self._prints = None
        self._codes, self._titles = {}, {}

    def _records(self, where, args=()):
        return [Record(self, row) for row in self.con.execute(
            "SELECT rec.id, sys, name, rom_name, size, serial, meta FROM rec WHERE id IN (" + where + ")", args)]

    def by_hash(self, h):
        """(records, "sha1" | "md5" | "crc32") for a hashing.Hashes."""
        for kind, value, how in ((2, h.sha1, "sha1"), (1, h.md5, "md5")):
            recs = self._records("SELECT rec FROM h WHERE k=? AND v=?", (kind, value))
            if recs:
                return recs, how
        return [r for r in self.by_crc(h.crc, h.size) if not self._has_strong_hash(r)], "crc32"

    def _has_strong_hash(self, rec):
        """The CRC32 agrees but the record's own SHA1/MD5 was not found: a different file."""
        return bool(self.con.execute("SELECT 1 FROM h WHERE k>0 AND rec=? LIMIT 1", (rec.id,)).fetchone())

    def by_crc(self, crc, size):
        return [r for r in self._records("SELECT rec FROM h WHERE k=0 AND v=?", (crc,)) if r.size in (None, size)]

    def by_filename(self, filename):
        stem = os.path.splitext(filename)[0]
        return self._records("SELECT rec FROM nm WHERE v=?", (filename.lower(),)) or \
            self._records("SELECT id FROM rec WHERE name=?", (stem,))

    def by_fingerprint(self, fp):
        """Arcade set whose chips all match (see hashing.romset_fingerprint)."""
        if self._prints is None:
            self._prints = {}
            for rid, meta in self.con.execute("SELECT id, meta FROM rec WHERE meta LIKE '%\"set_fp1\"%'"):
                value = json.loads(meta)["set_fp1"]
                self._prints.setdefault(value.encode("latin-1", "replace"), []).append(rid)
        return [r for i in self._prints.get(fp, ()) for r in self._records("?", (i,))]

    @property
    def sizes(self):
        """{size in bytes: number of dumps}: lets huge files skip hashing when it is hopeless."""
        if self._sizes is None:
            self._sizes = dict(self.con.execute(
                "SELECT size, count(*) FROM rec WHERE size IS NOT NULL GROUP BY size"))
        return self._sizes

    def by_size(self, size, sid):
        return [r for r in self._records("SELECT id FROM rec WHERE size=?", (size,)) if r.system == sid]

    def _load(self, sid):
        if sid in self._codes:
            return
        codes, titles = {}, {}
        ids = [i for i, n in self.sysnames.items() if n in SYSTEMS.get(sid, ())]
        for rid, name, serial in self.con.execute(
                f"SELECT id, name, serial FROM rec WHERE sys IN ({','.join('?' * len(ids))})", ids):
            for c in _code_keys(serial):
                codes.setdefault(c, []).append(rid)
            if name and not names.is_unofficial(name):  # their titles imitate the real game's
                titles.setdefault(names.key(name), []).append(rid)
        self._codes[sid], self._titles[sid] = codes, titles

    def by_code(self, code, sid):
        self._load(sid)
        for c in _code_keys(code):
            if c in self._codes[sid]:
                return [r for i in self._codes[sid][c] for r in self._records("?", (i,))]
        return []

    def by_title(self, title, sid):
        """Same title; or, as headers cut titles short, the only title that starts with it."""
        self._load(sid)
        k, titles = names.key(title), self._titles[sid]
        if len(k) < 3:
            return []
        if k not in titles:
            longer = [t for t in titles if t.startswith(k)] if len(k) >= 7 else []
            if len(longer) != 1:
                return []
            k = longer[0]
        return [r for i in titles[k] for r in self._records("?", (i,))]


def _code_keys(code):
    """Forms under which a product code is looked up, most specific first. Databases vary:
    'MK-4419-00', '4419'; 'CGB-BXTJ-JPN', 'BXTJ'; 'RVL-RMCE-USA', 'RMCE01'."""
    if not code:
        return []
    code = code.upper().strip()
    out = [code]
    m = re.match(r"(?:DMG|CGB|AGB|NTR|TWL|NUS|SNS|SNSP|SHVC|RVL|(?:DL-)?DOL)-([A-Z0-9]{4})(?:-|$)", code)
    if m:
        out.append(m[1])
    elif re.fullmatch(r"[A-Z0-9]{4}\d[A-Z0-9]", code):
        out.append(code[:4])  # GameCube/Wii disc ID: game code + publisher
    bare = re.sub(r"-\d\d$", "", re.sub(r"^MK-?", "", code))
    out += [re.sub(r"-\d\d$", "", code), bare]
    return list(dict.fromkeys(out))


def update(path=None):
    """(Re)build the index. Needs msgpack and ~270 MB of disk while it runs."""
    try:
        import msgpack
    except ImportError:
        raise ImportError("updating the libretro database needs the msgpack package") from None
    path = path or PATH
    os.makedirs(os.path.dirname(path), exist_ok=True)
    archive, part = path + ".download", path + ".part"
    text = lambda v: v.decode("latin-1") if isinstance(v, bytes) else v  # noqa: E731
    try:
        print(f"downloading {URL} ...", file=sys.stderr)
        req = urllib.request.Request(URL, headers=HEADERS)
        with urllib.request.urlopen(req, timeout=120) as r, open(archive, "wb") as f:
            date = r.headers.get("Last-Modified")
            while chunk := r.read(1 << 20):
                f.write(chunk)
        if os.path.exists(part):
            os.remove(part)
        con, rid = sqlite3.connect(part), 0
        con.executescript(_SCHEMA)
        with zipfile.ZipFile(archive) as zf:
            for sid, name in enumerate(n for n in zf.namelist() if n.endswith(".rdb")):
                con.execute("INSERT INTO sys VALUES(?,?)", (sid, os.path.splitext(os.path.basename(name))[0]))
                data = zf.read(name)  # 'RARCHDB\0', u64 BE offset of the trailer, msgpack maps
                up = msgpack.Unpacker(raw=False)
                up.feed(memoryview(data)[16:int.from_bytes(data[8:16], "big")])
                for r in up:
                    if not isinstance(r, dict):
                        continue
                    rid += 1
                    serial = text(r.get("serial"))
                    meta = {k: text(v) for k, v in r.items() if k not in _SKIP}
                    if meta.get("description") == r.get("name"):
                        meta.pop("description", None)
                    con.execute("INSERT INTO rec VALUES(?,?,?,?,?,?,?)",
                                (rid, sid, r.get("name"), r.get("rom_name"), r.get("size"), serial,
                                 json.dumps(meta, ensure_ascii=False, separators=(",", ":")) if meta else None))
                    for kind, v in ((0, r.get("crc")), (2, r.get("sha1")), (1, not r.get("sha1") and r.get("md5"))):
                        if v:
                            con.execute("INSERT OR IGNORE INTO h VALUES(?,?,?)", (v, kind, rid))
                    if serial:
                        con.execute("INSERT OR IGNORE INTO ser VALUES(?,?)", (serial.upper(), rid))
                    if r.get("rom_name"):
                        con.execute("INSERT OR IGNORE INTO nm VALUES(?,?)", (r["rom_name"].lower(), rid))
        con.commit()
        con.close()
        if date:  # so that the file's date says which version it is
            when = email.utils.parsedate_to_datetime(date).timestamp()
            os.utime(part, (when, when))
        os.replace(part, path)
    finally:
        for p in (archive, part):
            if os.path.exists(p):
                os.remove(p)
    print(f"{rid} dumps, {os.path.getsize(path) / 1e6:.0f} MB at {path}", file=sys.stderr)
