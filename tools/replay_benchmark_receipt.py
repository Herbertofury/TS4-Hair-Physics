"""Explicit owned replay-benchmark receipt, no game/renderer invocation."""
import argparse,hashlib,json,pathlib,re,subprocess,time
ROOT=pathlib.Path(__file__).resolve().parents[1]
def pin(path):
    path=path.resolve();h=hashlib.sha256();n=0
    with path.open('rb') as f:
        for block in iter(lambda:f.read(1024*1024),b''):h.update(block);n+=len(block)
    return {'path':str(path),'sha256':h.hexdigest().upper(),'bytes':n}
def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--sha256',required=True,help='exact release executable digest from sole build')
    p.add_argument('--replay-source-sha',required=True);p.add_argument('--benchmark-source-sha',required=True)
    p.add_argument('--output',required=True,type=pathlib.Path)
    p.add_argument('--workers',type=int,default=4);p.add_argument('--pairs',type=int,default=1)
    p.add_argument('--capsule',action='store_true');p.add_argument('--capture',type=pathlib.Path)
    p.add_argument('--capture-sha256');p.add_argument('--scope',choices=('correctness-only-mixed-resource','sole-controlled-portable-cpu'),required=True)
    p.add_argument('--election',choices=('ROOT-ELECTED-OWNED-REPLAY-NO-GAME',),required=True)
    a=p.parse_args();src=ROOT/'rust/src';exe=ROOT/'rust/target/release/replay_benchmark.exe';out=a.output.resolve()
    if out.exists() or ROOT.parent not in out.parents or a.workers<1 or a.pairs<1:raise ValueError('invalid or existing task-owned output')
    if a.scope=='sole-controlled-portable-cpu' and a.pairs<5:raise ValueError('at least five controlled pairs required for timing scope')
    if bool(a.capture)!=bool(a.capture_sha256) or (a.capture and a.capsule):raise ValueError('capture requires exact physical pin and immutable recorded collider configuration')
    pins=[pin(exe),pin(src/'replay.rs'),pin(src/'bin/replay_benchmark.rs')]
    expected=[a.sha256,a.replay_source_sha,a.benchmark_source_sha]
    if [r['sha256']for r in pins]!=[h.upper()for h in expected]:raise ValueError('release/source pin differs')
    if a.capture:
        capture=pin(a.capture)
        if capture['sha256']!=a.capture_sha256.upper():raise ValueError('capture hash differs')
        pins.append(capture)
    args=[str(exe),'--workers',str(a.workers),'--pairs',str(a.pairs)]
    if a.capsule:args.append('--capsule')
    if a.capture:args.extend(['--capture',str(a.capture.resolve())])
    out.mkdir(parents=False);start=time.perf_counter();result=subprocess.run(args,cwd=str(ROOT),stdout=subprocess.PIPE,stderr=subprocess.PIPE,check=False);elapsed=time.perf_counter()-start
    (out/'stdout.log').write_bytes(result.stdout);(out/'stderr.log').write_bytes(result.stderr)
    rows=[]
    for line in result.stdout.decode('utf-8','replace').splitlines():
        if line.startswith('scene='):
            values=dict(re.findall(r'(\w+)=([^\s]+)',line));rows.append(values)
    intact=all(pin(pathlib.Path(r['path']))==r for r in pins);expected_scenes=1 if a.capture else 4
    valid=result.returncode==0 and intact and len(rows)==expected_scenes and all(r.get('exact_reports_and_final_state')=='true' and r.get('exact_untimed_every_frame_trajectory')=='true' for r in rows)
    record={'state':'ACTUAL_PORTABLE_REPLAY_EQUAL_WORK_ONLY' if valid else 'HOLD_PORTABLE_REPLAY','actualArgs':args,'actualDirect':result.returncode,'actualExactInputs':pins,'actualSameAfter':intact,'actualElapsedSeconds':elapsed,'actualStdout':pin(out/'stdout.log'),'actualStderr':pin(out/'stderr.log'),'actualRows':rows,'actualScope':a.scope,'actualNoGameNoFPSNoLiveCaptureProof':True,'actualTimingControlledClaimNotIndependentProof':a.scope=='sole-controlled-portable-cpu'}
    (out/'terminal.actual.json').write_text(json.dumps(record,indent=2)+'\n',encoding='utf-8');print(json.dumps(record,indent=2));return 0 if valid else 1
if __name__=='__main__':raise SystemExit(main())
