"""Exact, reversible selected-copy QA staging for a marked disposable TS4 profile.

Never links or writes Daily content. Keep the fixture/receipt outside the repo.
The game must be closed for stage, config opt-in, and rollback.
"""
import argparse
import csv
import ctypes
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys


def need(value, message):
    if not value:
        raise ValueError(message)


def unlinked(path, exists=True):
    path = Path(path).absolute()
    need(path == path.resolve(strict=exists), "Noncanonical or redirected path")
    for item in (path, *path.parents):
        if item.exists():
            st = item.lstat()
            need(not item.is_symlink() and not getattr(st, "st_file_attributes", 0) & 0x400,
                 "Reparse point is not an approved QA owner")
    return path


def digest_stream(stream):
    h = hashlib.sha256()
    count = 0
    while True:
        chunk = stream.read(1024 * 1024)
        if not chunk:
            break
        h.update(chunk)
        count += len(chunk)
    return h.hexdigest().upper(), count


def pin(path):
    path = unlinked(path)
    need(path.is_file(), "Expected ordinary file")
    before = path.stat()
    with path.open("rb") as stream:
        sha, count = digest_stream(stream)
    after = path.stat()
    need((before.st_dev, before.st_ino, before.st_size, before.st_mtime_ns) ==
         (after.st_dev, after.st_ino, after.st_size, after.st_mtime_ns)
         and count == after.st_size, "File changed while verifying")
    return {"path": str(path), "sha256": sha, "bytes": count,
            "device": after.st_dev, "file_id": after.st_ino}


def exact(row):
    got = pin(row["path"])
    need((got["sha256"], got["bytes"]) == (row["sha256"].upper(), row["bytes"]),
         "Exact file bytes differ")
    if "device" in row:
        need((got["device"], got["file_id"]) == (row["device"], row["file_id"]),
             "Exact file was replaced")
    return got


def held_source(path):
    need(sys.platform == "win32", "Live QA staging is Windows-only")
    import msvcrt
    k = ctypes.WinDLL("kernel32", use_last_error=True)
    k.CreateFileW.argtypes = [ctypes.c_wchar_p, ctypes.c_uint32, ctypes.c_uint32,
                             ctypes.c_void_p, ctypes.c_uint32, ctypes.c_uint32, ctypes.c_void_p]
    k.CreateFileW.restype = ctypes.c_void_p
    h = k.CreateFileW(str(path), 0x80000000, 1, None, 3, 0x00200000, None)
    need(h not in (None, ctypes.c_void_p(-1).value), "Read-only no-write/no-delete share denied")
    return os.fdopen(msvcrt.open_osfhandle(h, os.O_RDONLY | os.O_BINARY), "rb")


def game_closed():
    need(sys.platform == "win32", "Live QA staging is Windows-only")
    proc = subprocess.run(["tasklist.exe", "/FO", "CSV", "/NH"], check=True,
                          capture_output=True, text=True, errors="replace",
                          creationflags=subprocess.CREATE_NO_WINDOW)
    names = {row[0].lower() for row in csv.reader(proc.stdout.splitlines()) if row}
    need(not names.intersection({"ts4_x64.exe", "ts4_dx9_x64.exe", "ts4_launcher_x64.exe"}),
         "The Sims 4 or its launcher is still running")


def list_files(root, exclude=None, hashes=True):
    root = unlinked(root)
    need(root.is_dir(), "Expected ordinary directory")
    found = []
    for base, directories, files in os.walk(root, followlinks=False):
        base = Path(base)
        directories[:] = sorted(directories)
        for name in list(directories):
            child = base / name
            if exclude is not None and child == exclude:
                directories.remove(name)
                continue
            unlinked(child)
        for name in sorted(files):
            path = unlinked(base / name)
            st = path.stat()
            if hashes:
                found.append(pin(path))
            else:
                found.append({"path": str(path), "bytes": st.st_size,
                              "mtime_ns": st.st_mtime_ns, "device": st.st_dev,
                              "file_id": st.st_ino})
    return sorted(found, key=lambda row: row["path"].casefold())


def context(profile, protected, stage_name, receipt):
    profile, protected = unlinked(profile), unlinked(protected)
    receipt = unlinked(receipt, exists=False)
    need(profile != protected and profile not in protected.parents and protected not in profile.parents,
         "Test and protected roots overlap")
    need(profile not in receipt.parents and protected not in receipt.parents,
         "Receipt must live outside profile and protected data")
    marker = profile / ".apex-disposable-profile.json"
    mark = json.loads(marker.read_bytes())
    need(mark.get("disposable") is True and mark.get("validation_safety") is True
         and isinstance(mark.get("token"), str) and re.fullmatch("[0-9a-f]{32}", mark["token"]),
         "Only an existing verified disposable profile is admitted")
    need(re.fullmatch("TS4HairPhysics-QA-[A-Za-z0-9-]+", stage_name) is not None,
         "Expected exact test-owned subdirectory name")
    mods = unlinked(profile / "Mods")
    stage = unlinked(mods / stage_name, exists=False)
    need(stage.parent == mods and protected not in stage.parents, "Stage path escaped test Mods")
    return profile, protected, mods, stage, receipt, pin(marker)


