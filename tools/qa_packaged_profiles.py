"""Exercise the packaged engine profile APIs with seven EA and five CC sources.

An offline neutral-bind test. Vertex skin and index streams are derived from
local sources with test palette numbering. No game launch or exported meshes.
"""
import argparse
import struct
import qa_cc_catalog as cc_catalog
import packed_identity
import pack_live_catalog as catalog_packer
from contextlib import ExitStack
from pathlib import Path
import os
import re
import subprocess
import sys

import qa_gpu_stream as gpu
import qa_style_cc as cc
import qa_style_fixtures as ea
from build_ea_catalog import check_path, sha, write_json
from pack_live_catalog import source_pin
from qa_isolated_profile import held_source

TEST = "profile_bridge::tests::packaged_profile_bridge"
LAYOUT = re.compile(
    r"case=(\d+) vertices=(\d+) triangles=(\d+) nodes=(\d+) chains=(\d+) max_nodes=(\d+)")
PROOF = re.compile(
    r"THP_PROFILE_CASE ordinal=(\d+) route=engine_v1 ib_width=(\d+) checks=(\d+) stale=2 released=1")
FIELDS = ("ordinal", "vertices", "triangles", "nodes", "chains", "max_nodes")
SHADOW_SHA = "730aa2d7b0ae6ce5e3f35c412f79b216606fd0024112a3bbf521584fe08025d4"
VS_SHA = "06a508314174ad6051889e3150172df250c2b874d257bba0fe0737d7992e85e0"
PRECOMP_SHA = "62ffab0f85c3af8ace5a375c968216d1ada2b1c9c2d18f32aa4b25d250a0b101"


