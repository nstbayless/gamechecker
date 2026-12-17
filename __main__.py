"""python -m gamechecker FILE_OR_FOLDER... : print what each game is."""
import argparse
import json
import os
import sys
from dataclasses import asdict

from . import database, downloads, find_artwork, identify, readers


def main():
    ap = argparse.ArgumentParser(prog="gamechecker", description="Identify game ROMs and disc images.")
    ap.add_argument("paths", nargs="*", metavar="FILE_OR_FOLDER")
    ap.add_argument("--json", action="store_true", help="full results, one JSON object per line")
    ap.add_argument("--exclude", action="append", default=[], metavar="SUBFOLDER", help="skip (repeatable)")
    ap.add_argument("--art", action="store_true", help="also look up where its pictures are (needs --json and network)")
    ap.add_argument("--sources", action="store_true", help="list the databases and whether newer ones exist")
    ap.add_argument("--update", choices=["libretro", "retroachievements", "all"], help="download databases")
    a = ap.parse_args()
    if a.art and not a.json:
        ap.error("--art needs --json")
    if a.update:
        downloads.update(None if a.update == "all" else a.update)
    if a.sources:
        for s in downloads.sources():
            state = {True: "update available", False: "up to date", None: "server gives no date"}[s.update_available()]
            print(f"{s.id}: {s.name}\n  from {s.url}\n  in {s.path}\n"
                  f"  {s.installed:%Y-%m-%d}, {state}" if s.installed else f"{s.id}: {s.name}\n  from {s.url}\n  not installed")
    if not a.paths:
        if not (a.update or a.sources):
            ap.error("no files given")
        return
    try:
        db = database.Database()
    except database.DatabaseMissing as e:
        sys.exit(str(e))
    failed = False
    for top in a.paths:
        for path in [os.path.join(top, r) for r in readers.walk_roms(top, exclude=a.exclude)] \
                if os.path.isdir(top) else [top]:
            try:
                game = identify(path, db)
            except Exception as e:  # one bad file must not end the run
                print(f"{path}: {type(e).__name__}: {e}", file=sys.stderr)
                failed = True
                continue
            if a.json:
                out = game.to_dict()
                if a.art:
                    try:
                        out["artwork"] = {k: v and asdict(v) for k, v in find_artwork(game, db).items()}
                    except OSError as e:
                        print(f"{path}: no artwork: {e}", file=sys.stderr)
                        failed = True
                print(json.dumps(out, ensure_ascii=False), flush=True)
            else:
                print(f"{game.certainty:<10}{game.system.id or '?':<11}{game.name or '-'}  [{path}]", flush=True)
    sys.exit(failed)


if __name__ == "__main__":
    main()
