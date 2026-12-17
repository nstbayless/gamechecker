"""Where the databases come from, whether there are newer ones, and fetching them.

    for s in gamechecker.sources(): print(s.name, s.url, s.installed, s.update_available())
    gamechecker.update()                  # all of them, or gamechecker.update("retroachievements")
"""
import datetime
import email.utils
import os
import urllib.request
from dataclasses import dataclass

from . import database, identify as _identify, retroachievements
from .web import HEADERS


@dataclass
class Source:
    id: str
    name: str
    url: str       # what update() downloads; for RetroAchievements one address per system
    homepage: str
    path: str      # where the converted database is kept
    required: bool

    @property
    def installed(self):
        """Date of the installed copy (a datetime), or None if there is none."""
        if not os.path.exists(self.path):
            return None
        return datetime.datetime.fromtimestamp(os.path.getmtime(self.path), datetime.timezone.utc)

    def update_available(self):
        """Asks the server. None if it does not say how new its copy is (RetroAchievements)."""
        if not self.installed:
            return True
        if self.id != "libretro":
            return None
        req = urllib.request.Request(self.url, method="HEAD", headers=HEADERS)
        with urllib.request.urlopen(req, timeout=30) as r:
            date = r.headers.get("Last-Modified")
        return email.utils.parsedate_to_datetime(date) > self.installed if date else None


def sources():
    return [
        Source("libretro", "libretro database (No-Intro, Redump, TOSEC, MAME, FBNeo)", database.URL,
               "https://github.com/libretro/libretro-database", database.PATH, True),
        Source("retroachievements", "RetroAchievements hash library",
               retroachievements.URL.replace("{}", "{what}", 1).replace("{}", "{console}", 1),
               "https://retroachievements.org", retroachievements.PATH, False)]


def update(source=None):
    """Download and convert one source by id, or all. The old copy stays until the new one is
    complete. libretro's needs the msgpack package."""
    todo = {"libretro": database.update, "retroachievements": retroachievements.update}
    if source is not None and source not in todo:
        raise ValueError(f"unknown source {source!r}; there are: {', '.join(todo)}")
    for name in [source] if source else todo:
        todo[name]()
    _identify.forget_databases()