def parse(stdout, pins, pairs, scene, shadow_first=False):
    lines = stdout.decode("utf-8", "strict").splitlines()
    headers = [line for line in lines if line.startswith("THP_GPU_PACKAGE ")]
    ea.require(headers == ["THP_GPU_PACKAGE revision={REVISION} manifest={MANIFEST} dll={DLL}".format(**pins)],
               "Wrong or missing packaged engine identity")
    ea.require(sum(line.startswith("test result: ok. 1 passed; 0 failed;") for line in lines) == 1,
               "Expected exactly one passing packaged profile test")
    layouts = [LAYOUT.fullmatch(line) for line in lines if line.startswith("case=")]
    proofs = [PROOF.fullmatch(line) for line in lines if line.startswith("THP_PROFILE_CASE ")]
    ea.require(len(layouts) == len(proofs) == len(pairs) == 12 and all(layouts) and all(proofs),
               "Missing or malformed profile results")
    scenes = [line for line in lines if line.startswith("THP_SCENE ")]
    expected = [f"THP_SCENE ordinal={i} rc=0" for i in range(12)] if scene else []
    ea.require(scenes == expected, "Unexpected scene test coverage")
    measured = [line for line in lines if line.startswith("ENGINE_STEP ")]
    summaries = [line for line in lines if line.startswith("ENGINE_SCENE ")]
    ea.require(len(measured) == 6 * len(expected) and len(summaries) == len(expected),
               "Incomplete scene measurement")
    paired = [line for line in lines if line.startswith("ENGINE_PAIR_STEP ")]
    pair_results = [line for line in lines if line.startswith("ENGINE_PAIR ")]
    ea.require(len(paired) == (len(measured) if shadow_first else 0)
               and len(pair_results) == (len(summaries) if shadow_first else 0),
               "Incomplete or unexpected paired stage evidence")
    rows = []
    for ordinal, (layout, proof, pair) in enumerate(zip(layouts, proofs, pairs)):
        row = dict(zip(FIELDS, map(int, layout.groups())))
        index, width, negatives = map(int, proof.groups())
        ea.require(row["ordinal"] == index == ordinal and width == (2 if ordinal % 2 == 0 else 4)
                   and negatives == (6 if ordinal < 7 else 5), "Wrong route, order or negative coverage")
        ea.require(0 < row["vertices"] <= 250000 and 0 < row["triangles"] <= 500000
                   and 0 < 2 * row["chains"] <= row["nodes"] <= 4096
                   and 2 <= row["max_nodes"] <= min(128, row["nodes"]), "Invalid GPU layout")
        part, mesh = pair
        ea.require(part[:4] == b"CASP" and mesh[:4] == b"GEOM", "Mismatched asset pair")
        row.update(source="EA" if ordinal < 7 else "CC", ib_width=width, negative_checks=negatives,
                   casp_sha256=sha(part[24:]), geom_sha256=sha(mesh[24:]),
                   stale_view_rejected=True, repeated_release_rejected=True, released=True,
                   scene_verified=scene)
        if row["scene_verified"]:
            ticks = []
            for tick, line in enumerate(measured[6*ordinal:6*ordinal+6], 1):
                m = re.fullmatch(r"ENGINE_STEP frame=(\d+) vertex=(\d+) tip=([01]) IA=(\d+) GS=(\d+) "
                                 r"displacement=([0-9.e+-]+) native_error=([0-9.e+-]+)", line)
                ea.require(m, "Invalid pixel readback")
                actual, vertex, tip, ia, gs = map(int, m.groups()[:5])
                displacement, error = map(float, m.groups()[5:])
                ea.require(tick == actual and (tick != 3) == bool(tip) and vertex < row["vertices"]
                           and ia == gs == row["triangles"] and 0 <= error < 1e-5
                           and 0 <= displacement < .1, "Invalid draw or corner measurement")
                ticks.append(dict(frame=tick, tick=tick-int(tick>=5), vertex=vertex, tip=bool(tip),
                                  triangles=ia, dt=0. if tick==5 else 1./60 if tick==6 else 1./120,
                                  displacement_m=displacement, reference_error_m=error))
            peak = max(t["displacement_m"] for t in ticks if t["tip"])
            root = ticks[2]["displacement_m"]
            ea.require(len({t["vertex"] for t in ticks if t["tip"]}) == 1
                       and ticks[0]["displacement_m"] < 1e-6 and peak > 1e-5 and
                       abs(ticks[3]["displacement_m"]-ticks[4]["displacement_m"]) < 1e-5
                       and min(t["displacement_m"] for t in ticks[4:]) > 1e-5 and
                       root < 1e-5 and peak > 5 * root, "Corner motion did not qualify")
            m = re.fullmatch(r"ENGINE_SCENE vertices=(\d+) triangles=(\d+) frames=6 ticks=5 tip=([0-9.e+-]+) "
                             r"root=([0-9.e+-]+) native_error=([0-9.e+-]+) PASS", summaries[ordinal])
            ea.require(m and (int(m[1]), int(m[2])) == (row["vertices"], row["triangles"])
                       and (float(m[3]), float(m[4]), float(m[5])) ==
                       (peak, root, max(t["reference_error_m"] for t in ticks)),
                       "Scene summary does not agree with draw readbacks")
            if shadow_first:
                for t, command in zip(ticks, paired[6*ordinal:6*ordinal+6]):
                    tri = t["triangles"]
                    t["first_recorded"] = 931 if t["tick"] == 1 else 992
                    ea.require(command == f"ENGINE_PAIR_STEP frame={t['frame']} recorded={t['first_recorded']} first=931 second=992 "
                               f"shadow_IA={tri} shadow_GS={tri} visible_IA={tri} visible_GS={tri}",
                               "Unexpected stage order or geometry count")
                summary = summaries[ordinal].replace("ENGINE_SCENE ", "ENGINE_PAIR ").replace(
                    "ticks=5 ", "ticks=5 producer=931 consumer=992 lists=12 reversed_rejected=1 ")
                ea.require(pair_results[ordinal] == summary, "Paired stage results disagree")
                row.update(stages=[931, 992], command_lists=12, reversed_order_rejected=True)
            else:
                row.update(stages=[992])
            row.update(scene_ib_width=2, measured_steps=ticks, peak_tip_m=peak, root_delta_m=root)
        rows.append(row)
    return rows


