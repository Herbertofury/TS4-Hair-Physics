"""Offline read-only EA skin comparison. Emits hashes and histograms only.
Field names match the diagnostic order in native/dx11/skin_identity.hpp.
A matching pattern alone is never a live identity or rig certificate.
"""
import argparse
from collections import Counter, defaultdict
import hashlib
import json
from pathlib import Path
import struct
import sys

from build_ea_catalog import configured, check_path, geom_info, read_payload, selected_index, stamp
from pack_live_catalog import FOCUS, HEADER, MAGIC, ROW, VERSION, source_pin
from probe_real_geom_profiles import mesh_segments
from verify_skin_pattern import pattern


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def details(data):
    skin_hash, joint_count = pattern(data)
    meta = mesh_segments(data, 0 if data.startswith(b"GEOM") else 44)
    channels = {}
    stride = 0
    for kind, _, size in meta["layout"]:
        channels[kind] = stride
        stride += size
    labels = {}
    joint_rows = bytearray()
    weight_rows = []
    positive = Counter()
    sums = Counter()
    first = meta["vertex_offset"]
    for p in range(first, first+meta["vertex_extent"], stride):
        js = data[p+channels[4]:p+channels[4]+4]
        ws = data[p+channels[5]:p+channels[5]+4]
        weight_rows.append(ws)
        sums[sum(ws)] += 1
        positive[sum(w != 0 for w in ws)] += 1
        for joint, w in zip(js, ws):
            joint_rows.append(labels.setdefault(joint, len(labels)+1) if w else 0)
    raw_weights = b"".join(weight_rows)
    combined = bytearray(2*len(joint_rows))
    combined[::2] = joint_rows
    combined[1::2] = raw_weights
    if len(labels) != joint_count or sha(combined) != skin_hash:
        raise ValueError("First-use labels disagree with the original pattern verifier")
    return dict(weight_pattern=skin_hash, weights=sha(raw_weights), labels=sha(joint_rows),
                sorted_rows=sha(b"".join(sorted(weight_rows))),
                sorted_lanes=sha(b"".join(bytes(sorted(row)) for row in weight_rows)),
                active_joints=joint_count, positive=[positive[n] for n in range(1,5)],
                sums=dict(sorted(sums.items())))


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    for option in ("game","legacy","catalog","out"):
        cli.add_argument("--"+option, type=Path, required=True)
    cli.add_argument("--matches", type=Path, action="append", default=[])
    cli.add_argument("--tgi", action="append", default=[])
    args = cli.parse_args()
    sys.path.insert(0, str(args.legacy/"src"))
    from hairphysics import dbpf
    check_path(args.catalog)
    out = args.out.resolve()
    check_path(out.parent)
    if not out.is_relative_to((args.legacy/"evidence").resolve()) or out.exists():
        raise ValueError("New private receipt required")
    root = args.game.resolve(strict=True)
    inv = args.catalog.parent/"inventory.json"
    provenance = json.loads(args.catalog.with_suffix(".json").read_bytes())
    raw = args.catalog.read_bytes()
    if (sha(raw) != provenance["sha256"] or source_pin(inv).hex()!=provenance["inputs"]["inventory.json"]
            or source_pin(root/"Game/Bin/TS4_x64.exe").hex()!=provenance["game_sha256"]):
        raise ValueError("Mismatched catalog, inventory or game")
    header = HEADER.unpack_from(raw)
    if (header[:3] != (MAGIC,VERSION,ROW.size) or header[3]*ROW.size + HEADER.size != len(raw)
            or hashlib.sha256(raw[HEADER.size:]).digest()!=header[-1]):
        raise ValueError("Invalid catalog")
    inventory = json.loads(inv.read_bytes())["files"]
    wanted = set(args.tgi)
    observations = defaultdict(list)
    for path in args.matches:
        check_path(path)
        for record in json.loads(path.read_bytes())["candidates"]:
            if record.get("source")=="EA":
                wanted.add(record["tgi"])
                observations[record["tgi"]].append(record)
    selected = {}
    for record in ROW.iter_unpack(raw[HEADER.size:]):
        key = dbpf.tgi(*record[4:7])
        if key in wanted or tuple(record[7:9]) in FOCUS:
            selected[key] = record
    if wanted-set(selected):
        raise ValueError("Missing or ambiguous TGI: "+str(wanted-set(selected)))
    providers = {}
    current = {p.relative_to(root).as_posix():(p,priority,cfg) for p,priority,cfg in configured(root)}
    if current.keys()!=inventory.keys():
        raise ValueError("Provider inventory changed")
    # The private inventory records the resolved winning package for each TGI.
    import csv
    with (inv.parent/"ea-hair-index-r1.csv").open(encoding="utf-8-sig",newline="") as stream:
        for row in csv.DictReader(stream):
            if row["tgi"] in selected:
                providers.setdefault(row["package"],[]).append(row["tgi"])
    rows = {}
    for name, keys in providers.items():
        path,priority,cfg = current[name]
        expected = inventory[name]
        if (list(stamp(path))!=expected["stamp"] or priority!=expected["priority"]
                or cfg!=expected["config_sha256"]):
            raise ValueError("Provider changed")
        with path.open("rb") as stream:
            entries, index_hash, _ = selected_index(stream,dbpf)
            if index_hash!=expected["header_index_sha256"]:
                raise ValueError("Source package index changed")
            for key in keys:
                mesh = read_payload(stream,entries[key],dbpf)
                info = geom_info(mesh)
                stat = details(mesh)
                idx, geom, skin = selected[key][:3]
                if (idx.hex(),geom.hex(),skin.hex())!=(info["dx16_sha256"],info["raw_sha256"],stat["weight_pattern"]):
                    raise ValueError("Catalog mismatch: "+key)
                live = [v for v in observations[key] if v.get("index_sha")==idx.hex()
                        and v["vertices"]==info["vertices"] and v["indices"]==info["index_count"]]
                results = Counter("unavailable" if not v.get("weight_pattern") else
                                  "matched" if v["weight_pattern"]==stat["weight_pattern"] else
                                  "mismatch" for v in live)
                rows[key] = dict(index_sha=idx.hex(),geometry_sha=geom.hex(),
                                 vertices=info["vertices"],indices=info["index_count"],
                                 history_weight_results=results,**stat)
        if list(stamp(path))!=expected["stamp"]:
            raise ValueError("Source changed during verification")
    if rows.keys()!=selected.keys():
        raise ValueError("Missing provider")
    report = dict(schema=1,catalog_sha256=sha(raw),tool_sha256=source_pin(Path(__file__)).hex(),
                  live_ownership=False, raw_assets_stored=False, rows=rows)
    with out.open("x",encoding="utf-8") as stream:
        json.dump(report,stream,indent=2,sort_keys=True)
    print("verified",len(rows),"meshes, receipt",source_pin(out).hex())


if __name__=="__main__":
    main()
