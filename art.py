"""Where to download a game's pictures, from libretro's thumbnail and menu icon collections.

    gamechecker.artwork(game)         # addresses to try, best first; no network
    gamechecker.find_artwork(game)    # asks the server which exist

Pictures are filed under the game's exact database name. Where that release has none, those of
the same game's other releases are tried: the cover can then be another region's.
"""
import posixpath
import re
import urllib.error
import urllib.parse
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass

from . import identify as _identify, names
from .database import SYSTEMS
from .web import HEADERS

THUMBNAILS = "https://raw.githubusercontent.com/libretro-thumbnails/{system}/master/{folder}/{name}.png"
ICONS = "https://raw.githubusercontent.com/libretro/retroarch-assets/master/xmb/{theme}/png/{name}.png"
KINDS = {"boxart": "Named_Boxarts", "title_screen": "Named_Titles", "screenshot": "Named_Snaps", "logo": "Named_Logos"}
MAX_TRIES = 5


@dataclass
class Art:
    url: str
    release: str  # the release the picture is filed under


def artwork(game, db=None):
    """{"boxart": [Art, ...], "title_screen": ..., "screenshot": ..., "logo": ...}: likely
    addresses, best first. Some may not exist."""
    releases = _releases(game, db)
    return {kind: [Art(THUMBNAILS.format(system=urllib.parse.quote(system.replace(" ", "_")), folder=folder,
                                         name=_quote(name)), name) for system, name in releases]
            for kind, folder in KINDS.items()}


def find_artwork(game, db=None):
    """{"boxart": Art or None, ...}, checked with the server. Raises OSError if it cannot be reached."""
    def first(arts):
        for a in arts:
            url = _resolve(a.url)
            if url:
                return Art(url, a.release)
        return None
    found = artwork(game, db)
    with ThreadPoolExecutor(len(found)) as pool:
        return dict(zip(found, pool.map(first, found.values())))


def system_icons(system_id, theme="monochrome"):
    """RetroArch's menu icons: {"system": url, "game": url}, or {} for an unknown system.
    Themes include "monochrome", "automatic" and "flatui"."""
    name = "FBNeo - Arcade Games" if system_id == "arcade" else SYSTEMS.get(system_id, [None])[0]
    return {what: ICONS.format(theme=theme, name=_quote(name + suffix))
            for what, suffix in (("system", ""), ("game", "-content"))} if name else {}


def _quote(name):
    return urllib.parse.quote(re.sub(r'[&*/:`<>?\\|"]', "_", name))  # RetroArch's rule for file names


def _releases(game, db):
    """[(database, name)] to look under, best first."""
    if not game.name or not game.system.id:
        return []
    db = db or _identify.default_database()
    out = [(game.database, game.name)] if game.id and game.database != "RetroAchievements" else []
    region = game.region.split(", ") if game.region else []
    for title in filter(None, (game.based_on, game.name)):
        recs = [r for r in db.by_title(title, game.system.id) if r.name]
        recs.sort(key=lambda r: (r.name == game.based_on, names.compatible(r.regions, region),
                                 not names.is_variant(r.name), bool(set(r.regions) & {"USA", "World", "Europe"}),
                                 -len(names.tags(r.name))), reverse=True)
        out += [(r.database, r.name) for r in recs]
    return list(dict.fromkeys(out))[:MAX_TRIES]


def _resolve(url):
    """The address of the picture itself, or None. Duplicates are links: a text file holding
    the name of the real one."""
    for _ in range(3):
        try:
            with urllib.request.urlopen(urllib.request.Request(url, method="HEAD", headers=HEADERS), timeout=30) as r:
                if r.headers.get_content_type().startswith("image/"):
                    return url
            with urllib.request.urlopen(urllib.request.Request(url, headers=HEADERS), timeout=30) as r:
                target = r.read(1024).decode("utf-8", "replace").strip()
        except urllib.error.HTTPError as e:
            if e.code == 404:
                return None
            raise
        if not target.endswith(".png"):
            return None
        base, path = re.match(r"(https://[^/]+/[^/]+/[^/]+/[^/]+/)(.*)", url).groups()
        path = posixpath.normpath(posixpath.join(posixpath.dirname(path), urllib.parse.quote(target)))
        if path.startswith(".."):
            return None
        url = base + path
    return None
