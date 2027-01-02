#!/usr/bin/env python3
"""Deletes from client-rs/target what no build will use again.

Cargo keeps every variant of a crate that it has ever built, and never removes
one: after another compiler, feature or profile the old ones just stay. Of our
own crates, which are most of it, this keeps the newest of each kind and what
was built in the last days; of others, everything that their variant still
has a record for. Whatever is missed is simply built again.

    scripts/tidy_builds.py [--days N] [--dry-run]

The build scripts run it after each build.
"""
import argparse
import collections
import json
import re
import shutil
import time
from pathlib import Path

TARGET = Path(__file__).resolve().parent.parent / "client-rs" / "target"
HASHED = re.compile(r"^(?:lib)?(.+)-([0-9a-f]{16})(?=\.|$)")


def size(path):
    if path.is_dir() and not path.is_symlink():
        return sum(size(p) for p in path.iterdir())
    info = path.lstat()
    # Cargo links its programs to a second place: gone only with the last one.
    # Windows does not tell how many blocks a file takes.
    return (info.st_blocks * 512 if hasattr(info, "st_blocks") else info.st_size) if info.st_nlink == 1 else 0


def stale(folder, since):
    """The units of a profile's folder that are out of date."""
    kinds = collections.defaultdict(list)
    for unit in (folder / ".fingerprint").iterdir():
        name = HASHED.match(unit.name)
        if not name or not name[1].startswith("usbridge-"):
            continue
        for record in unit.glob("*.json"):
            try:
                compiler = json.loads(record.read_text()).get("rustc")
            except ValueError:
                continue
            kinds[name[1], record.stem, compiler].append((record.stat().st_mtime, name[2]))
    keep = {max(units)[1] for units in kinds.values()}
    keep |= {code for units in kinds.values() for built, code in units if built > since}
    return {code for units in kinds.values() for _, code in units} - keep


def tidy(folder, since, dry):
    gone = stale(folder, since)
    known = {m[2] for u in (folder / ".fingerprint").iterdir() if (m := HASHED.match(u.name))}
    freed = 0
    for part in (".fingerprint", "build", "deps", "examples"):
        if not (folder / part).is_dir():
            continue
        for path in list((folder / part).iterdir()):
            name = HASHED.match(path.name)
            # Objects and programs stay behind when their record is gone.
            if name and (name[2] in gone or (part in ("deps", "examples") and name[2] not in known)):
                freed += size(path)
                if not dry:
                    shutil.rmtree(path) if path.is_dir() and not path.is_symlink() else path.unlink(missing_ok=True)
    return freed


def main():
    options = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    options.add_argument("--days", type=float, default=3, help="keep all that was built since (3)")
    options.add_argument("--dry-run", action="store_true", help="only tell how much it is")
    options = options.parse_args()
    since = time.time() - options.days * 86400
    for records in sorted(TARGET.glob("**/.fingerprint")):
        folder = records.parent
        if freed := tidy(folder, since, options.dry_run):
            print(f"{folder.relative_to(TARGET)}: {freed / 1e9:.1f} GB {'could go' if options.dry_run else 'freed'}")


if __name__ == "__main__":
    main()
