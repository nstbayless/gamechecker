# gamechecker

Identifies game ROMs and disc images: which game, which system, which region, and how sure it is.
A Rust library with a command-line tool, a C interface, and bindings for Python, Java, C#, Go and Lua.

```sh
gamechecker FILE_OR_FOLDER...          # one line per game
gamechecker --json FILE_OR_FOLDER...   # full results, one JSON object per line
gamechecker --quick FILE_OR_FOLDER...  # by header, name and size, without reading whole files
```

```rust
let checker = gamechecker::Checker::open_default()?;
let game = checker.identify("Silpheed (USA).chd".as_ref())?;
game.certainty      // "found" | "unsure" | "not found"
game.id             // Some("segacd/silpheed-usa")
game.name           // Some("Silpheed (USA)")
game.region         // Some("USA")
game.system         // System { id: Some("segacd"), certainty: "found", .. }
```

`identify_quick` reads only the start and the end of a file. Its result is at most `unsure`, except for
archives, which list the checksums of what is in them.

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
  `multitap` is this repository's own: what a NES, Mega Drive, Mega-CD or 32X game for more than two players
  expects its gamepads to be plugged into: `fourscore`, `famicom`, `teamplayer1`, `teamplayer2` (the port the
  Team Player goes in), `teamplayer` (port unknown), `4wayplay` or `jcart`. The list is [`src/multitap.tsv`](src/multitap.tsv); other systems had only
  one kind of adapter. `multitap::of_file(path)` looks a file up there without any database.
- `based_on` is the original game of a hack that has its own name.
- `series` and `genres` come from RetroAchievements' hubs (see Databases), when those are downloaded:
  `["The Legend of Zelda", "Four Swords"]`, `["Role-Playing Game", "Turn-based RPG"]`. libretro's own
  `franchise` and `genre` above are sparse.
- `licenses`, `developers` and `publishers` come from the same hubs: `["Disney"]`, `["Capcom"]`.
  Developers and publishers are only taken from hubs listing this very game, as ports differ.
- `hubs` has the other hubs it is in, as "kind - name": hacks (`"Hacks - Super Metroid"`,
  `"Hacker - Kaze Emanuar"`, `"Mario Hacks - Kaizo 2D"`), homebrew (`"Homebrew - Made with GB
  Studio"`), `"Fangames - Touhou"`, `"Unlicensed Games - Mario"`, `"Clones - Pac-Man"`.
- `hub_links` lists each of those hubs as `{id, kind, name, url, badge}`: `url` is its page on
  retroachievements.org, `badge` its 96x96 picture (null if it has none of its own).

## What it reads

Everything is read in-process, by pure-Rust code; no external programs.

- Cartridge ROMs of every system in `src/systems.json`, with copier and emulator headers (iNES, FDS, LYNX,
  A7800, SNES/PC Engine 512-byte) stripped and N64 byte orders normalised.
