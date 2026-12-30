"""Read-only genuine CC GEOM parser equivalence (no asset copies or writes)."""
import argparse, hashlib, json, pathlib, struct, subprocess, sys

def identity(path):
    with path.open('rb') as f: digest=hashlib.file_digest(f,'sha256').hexdigest()
    return path.stat().st_size,digest.lower()

def mesh_segments(payload, offset):
    # Exact source byte spans: independent decoder of observed GEOM format.
    p=offset+4
    def u32():
        nonlocal p
        v=struct.unpack_from('<I',payload,p)[0];p+=4;return v
    version=u32();u32();u32();shader=u32()
    if shader:p+=4+struct.unpack_from('<I',payload,p)[0]
    u32();u32();vertices=u32();fields=u32();layout=[]
    for _ in range(fields):
        kind=u32();subtype=u32();size=payload[p];p+=1;layout.append([kind,subtype,size])
    stride=sum(x[2] for x in layout);vertex_start=p;p+=vertices*stride;u32();width=payload[p];p+=1;points=u32();index_start=p
    return {'vertex_offset':vertex_start,'vertex_extent':vertices*stride,'vertex_stride':stride,'vertex_sha256':hashlib.sha256(payload[vertex_start:vertex_start+vertices*stride]).hexdigest(),'layout':layout,'index_offset':index_start,'index_width':width,'index_count':points,'index_extent':points*width,'index_sha256':hashlib.sha256(payload[index_start:index_start+points*width]).hexdigest()}

def main():
    ap=argparse.ArgumentParser();ap.add_argument('--probe',type=pathlib.Path);ap.add_argument('--legacy-root',type=pathlib.Path,required=True);ap.add_argument('--hair-root',type=pathlib.Path,required=True);a=ap.parse_args()
    sys.path.insert(0,str(a.legacy_root/'src'));from hairphysics.dbpf import PackageIndex
    prior=a.legacy_root/'evidence'/'resource-corpus.json';corpus=json.loads(prior.read_text(encoding='utf-8'));prior_size,prior_sha=identity(prior)
    probe_identity=identity(a.probe) if a.probe else None
    proc=subprocess.Popen([str(a.probe.resolve()),'--historical-verified-fixture-stdin'],stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.PIPE) if a.probe else None
    report=[]
    try:
        for package in corpus['packages']:
            relative=package['path'].split('\\Hair\\',1)[1];source=a.hair_root/relative
            expected=(package['bytes'],package['sha256'].lower());assert identity(source)==expected,relative
            with source.open('rb') as f:
                index=PackageIndex(f)
                for row in package['geoms']:
                    raw=index.read_resource(row['key']);md=row['metadata'];sha=hashlib.sha256(raw).hexdigest()
                    assert len(raw)==row['bytes'] and sha==md['resource_sha256'].lower(),row['key']
                    offset=0 if raw.startswith(b'GEOM') else 44;assert raw[offset:offset+4]==b'GEOM'
                    segments=mesh_segments(raw,offset)
                    if proc:
                        proc.stdin.write(struct.pack('<II',offset,len(raw)));proc.stdin.write(raw);proc.stdin.flush()
                        line=proc.stdout.readline();assert line,(row['key'],proc.poll())
                        observed=json.loads(line)
                        assert observed=={'version':row['version'],'vertices':row['vertices'],'triangles':row['triangles'],'skin_vertices':row['vertices'],'palette_hashes':[h.upper().removeprefix('0X').zfill(8) for h in md['decoded_tail']['bone_hashes']],'weighted_palette_entries':row['weighted_palette_entries'],'runtime_claim':False},(relative,row['key'],observed)
                        # Bit-identical float positions, exact u32 face indices,
                        # exact palette-index bytes and corresponding f32 weights.
                        offsets={};cursor=0
                        for kind,subtype,size in segments['layout']:
                            if kind in (1,4,5):offsets[kind]=(cursor,size,subtype)
                            cursor+=size
                        start=segments['vertex_offset'];stride=segments['vertex_stride'];n=row['vertices']
                        pos=b''.join(raw[start+i*stride+offsets[1][0]:start+i*stride+offsets[1][0]+12] for i in range(n))
                        i0=segments['index_offset'];w=segments['index_width'];faces=b''.join(struct.pack('<I',int.from_bytes(raw[i0+i*w:i0+(i+1)*w],'little')) for i in range(segments['index_count']))
                        skin=bytearray();io,_,_=offsets[4];wo,ws,wt=offsets[5]
                        for i in range(n):
                            base=start+i*stride;skin.extend(raw[base+io:base+io+4]);weights=raw[base+wo:base+wo+ws]
                            skin.extend(struct.pack('<4f',*(x/255.0 for x in weights)) if wt==2 else weights)
                        for label,expected_bytes in [('positions',pos),('indices',faces),('skin',skin)]:
                            assert proc.stdout.read(len(expected_bytes))==expected_bytes,(relative,row['key'],label)
                    report.append({'package_sha256':expected[1],'package_relative':relative,'tgi':row['key'],'raw_sha256':sha,'raw_extent':len(raw),'version':row['version'],'vertices':row['vertices'],'triangles':row['triangles'],**segments})
            assert identity(source)==expected,relative
        if proc:
            proc.stdin.close();assert proc.wait(timeout=30)==0,proc.stderr.read().decode('utf-8','replace')
    finally:
        if proc and proc.poll() is None:proc.kill();proc.wait()
    assert identity(prior)==(prior_size,prior_sha)
    if a.probe:assert identity(a.probe)==probe_identity
    assert len(report)==53 and len(corpus['packages'])==8 and sum(x['vertices'] for x in report)==198865
    result={'source_packages':len(corpus['packages']),'geom_resources':len(report),'total_vertices':sum(x['vertices'] for x in report),'rust_parser_equivalent':bool(proc),'active_rig_qualified':False,'runtime_game_claim':False,'rows':report}
    if proc:result.update({'probe_binary_sha256':probe_identity[1],'probe_binary_bytes':probe_identity[0],'historical_corpus_sha256':prior_sha,'historical_corpus_bytes':prior_size,'exact_position_records':sum(x['vertices'] for x in report),'exact_index_records':sum(x['index_count'] for x in report),'exact_skin_records':sum(x['vertices'] for x in report),'source_packages_unchanged':True,'raw_asset_files_written':False})
    print(json.dumps(result,indent=2))

if __name__=='__main__':main()
