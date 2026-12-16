"""identify(path) -> Game: what is this file, and how sure are we?

Evidence, strongest first:
  1. a SHA1/MD5 (or CRC32 and size) over all of the game's data        -> FOUND
  2. its header's product code and title, its file name, its size      -> UNSURE
The second kind is weighed together, so one wrong clue is outvoted by two good ones.
"""
import os
import shutil
from dataclasses import asdict, dataclass, field

from . import hashing, headers, names, readers, systems
from .database import Database

FOUND, UNSURE, NOT_FOUND = "found", "unsure", "not found"
MIN_HASHED = 1024  # a match on less data than this proves little
_NO_CODE = ("pce", "3do")  # discs without a product code: worth trying the track size


@dataclass
class System:
    id: str = None
    name: str = None
    certainty: str = NOT_FOUND


@dataclass
class Game:
    path: str
    certainty: str = NOT_FOUND
    id: str = None          # "system/name-slug" of the database entry; None if there is no exact entry
    system: System = field(default_factory=System)
    name: str = None        # full name as listed: "Silpheed (USA)"
    title: str = None       # without tags: "Silpheed"
    region: str = None      # "USA", "USA, Europe", ...
    tags: list = field(default_factory=list)          # other tags: "Rev 1", "Disc 2", "Beta"
    serial: str = None
    matched_by: list = field(default_factory=list)    # the evidence
    sha1: str = None        # of the game's data without any added header; None if not worked out
    matched_bytes: int = 0  # how much data a matching hash covers; 0 if there is none
    database: str = None
    metadata: dict = field(default_factory=dict)      # genre, developer, release year ...
    also_matches: list = field(default_factory=list)  # other entries the evidence fits
    notes: list = field(default_factory=list)

    def to_dict(self):
        return asdict(self)


class _File:
    """What is inside a path: a cartridge ROM, a disc, an arcade set, or something unknown."""

    def __init__(self, path):
        self.path, self.name = path, os.path.basename(path)
        self.stem, self.ext = os.path.splitext(self.name)
        self.ext = self.ext.lower()
        self.size = os.path.getsize(path)
        self.entries = self.disc = self.rom = self.system = self.member = None
        self.strength, self.notes = 0, []
        self._head = lambda n: readers.FileSrc(path).read(0, n)
        if self.ext in (".zip", ".7z"):
            self._open_archive()
        else:
            self._open_plain()

    def _open_archive(self):
        if self.ext == ".7z" and not shutil.which("7z"):
            self.notes.append("7z is not installed, so this archive was not opened")
        found = readers.archive_entries(self.path)
        if found is None and not self.notes:
            self.notes.append("the archive could not be read")
        self.entries = [e for e in found or [] if e.size]
        for e in self.entries[:200]:
            sid, strength = systems.by_file(e.name, e.read)
            if strength > self.strength:
                self.system, self.strength, self.member = sid, strength, e
        if self.member:
            self._head = self.member.read
            if self.member.size <= hashing.CART_MAX:
                self.rom = self.member.read(self.member.size)
        else:
            self._open_disc(readers.open_archive_disc(self.entries))

    def _open_plain(self):
        self.system, self.strength = systems.by_file(self.path, self._head)
        if self.ext == ".chd" and not shutil.which("chdman"):
            self.notes.append("chdman is not installed, so this disc was not opened")
        if self.strength < systems.STRONG and self.ext in readers.DISC_EXTS:
            self._open_disc(readers.open_disc(self.path))
        if self.ext not in (".cue", ".gdi", ".chd") and self.size <= hashing.CART_MAX:
            with open(self.path, "rb") as f:
                self.rom = f.read()

    def _open_disc(self, disc):
        self.disc = disc
        sid, strength = systems.by_disc(disc) if disc else (None, 0)
        if strength > self.strength:
            self.system, self.strength = sid, strength

    @property
    def rom_ext(self):
        return os.path.splitext(self.member.name)[1].lower() if self.member else self.ext

    def hashes(self, db):
        """Every hash worth looking up, best first. Large files are only hashed when the
        database has something of that size."""
        if self.rom is not None:
            yield from hashing.of_rom(self.rom, self.rom_ext)
        elif self.entries is None and self.ext not in (".cue", ".gdi", ".chd") and self.size in db.sizes:
            yield hashing.of_chunks("whole file", readers.FileSrc(self.path).chunks(0, self.size))
        for trk in self.disc.tracks if self.disc else ():
            if trk.kind == "data":
                yield from hashing.of_track(trk, db.sizes)
        for e in self.entries or ():  # e.g. a ROM with an unfamiliar extension
            if e is not self.member and e.crc is not None and e.size <= hashing.CART_MAX and any(
                    r.system != "arcade" for r in db.by_crc(e.crc.to_bytes(4, "big"), e.size)):
                yield hashing.of_chunks("whole file", e.stream())

    def header(self):
        if self.system in ("gc", "wii"):
            return headers.of_gc_wii(self._head(0x400))
        if self.disc and self.disc.first("data") and self.system:
            return headers.of_disc(self.system, self.disc)
        if self.rom is not None and self.system:
            return headers.of_rom(self.system, hashing.payload(self.rom, self.rom_ext))
        return headers.Header(None, None, None)


