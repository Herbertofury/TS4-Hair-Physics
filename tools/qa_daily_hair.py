"""Read-only Daily package index. Never installs files or changes the profile.

This is a private asset census, not a deployment, content seal or runtime
identity source. Unresolved equal-priority resources remain unresolved.
"""
import argparse
from collections import Counter
from contextlib import contextmanager
import json
import os
from pathlib import Path
import re
import sqlite3
import struct
import sys
import time

import build_ea_catalog as ea
import qa_daily_preflight as daily
import qa_isolated_profile as qa

PROJECT = daily.PROJECT
sys.path.insert(0, str(PROJECT / "src"))
from hairphysics import dbpf

SCHEMA = "ts4hp-private-index-1"


def patterns(data):
    current = None
    rules = []
    for line in data.decode("utf-8-sig").splitlines():
        items = line.strip().split()
        if not items or items[0].startswith("#"):
            continue
        qa.need(len(items) == 2, "Unknown loader syntax")
        op, field = items
        if op.lower() == "priority":
            current = int(field)
            continue
        value = field.replace(chr(92), "/").casefold()
        qa.need(op.lower() == "packedfile" and current is not None and
                re.fullmatch(r"(?:[a-z0-9_-]+/)?(?:[*]/)*[*][.]package", value), "Unknown loader rule")
        parts = value.split("/")
        rules.append((current, tuple(parts[:-1])))
    qa.need(rules, "Missing PackedFile rules")
    return rules


def priorities(name, rules):
    parts = name.casefold().split("/")
    if not parts[-1].endswith(".package"):
        return ()
    return tuple(sorted({priority for priority, dirs in rules if len(dirs) == len(parts)-1 and
                         all(x == "*" or x == y for x, y in zip(dirs, parts))}))


@contextmanager
def read_only(root, rel, expected):
    path = daily.checked(root / rel)
    qa.need(daily.identity(daily.ordinary(path)) == expected, "Source changed before opening")
    with qa.held_source(path) as stream:
        opened = os.fstat(stream.fileno())
        qa.need(daily.identity(opened) == expected and opened.st_nlink == 1, "Source identity changed")
        yield stream
        qa.need(daily.identity(os.fstat(stream.fileno())) == expected, "Source changed during inspection")


def discover(stage, output):
    qa.game_closed()
    receipt = daily.checked(Path(os.path.abspath(stage)))
    qa.need(daily.checked(PROJECT / "evidence") in receipt.parents, "Expected private staging provenance")
    old = json.loads(receipt.read_bytes())
    qa.need(old["state"] == "COPIED_EXACT_SELECTED_CC_NO_GAME", "Unexpected source")
    _, protected, _, _, _, marker = qa.context(old["profile"], old["protected"],
                                              "TS4HairPhysics-QA-Index", output)
    qa.need(old["marker"] == marker and old["fixtures"], "Profile marker changed")
    root = daily.checked(protected / "Mods")
    for row in old["fixtures"]:
        qa.need(root in Path(row["path"]).parents, "Fixture outside source")
        qa.exact(row)
    tree = daily.inventory(root)
    with read_only(root, "Resource.cfg", tree["files"]["Resource.cfg"]) as stream:
        raw = stream.read(65537)
    qa.need(len(raw) <= 65536, "Oversized config")
    rules = patterns(raw)
    names = sorted(name for name in tree["files"] if name.lower().endswith(".package"))
    return root, tree, names, rules, ea.sha(raw)


def scan(db, root, tree, names, rules, config):
    start = time.monotonic()
    db.executescript("""
        CREATE TABLE package(p INTEGER PRIMARY KEY, name_hash TEXT, priority INTEGER, index_sha TEXT, bytes INTEGER, error TEXT);
        CREATE TABLE resource(id TEXT, p INTEGER, offset INTEGER, stored INTEGER, size INTEGER, code INTEGER);
        CREATE TABLE metadata(key TEXT PRIMARY KEY,value TEXT);
    """)
    errors = Counter()
    loaded = total = overlaps = 0
    for i, name in enumerate(names):
        by = priorities(name, rules)
        pin = None
        error = None
        cost = 0
        if by:
            overlaps += len(by) > 1
            with read_only(root, name, tree["files"][name]) as stream:
                try:
                    entries, pin, cost = ea.selected_index(stream, dbpf)
                except (ValueError, struct.error, IndexError, EOFError) as exc:
                    error = type(exc).__name__ + ":" + str(exc).partition(":")[0][:96]
                    errors[error] += 1
                else:
                    db.executemany("INSERT INTO resource VALUES (?,?,?,?,?,?)",
                                   ((v.key, i, v.offset, v.stored_size, v.memory_size, v.compression)
                                    for v in entries.values()))
                    loaded += 1
                    total += len(entries)
        db.execute("INSERT INTO package VALUES (?,?,?,?,?,?)",
                   (i, ea.sha(name.encode("utf8")), by[0] if len(by)==1 else None, pin, cost, error))
        if (i+1) % 2000 == 0:
            db.commit()
            print("Scanned", i+1, "of", len(names), "relevant resources", total, flush=True)
    db.execute("CREATE INDEX resource_key ON resource(id,p)")
    db.execute("CREATE INDEX package_key ON resource(p,offset)")
    qa.need(tree == daily.inventory(root), "Daily metadata changed during indexing")
    qa.game_closed()
    stats = dict(schema=SCHEMA, configured=loaded+sum(errors.values()), opened=loaded,
                 package_files=len(names), multiple_priorities=overlaps, resources=total,
                 failures=dict(errors), config_sha256=config, tree_sha256=daily.digest(tree),
                 seconds=time.monotonic()-start, game_launched=False, verified_runtime=False,
                 full_content_hash=False)
    db.execute("INSERT INTO metadata VALUES (?,?)", ("inventory", json.dumps(stats)))
    db.commit()
    return stats


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--stage", type=Path, required=True)
    parser.add_argument("--name", required=True)
    args = parser.parse_args()
    qa.need(re.fullmatch("[a-z0-9-]{1,48}", args.name), "Unsafe identifier")
    path = daily.checked(PROJECT / "evidence") / ("daily-index-" + args.name + ".sqlite")
    qa.need(not os.path.lexists(path), "Use a new private evidence name")
    captured = discover(args.stage, path)
    with path.open("xb"):
        pass
    daily.checked(path)
    db = sqlite3.connect(path)
    try:
        db.execute("PRAGMA temp_store=memory")
        stats = scan(db, *captured)
    finally:
        db.close()
    stats["index_sha256"] = qa.pin(path)["sha256"]
    qa.write_new(path.with_suffix(".json"), stats)
    print(json.dumps(stats, indent=2), flush=True)


if __name__ == "__main__":
    main()
