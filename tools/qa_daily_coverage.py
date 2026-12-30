"""Cross-check private catalog receipts and report static coverage, never activation."""
import argparse
from collections import Counter, defaultdict
import csv
import io
import json
from pathlib import Path
import sqlite3

from qa_daily_assets import attach, daily, ea, PROJECT, qa


def geometry_status(rows, shared, fingerprints, ea_indices):
    if not rows:
        return "missing"
    if shared:
        return "also_nonhair"
    if len(rows) != 1:
        return "duplicate_provider"
    idx, error, bound, priority = rows[0]
    if priority is None:
        return "overlapping_priorities"
    if error or not idx:
        return "rejected_geometry"
    if bound != 1:
        return "different_rig"
    if fingerprints[idx] != 1:
        return "shared_index_pattern"
    if idx in ea_indices:
        return "same_index_as_ea_hair"
    return "static_candidate"


def ea_refs(catalog_sha):
    folder = PROJECT / "evidence" / "ea-catalog"
    meta = json.loads(daily.checked(folder/"live-r1.json").read_bytes())
    qa.need(meta["sha256"] == catalog_sha, "Wrong EA catalog")
    def verified(name):
        data = daily.checked(folder/name).read_bytes()
        qa.need(ea.sha(data) == meta["inputs"][name], "EA baseline mismatch")
        return data
    meshes = json.loads(verified("links.json"))
    rows = csv.DictReader(io.StringIO(verified("ea-hair-index-r1.csv").decode("utf-8-sig")))
    return set(meshes), {row["dx16_sha256"] for row in rows}


def summarize(db, ea_keys, ea_indices):
    fingerprints = Counter()
    records = defaultdict(list)
    versions, shaders, errors = Counter(), Counter(), Counter()
    inventory = {k: (count, priority) for k,count,priority in db.execute("""
        SELECT r.id, count(*), min(p.priority) FROM inv.resource r
        JOIN inv.package p ON p.p=r.p GROUP BY r.id
    """) if k.startswith("034AEECB:")}
    hair = {row[0] for row in db.execute("SELECT DISTINCT mesh FROM parts.link WHERE hair=1")}
    shared = {row[0] for row in db.execute("SELECT DISTINCT mesh FROM parts.link WHERE hair=0")}
    for code,sig,error,rig,version,shader,priority in db.execute("""
        SELECT g.id,g.idx,g.error,g.adult_rig,g.version,g.shader,p.priority
        FROM meshes.geom g JOIN inv.package p ON p.p=g.p
    """):
        if sig:
            fingerprints[sig] += 1
        if code not in hair:
            continue
        records[code].append((sig, error, rig, priority))
        versions[str(version)] += 1
        shaders[f"{shader:08X}" if shader is not None else "unknown"] += 1
        if error:
            errors[error] += 1
    status = {k: geometry_status(records[k], k in shared, fingerprints, ea_indices) for k in hair}
    for k in hair & ea_keys:
        if status[k] == "missing":
            status[k] = "ea_reference"
        elif status[k] == "static_candidate":
            status[k] = "ea_override"
    styles, lods = defaultdict(set), defaultdict(set)
    for part, lod, mesh in db.execute("SELECT id,lod,mesh FROM parts.link WHERE hair=1"):
        lods[lod].add(mesh)
        if lod == 0:
            styles[part].add(mesh)
    parts = {row[0] for row in db.execute("SELECT DISTINCT id FROM parts.part WHERE body=2")}
    outcomes, sets = Counter(), set()
    for key in parts:
        count, priority = inventory[key]
        if count != 1:
            outcomes["duplicate_part"] += 1
        elif priority is None:
            outcomes["unresolved_priority"] += 1
        elif not styles[key]:
            outcomes["missing_lod0"] += 1
        else:
            flags = Counter(status[x] for x in styles[key])
            if len(flags) == 1 and "static_candidate" in flags:
                outcomes["all_lod0_links_candidates"] += 1
                sets.add(tuple(sorted(styles[key])))
            elif flags["static_candidate"]:
                outcomes["partial_lod0"] += 1
            else:
                outcomes["no_lod0_candidate"] += 1
    return dict(distinct_parts=len(parts), parts=outcomes, distinct_complete_lod0_sets=len(sets),
                distinct_mesh_keys=len(hair), meshes=Counter(status.values()),
                by_lod={lod:Counter(status[m] for m in values) for lod,values in lods.items()},
                hair_resource_versions=versions, hair_shaders=shaders, hair_rejections=errors)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for kind in ("index", "parts", "meshes"):
        parser.add_argument("--"+kind, type=Path, required=True)
        parser.add_argument("--"+kind+"-sha256", required=True)
    parser.add_argument("--output", required=True)
    args = parser.parse_args()
    dest = daily.evidence_path(args.output)
    qa.need(not dest.exists(), "New report required")
    db = sqlite3.connect("file::memory:", uri=True)
    try:
        db.execute("PRAGMA temp_store=memory")
        index = attach(db, args.index, "inv", args.index_sha256)
        parts = attach(db, args.parts, "parts", args.parts_sha256)
        meshes = attach(db, args.meshes, "meshes", args.meshes_sha256)
        qa.need(index["tree_sha256"] == parts["tree_sha256"] == meshes["tree_sha256"]
                and args.index_sha256.upper() == parts["inventory_sha256"].upper() == meshes["inventory_sha256"].upper()
                and args.parts_sha256.upper() == meshes["parts_sha256"].upper(), "Mismatched receipts")
        summary = summarize(db, *ea_refs(meshes["catalog_sha256"]))
    finally:
        db.close()
    summary.update(scope="static Daily source candidates against neutral adult human rig",
                   inventory_sha256=args.index_sha256, parts_sha256=args.parts_sha256,
                   meshes_sha256=args.meshes_sha256, metadata_sha256=index["tree_sha256"],
                   deployed=False, loaded_in_game=False, material_verified=False, eligible_for_render=False)
    qa.write_new(dest, summary)
    print(json.dumps(summary, indent=2))


if __name__ == "__main__":
    main()
