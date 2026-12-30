"""Build an isolated, no-proxy QA bundle. Never deploy to a game profile."""
import argparse
import hashlib
import io
import json
from pathlib import Path
import re
import sys
import zipfile

from qa_isolated_profile import need, unlinked

ROOT = Path(__file__).resolve().parents[1]
GAME = '78222aeee942128060cf769986ad7ebd607bf626ce14feda03c586ee51e7a44f'


def sha(data):
    return hashlib.sha256(data).hexdigest()


def pack(entries):
    stream = io.BytesIO()
    with zipfile.ZipFile(stream, 'w') as z:
        for name, data in sorted(entries.items()):
            item = zipfile.ZipInfo(name, date_time=(1980, 1, 1, 0, 0, 0))
            item.create_system = 3
            item.external_attr = 0o100644 << 16
            z.writestr(item, data, compress_type=zipfile.ZIP_DEFLATED, compresslevel=9)
    with zipfile.ZipFile(stream) as z:
        need(z.testzip() is None and sorted(z.namelist()) == sorted(entries)
             and all(z.read(k) == v for k, v in entries.items()), 'Failed byte/CRC check')
    return stream.getvalue()


def build(dll, expected, revision, out):
    native = unlinked(dll).read_bytes()
    need(sha(native) == expected.lower() and native.startswith(b'MZ'), 'Unapproved DLL')
    need(re.fullmatch('[a-f0-9]{40}', revision), 'Use the exact source revision')
    import pefile
    image = pefile.PE(data=native, fast_load=True)
    image.parse_data_directories(directories=[0, 1])
    exports = {e.name for e in image.DIRECTORY_ENTRY_EXPORT.symbols}
    need(image.FILE_HEADER.Machine == 0x8664 and
         {b'thp_dx11_start_v1', b'thp_dx11_stop_v1', b'thp_dx11_status_v1',
          b'thp_menu_start_v1', b'thp_menu_stop_v1', b'thp_menu_observe_v1', b'thp_engine_v1'} == exports,
         'Wrong native target, missing engine or unexpected exports')
    need(not any(b'reshade' in e.dll.lower() for e in image.DIRECTORY_ENTRY_IMPORT),
         'Unapproved rendering dependency')
    apex = ROOT.parents[1] / 'Apex'
    sys.path.insert(0, str(apex / 'tools'))
    from build_script import compile_payloads
    source = (ROOT / 'src/ts4hair/ts4hair_boot.py').read_bytes().replace(b'\r\n', b'\n')
    source = source.replace(b'@DLL_SHA256@',sha(native).encode()).replace(
        b'@REVISION@',revision.encode()).replace(b'@MENU@',b'enabled')
    roster = (ROOT / 'src/ts4hair/ts4hair_roster.py').read_bytes().replace(b'\r\n', b'\n')
    sources = [('ts4hair_boot.py',source), ('ts4hair_roster.py',roster)]
    compiled, compiler = compile_payloads(sources,apex / '.work/build-python37/python.exe')
    script = pack(dict(sources + compiled + [('MINHOOK-LICENSE.txt',
                   (ROOT / 'native/dx11/MINHOOK-LICENSE.txt').read_bytes())]))
    manifest = dict(schema=1, mode='observe', game_sha256=GAME, dll_sha256=sha(native),
                    script_sha256=sha(script), revision=revision, protocol=1)
    info = (json.dumps(manifest,sort_keys=True,indent=2)+'\n').encode()
    files = {'TS4HairPhysics.ts4script':script,'Native/TS4HairPhysics.dll':native,
             'Native/manifest.json':info}
    archive = pack({'TS4HairPhysics/'+k:v for k,v in files.items()})
    out = unlinked(out,exists=False)
    need(ROOT.parent/'generated' in out.parents and not out.exists(), 'Use fresh project output')
    out.mkdir()
    (out/'TS4HairPhysics/Native').mkdir(parents=True)
    for k,v in files.items():
        with (out/'TS4HairPhysics'/k).open('xb') as f:
            f.write(v)
        need((out/'TS4HairPhysics'/k).read_bytes()==v,'Disk readback failed')
    path=out/'TS4HairPhysics-Diagnostic.zip'
    with path.open('xb') as f:
        f.write(archive)
    need(path.read_bytes()==archive,'Archive changed')
    print(json.dumps(dict(manifest=manifest,manifest_sha256=sha(info),zip_sha256=sha(archive),
        compiler=compiler,playable=False),indent=2))


if __name__=='__main__':
    ap=argparse.ArgumentParser(description=__doc__)
    for k in ('dll','expected','revision','out'):
        ap.add_argument('--'+k,required=True)
    build(**vars(ap.parse_args()))
