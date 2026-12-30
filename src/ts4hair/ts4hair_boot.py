"""Standalone TS4 game script. This diagnostic build requires a disposable profile."""
import hashlib
import importlib.machinery
import importlib.util
import json
import os
from pathlib import Path
import sys
import time

GAME = '78222aeee942128060cf769986ad7ebd607bf626ce14feda03c586ee51e7a44f'
EXTENSION = 'c526de0c20aaebb109624bf0db2800ea99fc20a2337266a71351f9a3ccbc04a7'
NATIVE = '@DLL_SHA256@'
REVISION = '@REVISION@'
_handle = None
_status = None
_client_source = None


def require(ok, message):
    if not ok:
        raise ValueError(message)


def plain(path):
    path = Path(os.path.abspath(str(path)))
    for entry in reversed((path,) + tuple(path.parents)):
        stat = entry.lstat()
        require(not getattr(stat, 'st_file_attributes', 0) & 1024 and
                not entry.is_symlink(), 'redirected component')
    return path


def digest(path, maximum):
    path = plain(path)
    stat = path.stat()
    require(path.is_file() and stat.st_nlink == 1 and 0 < stat.st_size <= maximum,
            'unexpected file')
    return hashlib.sha256(path.read_bytes()).hexdigest()


def verify(module_file):
    archive = plain(Path(module_file).parent)
    directory = archive.parent
    require(archive.name == 'TS4HairPhysics.ts4script' and directory.name == 'TS4HairPhysics'
            and directory.parent.name == 'Mods', 'install layout')
    profile = directory.parent.parent
    marker = plain(profile / '.apex-disposable-profile.json')
    require(marker.stat().st_size <= 4096, 'marker size')
    mark = json.loads(marker.read_bytes())
    require(mark.get('disposable') is True and mark.get('validation_safety') is True
            and profile.name == 'The Sims 4', 'QA profile required')
    native = plain(directory / 'Native' / 'TS4HairPhysics.dll')
    manifest = plain(native.parent / 'manifest.json')
    require(manifest.stat().st_size <= 4096, 'manifest size')
    info = json.loads(manifest.read_bytes())
    require(info == dict(schema=1, protocol=1, mode='observe', game_sha256=GAME,
                         revision=REVISION, dll_sha256=NATIVE,
                         script_sha256=digest(archive, 2097152)), 'bundle mismatch')
    require(digest(native, 16777216) == NATIVE, 'binary mismatch')
    return profile, native

def extension(dll_path):
    folder = plain(dll_path)
    require(folder.name.lower() == 'dlls' and folder.parent.name.lower() == 'python',
            'unexpected interpreter')
    exe = folder.parent.parent / 'TS4_x64.exe'
    require(digest(exe, 134217728) == GAME, 'unsupported build')
    path = plain(folder / '_ctypes_x64.pyd')
    require(digest(path, 8388608) == EXTENSION, 'unsupported extension')
    module = sys.modules.get('_ctypes')
    if module is not None:
        require(plain(module.__file__) == path, 'different extension owner')
        return module
    loader = importlib.machinery.ExtensionFileLoader('_ctypes', str(path))
    spec = importlib.util.spec_from_file_location('_ctypes', str(path), loader=loader)
    module = importlib.util.module_from_spec(spec)
    loader.exec_module(module)
    sys.modules['_ctypes'] = module
    return module


def result_code(value):
    # CPython 3.7 unboxes scalar native results to int in the game runtime.
    return int(getattr(value, 'value', value))


def require_engine(native, library):
    # Check the x64 ABI before starting the observer. The getter never
    # submits commands or attaches to a device.
    class Size(native._SimpleCData):
        _type_ = 'I'

    class Pointer(native._SimpleCData):
        _type_ = 'P'

    class Getter(native.CFuncPtr):
        _flags_ = native.FUNCFLAG_STDCALL
        _restype_ = Pointer
        _argtypes_ = (Size,)

    get = Getter(('thp_engine_v1', library))
    def present(size):
        value = get(size)
        return bool(getattr(value, 'value', value))
    require(present(112) and not present(111) and not present(113), 'engine ABI mismatch')


def start():
    global _handle, _status, _client_source
    require(_handle is None and sys.platform == 'win32' and sys.version_info[:2] == (3, 7),
            'unsupported runtime')
    profile, library = verify(__file__)
    output = profile / 'TS4HairPhysics'
    output.mkdir(exist_ok=True)
    output = plain(output)
    log = output / ('TS4HairPhysics-%d-%d.log' % (os.getpid(), time.time_ns()))
    try:
        import paths
        native = extension(paths.DLL_PATH)

        class UInt(native._SimpleCData):
            _type_ = 'I'

        class Wide(native._SimpleCData):
            _type_ = 'Z'

        class Start(native.CFuncPtr):
            _flags_ = native.FUNCFLAG_STDCALL
            _restype_ = UInt
            _argtypes_ = (Wide,)

        class Status(native.CFuncPtr):
            _flags_ = native.FUNCFLAG_STDCALL
            _restype_ = UInt
            _argtypes_ = ()

        class Library:
            _handle = native.LoadLibrary(str(library))

        _handle = Library()
        require_engine(native, _handle)
        _status = Status(('thp_dx11_status_v1', _handle))
        launch = Start(('thp_dx11_start_v1', _handle))
        require(result_code(launch(str(log))) == 1, 'native start declined')
        menu_accepted = False
        if '@MENU@' == 'enabled':
            menu = Status(('thp_menu_start_v1', _handle))
            menu_accepted = result_code(menu()) == 1
            require(menu_accepted, 'menu unavailable')
        # The zone manager can be absent in the main menu or in draft CAS.
        # Neither condition permits inferring a Live owner from a portrait.
        try:
            import ts4hair_roster
            require(plain(Path(ts4hair_roster.__file__).parent)
                    == plain(Path(__file__).parent), 'different roster owner')
            _client_source = ts4hair_roster.install()
        except Exception:
            _client_source = None
        with log.with_suffix('.json').open('x') as stream:
            json.dump(dict(engine_abi=1, client_events_registered=_client_source is not None,
                           native_status=result_code(_status()), menu_worker_started=menu_accepted,
                           revision=REVISION, observation_only=True), stream)
    except Exception as error:
        with log.with_suffix('.json').open('x') as stream:
            json.dump(dict(native_status=result_code(_status()) if _status else 0,
                           error=type(error).__name__, revision=REVISION), stream)
        raise


if __name__ == 'ts4hair_boot':
    try:
        start()
    except Exception:
        # Missing dependencies and unsupported game builds preserve gameplay.
        pass
