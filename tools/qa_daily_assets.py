"""Verify the indexed Daily CASP and GEOM provider links without changing Mods.

Only compact metadata, hashes and status are stored in private project evidence.
No source resource bodies or paths are cached and no runtime ownership is granted.
"""
import argparse
from collections import Counter
from contextlib import closing
import json
import os
from pathlib import Path
import re
import sqlite3
import struct
import time
import zlib

from qa_daily_hair import daily, discover, dbpf, ea, PROJECT, qa, read_only, SCHEMA
from hairphysics import casp


def attach(db, path, name, pin):
    qa.need(re.fullmatch(r"daily-(?:index|parts|meshes)-[a-z0-9-]+[.]sqlite", path.name)
            and daily.checked(path).parent == PROJECT / "evidence", "Use private inventory")
    header = json.loads(daily.checked(path.with_suffix(".json")).read_bytes())
    qa.need(qa.pin(path)["sha256"] == header["index_sha256"] == pin.upper(),
            "Metadata catalog pin mismatch")
    db.execute("ATTACH DATABASE ? AS " + name, (path.as_uri() + "?mode=ro&immutable=1",))
    return header


def batches(db, kind, names, root, tree, *, linked_only=False):
    # Include all contenders. An identical index row is still a distinct
    # provider. No deployment priority or material role is inferred.
    query = """SELECT p.p, p.name_hash, p.index_sha FROM inv.package p
               WHERE EXISTS(SELECT 1 FROM inv.resource r WHERE r.p=p.p
                 AND substr(r.id,1,8)=?) ORDER BY p.p"""
    for pid, key, digest in db.execute(query, (kind,)):
        name = names[pid]
        qa.need(ea.sha(name.encode("utf8")) == key, "Changed package order")
        wanted = db.execute("""SELECT id, offset, stored, size, code FROM inv.resource
            WHERE p=? AND substr(id,1,8)=? AND code!=65504 ORDER BY offset""", (pid, kind))
        if linked_only and kind == "015A1849":
            wanted = db.execute("""SELECT r.id,r.offset,r.stored,r.size,r.code FROM inv.resource r
                WHERE r.p=? AND substr(r.id,1,8)=? AND r.code!=65504
                AND EXISTS(SELECT 1 FROM parts.link l WHERE l.mesh=r.id AND l.hair=1)
                ORDER BY r.offset""", (pid, kind))
        rows = list(wanted)
        if not rows:
            continue
        with read_only(root, name, tree["files"][name]) as stream:
            entries, check, _ = ea.selected_index(stream, dbpf)
            qa.need(check == digest, "Changed DBPF index")
            for row in rows:
                entry = dbpf.ResourceEntry(*row)
                qa.need(entries[entry.key] == entry, "Resource location changed")
                yield pid, stream, entry


def read_parts(db, root, tree, names):
    db.executescript("""
        CREATE TABLE part(p INTEGER,id TEXT,body INTEGER,version INTEGER,age INTEGER,
                          species INTEGER,digest TEXT,error TEXT);
        CREATE TABLE link(p INTEGER,id TEXT,hair INTEGER,lod INTEGER,mesh TEXT);
    """)
    errors, versions, counts = Counter(), Counter(), Counter()
    for i, (pid, stream, entry) in enumerate(batches(db, "034AEECB", names, root, tree), 1):
        version = error = None
        try:
            raw = ea.read_payload(stream, entry, dbpf)
            version = struct.unpack_from("<I", raw)[0]
            part = casp.inspect(raw)
        except (ValueError, struct.error, IndexError, KeyError, OverflowError, zlib.error) as exc:
            error = type(exc).__name__ + ":" + str(exc).partition(":")[0][:80]
            errors[error] += 1
            db.execute("INSERT INTO part VALUES (?,?,NULL,?,NULL,NULL,NULL,?)",
                       (pid, entry.key, version, error))
        else:
            hair = int(part["body_type"] == 2)
            counts["decoded"] += 1
            if hair:
                counts["hair_candidates"] += 1
                versions[version] += 1
            db.execute("INSERT INTO part VALUES (?,?,?,?,?,?,?,NULL)",
                       (pid, entry.key, part["body_type"], version, part["age_gender_bits"],
                        part["species"], part["sha256"]))
            db.executemany("INSERT INTO link VALUES (?,?,?,?,?)",
                           ((pid,entry.key,hair,lod["level"],mesh)
                            for lod in part["lods"] for mesh in lod["mesh_keys"]))
        if i % 25000 == 0:
            db.commit()
            print("CASP", i, dict(counts), "rejected", sum(errors.values()), flush=True)
    db.executescript("""
        CREATE INDEX lookup_mesh ON link(mesh,hair);
        CREATE INDEX lookup_part ON link(p,id);
        CREATE INDEX part_id ON part(id,p);
    """)
    return dict(counts=counts, hair_versions=versions, failures=errors,
                linked_geometries=db.execute("SELECT count(DISTINCT mesh) FROM link WHERE hair=1").fetchone()[0],
                packages_with_hair=db.execute("SELECT count(DISTINCT p) FROM part WHERE body=2").fetchone()[0])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--stage", type=Path, required=True)
    parser.add_argument("--name", required=True)
    parser.add_argument("--index", type=Path, required=True)
    parser.add_argument("--index-sha256", required=True)
    args = parser.parse_args()
    qa.need(re.fullmatch("[a-z0-9-]{1,48}", args.name), "Unsafe identifier")
    dest = PROJECT / "evidence" / ("daily-parts-" + args.name + ".sqlite")
    qa.need(not os.path.lexists(dest), "Use a new private output")
    root, tree, names, _, config = discover(args.stage, dest)
    start = time.monotonic()
    with dest.open("xb"):
        pass
    with closing(sqlite3.connect(dest.as_uri()+"?mode=rw", uri=True)) as db:
        db.execute("PRAGMA temp_store=memory")
        inventory = attach(db, args.index, "inv", args.index_sha256)
        qa.need(inventory["schema"] == SCHEMA and inventory["tree_sha256"] == daily.digest(tree)
                and inventory["config_sha256"] == config, "Stale Daily inventory")
        result = read_parts(db, root, tree, names)
        db.commit()
    qa.need(tree == daily.inventory(root), "Daily changed during verification")
    qa.game_closed()
    result.update(index_sha256=qa.pin(dest)["sha256"], seconds=time.monotonic()-start,
                  inventory_sha256=args.index_sha256, tree_sha256=inventory["tree_sha256"],
                  profile_written=False, runtime_verified=False, raw_assets_stored=False)
    qa.write_new(dest.with_suffix(".json"), result)
    print(json.dumps(result, indent=2), flush=True)


if __name__=="__main__":
    main()