_db = None


def identify(path, db=None):
    """Raises OSError if the file cannot be read and DatabaseMissing if there is no index."""
    global _db
    if db is None:
        db = _db = _db or Database()
    f = _File(os.fspath(path))
    game = _by_contents(f, db) or _by_clues(f, db)
    game.notes = f.notes + game.notes
    return game


# --------------------------------------------------------------------------
# strong evidence
# --------------------------------------------------------------------------
def _by_contents(f, db):
    if f.entries:
        recs = db.by_fingerprint(hashing.romset_fingerprint(f.entries))
        if recs:
            return _game(f, recs, FOUND, ["crc32 of every chip in the set"],
                         matched_bytes=sum(e.size for e in f.entries))
    f.partial = f.sha1 = None
    for h in f.hashes(db):
        f.sha1 = h.sha1.hex()
        recs, how = db.by_hash(h)
        if how == "crc32":
            unsized = [r for r in recs if r.size is None]
            recs = [r for r in recs if r.size is not None]
            how = "crc32 and size"
            if unsized and not recs:
                f.partial = f.partial or (h, unsized, "crc32")
        if recs and h.size < MIN_HASHED:
            f.partial, recs = (h, recs, how), None
        if recs:
            game = _game(f, recs, FOUND, [f"{how} of the {h.label}"], sha1=h.sha1.hex(), matched_bytes=h.size)
            code = f.header().code if f.system else None
            _note_code_conflict(game, code, db.by_code(code, game.system.id) if code else [])
            return game
    return None


def _note_code_conflict(game, code, owners):
    if owners and names.key(game.name) not in {names.key(r.name) for r in owners}:
        game.notes.append(f"the header's product code {code} is listed for another game: {names.title(owners[0].name)}")


