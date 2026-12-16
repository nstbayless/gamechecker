# romid

Identifies game ROMs and disc images: which game, which system, which region, and how sure it is.

```python
import romid
game = romid.identify("Silpheed (USA).chd")
game.certainty      # "found" | "unsure" | "not found"
game.id             # "segacd/silpheed-usa"
game.name           # "Silpheed (USA)"
game.region         # "USA"
game.system.id, game.system.certainty   # "segacd", "found"
game.to_dict()      # everything, JSON-ready
```

```sh
python3 -m romid FILE_OR_FOLDER...          # one line per game
python3 -m romid --json FILE_OR_FOLDER...   # full results, one JSON object per line
```

## Certainty

| | Means |
|---|---|
| `found` | A hash over all of the game's data is in the database: SHA1 or MD5, or CRC32 with the size. For a disc that is its whole data track, for an arcade set every chip. Added headers and junk at the end are ignored. |
| `unsure` | No hash matched. The name comes from weaker clues: title and product code in the header, file name, data track size. Often a hack, translation or bad dump of the named game. |
| `not found` | No clue led anywhere. The system may still be known. |

`system.certainty` is separate: `found` if the contents show the system (or a hash matched), `unsure`
if only the file extension or an arcade set's name does.

Clues are weighed together: title and product code 3 points each, file name 2, size 1; the title wins a
tie. So Silpheed is recognised even though its disc carries Double Switch's product code.

## Fields

- `id` is `system/name-in-the-database`. It does not depend on the container (zip, chd, cue ...), but it
  can change if the database renames a game; use `sha1` where that matters. It is `null` if the exact
  release is not in the database.
- `matched_by` lists the evidence, `matched_bytes` how much data a matching hash covers.
- `also_matches` lists other releases that fit equally well. `notes` has warnings for people to read.
- `metadata` is whatever the database has: genre, developer, release year ...

## Setup

Python 3.9+, no packages needed. `.7z` needs the `7z` program and `.chd` needs `chdman`.
The database is libretro's (No-Intro, Redump, TOSEC, MAME, FBNeo). Fetch it once (~54 MB download, ~210 MB
on disk in `~/.cache/rom-categorize/`, or wherever `$ROMID_DB` points):

```sh
uv run --with msgpack python -m romid --update-db
```

## Tests

```sh
python3 -m unittest romid.tests.test_romid   # from the folder that contains romid/
```
