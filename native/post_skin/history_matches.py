"""Offline, read-only correlation. Historical samples never authorize a draw."""
from collections import Counter, defaultdict
from pathlib import Path
import argparse
import hashlib
import json
from direct_matches import parse, HASH
from match_uploads import catalog

KNOWN = {900,902,931,933,967,992,924,978}
VISIBLE = {902,933,967,992,924,978}


def identify(row, index, blocked):
    # The runtime never exports raw geometry. Validate every required digest.
    if (row['identity_unqualified'] != '1' or row['current'] != '0'
            or int(row['batch']) <= 0 or int(row['exec']) <= 0 or int(row['ordinal']) <= 0
            or int(row['mode']) not in (4,5) or int(row['cb_offset']) % 256
            or not 0 <= int(row['delay_ticks16']) <= 45
            or not all(HASH.fullmatch(row[k]) and row[k] != '0'*64
                       for k in ('index_sha','vertex_sha','cb_sha'))):
        return 'incomplete_capture', None
    key=row['index_sha']
    entries=index.get(key, ())
    if key in blocked or len(entries)>1:
        return 'ambiguous_or_nonhair', None
    if not entries:
        return 'unlisted', None
    source,tgi,count,width,vertices=entries[0]
    if (int(row['count']), int(row['width']), int(row['ib_bytes'])) != (count,width,count*width):
        return 'index_extent', None
    if int(row['vb_bytes']) != 36*vertices:
        return 'vertex_extent', None
    vs=int(row['vs'])
    if vs not in KNOWN:
        return 'unknown_or_nonrender_stage', None
    if vs not in (924,978):
        stride=int(row['morph_stride'])
        if (not stride or stride*vertices!=int(row['morph_bytes'])
                or not HASH.fullmatch(row['morph_sha']) or row['morph_sha']=='0'*64):
            return 'missing_morph', None
    return 'historical_candidate', dict(source=source, tgi=tgi, vs=vs,
        ordinal=int(row['ordinal']), batch=int(row['batch']), execution=int(row['exec']),
        cb_offset=int(row['cb_offset']), cb_owner_known=int(row['cb_owner'])!=0,
        capture_delay_ticks16=int(row['delay_ticks16']), visible_stage=vs in VISIBLE,
        vertices=vertices, indices=count, weight_pattern=row.get("weight_pattern"),payload=row['cb_sha'], index_sha=key)


def analyse(lines,index,blocked):
    seen=set()
    counts=Counter()
    candidates=[]
    samples=defaultdict(set)
    poses={}
    for line in lines:
        if line.startswith("THP_POSE "):
            pose=parse(line)
            key=tuple(int(pose[k]) for k in ("batch","ordinal","exec"))
            if key in poses or pose.get("current")!="0":
                raise ValueError("Repeated or unqualified pose result")
            poses[key]=pose
            counts["pose_result_"+pose["rc"]]+=1
            continue
        if not line.startswith('THP_HISTORY '):
            continue
        row=parse(line)
        identity=tuple(int(row[k]) for k in ('lane','batch','ordinal'))
        if identity in seen:
            raise ValueError('Duplicate historical draw')
        seen.add(identity)
        reason,match=identify(row,index,blocked)
        counts[reason]+=1
        if match:
            key=tuple(int(row[k]) for k in ("batch","ordinal","exec"))
            pose=poses.get(key)
            if pose and pose["rc"]=="0":
                if (int(pose["vertices"])!=match["vertices"] or int(pose["vs"])!=match["vs"]
                        or not int(pose["palette"],16) or int(pose["palette"],16)>>60):
                    raise ValueError("Historical pose and recorded geometry differ")
                match.update(decoded_pose=pose["digest"],used_palette=pose["palette"])
                counts["decoded_candidate"]+=1
            candidates.append(match)
            samples[match['tgi']].add(match['payload'])
    return dict(runtime_qualified=False,current_pose_verified=False,draw_replacement=False,
                observations=len(seen),counts=dict(counts),candidates=candidates,
                distinct_constant_payloads={k:len(v) for k,v in samples.items()})


if __name__=='__main__':
    a=argparse.ArgumentParser(description=__doc__)
    for key in ('log','catalog','associations','cc'):
        a.add_argument(key,type=Path)
    args=a.parse_args()
    paths=[args.log,args.catalog/'ea-hair-index-r1.csv',args.catalog/'ea-index-negative-r1.json',
           args.cc,args.associations]
    raw=[p.read_bytes() for p in paths]
    result=analyse(raw[0].decode('utf-8').splitlines(),
                   *catalog(raw[1].decode('utf-8-sig'),*(json.loads(b) for b in raw[2:])))
    result['inputs']={p.name:hashlib.sha256(b).hexdigest() for p,b in zip(paths,raw)}
    print(json.dumps(result,indent=2))
