"""Detached guide WARP matrix. Stream approved neutral EA/CC geometry only.

Requires the SHA-256 pin of the explicitly selected project test DLL. No game
launch, staged mod, exported geometry or claim about live draw ownership.
"""
import argparse
import hashlib
import os
from pathlib import Path
import re
import struct
import subprocess
import sys

import qa_style_cc as cc
import qa_style_fixtures as ea
from build_ea_catalog import check_path, stamp, write_json
from pack_live_catalog import source_pin

TEST = "gpu_stream_test::private_gpu_stream"
DLL = ea.PROJECT / "generated/guide-warp/Release/guide_warp.dll"
CASE = re.compile(
    rb"^THP_GPU_CASE ordinal=(\d+) vertices=(\d+) triangles=(\d+) nodes=(\d+) "
    rb"chains=(\d+) max_nodes=(\d+) rc=(-?\d+)\r?$", re.MULTILINE)
FIELDS = ("ordinal", "vertices", "triangles", "nodes", "chains", "max_nodes", "rc")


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


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("--game", type=Path, required=True)
    cli.add_argument("--dll", type=Path, required=True)
    cli.add_argument("--sha256", required=True)
    cli.add_argument("--out", type=Path)
    args = cli.parse_args()
    pin = args.sha256.lower()
    dll = args.dll.absolute()
    identity = verify_library(dll, pin)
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
    provenance = {p.name: source_pin(p).hex() for p in sources}
    env = dict(os.environ, THP_GUIDE_WARP=str(dll.resolve()), THP_GUIDE_WARP_SHA256=pin,
               THP_GUIDE_STREAM_SHA256=stream_sha)
    run = subprocess.run(["cargo", "test", "--manifest-path", "rust/Cargo.toml",
                          "--locked", "--release", "--lib", "--", "--exact", TEST,
                          "--ignored", "--nocapture"], env=env, cwd=root, input=stream,
                         stdout=subprocess.PIPE)
    sys.stdout.buffer.write(run.stdout)
    ea.require(run.returncode == 0 and b"test result: ok. 1 passed; 0 failed;" in run.stdout,
               "WARP matrix test did not pass")
    rows = parse_cases(run.stdout)
    ea.require(verify_library(dll, pin) == identity, "QA library changed during verification")
    ea.require(all(source_pin(p).hex() == provenance[p.name] for p in sources),
               "Test source changed during verification")
    for row, frame in zip(rows, data[2:]):
        row["geometry_sha256"] = hashlib.sha256(frame[24:]).hexdigest()
    if args.out:
        write_json(args.out, dict(schema=1, kind="detached-guide-WARP", live_verified=False,
            raw_assets_retained=False, game_sha256=baseline["game_sha256"], dll_sha256=pin,
            source_sha256=provenance, fixture_sha256=stream_sha, ea_sha256=baseline["stream_sha256"],
            cc_sha256=custom["frame_sha256"], stdout_sha256=hashlib.sha256(run.stdout).hexdigest(),
            cases=rows))


if __name__ == "__main__":
    main()
