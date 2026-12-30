"""Guide WARP matrix. Stream approved neutral EA/CC geometry only.

--dll and --sha256 always identify the project WARP helper. Supplying both
--bundle and --manifest-sha256 runs the packaged thp_engine_v1 compute API.
No game launch, staged mod, exported geometry or live draw ownership claim.
"""
import argparse
from contextlib import ExitStack
import hashlib
import math
import os
from pathlib import Path
import re
import struct
import subprocess
import sys

import qa_style_cc as cc
import qa_style_fixtures as ea
import qa_sidecar as side
from qa_isolated_profile import held_source
from build_ea_catalog import check_path, stamp, write_json
from pack_live_catalog import source_pin

TEST = "gpu_stream_test::private_gpu_stream"
DLL = ea.PROJECT / "generated/guide-warp/Release/guide_warp.dll"
CASE = re.compile(
    rb"^THP_GPU_CASE ordinal=(\d+) vertices=(\d+) triangles=(\d+) nodes=(\d+) "
    rb"chains=(\d+) max_nodes=(\d+) rc=(-?\d+)\r?$", re.MULTILINE)
FIELDS = ("ordinal", "vertices", "triangles", "nodes", "chains", "max_nodes", "rc")
PATH = re.compile(rb"^GUIDE_PATH ordinal=(\d+) mode=(\w+) accepted=(\d+) declined=(\d+)\r?$", re.MULTILINE)
MEASURE = re.compile(rb"^GUIDE ordinal=(\d+) peak=(\S+) residual=(\S+) max_moved=(\d+)\r?$", re.MULTILINE)


def bundle_path(folder):
    folder = Path(os.path.abspath(folder))
    if folder.name != side.MOD:
        folder = folder / side.MOD
    match = re.fullmatch(r"direct-([a-f0-9]{7,40})", folder.parent.name)
    ea.require(match and folder.parent.parent == ea.PROJECT / "generated",
               "Expected generated/direct-<revision>/TS4HairPhysics")
    side.checked(folder)
    return folder, match[1]


def verify_bundle(folder, manifest_pin, game_sha):
    folder, prefix = bundle_path(folder)
    ea.require(re.fullmatch(r"[a-f0-9]{64}", manifest_pin), "Expected manifest SHA-256")
    rows = side.qualify(folder, manifest_pin, {"sha256": game_sha})
    manifest = side.read(folder / side.MANIFEST)
    revision = manifest["revision"]
    ea.require(re.fullmatch(r"[a-f0-9]{40}", revision) and revision.startswith(prefix),
               "Package revision and directory differ")
    commit = subprocess.run(["git", "rev-parse", "--verify", revision + "^{commit}"],
                            cwd=ea.PROJECT / "Dev", capture_output=True, check=True)
    ea.require(commit.stdout.strip().decode("ascii") == revision, "Unknown project revision")
    pins = dict(REVISION=revision, PREFIX=prefix, MANIFEST=manifest_pin,
                GAME=game_sha, DLL=manifest["dll_sha256"], SCRIPT=manifest["script_sha256"])
    return pins, rows


def verify_library(dll, pin):
    ea.require(re.fullmatch(r"[0-9a-f]{64}", pin), "Expected a SHA-256 digest")
    check_path(dll)
    check_path(DLL)
    ea.require(dll.resolve(strict=True) == DLL.resolve(strict=True)
               and dll.is_file() and dll.lstat().st_nlink == 1, "Unexpected QA DLL path")
    ea.require(0 < stamp(dll)[2] <= 128 << 20, "Invalid QA DLL extent")
    ea.require(source_pin(dll).hex() == pin, "QA DLL SHA-256 mismatch")
    return stamp(dll)


def parse_cases(stdout):
    cases = [dict(zip(FIELDS, map(int, match))) for match in CASE.findall(stdout)]
    ea.require([row["ordinal"] for row in cases] == list(range(12)), "Expected 12 ordered GPU cases")
    for row in cases:
        ea.require(row["rc"] == 0 and row["vertices"] > 0 and row["triangles"] > 0 and
                   2 <= row["max_nodes"] <= 128 and 0 < 2 * row["chains"] <= row["nodes"] <= 4096
                   and row["max_nodes"] <= row["nodes"], "Failed or malformed GPU case")
        row["source"] = "EA" if row["ordinal"] < 7 else "CC"
    return cases