def fixtures(game):
    sys.path.insert(0, str(ea.PROJECT / "src"))
    frames, baseline = ea.samples(game)
    with cc.decoder() as (exe, _):
        more, custom = cc.prepare(game, exe)
    common = [f for f in frames if f[:4] in (b"RIG ", b"SCAL")]
    ea.require(len(common) == 2 and common == [f for f in more if f[:4] in (b"RIG ", b"SCAL")]
               and baseline["game_sha256"] == custom["game_sha256"], "Neutral rig or head mismatch")
    sources = []
    for sequence, count in [(frames, 7), (more, 5)]:
        selected = [f for f in sequence if f[:4] in (b"CASP", b"GEOM")]
        ea.require([f[:4] for f in selected] == [b"CASP", b"GEOM"] * count,
                   "Incomplete geometry matrix")
        sources.extend(selected)
    pairs = list(zip(sources[::2], sources[1::2]))
    return b"".join(common + sources), pairs, baseline, custom


def scene_stage(locks, game, pin, shadow_first):
    stage = ea.PROJECT / "generated/guide-warp/Release/guide_stage.exe"
    precomp = game / "Game/Bin/res/Shaders_DX11.precomp"
    for path, expected in ((stage, pin), (precomp, PRECOMP_SHA)):
        check_path(path)
        locks.enter_context(held_source(path))
        ea.require(path.is_file() and re.fullmatch(r"[0-9a-f]{64}", expected)
                   and source_pin(path).hex() == expected, "Scene input pin mismatch")
    ea.require(stage.lstat().st_nlink == 1, "Unexpected reader link")
    args = [str(stage), str(precomp)]
    if shadow_first:
        args.append("--shadow-first")
    result = subprocess.run(args, capture_output=True, timeout=90)
    ea.require(result.returncode == 0 and len(result.stdout) == (5780 if shadow_first else 4024)
               and sha(result.stdout[:4024]) == VS_SHA and
               (not shadow_first or sha(result.stdout[4024:]) == SHADOW_SHA),
               "Unexpected scene reader result")
    return result.stdout


