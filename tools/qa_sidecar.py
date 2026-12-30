"""Additive, observer-only fixture on a marked, closed, independent QA profile.

The SDK binding is for unsealed tests only. It cannot authorize load or
refresh of a sealed household. Never edits Apex, Resource.cfg, saves, banks,
seals, holds, the game directory or Daily. This CLI never launches the game.
"""
import argparse
import contextlib
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import uuid
import zipfile

import qa_apex_sdk as apex
import qa_isolated_profile as qa
from qa_daily_preflight import checked

ROOT = Path(__file__).resolve().parents[2]
MOD = "TS4HairPhysics"
SCRIPT, DLL, MANIFEST = MOD + ".ts4script", "Native/" + MOD + ".dll", "Native/manifest.json"
FILES = (SCRIPT, DLL, MANIFEST)
SCHEMA = "ts4hp-qa-sidecar/1"


def read(path):
    def unique(pairs):
        qa.need(len(dict(pairs)) == len(pairs), "Duplicate JSON key")
        return dict(pairs)
    return json.loads(checked(path).read_bytes(), object_pairs_hook=unique)


def fixed_tree(folder):
    checked(folder)
    for parent, names in ((folder, {SCRIPT, "Native"}), (folder / "Native", {MOD + ".dll", "manifest.json"})):
        qa.need(checked(parent).is_dir() and {p.name for p in parent.iterdir()} == names,
                "Unexpected sidecar membership")
    return {name: qa.pin(checked(folder / name)) for name in FILES}


def qualify(bundle, manifest_sha256, game):
    rows = fixed_tree(bundle)
    qa.need(rows[MANIFEST]["sha256"].lower() == manifest_sha256.lower()
            and rows[MANIFEST]["bytes"] <= 65536, "Manifest pin differs")
    m = read(bundle / MANIFEST)
    qa.need(isinstance(m, dict) and set(m) == {"schema", "mode", "game_sha256", "dll_sha256",
            "script_sha256", "revision", "protocol"} and m["mode"] == "observe"
            and all(type(m[k]) is int and m[k] == 1 for k in ("schema", "protocol"))
            and isinstance(m["revision"], str) and bool(m["revision"].strip())
            and m["game_sha256"] == game["sha256"].lower()
            and m["script_sha256"] == rows[SCRIPT]["sha256"].lower()
            and m["dll_sha256"] == rows[DLL]["sha256"].lower(), "Wrong observer or game identity")
    with (bundle / DLL).open("rb") as stream:
        qa.need(stream.read(2) == b"MZ", "Expected Windows DLL")
        stream.seek(60)
        stream.seek(int.from_bytes(stream.read(4), "little"))
        qa.need(stream.read(6) == b"PE\0\0\x64\x86", "Expected AMD64 PE")
    with zipfile.ZipFile(bundle / SCRIPT) as archive:
        qa.need(any(n.endswith((".pyc", ".py")) for n in archive.namelist())
                and archive.testzip() is None, "Script archive is incomplete")
    return rows


def independent_work(work):
    work = Path(work)
    qa.need(work.is_absolute() and ".." not in work.parts and
            checked(ROOT / "evidence") in work.parents, "Use private project evidence")
    checked(work.parent)
    if os.path.lexists(work):
        qa.need(checked(work).is_dir(), "Invalid work directory")
    return work


def before(config, receipt, work, baseline=False):
    work = independent_work(work)
    work.mkdir(exist_ok=True)
    original = read(config)
    state = checked(original["state"])
    qa.need(checked(ROOT.parent / "Apex") == Path(original["apex"]) and
            state == Path(original["apex"]) / ".work/current/test-profile-context.json",
            "Use the canonical Apex test journal")
    original_pins = [qa.pin(checked(p)) for p in (config, state, receipt)]
    sdk = apex.client(config, receipt, work / "base", baseline=baseline, inspect_only=True)
    base = read(work / "base/test-binding.json")
    qa.need(base.get("mode") == "reusable-test-only" and base.get("phase") == "active"
            and not base.get("pending_artifacts") and not base.get("catalog_observer"),
            "Expected active and stable disposable journal")
    profile = checked(base["profile"])
    marker = checked(profile / ".apex-disposable-profile.json")
    mark = read(marker)
    qa.need(mark.get("validation_safety") is True and mark.get("disposable") is True
            and mark.get("token") == base["token"], "Wrong disposable profile")
    mods = checked(profile / "Mods")
    game = qa.pin(checked(Path(original["game"]) / "Game/Bin/TS4_x64.exe"))
    protected = original_pins + [qa.pin(marker), game, qa.pin(checked(mods / "Resource.cfg"))]
    qa.need(all(qa.exact(p) == p for p in protected), "Canonical binding changed")
    return sdk, base, mods, protected, game


