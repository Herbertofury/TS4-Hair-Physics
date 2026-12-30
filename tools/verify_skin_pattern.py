"""Join only readback candidates to actual selected EA source skin and topology."""
import argparse
import csv
import hashlib
import json
from pathlib import Path
import sys
from build_ea_catalog import check_path, geom_info, configured, selected_index, stamp
from probe_real_geom_profiles import mesh_segments


def pattern(data):
    offset=0 if data.startswith(b'GEOM') else 44
    meta=mesh_segments(data,offset)
    channels={}
    stride=0
    for kind,encoding,size in meta['layout']:
        if kind in (4,5):
            if kind in channels or (encoding,size)!=(2,4):
                raise ValueError('Unsupported source influences')
            channels[kind]=stride
        stride+=size
    if len(channels)!=2 or stride!=meta['vertex_stride']:
        raise ValueError('Missing skin')
    first=meta['vertex_offset']
    labels={}
    out=bytearray()
    for base in range(first,first+meta['vertex_extent'],stride):
        joints=data[base+channels[4]:base+channels[4]+4]
        weights=data[base+channels[5]:base+channels[5]+4]
        if len(joints)!=4 or len(weights)!=4 or not 250<=sum(weights)<=260:
            raise ValueError('Malformed influences')
        for joint,weight in zip(joints,weights):
            out.extend((labels.setdefault(joint,len(labels)+1) if weight else 0,weight))
    if not 0<len(labels)<=60:
        raise ValueError('Unsupported joint count')
    return hashlib.sha256(out).hexdigest(),len(labels)


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    for k in ('game','legacy','catalog','matches'):
        parser.add_argument("--"+k,type=Path,required=True)
    args=parser.parse_args()
    sys.path.insert(0,str(args.legacy/'src'))
    from hairphysics import dbpf
    observed=json.loads(args.matches.read_bytes())
    catalog=args.catalog
    raw=(catalog/'ea-hair-index-r1.csv').read_bytes()
    if hashlib.sha256(raw).hexdigest()!=observed['inputs']['ea-hair-index-r1.csv']:
        raise ValueError('Different index')
    metadata=json.loads((catalog/'inventory.json').read_bytes())['files']
    current={p.relative_to(args.game).as_posix():(p,priority,cfg)
             for p,priority,cfg in configured(args.game)}
    if metadata.keys()!=current.keys():
        raise ValueError('Provider list changed')
    for name,(p,priority,cfg) in current.items():
        m=metadata[name]
        if list(stamp(p))!=m['stamp'] or priority!=m['priority'] or cfg!=m['config_sha256']:
            raise ValueError('Provider changed')
    wanted={v['tgi'] for v in observed['candidates'] if v['source']=='EA'}
    matches=[]
    for row in csv.DictReader(raw.decode('utf-8-sig').splitlines()):
        key=row['tgi']
        if key not in wanted or row['hair_only']!='1' or row['dx16_multiplicity']!='1':
            continue
        name=row['package']
        if name not in current:
            raise ValueError('Missing indexed provider')
        path=current[name][0]
        check_path(path)
        with path.open('rb') as stream:
            _,idx,_=selected_index(stream,dbpf)
            if idx!=metadata[name]['header_index_sha256']:
                raise ValueError('Source index changed')
            stream.seek(0)
            data=dbpf.PackageIndex(stream).read_resource(key)
        info=geom_info(data)
        if list(stamp(path))!=metadata[name]['stamp'] or info['raw_sha256']!=row['raw_sha256']:
            raise ValueError('Source bytes changed')
        try:
            digest,joints=pattern(data)
        except ValueError as error:
            matches.append(dict(tgi=key,unsupported=str(error)))
            continue
        draws=[v for v in observed['candidates'] if v['source']=='EA' and v['tgi']==key
               and v['index_sha']==info['dx16_sha256'] and v['vertices']==info['vertices']]
        same=[v['ordinal'] for v in draws if v.get('weight_pattern')==digest]
        matches.append(dict(tgi=key,source_skin=digest,joints=joints,topology_samples=len(draws),
                            ordered_weight_matches=same,live_actor_qualified=False))
    print(json.dumps(matches,indent=2))


if __name__=='__main__':
    main()
