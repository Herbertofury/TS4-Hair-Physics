"""Private Daily mesh and shadow-index collision census. No game or mod writes."""
import argparse
from collections import Counter
from contextlib import closing
import json
import os
from pathlib import Path
import re
import sqlite3
import struct
import subprocess
import time
import zlib

from qa_daily_assets import daily, discover, dbpf, ea, PROJECT, qa, SCHEMA, attach, batches
import qa_style_fixtures as fixture


def probe(proc, tag, data):
    proc.stdin.write(struct.pack("<4sI", tag, len(data)))
    proc.stdin.write(data)
    proc.stdin.flush()
    line = proc.stdout.readline(65536)
    qa.need(line.endswith(b"\n"), "Truncated mesh diagnostic")
    return json.loads(line)


def scan(db, proc, root, tree, names):
    db.executescript("""
        CREATE TABLE geom(p INTEGER, id TEXT, version INTEGER, verts INTEGER,
                          triangles INTEGER, idx TEXT, payload TEXT, shader INTEGER,
                          adult_rig INTEGER, error TEXT);
        CREATE INDEX geom_id ON geom(id);
    """)
    hair = {r[0] for r in db.execute("SELECT DISTINCT mesh FROM parts.link WHERE hair=1")}
    tally = Counter()
    errors = Counter()
    for i, (pid, stream, entry) in enumerate(batches(db, "015A1849", names, root, tree), 1):
        linked = entry.key in hair
        try:
            raw = ea.read_payload(stream, entry, dbpf)
            info = ea.geom_info(raw)
            shader = struct.unpack_from("<I", raw, 16 if raw.startswith(b"GEOM") else 60)[0]
        except (ValueError, KeyError, IndexError, struct.error, OverflowError, zlib.error) as exc:
            kind = type(exc).__name__ + ":" + str(exc).partition(":")[0][:96]
            errors[kind] += 1
            db.execute("INSERT INTO geom(p,id,error) VALUES(?,?,?)", (pid, entry.key, kind))
            tally["missing_topology"] += 1
        else:
            reason = rig = None
            if linked:
                answer = probe(proc, b"GEOM", raw)
                reason = answer.get("rejected")
                if reason:
                    errors[reason] += 1
                else:
                    qa.need(answer.get("live_rig_verified") is False and
                            answer["version"] == info["version"] and
                            answer["vertices"] == info["vertices"] and
                            answer["triangles"]*3 == info["index_count"] and
                            answer["compatible_rigs"] in ([], [0]), "Mesh extent mismatch")
                    rig = int(answer["compatible_rigs"] == [0])
                    tally["decoded_hair"] += 1
                    tally["adult_rig_bindings"] += rig
            db.execute("INSERT INTO geom VALUES(?,?,?,?,?,?,?,?,?,?)",
                       (pid, entry.key, info["version"], info["vertices"], info["index_count"]//3,
                        info["dx16_sha256"], info["raw_sha256"], shader, rig, reason))
        tally["read"] += 1
        tally["compressed_bytes"] += entry.stored_size
        tally["linked_hair"] += int(linked)
        if i % 5000 == 0:
            db.commit()
            print("GEOM", i, "hair linked", tally["linked_hair"], "decoded", tally["decoded_hair"],
                  "rejections", sum(errors.values()), flush=True)
    db.execute("CREATE INDEX geom_fingerprint ON geom(idx)")
    db.commit()
    return dict(counts=tally, failures=errors)


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    for key in ("stage", "index", "parts", "game"):
        cli.add_argument("--" + key, type=Path, required=True)
    for key in ("name", "index-sha256", "parts-sha256", "probe-sha256"):
        cli.add_argument("--" + key, required=True)
    args = cli.parse_args()
    qa.need(re.fullmatch("[a-z0-9-]{1,48}", args.name), "Unsafe identifier")
    dest = PROJECT / "evidence" / ("daily-meshes-" + args.name + ".sqlite")
    qa.need(not os.path.lexists(dest), "Use a new private output")
    # Cargo publishes its executable as a hard link into the build tree.
    # Pin and hold the exact build file. Daily files still require one link.
    exe = qa.unlinked(PROJECT / "Dev/rust/target/release/geom_profile_probe.exe")
    qa.need(qa.pin(exe)["sha256"] == args.probe_sha256.upper(), "Unexpected probe")
    root, tree, names, _, config = discover(args.stage, dest)
    inputs, reference = fixture.samples(args.game.absolute())
    rig, = [x[24:] for x in inputs if x[:4] == b"RIG "]
    start = time.monotonic()
    with dest.open("xb"):
        pass
    with closing(sqlite3.connect(dest.as_uri()+"?mode=rw", uri=True)) as db:
        db.execute("PRAGMA temp_store=memory")
        inventory = attach(db, args.index, "inv", args.index_sha256)
        parts = attach(db, args.parts, "parts", args.parts_sha256)
        qa.need(inventory["schema"] == SCHEMA and inventory["tree_sha256"] == daily.digest(tree)
                and inventory["config_sha256"] == config and
                parts["tree_sha256"] == inventory["tree_sha256"] and
                parts["inventory_sha256"].upper() == args.index_sha256.upper(),
                "Stale package or part inventory")
        with closing(qa.held_source(exe)) as lease:
            qa.need(qa.digest_stream(lease)[0] == args.probe_sha256.upper(), "Probe changed at open")
            proc = subprocess.Popen([str(exe), "--association-fixture-stdin"],
                                    stdin=subprocess.PIPE, stdout=subprocess.PIPE)
            with proc:
                answer = probe(proc, b"RIG ", rig)
                qa.need(len(answer["hashes"]) == 165 and answer["heads"] > 0, "Reference rig differs")
                result = scan(db, proc, root, tree, names)
                proc.stdin.close()
                qa.need(proc.wait(timeout=30) == 0, "Failed mesh diagnostic")
    qa.need(qa.pin(exe)["sha256"] == args.probe_sha256.upper(), "Probe changed")
    qa.need(tree == daily.inventory(root), "Changed source metadata")
    qa.game_closed()
    result.update(game_sha256=reference["game_sha256"], catalog_sha256=reference["catalog_sha256"],
                  probe_sha256=args.probe_sha256, index_sha256=qa.pin(dest)["sha256"],
                  seconds=time.monotonic()-start, inventory_sha256=args.index_sha256,
                  parts_sha256=args.parts_sha256, tree_sha256=inventory["tree_sha256"],
                  raw_assets_stored=False, live_verified=False)
    qa.write_new(dest.with_suffix(".json"), result)
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