def protected_state(profile):
    rows = {}
    for sub in ("saves", "TD1_OccultHybridApexData"):
        base = profile / sub
        if not os.path.lexists(base):
            continue
        if sub == "saves":
            for row in qa.list_files(checked(base)):
                rows[Path(row["path"]).relative_to(profile).as_posix()] = row
        else:
            for path in checked(base).iterdir():
                if re.search("seal|hold|^form_bank[.]json$", path.name, re.I):
                    rows[path.relative_to(profile).as_posix()] = qa.pin(checked(path))
    return rows


def stage(config, receipt, work, bundle, manifest_sha256):
    qa.game_closed()
    work = independent_work(work)
    qa.need(not os.path.lexists(work), "Use a fresh work directory")
    qa.need(checked(ROOT / "generated") in checked(bundle).parents and bundle.name == MOD,
            "Expected generated observer bundle")
    sdk, base, mods, protected, game = before(config, receipt, work)
    target = mods / MOD
    qa.need(not os.path.lexists(target), "Sidecar path occupied")
    status = sdk.apex_status()
    qa.need(status.get("ok") and status["result"]["isolated"] and
            status["result"]["state"] == "disconnected", "Apex baseline must be closed and isolated")
    source = qualify(bundle, manifest_sha256, game)
    previous = qa.list_files(mods)
    qa.need(not any(Path(p["path"]).name.casefold() in {SCRIPT.casefold(), (MOD + ".dll").casefold()}
                    for p in previous), "Another hair sidecar is installed")
    scratch = mods.parent / (".ts4hp-" + uuid.uuid4().hex)
    plan = dict(schema=SCHEMA, canonical=protected, generation=base["generation"],
                previous=previous, protected_state=protected_state(mods.parent),
                source=source, scratch=str(scratch), target=str(target), sealed_load_allowed=False)
    qa.write_new(work / "sidecar-plan.json", plan)
    qa.game_closed()
    scratch.mkdir()
    (scratch / "Native").mkdir()
    for name in FILES:
        with qa.held_source(checked(bundle / name)) as src, (scratch / name).open("xb") as dest:
            shutil.copyfileobj(src, dest, 1024 * 1024)
            dest.flush()
            os.fsync(dest.fileno())
    staged = qualify(scratch, manifest_sha256, game)
    qa.need(all(qa.exact(source[n]) == source[n] and staged[n]["sha256"] == source[n]["sha256"]
                for n in FILES), "Staged observer differs from approved source")
    qa.need(qa.list_files(mods) == previous and all(qa.exact(p) == p for p in protected)
            and protected_state(mods.parent) == plan["protected_state"]
            and not os.path.lexists(target), "Fixture changed during preparation")
    plan["staged"] = staged
    stage_receipt = work / "sidecar-stage.json"
    qa.write_new(stage_receipt, plan)
    digest = qa.pin(stage_receipt)["sha256"]
    qa.game_closed()
    scratch.rename(target)  # Windows non-replacing, same-volume directory publish
    check_stage(plan, mods)
    return dict(stage_sha256=digest, generation=base["generation"], sealed_load_allowed=False,
                files={n: staged[n]["sha256"] for n in FILES})


def load_plan(work, stage_sha256):
    path = checked(independent_work(work) / "sidecar-stage.json")
    raw = path.read_bytes()
    qa.need(hashlib.sha256(raw).hexdigest() == stage_sha256.lower(), "Stage receipt pin differs")
    plan = json.loads(raw)
    qa.need(plan["schema"] == SCHEMA and set(plan["staged"]) == set(FILES)
            and plan["sealed_load_allowed"] is False, "Wrong stage contract")
    return plan


def check_stage(plan, mods, *, withdrawn=False):
    qa.need(plan["target"] == str(mods / MOD), "Different target")
    folder = Path(plan["scratch"]) if withdrawn else mods / MOD
    if withdrawn:
        qa.need(folder.parent == mods.parent and re.fullmatch(r"[.]ts4hp-[a-f0-9]{32}", folder.name),
                "Invalid private preparation folder")
    actual = fixed_tree(folder)
    for name in FILES:
        expected = dict(plan["staged"][name], path=str(folder / name))
        qa.need(expected == actual[name], "Staged file replaced or changed")
    return actual


def diff(old, now):
    return sorted(k for k in old.keys() | now.keys() if old.get(k) != now.get(k))