def read_fixture(manifest, protected):
    rows = json.loads(Path(manifest).read_text(encoding="utf-8"))["fixtures"]
    need(rows and isinstance(rows, list), "Exact fixture list required")
    checked = []
    names = set()
    for row in rows:
        current = exact(row)
        path = Path(current["path"])
        need(protected / "Mods" in path.parents and path.suffix.lower() == ".package",
             "Fixture must be a selected protected package")
        need(path.name.casefold() not in names, "Duplicate fixture destination basename")
        names.add(path.name.casefold())
        checked.append(current)
    return checked


def write_new(path, data):
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("x", encoding="utf-8", newline="\n") as stream:
        json.dump(data, stream, indent=2)
        stream.write("\n")
        stream.flush()
        os.fsync(stream.fileno())


def stage_copy(args):
    profile, protected, mods, stage, receipt, marker = context(
        args.profile, args.protected, args.stage_name, args.receipt)
    game_closed()
    need(not stage.exists() and not receipt.exists(), "Existing QA stage/receipt; no replay")
    sources = read_fixture(args.fixtures, protected)
    original_mods = list_files(mods)
    test_saves = list_files(profile / "saves")
    protected_save_metadata = list_files(protected / "saves", hashes=False)
    cfg = exact(next(x for x in original_mods if Path(x["path"]) == mods / "Resource.cfg"))
    stage.mkdir()
    copied = []
    for source in sources:
        src = Path(source["path"])
        dest = stage / src.name
        need(not dest.exists() and dest.parent == stage, "Copy destination exists/escaped")
        with held_source(src) as src_file:
            before = os.fstat(src_file.fileno())
            sha, count = digest_stream(src_file)
            need((sha, count) == (source["sha256"], source["bytes"])
                 and (before.st_dev, before.st_ino) == (source["device"], source["file_id"]),
                 "Read-only source identity differs")
            src_file.seek(0)
            with dest.open("xb") as out:
                shutil.copyfileobj(src_file, out, 1024 * 1024)
                out.flush()
                os.fsync(out.fileno())
            src_file.seek(0)
            need(digest_stream(src_file) == (sha, count), "Held original bytes changed")
        target = pin(dest)
        need((target["sha256"], target["bytes"]) == (sha, count)
             and (target["device"], target["file_id"]) != (source["device"], source["file_id"]),
             "Copied package is not exact distinct physical data")
        copied.append(target)
    need(list_files(mods, exclude=stage) == original_mods
         and list_files(profile / "saves") == test_saves
         and list_files(protected / "saves", hashes=False) == protected_save_metadata,
         "Unexpected preexisting test or protected save change")
    need([exact(x) for x in sources] == sources, "Original fixture changed")
    report = {"state": "COPIED_EXACT_SELECTED_CC_NO_GAME", "schema": 1,
              "profile": str(profile), "protected": str(protected), "stage": str(stage),
              "marker": marker, "fixtures": sources, "copies": copied,
              "existing_test_mods": original_mods, "existing_test_saves": test_saves,
              "protected_save_metadata": protected_save_metadata, "resource_cfg": cfg,
              "fixture_bytes": sum(row["bytes"] for row in copied),
              "read_only_sources_distinct_copies": True, "daily_not_linked": True,
              "unselected_daily_cc_full_hash_not_performed": True,
              "no_game_no_config_mutation": True}
    write_new(receipt, report)
    return report


def load_stage(args):
    profile, protected, mods, stage, receipt, marker = context(
        args.profile, args.protected, args.stage_name, args.receipt)
    report = json.loads(receipt.read_text(encoding="utf-8"))
    need(report["state"] == "COPIED_EXACT_SELECTED_CC_NO_GAME" and report["marker"] == marker
         and [report[x] for x in ("profile", "protected", "stage")] ==
         [str(profile), str(protected), str(stage)], "Stage receipt identity differs")
    need([exact(x) for x in report["fixtures"]] == report["fixtures"]
         and [exact(x) for x in report["copies"]] == report["copies"]
         and list_files(stage) == sorted(report["copies"], key=lambda x: x["path"].casefold()),
         "Fixture/stage files changed")
    return report, profile, protected, mods, stage, receipt