# --------------------------------------------------------------------------
# weak evidence
# --------------------------------------------------------------------------
def _by_clues(f, db):
    header, sid = f.header(), f.system
    clues = []  # (weight, description, records)
    if sid:
        # On a tie the first wins: the title, as a wrong product code goes unnoticed for longer.
        if header.title:
            clues.append((3, f"title in the header ({header.title})", db.by_title(header.title, sid)))
        if header.code:
            clues.append((3, f"product code in the header ({header.code})", db.by_code(header.code, sid)))
        by_name = [r for r in db.by_filename(f.name) if r.system == sid] or db.by_title(f.stem, sid)
        clues.append((2, "file name", by_name))
        if sid in _NO_CODE and f.disc and f.disc.first("data"):
            recs = [r for size, _ in hashing.track_sizes(f.disc.first("data")) for r in db.by_size(size, sid)]
            if len({r.name for r in recs}) == 1:
                clues.append((1, "size of the data track", recs))
    elif f.entries is not None:
        if not f.disc:
            clues.append((1, "file name of the arcade set",
                          [r for r in db.by_filename(f.stem + ".zip") if r.system == "arcade"]))
    else:
        recs = db.by_filename(f.name)
        clues.append((1, "file name", recs if len({(r.system, r.name) for r in recs}) == 1 else []))
    if f.partial:
        h, recs, how = f.partial
        clues.insert(0, (5, f"{how} only, of {h.size} bytes", recs))

    votes = {}  # title key -> [weight, descriptions, records]
    for weight, what, recs in clues:
        for k in dict.fromkeys(names.key(r.name) for r in recs if r.name):
            v = votes.setdefault(k, [0, [], []])
            v[0] += weight
            v[1].append(what)
            v[2] += [r for r in recs if r.name and names.key(r.name) == k]
    want = header.region.split(", ") if header.region else names.regions(f.name)
    extra = {"sha1": f.sha1}
    if f.partial:
        extra = {"sha1": f.partial[0].sha1.hex(), "matched_bytes": f.partial[0].size}
    if votes:
        rank = _ranking(f, want)
        order = [what for _, what, _ in clues]
        _, reasons, recs = max(votes.values(), key=lambda v: (v[0], -order.index(v[1][0]), max(map(rank, v[2]))))
        game = _game(f, recs, UNSURE, reasons, want, **extra)
        if header.code:
            _note_code_conflict(game, header.code, db.by_code(header.code, sid))
    elif header.title or f.partial:
        game = Game(f.path, UNSURE, region=header.region, serial=header.code, **extra)
        game.name = game.title = header.title or names.title(f.stem)
        game.matched_by = [f"title in the header ({header.title})"] if header.title else []
        game.notes.append("the database has no game with this title")
        game.system = _system(f)
    else:
        return Game(f.path, system=_system(f), sha1=f.sha1)
    if f.partial and clues[0][1] not in game.matched_by:
        game.matched_by.insert(0, clues[0][1])
    if f.partial:  # an entry that lists a CRC32 and facts about the game, but not its name
        game.metadata = game.metadata or _metadata(f.partial[1][0])
        game.database = game.database or f.partial[1][0].database
    elif f.system:
        game.notes.append("the contents match no known dump: possibly a hack, translation, bad dump or unlisted version")
    return game


# --------------------------------------------------------------------------
# results
# --------------------------------------------------------------------------
def _system(f):
    if not f.system:
        return System()
    return System(f.system, systems.name_of(f.system), FOUND if f.strength == systems.STRONG else UNSURE)


def _metadata(rec):
    return {k: v for k, v in rec.meta.items() if k not in ("region", "set_fp1", "set_fpm1", "rom_name")}


def _ranking(f, want):
    """Key function: how well an entry fits a file, among entries the evidence fits equally."""
    return lambda r: (r.system == f.system, names.compatible(r.regions, want), r.name == f.stem,
                      not names.is_variant(r.name or ""), bool(want) and set(r.regions) == set(want),
                      len(r.meta), -len(names.tags(r.name)))


def _game(f, recs, certainty, matched_by, want=None, **extra):
    want = names.regions(f.name) if want is None else want
    recs = sorted({r.id: r for r in recs if r.name or certainty == UNSURE}.values(),
                  key=_ranking(f, want), reverse=True)
    rec = recs[0]
    region = rec.regions or names.regions(f"({rec.meta.get('region', '')})")
    game = Game(f.path, certainty, f"{rec.system}/{names.slug(rec.name)}", name=rec.name,
                title=names.title(rec.name), serial=rec.serial, matched_by=matched_by,
                database=rec.database, metadata=_metadata(rec), **extra)
    if certainty == FOUND:
        game.system = System(rec.system, systems.name_of(rec.system), FOUND)
        if f.strength == systems.STRONG and f.system != rec.system:
            game.notes.append(f"the header looks like {systems.name_of(f.system)}")
    else:
        game.system = _system(f)
        if not f.system:
            game.system = System(rec.system, systems.name_of(rec.system), UNSURE)
        if not names.compatible(region, want):  # right game, but this release is not listed
            game.notes.append(f"closest entry is {rec.name}, but this one is for {', '.join(want)}")
            game.id = game.serial = None
            game.name, region = game.title, want
    # Differently written names of one release (DATs vary) are not worth listing.
    game.also_matches = list({(names.key(r.name), tuple(r.regions)): r.name for r in recs[::-1]
                              if (names.key(r.name), r.regions) != (names.key(rec.name), rec.regions)}.values())[:5]
    game.region = ", ".join(region) or None
    game.tags = [t for t in names.tags(game.name) if not names.regions(f"({t})")]
    return game
