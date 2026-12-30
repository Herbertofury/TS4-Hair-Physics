"""Correlate direct DX11 observations, static topology and submission receipts.

A match cannot authorize deformation. No raw meshes, process pointers or Sim names.
"""
import argparse
from collections import Counter
from pathlib import Path
import hashlib
import json
import re

from match_uploads import catalog, HASH

BUFFER = re.compile(r"(\d+):(\d+)\+(\d+)/(\d+):(\d+)")
STAGES = {"924": "0c09f08016b8b2fd008624108d6c7b986e9ed798542b6ab89d08247d220a7b1e",
          "978": "b71b3fb76adcae370667f73c6886cc5dc43b4a0b9022e87d5dd3bf09c518c8c4"}


def parse(line):
    fields = {}
    for pair in line.split()[1:]:
        k, sep, v = pair.partition("=")
        if not sep or k in fields:
            raise ValueError("Invalid or duplicate trace field")
        fields[k] = v
    return fields


def analyse(lines, index, blocked):
    pending, submitted, counts = [], Counter(), Counter()
    health = {}
    contexts = Counter()
    ready = False
    for line in lines:
        if line.startswith("THP_DIRECT_READY "):
            if ready:
                raise ValueError("Analyse one process at a time")
            ready = parse(line).get("draw_mutation") == "0"
            if not ready:
                raise ValueError("Unexpected runtime mode")
        elif line.startswith("THP_HEALTH "):
            health = parse(line)
        elif line.startswith("THP_EXECUTED "):
            e = parse(line)
            if int(e["samples"]) > 0 and int(e["indexed"]) >= int(e["samples"]):
                submitted[int(e["batch"])] += 1
        elif line.startswith("THP_DRAW "):
            row = parse(line)
            if row["identity_unqualified"] != "1":
                raise ValueError("Not a diagnostic record")
            pending.append(row)
    if not ready:
        raise ValueError("No direct observer acknowledgement")
    records = []
    for r in pending:
        deferred = r["deferred"] == "1"
        batch = int(r["batch"])
        execution = submitted[batch] if deferred else None
        ctx = ("recorded" if not execution else "submitted") if deferred else "immediate"
        contexts[ctx] += 1
        obj = dict(ordinal=int(r["ordinal"]), batch=batch, context=ctx,
                   observed_executions=execution,stage=r["vs"],ranged=r["ranged"]=="1")
        if r["map_type"] != "0":
            counts["map_"+r["map_type"]] += 1
        if r["pose_candidate"] == "1":
            if (STAGES.get(r["vs"]) != r["sha"] or r["range_valid"]!="1"
                    or int(r["bytes"]) < 3024 or r["map_type"]!="0"
                    or not all(HASH.fullmatch(r[k]) for k in ("skin","world"))):
                raise ValueError("Inconsistent pose provenance")
            counts["sampled_pose"] += 1
            obj.update(world=r["world"],skin=r["skin"])
        digest=r.get("index_sha","")
        entries=index.get(digest,())
        if not HASH.fullmatch(digest):
            why="no_index_upload"
        elif digest in blocked or len(entries)>1:
            why="ambiguous_or_nonhair"
        elif not entries:
            why="outside_fixture"
        else:
            source,key,n,width,vertices=entries[0]
            ib,vb=(BUFFER.fullmatch(r[k]) for k in ("ib","vb"))
            if not ib or not vb:
                raise ValueError("Invalid buffer record")
            ib,vb=tuple(map(int,ib.groups())),tuple(map(int,vb.groups()))
            if [int(r[k]) for k in ("count","first","base","instances","start")]!=[n,0,0,1,0]:
                why="different_range"
            elif not ib[0] or ib[1:4]!=(width,0,n*width) or ib[4] not in (1,2,3):
                why="index_extent"
            elif not vb[0] or vb[1:4]!=(36,0,vertices*36) or vb[4] not in (1,2,3):
                why="vertex_extent"
            elif deferred and execution!=1:
                why="missing_or_repeated_execution"
            elif r["vs"] not in STAGES or STAGES[r["vs"]]!=r["sha"]:
                why="unknown_stage"
            else:
                why="topology_candidate"
                obj.update(source=source,tgi=key)
        counts[why]+=1
        obj["classification"]=why
        records.append(obj)
    return dict(runtime_qualified=False,observations=len(records),contexts=dict(contexts),
                counts=dict(counts),last_health=health,records=records)


if __name__=="__main__":
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("log",type=Path)
    p.add_argument("evidence",type=Path)
    p.add_argument("cc",type=Path)
    a=p.parse_args()
    sources=[a.log,a.evidence/"ea-hair-index-r1.csv",a.evidence/"ea-index-negative-r1.json",
             a.cc,a.evidence/"association-rust-r2.json"]
    raw=[x.read_bytes() for x in sources]
    index=catalog(raw[1].decode("utf-8-sig"),*(json.loads(x) for x in raw[2:]))
    result=analyse(raw[0].decode("utf-8").splitlines(),*index)
    result["inputs"]={x.name:hashlib.sha256(b).hexdigest() for x,b in zip(sources,raw)}
    print(json.dumps(result,indent=2))
