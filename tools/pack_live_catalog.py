"""Build a private, versioned EA candidate cache from an existing verified EA inventory.

No game/CC resource bodies, labels or paths go in the binary. Installation-time
tool only. The caller must invalidate on provider, game or policy changes.
"""
import argparse
from collections import Counter, defaultdict
import csv
import hashlib
import json
from pathlib import Path
import struct
import sys

from build_ea_catalog import check_path, configured, geom_info, read_payload, selected_index, stamp
from probe_real_geom_profiles import mesh_segments
from verify_skin_pattern import pattern

HEADER = struct.Struct("<8sIIII32s32s32s")
ROW = struct.Struct("<32s32s32s32sIIQIIIHH60s60I")
MAGIC = b"THPEA001"
VERSION = 1
FOCUS = {(9636,2604), (3510,811), (16302,4365), (16302,4359)}


def digest(data):
    return hashlib.sha256(data).digest()


def channel_map(data):
    """Resolve first-use slots from a complete, version-checked GEOM tail."""
    start = 0 if data.startswith(b"GEOM") else 44
    version = struct.unpack_from("<I", data, start+4)[0]
    s = mesh_segments(data, start)
    if version in (12, 13, 14):
        from hairphysics import geom
        meta = geom.extract(data, full=True)["metadata"]
        tail = meta["decoded_tail"]
        bones = [int(key, 16) for key in tail["bone_hashes"]]
        count = len(bones)
        if (meta["geom_version"] != version or not tail["static_tail_decoded"]
                or not 1 <= count <= 256 or len(set(bones)) != count):
            raise ValueError("Invalid legacy palette")
    elif version == 15:
        pos = s["index_offset"] + s["index_extent"]
        table = start + 12 + struct.unpack_from("<I",data,start+8)[0]
        if table + struct.unpack_from("<I",data,start+12)[0] != len(data):
            raise ValueError("Bad TGI table")
        def word():
            nonlocal pos
            value = struct.unpack_from("<I",data,pos)[0]
            pos += 4
            return value
        stitches = word()
        if stitches > (table-pos)//8:
            raise ValueError("Bad stitch count")
        for _ in range(stitches):
            word()
            size = word()
            pos += 8*size
        seams = word()
        pos += 6*seams
        slots = word()
        pos += 66*slots
        count = word()
        if not 1 <= count <= 256:
            raise ValueError("Unsupported palette count")
        bones = [word() for _ in range(count)]
        states = word()
        if len(set(bones)) != count or pos+20*states != table:
            raise ValueError("Invalid palette or state extent")
    else:
        raise ValueError("Unsupported GEOM version")
    offsets = {}
    width = 0
    for kind,_,size in s["layout"]:
        offsets[kind] = width
        width += size
    ordered = {}
    for p in range(s["vertex_offset"], s["vertex_offset"]+s["vertex_extent"],width):
        for i in range(4):
            if data[p+offsets[5]+i]:
                slot = data[p+offsets[4]+i]
                if slot >= count:
                    raise ValueError("Weighted slot outside GEOM palette")
                ordered[slot] = bones[slot]
    return count, ordered


def source_pin(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream,"sha256").digest()


def pack(row, data, links):
    info = geom_info(data)
    if any(str(info[k]) != row[k] for k in ("raw_sha256","vertices","index_count","dx16_sha256","index_width")):
        raise ValueError("Geometry disagrees with verified inventory")
    skin_digest, used = pattern(data)
    count, ordered = channel_map(data)
    if len(ordered) != used:
        raise ValueError("Inconsistent active joint count")
    kind, group, instance = [int(x,16) for x in row["tgi"].split(":")]
    if kind != 0x015A1849 or not instance or not links:
        raise ValueError("Missing hair association")
    lod_mask = 0
    for key,lod,_,_,_ in links:
        if not key.startswith("034AEECB:") or not 0 <= lod < 32:
            raise ValueError("Unsupported hair reference")
        lod_mask |= 1 << lod
    semantic = digest(json.dumps(sorted(links),separators=(",",":")).encode())
    return ROW.pack(bytes.fromhex(info["dx16_sha256"]),bytes.fromhex(info["raw_sha256"]),
                    bytes.fromhex(skin_digest),semantic,kind,group,instance,
                    info["index_count"],info["vertices"],lod_mask,used,count,bytes(ordered),
                    *ordered.values(),*([0]*(60-used)))


