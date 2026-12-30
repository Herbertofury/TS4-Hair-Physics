"""Verify packed-position and influence discrimination on conflicting Daily index digests."""
from collections import Counter, defaultdict
from contextlib import closing
import argparse
import os
from pathlib import Path
import re
import sqlite3
import time
from qa_daily_assets import PROJECT, qa, ea, dbpf, read_only, discover, attach, daily
from packed_identity import signature


def collect(db, root, names, tree):
    db.executescript("""
        CREATE TABLE signatures(id TEXT, p INTEGER, idx TEXT, pos TEXT, skin TEXT, combined TEXT, reason TEXT);
        CREATE TEMP TABLE repeated AS SELECT idx FROM meshes.geom WHERE idx IS NOT NULL
          GROUP BY idx HAVING count(*)>1 AND sum(adult_rig=1)>0;
        CREATE UNIQUE INDEX temp.repeated_index ON repeated(idx);
    """)
    groups = defaultdict(list)
    for key,pid,digest,index,offset,stored,size,code,index_sha,name_digest in db.execute("""
        SELECT g.id,g.p,g.payload,g.idx,r.offset,r.stored,r.size,r.code,p.index_sha,p.name_hash
        FROM repeated x JOIN meshes.geom g ON g.idx=x.idx
        JOIN inv.resource r ON r.id=g.id AND r.p=g.p JOIN inv.package p ON p.p=r.p
        ORDER BY g.p,r.offset
    """):
        qa.need(ea.sha(names[pid].encode("utf8")) == name_digest, "Changed package ordering")
        groups[pid].append((key,digest,index,dbpf.ResourceEntry(key,offset,stored,size,code),index_sha))
    count=0
    for pid, rows in groups.items():
        rel=names[pid]
        with read_only(root,rel,tree["files"][rel]) as stream:
            entries,pin,_=ea.selected_index(stream,dbpf)
            for key,digest,index,entry,expected in rows:
                qa.need(entries[key]==entry and pin==expected, "Changed DBPF row")
                raw=ea.read_payload(stream,entry,dbpf)
                qa.need(ea.sha(raw)==digest and ea.geom_info(raw)["dx16_sha256"]==index, "Changed source")
                try:
                    pos,skin,combined=signature(raw,bytes.fromhex(index))
                except ValueError as exc:
                    db.execute("INSERT INTO signatures VALUES (?,?,?,NULL,NULL,NULL,?)",(key,pid,index,str(exc)))
                else:
                    db.execute("INSERT INTO signatures VALUES (?,?,?,?,?,?,NULL)",
                               (key,pid,index,pos.hex(),skin.hex(),combined.hex()))
                count+=1
                if count%1000==0:
                    print("Signatures processed",count,flush=True)
        if count%1000<len(rows):
            db.commit()
    db.commit()


def evaluate(db):
    entries = list(db.execute("""
        SELECT s.id,s.idx,s.pos,s.skin,s.combined,s.reason,g.adult_rig,p.priority
        FROM signatures s JOIN meshes.geom g ON g.id=s.id AND g.p=s.p
        JOIN inv.package p ON p.p=s.p
    """))
    totals = Counter()
    providers = Counter(row[0] for row in entries)
    patterns = Counter((r[1],r[3]) for r in entries)
    positions = Counter((r[1],r[2]) for r in entries)
    repeated = Counter(r[4] for r in entries)
    unsupported = {r[1] for r in entries if r[5]}
    for key,idx,pos,weights,full,error,adult,priority in entries:
        if adult!=1 or providers[key]!=1 or priority is None:
            totals["other_or_ambiguous_provider"]+=1
        elif idx in unsupported:
            totals["incomplete_bucket"]+=1
        else:
            totals["weight_only_unique"] += patterns[idx,weights]==1
            totals["position_only_unique"] += positions[idx,pos]==1
            totals["combined_unique"] += repeated[full]==1
            totals["combined_ambiguous"] += repeated[full]!=1
    return dict(records=len(entries),counts=totals,errors=Counter(r[5] for r in entries if r[5]))


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    for key in ("index","meshes","stage"):
        parser.add_argument("--"+key, type=Path, required=True)
    for key in ("index-sha256","meshes-sha256","name"):
        parser.add_argument("--"+key, required=True)
    a=parser.parse_args()
    qa.need(re.fullmatch("[a-z0-9-]{1,48}",a.name),"Invalid receipt name")
    dest=PROJECT/"evidence"/("daily-collision-"+a.name+".sqlite")
    qa.need(not os.path.lexists(dest),"Private output already exists")
    root,tree,names,_,config=discover(a.stage,dest)
    start=time.monotonic()
    with dest.open("xb"):
        pass
    with closing(sqlite3.connect(dest.as_uri()+"?mode=rw",uri=True)) as db:
        db.execute("PRAGMA temp_store=memory")
        index=attach(db,a.index,"inv",a.index_sha256)
        meshes=attach(db,a.meshes,"meshes",a.meshes_sha256)
        qa.need(index["tree_sha256"]==meshes["tree_sha256"]==daily.digest(tree)
                and index["config_sha256"]==config and a.index_sha256.upper()==meshes["inventory_sha256"].upper(),
                "Changed inputs")
        collect(db,root,names,tree)
        summary=evaluate(db)
    qa.need(tree==daily.inventory(root),"Daily metadata changed")
    qa.game_closed()
    summary.update(seconds=time.monotonic()-start,inventory_sha256=a.index_sha256,
                   meshes_sha256=a.meshes_sha256,index_sha256=qa.pin(dest)["sha256"],
                   raw_assets_stored=False, live_packing_verified=False,owner_verified=False)
    qa.write_new(dest.with_suffix(".json"),summary)
    print(summary)


if __name__=="__main__":
    main()
