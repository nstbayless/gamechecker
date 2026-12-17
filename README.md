# gamechecker

Identifies game ROMs and disc images: which game, which system, which region, and how sure it is.

```python
import gamechecker
game = gamechecker.identify("Silpheed (USA).chd")
game.certainty      # "found" | "unsure" | "not found"
game.id             # "segacd/silpheed-usa"
game.name           # "Silpheed (USA)"
game.region         # "USA"
game.system.id, game.system.certainty   # "segacd", "found"
game.to_dict()      # everything, JSON-ready
```

```sh
python3 -m gamechecker FILE_OR_FOLDER...          # one line per game
python3 -m gamechecker --json FILE_OR_FOLDER...   # full results, one JSON object per line
```

## Certainty

| | Means |
|---|---|
| `found` | A hash over all of the game's data is in the database: SHA1 or MD5, or CRC32 with the size. libretro's database comes first, then RetroAchievements'. For a disc that is its whole data track, for an arcade set every chip. Added headers and junk at the end are ignored. |
| `unsure` | No hash matched. The name comes from weaker clues: title and product code in the header, a RetroAchievements hash of only the start-up parts (DS games and discs), file name, data track size. Often a hack, translation or bad dump of the named game. |
| `not found` | No clue led anywhere. The system may still be known. |

`system.certainty` is separate: `found` if the contents show the system (or a hash matched), `unsure`
if only the file extension or an arcade set's name does.

Clues are weighed together: start-up hash 4 points, title and product code 3 each, file name 2, size 1; the title wins a
tie. So Silpheed is recognised even though its disc carries Double Switch's product code.

## Fields

- `id` is `system/name-in-the-database`. It does not depend on the container (zip, chd, cue ...), but it
  can change if the database renames a game; use `sha1` where that matters. Games only RetroAchievements
  has get `system/ra-NUMBER`. It is `null` if the exact release is in neither.
- `matched_by` lists the evidence, `matched_bytes` how much data a matching hash covers.
- `also_matches` lists other releases that fit equally well. `notes` has warnings for people to read.
- `metadata` is whatever the database has: `publisher`, `developer`, `franchise` (the series), `genre`,
  `releaseyear`, `releasemonth` ... Publisher, developer, series and genre are filled in from the game's
  other releases if those agree; dates are not, as they differ by region.
- `based_on` is the original game of a hack that has its own name.

## Artwork

```python
gamechecker.find_artwork(game)["boxart"].url   # also "title_screen", "screenshot", "logo"; None if there is none
gamechecker.artwork(game)                      # addresses to try, best first, without using the network
gamechecker.system_icons("snes")               # menu icons: {"system": url, "game": url}
```

The pictures are libretro's. `.release` says which release a picture belongs to, since the cover may be
another region's. On the command line: `python3 -m gamechecker --json --art FILE`.

## Databases

```python
for s in gamechecker.sources():
    s.id, s.url, s.path, s.installed, s.update_available()
gamechecker.update()                    # all, or gamechecker.update("retroachievements")
```

On the command line: `--sources` and `--update all`. RetroAchievements does not say how new its list is,
so there `update_available()` is `None`. The libretro update needs the `msgpack` package.

## Setup

Python 3.9+, no packages needed. `.7z` needs the `7z` program and `.chd` needs `chdman`.
The database is libretro's (No-Intro, Redump, TOSEC, MAME, FBNeo). Fetch it once (~54 MB download, ~210 MB
on disk in `~/.cache/rom-categorize/`, or wherever `$GAMECHECKER_DB` points):

```sh
uv run --with msgpack python -m gamechecker --update libretro
```

Optional: RetroAchievements' list (~2 MB, half a minute) adds exact names for many hacks, and recognises
translations and homebrew. It has titles only, so the region comes from the header or file name, and
nothing in it says that a file is a translation.

```sh
python3 -m gamechecker --update retroachievements
```

## Tests

```sh
python3 -m unittest gamechecker.tests.test_gamechecker   # from the folder that contains gamechecker/
```