def enable_config(args):
    report, profile, protected, mods, stage, receipt = load_stage(args)
    game_closed()
    cfg = mods / "Resource.cfg"
    need(exact(report["resource_cfg"]) == report["resource_cfg"], "Original test config changed")
    raw = cfg.read_bytes()
    nl = b"\r\n" if b"\r\n" in raw else b"\n"
    line = ("PackedFile " + stage.name + "/*.package").encode("ascii") + nl
    need(line not in raw and raw.count(b"Priority 600") == 1
         and raw.startswith(b"Priority 500"), "Exact test config layout unsupported")
    new = raw.replace(b"Priority 600", line + b"Priority 600", 1)
    cfg_receipt = receipt.with_name(receipt.stem + ".config.json")
    backup = receipt.with_name(receipt.stem + ".Resource.cfg.original")
    need(not cfg_receipt.exists() and not backup.exists(), "Existing config transaction")
    with backup.open("xb") as out:
        out.write(raw)
        out.flush()
        os.fsync(out.fileno())
    want = hashlib.sha256(new).hexdigest().upper()
    # Write only marked TEST profile config; never any Daily file.
    game_closed()
    need(cfg.read_bytes() == raw, "Test config changed before opt-in")
    with cfg.open("wb") as out:
        out.write(new)
        out.flush()
        os.fsync(out.fileno())
    after = pin(cfg)
    need(after["sha256"] == want, "Test config readback differs")
    data = {"state": "TEST_ONLY_CONFIG_ONE_LINE_ENABLED", "original": pin(backup),
            "before": report["resource_cfg"], "after": after,
            "stage_receipt": pin(receipt), "line": line.decode("ascii").strip()}
    write_new(cfg_receipt, data)
    return data


def verify(args, rollback=False):
    report, profile, protected, mods, stage, receipt = load_stage(args)
    cfg_receipt = receipt.with_name(receipt.stem + ".config.json")
    original = report["existing_test_mods"]
    config = None
    if cfg_receipt.exists():
        config = json.loads(cfg_receipt.read_text(encoding="utf-8"))
        need(config["stage_receipt"] == pin(receipt), "Config receipt differs")
        exact(config["original"])
        current = pin(mods / "Resource.cfg")
        need(current == config["after"] or current == config["before"],
             "Test config has unknown changes")
        expected = [current if row["path"] == current["path"] else row for row in original]
    else:
        expected = original
    need(list_files(mods, exclude=stage) == expected, "Non-QA test Mods changed")
    need(list_files(protected / "saves", hashes=False) == report["protected_save_metadata"],
         "Protected Daily save metadata changed")
    test_save_originals = {row["path"]: row for row in report["existing_test_saves"]}
    current_saves = {row["path"]: row for row in list_files(profile / "saves")}
    need(all(current_saves.get(path) == row for path, row in test_save_originals.items()),
         "Preexisting disposable saves changed")
    if rollback:
        game_closed()
        if config and pin(mods / "Resource.cfg") == config["after"]:
            restored = Path(config["original"]["path"]).read_bytes()
            need(hashlib.sha256(restored).hexdigest().upper() == config["before"]["sha256"],
                 "Original backup bytes differ")
            cfg = mods / "Resource.cfg"
            with cfg.open("wb") as out:
                out.write(restored)
                out.flush()
                os.fsync(out.fileno())
            need(pin(cfg) == config["before"], "Test config rollback differs")
        for row in report["copies"]:
            path = unlinked(row["path"])
            need(path.parent == stage and exact(row) == row, "QA copy rollback owner differs")
            path.unlink()  # Individual exact task-owned files only; no recursive deletion.
        stage.rmdir()
        need(list_files(mods) == original, "Test Mods rollback exact readback differs")
    return {"state": "ROLLED_BACK_EXACT_TEST_FIXTURES" if rollback else "VERIFIED_TEST_FIXTURES",
            "fixture_count": len(report["fixtures"]), "fixture_bytes": report["fixture_bytes"],
            "selected_daily_cc_sha_exact": True, "preexisting_test_mods_unchanged": True,
            "preexisting_test_saves_unchanged": True, "protected_daily_save_metadata_unchanged": True,
            "new_test_saves_retained": len(current_saves) - len(test_save_originals),
            "unselected_daily_cc_full_hash_not_performed": True,
            "no_daily_links_or_writes": True, "no_game_launch": True}


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("operation", choices=("stage", "enable-config", "verify", "rollback"))
    for key in ("profile", "protected", "stage-name", "receipt"):
        p.add_argument("--" + key, required=True)
    p.add_argument("--fixtures")
    args = p.parse_args()
    if args.operation == "stage":
        need(args.fixtures, "Stage requires selected fixture manifest")
        result = stage_copy(args)
    elif args.operation == "enable-config":
        result = enable_config(args)
    else:
        result = verify(args, rollback=args.operation == "rollback")
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()