"""python3 -m unittest gamechecker.tests.test_gamechecker   (from the folder that contains gamechecker/)

Everything is synthetic: no ROMs, game database or external programs are needed."""
import hashlib
import json
import os
import random
import sqlite3
import struct
import tempfile
import unittest
import zipfile
import zlib

import gamechecker
from gamechecker import database, hashing, headers, names, readers


def noise(n, seed=1):
    return random.Random(seed).randbytes(n)


def gba(title=b"KIRBY DX", code=b"A7KE", seed=1):
    rom = bytearray(noise(65536, seed))
    rom[4:12] = b"\x24\xff\xae\x51\x69\x9a\xa2\x21"
    rom[0xA0:0xB0] = title.ljust(12, b"\0") + code
    return bytes(rom)


def sega_cd(title, code, region=b"U", seed=1):
    data = bytearray(noise(2048 * 300, seed))
    data[:0x200] = bytes(0x200)
    data[:16] = b"SEGADISCSYSTEM  "
    data[0x150:0x180] = title.ljust(48)
    data[0x180:0x190] = code.ljust(16)
    data[0x1F0:0x200] = region.ljust(16)
    return bytes(data)


def nes(prg, junk=b""):
    return b"NES\x1a" + bytes([len(prg) // 16384, 0]) + bytes(10) + prg + junk


class Base(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.dir, self.n = tmp.name, 0
        self.con = sqlite3.connect(os.path.join(self.dir, "db.sqlite"))
        self.addCleanup(self.con.close)
        self.con.executescript(database._SCHEMA)
        self.systems = {}
        self.ra = sqlite3.connect(os.path.join(self.dir, "ra.sqlite"))
        self.addCleanup(self.ra.close)
        self.ra.executescript("CREATE TABLE game(id INTEGER PRIMARY KEY, console INTEGER, title TEXT);"
                              "CREATE TABLE hash(md5 BLOB PRIMARY KEY, game INTEGER) WITHOUT ROWID;")

    def list_ra(self, console, title, data):
        """Add a RetroAchievements entry; returns its number."""
        n = self.ra.execute("INSERT INTO game(console, title) VALUES(?,?)", (console, title)).lastrowid
        self.ra.execute("INSERT INTO hash VALUES(?,?)", (hashlib.md5(data).digest(), n))
        return n

    def list(self, system, name, data=None, serial=None, crc_only=False, rom_name=None, **meta):
        """Add a database entry."""
        sid = self.systems.setdefault(system, len(self.systems))
        self.con.execute("INSERT OR IGNORE INTO sys VALUES(?,?)", (sid, system))
        self.n += 1
        size = None if data is None or crc_only else len(data)
        self.con.execute("INSERT INTO rec VALUES(?,?,?,?,?,?,?)",
                         (self.n, sid, name, rom_name, size, serial, json.dumps(meta)))
        if data is not None:
            self.con.execute("INSERT INTO h VALUES(?,0,?)", (struct.pack(">I", zlib.crc32(data)), self.n))
            if not crc_only:
                self.con.execute("INSERT INTO h VALUES(?,2,?)", (hashlib.sha1(data).digest(), self.n))
        if rom_name:
            self.con.execute("INSERT INTO nm VALUES(?,?)", (rom_name.lower(), self.n))

    def identify(self, filename, data):
        path = os.path.join(self.dir, filename)
        with open(path, "wb") as f:
            f.write(data)
        return self.identify_path(path)

    def identify_path(self, path):
        self.con.commit()
        self.ra.commit()
        db = gamechecker.Database(os.path.join(self.dir, "db.sqlite"))
        self.addCleanup(db.con.close)
        ra = gamechecker.RetroAchievements(os.path.join(self.dir, "ra.sqlite"))
        self.addCleanup(ra.con.close)
        return gamechecker.identify(path, db, ra)


class Found(Base):
    def test_whole_file(self):
        self.list("Nintendo - Game Boy Advance", "Kirby (USA, Europe) (Rev 1)", gba(), "A7KE", developer="HAL")
        g = self.identify("whatever.gba", gba())
        self.assertEqual((g.certainty, g.id, g.name, g.title, g.region, g.tags, g.serial),
                         ("found", "gba/kirby-usa-europe-rev-1", "Kirby (USA, Europe) (Rev 1)", "Kirby",
                          "USA, Europe", ["Rev 1"], "A7KE"))
        self.assertEqual((g.system.id, g.system.certainty, g.matched_bytes), ("gba", "found", 65536))
        self.assertEqual((g.metadata, g.sha1, g.notes), ({"developer": "HAL"}, hashlib.sha1(gba()).hexdigest(), []))

    def test_hash_beats_header_file_name_and_extension(self):
        self.list("Nintendo - Game Boy Advance", "Kirby (USA)", gba())
        self.list("Nintendo - Game Boy Advance", "Metroid (USA)", serial="A7KE", rom_name="metroid (usa).zzz")
        g = self.identify("Metroid (USA).zzz", gba())
        self.assertEqual((g.certainty, g.name, g.system.id, g.system.certainty),
                         ("found", "Kirby (USA)", "gba", "found"))

    def test_wrong_product_code_is_noted(self):
        self.list("Nintendo - Game Boy Advance", "Kirby (USA)", gba())
        self.list("Nintendo - Game Boy Advance", "Metroid (USA)", serial="A7KE")
        self.assertIn("Metroid", self.identify("a.gba", gba()).notes[0])

    def test_header_and_trailing_junk_are_ignored(self):
        self.list("Nintendo - Nintendo Entertainment System", "Golf (Europe)", noise(16384))
        g = self.identify("a.nes", nes(noise(16384), b"junk" * 32))
        self.assertEqual((g.certainty, g.name, g.matched_bytes), ("found", "Golf (Europe)", 16384))

    def test_inside_zip(self):
        self.list("Nintendo - Game Boy Advance", "Kirby (USA)", gba())
        path = os.path.join(self.dir, "a.zip")
        with zipfile.ZipFile(path, "w") as z:
            z.writestr("readme.txt", "hi")
            z.writestr("k.gba", gba())
        self.assertEqual(self.identify_path(path).certainty, "found")

    def test_disc_without_error_correction_is_rebuilt(self):
        data = sega_cd(b"SILPHEED", b"GM MK-4419-00")
        self.list("Sega - Mega-CD - Sega CD", "Silpheed (USA)", readers.encode_mode1(data, 0), "4423")
        g = self.identify("a.iso", data)
        self.assertEqual((g.certainty, g.id, g.matched_by),
                         ("found", "segacd/silpheed-usa", ["sha1 of the whole data track, rebuilt"]))

    def test_arcade_set_by_its_chips(self):
        chips = [noise(2048, 5), noise(2048, 6)]
        fp = zlib.crc32(b"".join(struct.pack(">I", c) for c in sorted(map(zlib.crc32, chips))))
        self.list("FBNeo - Arcade Games", "Boogie Wings (Euro v1.5)", set_fp1=struct.pack(">I", fp).decode("latin-1"))
        path = os.path.join(self.dir, "renamed.zip")
        with zipfile.ZipFile(path, "w") as z:
            for i, c in enumerate(chips):
                z.writestr(f"{i}.bin", c)
        g = self.identify_path(path)
        self.assertEqual((g.certainty, g.system.id, g.region, g.metadata), ("found", "arcade", "Europe", {}))


def nds(title, code, junk=b"", seed=1):
    rom = bytearray(noise(0x8000, seed))
    rom[:16] = title.ljust(12, b"\0") + code
    rom[0x12] = 0
    rom[0xC0:0xC8] = b"\x24\xff\xae\x51\x69\x9a\xa2\x21"
    for at, value in ((0x20, 0x4000), (0x2C, 0x800), (0x30, 0x5000), (0x3C, 0x800), (0x68, 0x6000)):
        rom[at:at + 4] = struct.pack("<I", value)
    startup = rom[:0x160] + rom[0x4000:0x4800] + rom[0x5000:0x5800] + rom[0x6000:0x6A00]
    return bytes(rom) + junk, bytes(startup)


class Achievements(Base):
    def test_exact_hack(self):
        self.list("Nintendo - Game Boy Advance", "Kirby (USA)", gba(), "A7KE", genre="Platform")
        n = self.list_ra(5, "~Hack~ Kirby: Hard-Type", gba(seed=2))
        g = self.identify("a.gba", gba(seed=2))
        self.assertEqual((g.certainty, g.id, g.name, g.tags, g.region, g.matched_bytes),
                         ("found", f"gba/ra-{n}", "Kirby: Hard-Type", ["Hack"], "USA", 65536))
        self.assertEqual((g.metadata, g.notes), ({"retroachievements_id": n}, ["its header says Kirby (USA)"]))

    def test_translation(self):
        self.list("Nintendo - Game Boy Advance", "Kirby (Japan)", gba(), "A7KJ", genre="Platform")
        n = self.list_ra(5, "Hoshi no Kirby | Kirby", gba(code=b"A7KJ", seed=2))
        g = self.identify("a.gba", gba(code=b"A7KJ", seed=2))
        self.assertEqual((g.certainty, g.name, g.region, g.metadata),
                         ("found", "Hoshi no Kirby", "Japan", {"genre": "Platform", "retroachievements_id": n}))
        self.assertIn("translation", g.notes[0])

    def test_libretro_comes_first(self):
        self.list("Nintendo - Game Boy Advance", "Kirby (USA)", gba())
        n = self.list_ra(5, "Kirby's Other Name", gba())
        g = self.identify("a.gba", gba())
        self.assertEqual((g.id, g.name, g.metadata), ("gba/kirby-usa", "Kirby (USA)", {"retroachievements_id": n}))

    def test_n64_file_listed_in_both_byte_orders(self):
        z64 = b"\x80\x37\x12\x40" + noise(4092)
        n64 = b"".join(z64[i:i + 4][::-1] for i in range(0, 4096, 4))
        self.list("Nintendo - Nintendo 64", "Golf (USA)", n64)
        n = self.list_ra(2, "Golf", z64)
        g = self.identify("a.n64", n64)
        self.assertEqual((g.id, g.metadata), ("n64/golf-usa", {"retroachievements_id": n}))

    def test_nes_with_trailing_data(self):
        self.list_ra(7, "~Homebrew~ Golf", noise(16384) + b"junk" * 32)
        self.assertEqual(self.identify("a.nes", nes(noise(16384), b"junk" * 32)).certainty, "found")

    def test_startup_parts_are_only_a_clue(self):
        rom, startup = nds(b"KIRBY", b"AKWE")
        self.list("Nintendo - Nintendo DS", "Kirby (USA)", serial="AKWE")
        self.list_ra(18, "Kirby", startup)
        g = self.identify("a.nds", rom)
        self.assertEqual((g.certainty, g.id, g.matched_bytes), ("unsure", "nds/kirby-usa", 0))
        self.assertIn("RetroAchievements: Kirby", g.matched_by[0])

    def test_startup_parts_under_another_title(self):
        rom, startup = nds(b"999HRPERDOOR", b"BSKE")
        self.list("Nintendo - Nintendo DS", "Nine Hours (USA)", serial="BSKE")
        self.list_ra(18, "999: Nine Hours", startup)
        g = self.identify("a.nds", rom)
        self.assertEqual((g.certainty, g.name), ("unsure", "Nine Hours (USA)"))
        self.assertIn("999: Nine Hours", " ".join(g.notes))

    def test_works_without_the_list(self):
        self.assertIsNone(gamechecker.RetroAchievements(os.path.join(self.dir, "nope")).lookup(b"", "", 0, True))


class Unsure(Base):
    def test_hack_is_named_after_its_header(self):
        self.list("Nintendo - Game Boy Advance", "Kirby (USA)", gba(), "A7KE")
        g = self.identify("my hack.gba", gba(seed=2))
        self.assertEqual((g.certainty, g.id, g.region, g.matched_bytes), ("unsure", "gba/kirby-usa", "USA", 0))
        self.assertEqual(g.system.certainty, "found")
        self.assertIn("hack", g.notes[0])

    def test_title_outvotes_a_wrong_product_code(self):
        self.list("Sega - Mega-CD - Sega CD", "Double Switch (USA)", serial="4419")
        self.list("Sega - Mega-CD - Sega CD", "Silpheed (USA)", serial="4423")
        g = self.identify("a.iso", sega_cd(b"SILPHEED", b"GM MK-4419-00 \1"))
        self.assertEqual((g.certainty, g.name), ("unsure", "Silpheed (USA)"))
        self.assertIn("Double Switch", " ".join(g.notes))

    def test_unlisted_region_gets_no_id(self):
        self.list("Sega - Mega-CD - Sega CD", "Sonic CD (Europe)", serial="4407")
        g = self.identify("a.iso", sega_cd(b"SONIC CD", b"GM MK-4407 -00"))
        self.assertEqual((g.certainty, g.id, g.serial, g.name, g.region), ("unsure", None, None, "Sonic CD", "USA"))

    def test_region_chooses_between_releases(self):
        for r in ("Europe", "USA", "Japan"):
            self.list("Sega - Mega-CD - Sega CD", f"Sonic CD ({r})")
        self.assertEqual(self.identify("a.iso", sega_cd(b"SONIC CD", b"", b"J")).name, "Sonic CD (Japan)")

    def test_title_the_database_does_not_have(self):
        self.list("Nintendo - Game Boy Advance", "Kirby (USA)")
        g = self.identify("a.gba", gba(b"HOMEBREW", b"ZZZZ"))
        self.assertEqual((g.certainty, g.id, g.name), ("unsure", None, "HOMEBREW"))

    def test_file_name_alone(self):
        self.list("Atari - 2600", "Frogger (USA)", noise(4096))
        g = self.identify("Frogger (USA).a26", noise(4096, 9))
        self.assertEqual((g.certainty, g.id, g.matched_by), ("unsure", "a2600/frogger-usa", ["file name"]))
        self.assertEqual(g.system.certainty, "unsure")  # nothing but the extension says 2600

    def test_hash_of_very_little_data(self):
        self.list("Atari - 2600", "Tiny (USA)", noise(64))
        self.assertEqual(self.identify("a.a26", noise(64)).certainty, "unsure")

    def test_crc32_without_a_known_size(self):
        self.list("Nintendo - Game Boy Advance", None, gba(), crc_only=True, genre="Action")
        g = self.identify("a.gba", gba())
        self.assertEqual((g.certainty, g.name, g.metadata), ("unsure", "KIRBY DX", {"genre": "Action"}))

    def test_fan_made_entries_do_not_claim_a_title(self):
        self.list("Nintendo - Game Boy Advance", "Kirby DX (World) (Pirate)")
        self.assertIsNone(self.identify("a.gba", gba()).id)


class NotFound(Base):
    def test_unknown_game_of_a_known_system(self):
        g = self.identify("a.nes", nes(noise(16384)))
        self.assertEqual((g.certainty, g.id, g.name, g.system.id, g.system.certainty),
                         ("not found", None, None, "nes", "found"))

    def test_not_a_game(self):
        g = self.identify("a.dat", b"hello")
        self.assertEqual((g.certainty, g.system.id, g.system.certainty), ("not found", None, "not found"))

    def test_broken_files_do_not_raise(self):
        for name in ("a.zip", "a.iso", "a.cue", "a.gba", "a.sfc", "a.md", "a.rvz", "a.min", "a.vb", "a.ngp"):
            for data in (b"", b"\0", noise(700)):
                self.assertEqual(self.identify(name, data).certainty, "not found", (name, len(data)))

    def test_missing_file_and_missing_database(self):
        with self.assertRaises(OSError):
            self.identify_path(os.path.join(self.dir, "nope.gba"))
        with self.assertRaises(gamechecker.DatabaseMissing):
            gamechecker.Database(os.path.join(self.dir, "nope.sqlite"))


class Extras(Base):
    def test_gaps_are_filled_from_other_releases(self):
        a = "Nintendo - Game Boy Advance"
        self.list(a, "Kirby (USA)", gba(), releaseyear=2002)
        self.list(a, "Kirby (Europe)", franchise="Kirby", publisher="Nintendo", releasemonth=3)
        self.list(a, "Kirby (Japan)", franchise="Kirby", publisher="HAL")
        g = self.identify("a.gba", gba())
        self.assertEqual(g.metadata, {"releaseyear": 2002, "franchise": "Kirby"})  # publishers disagree

    def test_collectors_file_names(self):
        self.list("Nintendo - Nintendo Entertainment System", "Zelda II - The Adventure of Link (USA)")
        for name in ("Zelda 2 - the Adventure of Link # NES.NES", "0123 - Zelda II - The Adventure of Link.nes"):
            self.assertEqual(self.identify(name, nes(noise(16384))).id, "nes/zelda-ii-the-adventure-of-link-usa")

    def art(self, game):
        self.con.commit()
        db = gamechecker.Database(os.path.join(self.dir, "db.sqlite"))
        self.addCleanup(db.con.close)
        return gamechecker.artwork(game, db)["boxart"]

    def test_artwork_addresses(self):
        self.list("Nintendo - Game Boy Advance", "Kirby & Co: 1 (USA)", gba())
        self.list("Nintendo - Game Boy Advance", "Kirby & Co: 1 (Japan)")
        arts = self.art(self.identify("a.gba", gba()))
        self.assertEqual([a.release for a in arts], ["Kirby & Co: 1 (USA)", "Kirby & Co: 1 (Japan)"])
        self.assertEqual(arts[0].url, "https://raw.githubusercontent.com/libretro-thumbnails/"
                                      "Nintendo_-_Game_Boy_Advance/master/Named_Boxarts/Kirby%20_%20Co_%201%20%28USA%29.png")

    def test_hack_uses_the_original_games_art(self):
        self.list("Nintendo - Game Boy Advance", "Kirby (USA)", gba(), "A7KE")
        self.list_ra(5, "~Hack~ Kirby: Hard-Type", gba(seed=2))
        g = self.identify("a.gba", gba(seed=2))
        self.assertEqual((g.based_on, [a.release for a in self.art(g)]), ("Kirby (USA)", ["Kirby (USA)"]))

    def test_no_game_no_art(self):
        self.assertEqual(self.art(self.identify("a.dat", b"hello")), [])
        self.assertEqual(gamechecker.system_icons("nope"), {})
        self.assertTrue(gamechecker.system_icons("snes")["game"].endswith("System-content.png"))

    def test_sources(self):
        self.assertEqual([s.id for s in gamechecker.sources()], ["libretro", "retroachievements"])
        with self.assertRaises(ValueError):
            gamechecker.update("nope")


class Names(unittest.TestCase):
    def test_parts(self):
        for name, title, regions, tags in (
                ("Star Fox Rev 2 (USA)", "Star Fox", ["USA"], ["Rev 2", "USA"]),
                ("Boogie Wings (Euro v1.5, 92.12.07)", "Boogie Wings", ["Europe"], ["Euro v1.5, 92.12.07"]),
                ("Kirby (U) [!]", "Kirby", ["USA"], ["U", "!"]),
                ("Legend of Zelda Rev PRG0, The (USA)", "Legend of Zelda, The", ["USA"], ["Rev PRG0", "USA"]),
                ("X (En,Ja)", "X", [], ["En,Ja"])):
            self.assertEqual((names.title(name), names.regions(name), names.tags(name)), (title, regions, tags))

    def test_key(self):
        self.assertEqual(names.key("Legend of Zelda, The (USA)"), names.key("THE LEGEND OF ZELDA"))
        self.assertEqual(names.key("Mega Man V (USA)"), names.key("MEGAMAN5"))
        self.assertNotEqual(names.key("Mega Man X"), names.key("Mega Man 10"))

    def test_codes(self):
        self.assertIn("4419", database._code_keys("MK-4419-00"))
        self.assertIn("BXTJ", database._code_keys("CGB-BXTJ-JPN"))
        self.assertIn("RMCE", database._code_keys("RMCE01"))
        self.assertEqual(headers._sega_code(b"GM MK-4419-00 \1\0"), "MK-4419")
        self.assertEqual(headers._sega_code(b"GM T-95035 -00"), "T-95035")

    def test_n64_byte_orders(self):
        z64 = b"\x80\x37\x12\x40" + noise(60)
        v64 = b"".join(z64[i:i + 2][::-1] for i in range(0, 64, 2))
        n64 = b"".join(z64[i:i + 4][::-1] for i in range(0, 64, 4))
        self.assertEqual({hashing.payload(d, ".n64") for d in (z64, v64, n64)}, {z64})


if __name__ == "__main__":
    unittest.main()
