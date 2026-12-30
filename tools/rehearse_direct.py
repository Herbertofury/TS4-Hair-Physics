"""Validate an exact direct-mode archive in a private temporary test tree.
Does not touch the user's profile, execute the native DLL, or request launch.
"""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import tempfile
import zipfile
import qa_sidecar as side


def rehearsal(bundle, expected, game, compiler):
    game_pin=side.qa.pin(game)
    archive=side.checked(bundle.parent/'TS4HairPhysics-Diagnostic.zip')
    side.qa.need(side.qa.pin(archive)['sha256'].lower()==expected.lower(),'Wrong diagnostic')
    manifest=side.qa.pin(bundle/side.MANIFEST)['sha256']
    files=side.qualify(bundle,manifest,game_pin)
    with tempfile.TemporaryDirectory(dir=side.ROOT/'evidence') as scratch:
        profile=Path(scratch)/"The Sims 4"
        mods=profile/'Mods'
        mods.mkdir(parents=True)
        marker=profile/'.apex-disposable-profile.json'
        marker.write_text(json.dumps(dict(disposable=True,validation_safety=True)))
        prior=side.qa.list_files(profile)
        target=mods/side.MOD
        (target/'Native').mkdir(parents=True)
        with zipfile.ZipFile(archive) as z:
            side.qa.need(sorted(z.namelist())==sorted(side.MOD+'/'+x for x in side.FILES)
                         and z.testzip() is None,'Unexpected member or CRC mismatch')
            for name in side.FILES:
                content=z.read(side.MOD+'/'+name)
                side.qa.need(hashlib.sha256(content).hexdigest().upper()==files[name]['sha256'],
                             'Source/delivery mismatch')
                with (target/name).open('xb') as out:
                    out.write(content)
        deployed=side.qualify(target,manifest,game_pin)
        code="""import sys,zipimport
loader=zipimport.zipimporter(sys.argv[1])
roster=loader.get_code('ts4hair_roster')
scope={'__name__':'roster_qualification'}
exec(roster,scope)
assert callable(scope['install']) and callable(scope['candidates'])
module=loader.get_code('ts4hair_boot')
env={'__name__':'qualification'}
exec(module,env)
file=loader.get_filename('ts4hair_boot')
profile,dll=env['verify'](file)
assert env['result_code'](1)==1 and env['result_code'](type('Box',(),{'value':1})())==1
assert dll.name=='TS4HairPhysics.dll'
print(env['REVISION'])
"""
        proc=subprocess.run([compiler,'-B','-s','-S','-c',code,str(target/side.SCRIPT)],
                            check=True,text=True,capture_output=True,timeout=20)
        revision=side.read(target/side.MANIFEST)['revision']
        side.qa.need(proc.stdout.strip()==revision,'Script revision mismatch')
        side.qa.need(deployed==side.fixed_tree(target),'Fixture changed')
        for name in side.FILES:
            side.qa.exact(deployed[name])
            (target/name).unlink()
        (target/'Native').rmdir()
        target.rmdir()
        side.qa.need(side.qa.list_files(profile)==prior,'Isolated rollback failed')
    side.qa.exact(game_pin)
    return dict(revision=revision,archive_sha256=expected,manifest_sha256=manifest,
                installation='isolated temporary fixture only',members=sorted(files),
                script_verified=True,exact_rollback=True,game_launched=False,
                native_executed=False,playable=False)


if __name__=='__main__':
    p=argparse.ArgumentParser(description=__doc__)
    for key in ('bundle','game','compiler'):
        p.add_argument('--'+key,type=Path,required=True)
    p.add_argument('--expected',required=True)
    print(json.dumps(rehearsal(**vars(p.parse_args())),indent=2))