def verify_results(stdout, rows, pins):
    mode = b"engine_v1" if pins else b"standalone"
    held = [line for line in stdout.splitlines() if line.startswith(b"HELD ")]
    ea.require(held == [f"HELD ordinal={i} same_tick=exact stale_pose=native changed_contact=refused".encode()
                        for i in range(12)], "Missing pause or stale-pose controls")
    for row in rows:
        row.update(held_exact=True, stale_pose_native=True, changed_contact_refused=True)
    packed = re.findall(rb"^PACKED ordinal=(\d+) collapsed=(\d+) steps=4 moving=(\d+)\r?$",
                        stdout, re.MULTILINE)
    ea.require(len(packed) == 12, "Missing packed motion controls")
    for case, (index, collapsed, moved) in zip(rows, packed):
        ea.require(case["ordinal"] == int(index) and int(collapsed) <= 3 * case["triangles"]
                   and 0 < int(moved) <= case["vertices"] * 3, "Invalid packed motion coverage")
        case.update(packed_steps=4, collapsed_edges=int(collapsed),
                    packed_moving_vertex_samples=int(moved))
    paths = PATH.findall(stdout)
    values = MEASURE.findall(stdout)
    ea.require(len(paths) == len(values) == len(rows) == 12, "Missing WARP measurements")
    banners = [s for s in stdout.splitlines() if s.startswith(b"THP_GPU_PACKAGE ")]
    expected = ("THP_GPU_PACKAGE revision={REVISION} manifest={MANIFEST} dll={DLL}".format(**pins)
                .encode("ascii") if pins else None)
    ea.require(banners == ([expected] if pins else []), "Wrong or missing engine identity")
    for case, (i, route, approved, rejected), (ordinal, peak, residual, moved) in zip(rows, paths, values):
        ea.require(int(i) == case["ordinal"] == int(ordinal) and route == mode and
                   int(approved) == 241 and int(rejected) == 246, "Wrong compute path or test coverage")
        peak, residual, moved = float(peak), float(residual), int(moved)
        ea.require(math.isfinite(peak) and math.isfinite(residual) and 0 < peak <= .02 and
                   0 <= residual <= min(.001, peak * .1) and 0 < moved <= case["vertices"],
                   "Invalid motion measurements")
        case.update(compute=route.decode(), accepted_steps=int(approved), declined_steps=int(rejected),
                    peak=peak, residual=residual, max_moved=moved)


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("--game", type=Path, required=True)
    cli.add_argument("--dll", type=Path, required=True)
    cli.add_argument("--sha256", required=True)
    cli.add_argument("--bundle", type=Path)
    cli.add_argument("--manifest-sha256")
    cli.add_argument("--out", type=Path)
    args = cli.parse_args()
    ea.require((args.bundle is None) == (args.manifest_sha256 is None),
               "Use --bundle and --manifest-sha256 together")
    with ExitStack() as locks:
        execute(args, locks)


