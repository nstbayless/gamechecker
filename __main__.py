"""python -m romid FILE_OR_FOLDER... : print what each game is."""
import argparse
import json
import os
import sys

from . import database, identify, readers


def main():
    ap = argparse.ArgumentParser(prog="romid", description="Identify game ROMs and disc images.")
    ap.add_argument("paths", nargs="*", metavar="FILE_OR_FOLDER")
    ap.add_argument("--json", action="store_true", help="full results, one JSON object per line")
    ap.add_argument("--exclude", action="append", default=[], metavar="SUBFOLDER", help="skip (repeatable)")
    ap.add_argument("--update-db", action="store_true", help="download the game database (needs msgpack)")
    a = ap.parse_args()
    if a.update_db:
        database.update()
    elif not a.paths:
        ap.error("no files given")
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
                print(json.dumps(game.to_dict(), ensure_ascii=False), flush=True)
            else:
                print(f"{game.certainty:<10}{game.system.id or '?':<11}{game.name or '-'}  [{path}]", flush=True)
    sys.exit(failed)


if __name__ == "__main__":
    main()
