"""GAMECHECKER_LIB=.../libgamechecker.so python3 test_gamechecker.py ROM..."""
import sys
import unittest

import gamechecker


class Binding(unittest.TestCase):
    def test_files(self):
        with gamechecker.GameChecker() as gc:
            for path in sys.argv[1:]:
                g = gc.identify(path)
                self.assertIn(g["certainty"], ("found", "unsure", "not found"))
                print(f'{g["certainty"]:<10} {g["system"]["id"] or "?":<10} {g["name"]}')
                self.assertEqual(set(gc.artwork(g)), {"boxart", "title_screen", "screenshot", "logo"})
            with self.assertRaises(gamechecker.GameCheckerError):
                gc.identify("/nonexistent/file.gba")
        with self.assertRaises(gamechecker.GameCheckerError):
            gc.identify(sys.argv[1])  # closed

    def test_misc(self):
        self.assertTrue(gamechecker.system_icons("snes")["game"].endswith("System-content.png"))
        self.assertEqual([s["id"] for s in gamechecker.sources()], ["libretro", "retroachievements"])
        self.assertRegex(gamechecker.version(), r"^\d+\.\d+\.\d+$")
        with self.assertRaises(gamechecker.GameCheckerError):
            gamechecker.update("nope")
        with self.assertRaises(gamechecker.GameCheckerError):
            gamechecker.GameChecker("/nonexistent/db.sqlite")


if __name__ == "__main__":
    unittest.main(argv=sys.argv[:1])