def execute(args, locks):
    pin = args.sha256.lower()
    dll = args.dll.absolute()
    identity = verify_library(dll, pin)
    locks.enter_context(held_source(dll))
    pins = None
    if args.bundle is not None:
        folder, _ = bundle_path(args.bundle)
        for name in side.FILES:
            locks.enter_context(held_source(side.checked(folder / name)))
        game = args.game.absolute() / "Game/Bin/TS4_x64.exe"
        check_path(game)
        pins, original = verify_bundle(folder, args.manifest_sha256.lower(), source_pin(game).hex())
    if args.out:
        check_path(args.out.absolute().parent)
        ea.require(args.out.resolve().is_relative_to((ea.PROJECT / "evidence").resolve())
                   and args.out.suffix == ".json" and not args.out.exists(),
                   "Use a new private evidence file")
    sys.path.insert(0, str(ea.PROJECT / "src"))
    frames, baseline = ea.samples(args.game.absolute())
    with cc.decoder() as (exe, _):
        more, custom = cc.prepare(args.game.absolute(), exe)
    data = [f for f in frames if f[:4] in (b"RIG ", b"SCAL", b"GEOM")]
    extra = [f for f in more if f[:4] == b"GEOM"]
    ea.require([f[:4] for f in data] == [b"RIG ", b"SCAL"] + 7 * [b"GEOM"] and
               len(extra) == 5, "Incomplete EA/CC input matrix")
    ea.require(baseline["game_sha256"] == custom["game_sha256"] and
               data[:2] == [f for f in more if f[:4] in (b"RIG ", b"SCAL")],
               "Different rig, head or game build")
    data.extend(extra)
    stream = b"".join(struct.pack("<I", len(f)-24) + f[24:] for f in data)
    stream_sha = hashlib.sha256(stream).hexdigest()
    root = ea.PROJECT / "Dev"
    sources = [root / "rust/src" / name for name in (
        "gpu_stream_test.rs", "instance.rs", "profile.rs", "tie.rs", "seams.rs", "guide_builder.rs")]
    sources.extend([Path(__file__), Path(ea.__file__), Path(cc.__file__)])
    sources.extend([root / "native/dx11/guide_warp/tests.cpp", root / "native/dx11/engine_api.hpp",
                    root / "native/dx11/guide_gpu.hpp", root / "native/dx11/current_pose.hpp"])
    provenance = {p.name: source_pin(p).hex() for p in sources}
    env = dict(os.environ, THP_GUIDE_WARP=str(dll.resolve()), THP_GUIDE_WARP_SHA256=pin,
               THP_GUIDE_STREAM_SHA256=stream_sha)
    env = {k: v for k, v in env.items() if not k.upper().startswith("THP_GUIDE_PACKAGE_")}
    if pins:
        ea.require(pins["GAME"] == baseline["game_sha256"], "Game differs from pinned bundle")
        env.update({"THP_GUIDE_PACKAGE_" + k: v for k, v in pins.items()})
    run = subprocess.run(["cargo", "test", "--manifest-path", "rust/Cargo.toml",
                          "--locked", "--release", "--lib", "--", "--exact", TEST,
                          "--ignored", "--nocapture"], env=env, cwd=root, input=stream,
                         stdout=subprocess.PIPE)
    sys.stdout.buffer.write(run.stdout)
    ea.require(run.returncode == 0 and b"test result: ok. 1 passed; 0 failed;" in run.stdout,
               "WARP matrix test did not pass")
    rows = parse_cases(run.stdout)
    verify_results(run.stdout, rows, pins)
    ea.require(verify_library(dll, pin) == identity, "QA library changed during verification")
    if pins:
        ea.require(verify_bundle(folder, pins["MANIFEST"], baseline["game_sha256"]) == (pins, original),
                   "Bundle changed during verification")
    ea.require(all(source_pin(p).hex() == provenance[p.name] for p in sources),
               "Test source changed during verification")
    for row, frame in zip(rows, data[2:]):
        row["geometry_sha256"] = hashlib.sha256(frame[24:]).hexdigest()
    if args.out:
        package = (dict(revision=pins["REVISION"], manifest_sha256=pins["MANIFEST"],
                        dll_sha256=pins["DLL"], script_sha256=pins["SCRIPT"],
                        getter="thp_engine_v1", version=1) if pins else None)
        write_json(args.out, dict(schema=2, kind="packaged-guide-WARP" if pins else "detached-guide-WARP",
            live_verified=False, packaged_compute_verified=bool(pins), package=package,
            helper_sha256=pin, draw_submitted=False,
            raw_assets_retained=False, game_sha256=baseline["game_sha256"], dll_sha256=pin,
            source_sha256=provenance, fixture_sha256=stream_sha, ea_sha256=baseline["stream_sha256"],
            cc_sha256=custom["frame_sha256"], stdout_sha256=hashlib.sha256(run.stdout).hexdigest(),
            cases=rows))


if __name__ == "__main__":
    main()
