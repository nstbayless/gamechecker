"""Python binding of the gamechecker library (ctypes; no compiler needed).

    import gamechecker
    with gamechecker.GameChecker() as gc:
        game = gc.identify("Super Mario Land (World).gb")
        print(game["certainty"], game["system"]["id"], game["name"])

The library is found through $GAMECHECKER_LIB, next to this file, or the system's search path.
Results are dicts (see include/gamechecker.h for the fields).
"""
import ctypes
import ctypes.util
import json
import os
import sys

__all__ = ["GameChecker", "GameCheckerError", "system_icons", "sources", "update", "update_available", "list_roms", "version",
           "set_retroachievements_key", "has_retroachievements_key"]


class GameCheckerError(OSError):
    pass


def _load():
    names = {"win32": "gamechecker.dll", "darwin": "libgamechecker.dylib"}
    name = names.get(sys.platform, "libgamechecker.so")
    for path in (os.environ.get("GAMECHECKER_LIB"), os.path.join(os.path.dirname(os.path.abspath(__file__)), name),
                 ctypes.util.find_library("gamechecker")):
        if path and (os.path.exists(path) or os.path.basename(path) == path):
            try:
                return ctypes.CDLL(path)
            except OSError:
                continue
    raise GameCheckerError(f"cannot find {name}: set GAMECHECKER_LIB to its path")


_lib = _load()
_P, _S = ctypes.c_void_p, ctypes.c_char_p
_ERR = ctypes.POINTER(ctypes.c_void_p)
for _name, _args, _ret in [
    ("gamechecker_open", [_S, _S, _ERR], _P), ("gamechecker_close", [_P], None),
    ("gamechecker_identify_json", [_P, _S, _ERR], _P), ("gamechecker_artwork_json", [_P, _S, _ERR], _P),
    ("gamechecker_find_artwork_json", [_P, _S, _ERR], _P), ("gamechecker_system_icons_json", [_S, _S], _P),
    ("gamechecker_sources_json", [_S, _S], _P), ("gamechecker_update_available", [_S, _S, _S, _ERR], ctypes.c_int),
    ("gamechecker_update", [_S, _S, _S, _ERR], ctypes.c_int), ("gamechecker_list_roms_json", [_S, _ERR], _P),
    ("gamechecker_string_free", [_P], None), ("gamechecker_version", [], _S),
    ("gamechecker_set_retroachievements_key", [_S], None), ("gamechecker_has_retroachievements_key", [], ctypes.c_int),
]:
    _f = getattr(_lib, _name)
    _f.argtypes, _f.restype = _args, _ret


def _arg(s):
    return None if s is None else os.fsencode(s)


def _take(p):
    """Copy and free a string the library returned."""
    if not p:
        return None
    try:
        return ctypes.string_at(p).decode("utf-8")
    finally:
        _lib.gamechecker_string_free(p)


def _call(fn, *args, parse=True):
    err = ctypes.c_void_p()
    out = fn(*args, ctypes.byref(err))
    if err.value:
        raise GameCheckerError(_take(err.value))
    return json.loads(_take(out)) if parse else out


class GameChecker:
    """The databases, open. db, ra: paths, or None for the default places."""

    def __init__(self, db=None, ra=None):
        self._h = _call(_lib.gamechecker_open, _arg(db), _arg(ra), parse=False)

    def close(self):
        if self._h:
            _lib.gamechecker_close(self._h)
            self._h = None

    __del__ = close

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.close()

    def _handle(self):
        if not self._h:
            raise GameCheckerError("the GameChecker is closed")
        return self._h

    def identify(self, path):
        """What a file is: a dict with certainty, id, system, name, region, ..."""
        return _call(_lib.gamechecker_identify_json, self._handle(), os.fsencode(path))

    def artwork(self, game):
        """{"boxart": [{"url", "release"}, ...], ...}: likely addresses, without using the network."""
        return _call(_lib.gamechecker_artwork_json, self._handle(), json.dumps(game).encode())

    def find_artwork(self, game):
        """{"boxart": {"url", "release"} or None, ...}, checked with the server."""
        return _call(_lib.gamechecker_find_artwork_json, self._handle(), json.dumps(game).encode())


def system_icons(system_id, theme="monochrome"):
    return json.loads(_take(_lib.gamechecker_system_icons_json(system_id.encode(), theme.encode())))


def sources(db=None, ra=None):
    return json.loads(_take(_lib.gamechecker_sources_json(_arg(db), _arg(ra))))


def update_available(source_id, db=None, ra=None):
    """True, False, or None if the server does not say."""
    n = _call(_lib.gamechecker_update_available, source_id.encode(), _arg(db), _arg(ra), parse=False)
    return None if n < 0 else bool(n)


def update(source_id=None, db=None, ra=None):
    """Download and convert "libretro", "retroachievements", "retroachievements-hubs" (series and
    genres; needs set_retroachievements_key), or all (None; the hubs only if a key is set)."""
    _call(_lib.gamechecker_update, _arg(source_id), _arg(db), _arg(ra), parse=False)


def set_retroachievements_key(key):
    """The RetroAchievements web API key (from your RetroAchievements settings page), needed only to
    download "retroachievements-hubs". Kept for this process, never saved; None or "" forgets it,
    falling back to $GAMECHECKER_RA_KEY."""
    _lib.gamechecker_set_retroachievements_key(_arg(key))


def has_retroachievements_key():
    return bool(_lib.gamechecker_has_retroachievements_key())


def list_roms(folder):
    return _call(_lib.gamechecker_list_roms_json, os.fsencode(folder))


def version():
    return _lib.gamechecker_version().decode()