- Discs: `.cue` (several FILEs, mixed 2048/2352-byte tracks; a sheet naming one missing file falls back to
  the `.bin` named like it), CloneCD `.ccd`/`.img`, `.gdi`, bare `.iso`/`.bin`/`.img`, and `.chd`
  (CD, GD-ROM, DVD), through the [`chd`](https://crates.io/crates/chd) crate. Discs dumped as 2048-byte
  sectors get their sync, header and error-correction data rebuilt, to match Redump's raw-track hashes.
- GameCube and Wii: `.iso`, `.rvz`, `.wia`, `.wbfs`, `.ciso`, `.gcz`, `.nfs`, through
  [`nod`](https://crates.io/crates/nod) (feature `gamecube-wii`, on by default). RVZ/WIA files carry the
  original disc's hashes, which are used when present; other images are hashed in full.
- Xbox game partitions (`.xiso`): title, title ID and regions from `default.xbe`. Redump lists whole discs
  only, so these are never more than "unsure". Nintendo 3DS `.3ds`/`.cci`/`.cxi`: product code; `.cia`:
  that and the title, as far as it is not encrypted.
- Archives: `.zip` and `.7z` (LZMA/LZMA2), including discs inside them.

## Looking inside

`inspect::rom(system, ext, source, size)` and `inspect::disc(system, disc)` give the fields of a header by name
(iNES/NES 2.0, FDS, Game Boy, GBA, DS, 3DS, N64, SNES, Virtual Boy, Pokémon mini, Sega, Lynx, 7800, Neo Geo
Pocket, WonderSwan, GameCube/Wii, Xbox, and discs' system areas), `inspect::volume(track)` those of an ISO 9660 volume.
`contents::Contents` lists the tracks of a disc and the files in them (ISO 9660, XDVDFS, Opera; GameCube and Wii with
the feature `gamecube-wii-files`), and reads only the parts that are asked for.

## Artwork

`artwork(game)` gives the addresses to try, best first, without using the network; `find_artwork(game)` asks
the server which exist; `system_icons("snes")` gives RetroArch's menu icons. The pictures are libretro's.
Each has a `release` saying which release it belongs to, since the cover may be another region's.
On the command line: `gamechecker --json --art FILE`.

## Databases

The game database is libretro's (No-Intro, Redump, TOSEC, MAME, FBNeo); it is not part of this repository.
Fetch it once (~54 MB download, ~210 MB on disk in `~/.cache/rom-categorize/`, or wherever `$GAMECHECKER_DB`
points):

```sh
gamechecker --update libretro
```

Optional: RetroAchievements' list (~2 MB, half a minute; `$GAMECHECKER_RA_DB`) adds exact names for many
hacks, and recognises translations and homebrew. It has titles only, so the region comes from the header or
file name, and nothing in it says that a file is a translation.

```sh
gamechecker --update retroachievements
gamechecker --sources                  # where they come from, and whether newer ones exist
```

Optional, for series and genres: RetroAchievements' hubs, the lists its members keep of each series
("Mario", with subseries such as "Paper Mario"), genre and subgenre ("Role-Playing Game", "Turn-based
RPG"), license, developer and publisher, and of hacks, homebrew, fan games, unlicensed games and
clones. Which games a hub holds only comes from their v2 API, which needs a web API key: the one on the
settings page of your RetroAchievements account. The key is kept in memory, sent only to
api.retroachievements.org and never saved. The API allows 60 requests a minute, so this takes about 70
minutes. Results then have `series`, `genres` and the fields after them, found by the game's
RetroAchievements id or else by its title; they stay empty for games no hub lists.

```sh
gamechecker --ra-key-file ~/.ra-key --update retroachievements-hubs   # or $GAMECHECKER_RA_KEY
```

From a program: `set_retroachievements_key(key)` in every binding (`gamechecker_set_retroachievements_key`
in C, `setRetroAchievementsKey` in Java, `SetRetroAchievementsKey` in C# and Go), then `update`.

Downloads use the operating system's TLS library and certificates (feature `download`, on by default).

A program can ship a small stand-in for all three, for when they have not been or cannot be
downloaded: `gamechecker --write-bundle FILE` writes one (about 4 MB of xz) from the downloaded copies,
and `bundle::unpack` turns it back into the three databases. It has every console game libretro lists,
but by CRC32 and size alone, with a few of its details, and no arcade sets.

## Building

```sh
cargo build --release
```

This makes `target/release/gamechecker`, and the library as `libgamechecker.so` (`.dylib`, `gamechecker.dll`)
and `libgamechecker.a`. Rust 1.93 or newer. SQLite is compiled in.

## Bindings

All go through the C interface in [`include/gamechecker.h`](include/gamechecker.h). Results are JSON
objects with the fields above, turned into each language's natural form.

| Language | Where | Try it |
|---|---|---|
| C, C++ | `include/gamechecker.h`, `bindings/c/example.c` | `cc example.c -I../../include -L$LIB -lgamechecker` |
| Python 3.6+ | `bindings/python/gamechecker.py` (ctypes) | `GAMECHECKER_LIB=$LIB/libgamechecker.so python3 test_gamechecker.py ROM...` |
| Java 8+ | `bindings/java` (JNI, built into the library) | `javac -d out org/gamechecker/GameChecker.java Example.java && java -Dgamechecker.lib=$LIB/libgamechecker.so -cp out Example ROM...` |
| C# | `bindings/csharp/GameChecker.cs` (P/Invoke; .NET or Mono) | `mcs Example.cs GameChecker.cs && LD_LIBRARY_PATH=$LIB mono Example.exe ROM...` |
| Go | `bindings/go` (cgo) | `CGO_CFLAGS=-I$REPO/include CGO_LDFLAGS=-L$LIB LD_LIBRARY_PATH=$LIB go test` |
| Lua 5.1-5.4, LuaJIT | `bindings/lua/gamechecker_lua.c` | `cc -shared -fPIC -I/usr/include/lua5.4 -I../../include gamechecker_lua.c -L$LIB -lgamechecker -o gamechecker.so` |

```python
import gamechecker
with gamechecker.GameChecker() as gc:
    game = gc.identify("Silpheed (USA).chd")
    print(game["certainty"], game["system"]["id"], game["name"])
    print(gc.find_artwork(game)["boxart"])
```

## Tests

```sh
cargo test        # synthetic ROMs and databases: needs neither real games nor the downloaded database
```

## License

The code is MIT-licensed; see [`LICENSE`](LICENSE). Every Rust dependency is under a permissive licence
(MIT, Apache-2.0, BSD, Zlib or similar; `cargo tree -f '{p} {l}'` lists them). CHD images are read with the
pure-Rust [`chd`](https://crates.io/crates/chd) crate (BSD-3-Clause), not MAME's code.

## Data and credits

Apart from the short list of multitap games, no game data is in this repository; the databases are downloaded
separately and keep their own terms.

- **Game database:** [libretro-database](https://github.com/libretro/libretro-database), compiled by the
  libretro team from the dat files of [No-Intro](https://no-intro.org), [Redump](http://redump.org),
  [TOSEC](https://www.tosecdev.org), [MAME](https://www.mamedev.org), [FBNeo](https://github.com/finalburnneo/FBNeo)
  and others.
- **Multitap games:** compiled from the lists in [FCEUmm](https://github.com/libretro/libretro-fceumm),
  [Nestopia UE](https://github.com/0ldsk00l/nestopia), FBNeo and [CabinetOS](https://github.com/MMagTech/cabinetos/pull/804),
  and from [darksakul's list](https://misterfpga.org/viewtopic.php?t=2673) on the MiSTer FPGA forum.
- **Hashes and titles of hacks, translations and homebrew:** [RetroAchievements](https://retroachievements.org).
- **Hashing rules for disc start-up files** follow RetroAchievements'
  [rcheevos](https://github.com/RetroAchievements/rcheevos).
- **Box art, title screens, snapshots and menu icons:** [libretro-thumbnails](https://thumbnails.libretro.com)
  and RetroArch's assets. They are linked to, not copied.