def execute(args, locks):
    game = args.game.resolve(strict=True)
    root = ea.PROJECT / "Dev"
    helper = args.dll.resolve(strict=True)
    helper_pin = args.sha256.lower()
    identity = gpu.verify_library(helper, helper_pin)
    locks.enter_context(held_source(helper))
    folder, _ = gpu.bundle_path(args.bundle)
    for name in gpu.side.FILES:
        locks.enter_context(held_source(gpu.side.checked(folder / name)))
    game_exe = game / "Game/Bin/TS4_x64.exe"
    check_path(game_exe)
    pins, original = gpu.verify_bundle(folder, args.manifest_sha256.lower(), source_pin(game_exe).hex())
    for path in [ea.CATALOG, ea.CATALOG.with_suffix(".json")]:
        check_path(path)
        locks.enter_context(held_source(path))
    if args.out:
        check_path(args.out.absolute().parent)
        ea.require(args.out.resolve().is_relative_to((ea.PROJECT / "evidence").resolve())
                   and args.out.suffix == ".json" and not args.out.exists(),
                   "Expected a new private evidence JSON path")
    scene = args.scene_reader_sha256 is not None
    ea.require(scene or not args.shadow_first, "Paired stages require a pinned scene reader")
    prefix = scene_stage(locks, game, args.scene_reader_sha256.lower(), args.shadow_first) if scene else b""
    stream, pairs, baseline, custom = fixtures(game)
    custom_catalog = cc_catalog.build(baseline["game_sha256"], pairs[7:]) if scene else b""
    if scene:
        prefix += struct.pack("<I", len(custom_catalog)) + custom_catalog
    stream = prefix + stream
    ea.require(baseline["game_sha256"] == pins["GAME"] and
               baseline["catalog_sha256"] == source_pin(ea.CATALOG).hex(),
               "Different game or catalog revision")
    sources = [Path(__file__), Path(gpu.__file__), Path(ea.__file__), Path(cc.__file__),
               Path(cc_catalog.__file__), Path(catalog_packer.__file__), Path(packed_identity.__file__)]
    sources.extend(root / item for item in [
        "rust/src/profile_bridge.rs", "rust/src/gpu_stream_test.rs", "include/hair/profile_bridge.h",
        "native/dx11/guide_warp/tests.cpp", "native/dx11/engine_api.hpp",
        "native/dx11/guide_warp/scene.cpp", "native/dx11/guide_warp/stage.rs",
        "include/hair/witness_bridge.h", "include/hair/render_witness.h",
        "rust/src/witness_bridge.rs", "rust/src/render_witness.rs", "native/dx11/engine.cpp"])
    before = {p.name: source_pin(p).hex() for p in sources}
    env = {k: v for k, v in os.environ.items()
           if not k.upper().startswith("THP_GUIDE_PACKAGE_") and k.upper() not in ("THP_GUIDE_SCENE", "THP_GUIDE_SHADOW_FIRST")}
    env.update({"THP_GUIDE_PACKAGE_" + k: v for k, v in pins.items()})
    env.update(THP_GUIDE_WARP=str(helper), THP_GUIDE_WARP_SHA256=helper_pin,
               THP_GUIDE_STREAM_SHA256=sha(stream), THP_EA_CATALOG=str(ea.CATALOG),
               THP_PROFILE_CATALOG_SHA256=baseline["catalog_sha256"])
    if scene:
        env["THP_GUIDE_SCENE"] = "1"
        if args.shadow_first:
            env["THP_GUIDE_SHADOW_FIRST"] = "1"
        env["THP_CC_CATALOG_SHA256"] = sha(custom_catalog)
    run = subprocess.run(["cargo", "test", "--manifest-path", "rust/Cargo.toml", "--locked", "--release",
                          "--lib", "--", "--exact", TEST, "--ignored", "--nocapture"],
                         cwd=root, env=env, input=stream, stdout=subprocess.PIPE)
    sys.stdout.buffer.write(run.stdout)
    ea.require(run.returncode == 0, "Packaged profile API test failed")
    rows = parse(run.stdout, pins, pairs, scene, args.shadow_first)
    ea.require(gpu.verify_library(helper, helper_pin) == identity, "Test helper changed")
    ea.require(gpu.verify_bundle(folder, pins["MANIFEST"], pins["GAME"]) == (pins, original),
               "Package changed during validation")
    ea.require(all(before[p.name] == source_pin(p).hex() for p in sources), "Test source changed")
    if args.out:
        write_json(args.out, dict(schema=1, kind="packaged-profile-bridge", live_verified=False,
            custom_catalog_sha256=sha(custom_catalog) if scene else None,
            custom_scope=cc.FIXTURE_SHA, live_alpha_verified=False,
            scene_verified=scene, renderer="D3D11 WARP",
            actor_source="controlled neutral fixture", live_owner_verified=False,
            scene_reader_sha256=args.scene_reader_sha256,
            vs931_sha256=SHADOW_SHA if args.shadow_first else None,
            vs992_sha256=VS_SHA if scene else None, precomp_sha256=PRECOMP_SHA if scene else None,
            raw_assets_retained=False, fixture_stream_sha256=sha(stream),
            submitted_streams="source-derived neutral test buffers with remapped joints",
            helper_sha256=helper_pin, catalog_sha256=baseline["catalog_sha256"],
            source_sha256=before, game_sha256=baseline["game_sha256"], stdout_sha256=sha(run.stdout),
            package=dict(revision=pins["REVISION"], dll_sha256=pins["DLL"], script_sha256=pins["SCRIPT"],
                         manifest_sha256=pins["MANIFEST"], getter="thp_engine_v1", version=1),
            ea_sha256=baseline["stream_sha256"], cc_sha256=custom["frame_sha256"], cases=rows))


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("--game", type=Path, required=True)
    cli.add_argument("--dll", type=Path, required=True, help="Pinned guide_warp.dll helper")
    cli.add_argument("--sha256", required=True, help="Helper SHA-256")
    cli.add_argument("--bundle", type=Path, required=True)
    cli.add_argument("--manifest-sha256", required=True)
    cli.add_argument("--scene-reader-sha256", help="Enable twelve additional VS992 scene cases")
    cli.add_argument("--out", type=Path)
    cli.add_argument("--shadow-first", action="store_true", help="Exercise VS931 before VS992")
    args = cli.parse_args()
    with ExitStack() as locks:
        execute(args, locks)


if __name__ == "__main__":
    main()