def audit(config, receipt, work, stage_sha256, *, rollback=False):
    qa.game_closed()
    plan = load_plan(work, stage_sha256)
    _, base, mods, pins, _ = before(config, receipt, work)
    qa.need(pins == plan["canonical"] and base["generation"] == plan["generation"],
            "Canonical binding changed")
    withdrawn = rollback and not os.path.lexists(mods / MOD)
    check_stage(plan, mods, withdrawn=withdrawn)
    if rollback:
        qa.need(not os.path.lexists(work / "sidecar-rollback.json"), "Rollback already recorded")
        scratch = Path(plan["scratch"])
        qa.need(scratch.parent == mods.parent and re.fullmatch(r"[.]ts4hp-[a-f0-9]{32}", scratch.name),
                "Invalid withdrawal location")
        qa.game_closed()
        if not withdrawn:
            qa.need(not os.path.lexists(scratch), "Withdrawal folder occupied")
            (mods / MOD).rename(scratch)
        actual = check_stage(plan, mods, withdrawn=True)
        for name in FILES:
            path = checked(scratch / name)
            qa.need(qa.pin(path) == actual[name], "Observer member changed before removal")
            path.unlink()
        (scratch / "Native").rmdir()
        scratch.rmdir()
    previous = {p["path"]: p for p in plan["previous"]}
    current = {p["path"]: p for p in qa.list_files(mods, exclude=None if rollback else mods / MOD)}
    changed = diff(previous, current)
    protected = diff(plan["protected_state"], protected_state(mods.parent))
    qa.need(all(qa.exact(p) == p for p in pins), "Apex, config or marker changed")
    result = dict(rolled_back=rollback, stage_sha256=stage_sha256, changed_mod_files=changed,
                  changed_protected_state=protected, original_bytes_exact=not changed and not protected,
                  sealed_load_allowed=False)
    if rollback:
        qa.write_new(work / "sidecar-rollback.json", result)
    return result


@contextlib.contextmanager
def fixture_paths():
    """Narrow in-process development binding. Original Apex code and seals stay intact."""
    import reusable_profile
    old = reusable_profile.BUNDLE_PATHS
    reusable_profile.BUNDLE_PATHS = old.union(MOD + "/" + n for n in FILES)
    try:
        yield
    finally:
        reusable_profile.BUNDLE_PATHS = old


class IndependentClient:
    def __init__(self, sdk):
        self.sdk = sdk

    def __getattr__(self, name):
        fn = getattr(self.sdk, name)
        def run(*args, **kwargs):
            with fixture_paths():
                return fn(*args, **kwargs)
        return run


def client(config, receipt, work, stage_sha256, *, baseline=False, inspect_only=False):
    plan = load_plan(work, stage_sha256)
    _, base, mods, pins, _ = before(config, receipt, work, baseline)
    qa.need(plan["canonical"] == pins and base["generation"] == plan["generation"],
            "Apex or game identity changed")
    files = check_stage(plan, mods)
    augmented = dict(base, artifacts=base["artifacts"] + [
        dict(name=Path(n).name, relative=MOD + "/" + n, bytes=files[n]["bytes"],
             sha256=files[n]["sha256"].lower(), source=plan["source"][n]["path"])
        for n in FILES])
    journal = work / "observer-binding.json"
    apex.same_or_new(journal, augmented)
    name = "baseline.json" if baseline else "read-only.json"
    cfg = read(work / "base" / name)
    scopes = set(cfg["scopes"])
    qa.need(scopes.issubset(read(config)["scopes"]) and scopes <= {"read", "launch", "live", "preview", "exit"},
            "Invalid observer scopes")
    cfg.update(state=str(journal), scratch=str(work))
    apex.same_or_new(work / name, cfg)
    from cli_anything.sims4.sdk import Client
    with fixture_paths():
        sdk = Client(work / name, grants={"read"} if inspect_only else scopes)
        status = sdk.apex_status()
        qa.need(status.get("ok") and status["result"]["isolated"], "Observer inventory differs")
    return IndependentClient(sdk)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("stage", "verify", "plan", "rollback"))
    for key in ("config", "receipt", "work"):
        parser.add_argument("--" + key, type=Path, required=True)
    parser.add_argument("--bundle", type=Path)
    parser.add_argument("--manifest-sha256")
    parser.add_argument("--stage-sha256")
    args = parser.parse_args()
    common = args.config, args.receipt, args.work
    if args.action == "stage":
        qa.need(args.bundle and args.manifest_sha256, "Supply bundle and pinned observer manifest")
        result = stage(*common, args.bundle, args.manifest_sha256)
    else:
        qa.need(args.stage_sha256, "Supply pinned stage receipt")
        if args.action == "plan":
            qa.game_closed()
            result = client(*common, args.stage_sha256, baseline=True, inspect_only=True).game_launch_plan()
        else:
            result = audit(*common, args.stage_sha256, rollback=args.action == "rollback")
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