def main():
    cli=argparse.ArgumentParser(description=__doc__)
    for k in ("legacy","catalog","game","out"):
        cli.add_argument("--"+k, type=Path,required=True)
    args=cli.parse_args()
    sys.path.insert(0,str(args.legacy/"src"))
    from hairphysics import dbpf,casp
    root=args.game.resolve(strict=True)
    private=(args.legacy/"evidence").resolve(strict=True)
    out=args.out.resolve()
    check_path(out.parent)
    check_path(args.catalog)
    if not out.is_relative_to(private) or out.exists() or out.with_suffix(".json").exists() or out.suffix!=".bin":
        raise ValueError("Choose a new private evidence .bin path")
    files=["inventory.json","links.json","ea-hair-index-r1.csv","ea-index-negative-r1.json","summary.json"]
    pins={name:source_pin(args.catalog/name).hex() for name in files}
    provenance=digest(json.dumps([VERSION,pins],sort_keys=True,separators=(",",":")).encode())
    game_file=root/"Game/Bin/TS4_x64.exe"
    check_path(game_file)
    game_pin=source_pin(game_file)
    def load(name):
        return json.loads((args.catalog/name).read_bytes())
    inventory=load("inventory.json")
    summary=load("summary.json")
    if summary["failures"] or not summary["source_metadata_unchanged"]:
        raise ValueError("Incomplete inventory")
    metadata=inventory["files"]
    ties=set(inventory["equal_priority"])
    missing=set(inventory["tombstones"])
    blocked=set(load("ea-index-negative-r1.json")["unrelated_matches"])
    links=load("links.json")
    with (args.catalog/files[2]).open(newline="",encoding="utf-8-sig") as stream:
        rows=list(csv.DictReader(stream))
    counts=Counter(r["dx16_sha256"] for r in rows)
    current={p.relative_to(root).as_posix():(p,priority,cfg) for p,priority,cfg in configured(root)}
    if current.keys()!=metadata.keys() or len(rows)!=summary["static_hair_geoms"]:
        raise ValueError("Provider set or inventory changed")
    def check_providers():
        for name,(path,priority,cfg) in current.items():
            info=metadata[name]
            if list(stamp(path))!=info["stamp"] or priority!=info["priority"] or cfg!=info["config_sha256"]:
                raise ValueError("Provider identity changed")
    check_providers()
    groups=defaultdict(list)
    witnesses=defaultdict(set)
    eligible=[]
    for row in rows:
        key=row["tgi"]
        h=row["dx16_sha256"]
        if (row["hair_only"]!="1" or row["dx16_multiplicity"]!="1" or h in blocked
             or counts[h]!=1 or key in ties or key in missing):
            continue
        eligible.append(row)
        groups[row["package"]].append(row)
        for cid,_,_,_,provider in links[key]:
            witnesses[provider].add(cid)
    if len(eligible)!=summary["unique_unblocked"]:
        raise ValueError("Candidate count changed")
    # Check the applicable CASPs again rather than assuming a name or a type.
    associations=set()
    entries={}
    for name in witnesses.keys() | groups.keys():
        path=current[name][0]
        with path.open("rb") as stream:
            index,idx,_=selected_index(stream,dbpf)
            if idx!=metadata[name]["header_index_sha256"]:
                raise ValueError("Package index changed")
            entries[name]={r["tgi"]:index[r["tgi"]] for r in groups[name]}
            for cid in sorted(witnesses[name],key=lambda k:index[k].offset):
                if cid in ties or cid in missing:
                    raise ValueError("Unresolved CASP")
                part=casp.inspect(read_payload(stream,index[cid],dbpf))
                if part["body_type"]!=2:
                    raise ValueError("Non-hair CASP")
                for lod in part["lods"]:
                    for mesh in lod["mesh_keys"]:
                        associations.add((name,cid,lod["level"],mesh))
    focused=[]
    records=[]
    skipped=[]
    def priority(name):
        return not any((int(r["index_count"]),int(r["vertices"])) in FOCUS for r in groups[name])
    for name in sorted(groups,key=priority):
        path=current[name][0]
        with path.open("rb") as stream:
            for row in sorted(groups[name],key=lambda r:entries[name][r["tgi"]].offset):
                key=row["tgi"]
                if not all((provider,cid,lod,key) in associations for cid,lod,_,_,provider in links[key]):
                    raise ValueError("CASP-to-LOD association changed")
                raw=read_payload(stream,entries[name][key],dbpf)
                if digest(raw).hex()!=row["raw_sha256"]:
                    raise ValueError("Provider geometry changed")
                try:
                    record=pack(row,raw,links[key])
                except (KeyError,ValueError,struct.error,IndexError) as err:
                    skipped.append([key,str(err)])
                    continue
                records.append(record)
                if (int(row["index_count"]),int(row["vertices"])) in FOCUS:
                    focused.append(dict(tgi=key,index_sha256=record[:32].hex(),skin_sha256=record[64:96].hex(),
                                        vertices=int(row["vertices"]),index_count=int(row["index_count"]),
                                        active_joints=struct.unpack_from("<H",record,156)[0]))
                    print(focused[-1],flush=True)
    check_providers()
    if source_pin(game_file)!=game_pin or any(pins[n]!=source_pin(args.catalog/n).hex() for n in files):
        raise ValueError("Input changed during catalog build")
    records.sort()
    if not records or any(a[:32]>=b[:32] for a,b in zip(records,records[1:])):
        raise ValueError("Ambiguous catalog")
    body=b"".join(records)
    header=HEADER.pack(MAGIC,VERSION,ROW.size,len(records),2,game_pin,provenance,digest(body))
    with out.open("xb") as stream:
        stream.write(header)
        stream.write(body)
    if out.read_bytes()!=header+body:
        raise ValueError("Catalog readback failed")
    report=dict(schema=VERSION,rows=len(records),skipped=skipped,bytes=len(header)+len(body),
                sha256=source_pin(out).hex(),game_sha256=game_pin.hex(),content_sha256=provenance.hex(),
                source_sha256=source_pin(Path(__file__)).hex(),inputs=pins,focus=focused,
                active_rig=False,scalp_verified=False,live_identity=False,raw_assets_stored=False)
    with out.with_suffix(".json").open("x",encoding="utf-8") as stream:
        json.dump(report,stream,indent=2)
    print("rows",len(records),"skipped",len(skipped),"sha256",report["sha256"])


if __name__=="__main__":
    main()
