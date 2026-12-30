"""Private static CC swatch probe. No game launch or extracted assets on disk.

The pinned eight-package subset is isolated from all other Mods. Texture job
selection follows External CAS native_image_source.rs within that subset only.
UV0 coverage is diagnostic mip-zero source coverage, never the live composite.
"""
import argparse
from collections import Counter, defaultdict
from contextlib import contextmanager
from io import BytesIO
import json
import math
from pathlib import Path
import re
import struct
import subprocess
import sys
import tempfile

import qa_style_fixtures as ea
from qa_isolated_profile import held_source
from build_ea_catalog import check_path, sha, stamp, write_json
from pack_live_catalog import source_pin

PROJECT = ea.PROJECT
FIXTURE = PROJECT / "evidence/hair-sprint-20261230/fixtures.private.json"
FIXTURE_SHA = "0bfd5c7071d50913504ed9600c31f75401cb22fd558f441a91d331f4f2c6b026"
EXTERNAL = PROJECT.parent / "External-CAS"
SHADERS = {0x548394B9: "SimSkin", 0x5EDA9CDE: "SimGlass"}
require = ea.require

# Diagnostic-only adapter to the owner's already-built External CAS libraries.
# Neither this executable nor those libraries belong in a game distribution.
ADAPTER = r"""
use std::io::{Read, Write};
use external_cas_assets::{ReadLimits, lrle::decode_lrle};
use external_cas_material::{texture::decode, shader::{SIMSKIN,SIMGLASS}};
fn main() -> Result<(),String> {
    assert_eq!((SIMSKIN,SIMGLASS),(0x548394b9,0x5eda9cde));
    let mut raw=vec![];
    std::io::stdin().take(64<<20).read_to_end(&mut raw).map_err(|e|e.to_string())?;
    let (w,h,rgba) = if raw.starts_with(b"LRLE") {
        let d=decode_lrle(&raw,ReadLimits{max_resource_bytes:64<<20}).map_err(|e|e.to_string())?;
        (d.width,d.height,d.rgba)
    } else if raw.starts_with(b"DXT5RLE2") {
        let d=decode(&raw)?;
        if !d.warnings.is_empty() {return Err(d.warnings.join(","))}
        (d.width,d.height,d.rgba)
    } else {return Err("Unknown diffuse encoding".into())};
    if rgba.len()!=4*w as usize*h as usize {return Err("Invalid RGBA extent".into())}
    let mut out=Vec::with_capacity(8+rgba.len()/4);
    out.extend(w.to_le_bytes());out.extend(h.to_le_bytes());
    out.extend(rgba.into_iter().skip(3).step_by(4));
    std::io::stdout().write_all(&out).map_err(|e|e.to_string())
}
"""


@contextmanager
def decoder():
    deps = EXTERNAL / "target/casdev/deps"
    check_path(deps)
    libraries = {}
    for name in ("external_cas_assets", "external_cas_material"):
        lib = max(deps.glob("lib" + name + "-*.rlib"), key=lambda p: p.lstat().st_mtime_ns)
        check_path(lib)
        libraries[name] = lib
    hashes = {name: source_pin(p).hex() for name, p in libraries.items()}
    check_path(PROJECT / "evidence")
    with tempfile.TemporaryDirectory(dir=PROJECT / "evidence", prefix="cc-decoder-") as folder:
        exe = Path(folder) / "cc_mask.exe"
        versions = set()
        for p in libraries.values():
            with p.with_suffix(".rmeta").open("rb") as src:
                versions.add(re.search(rb"rustc (\d+\.\d+\.\d+) ", src.read(128))[1].decode())
        version, = versions
        cmd = ["rustup", "run", version, "rustc", "--edition=2024", "-C", "debuginfo=0", "-C", "opt-level=1",
               "-L", "dependency=" + str(deps), "-o", str(exe)]
        for lib in Path.home().glob(".cargo/registry/src/*/windows_x86_64_msvc-0.52.*/lib/windows.0.52.0.lib"):
            check_path(lib)
            cmd.extend(["-L", "native=" + str(lib.parent)])
        for name, p in libraries.items():
            cmd.extend(["--extern", name + "=" + str(p)])
        subprocess.run(cmd + ["-"], input=ADAPTER.encode(), cwd=folder, check=True, timeout=90)
        require(all(source_pin(p).hex() == hashes[name] for name, p in libraries.items()),
                "External CAS libraries changed during link")
        yield exe, hashes


def decode_image(exe, data):
    require(12 <= len(data) < 64 << 20 and data[:8] in (b"LRLEV002", b"DXT5RLE2"),
            "Unexpected texture input")
    width, height = struct.unpack_from("<HH", data, 8)
    require(width > 0 and height == width * 2 and width * height <= 16 << 20,
            "Expected upright human atlas")
    result = subprocess.run([str(exe)], input=data, capture_output=True, timeout=30)
    require(result.returncode == 0, result.stderr.decode("utf8", "replace")[:300])
    require(len(result.stdout) == 8 + width * height and
            struct.unpack_from("<II", result.stdout) == (width, height), "Mip dimensions differ")
    return width, height, result.stdout[8:]


def read_sources():
    from hairphysics import dbpf
    check_path(FIXTURE)
    manifest = FIXTURE.read_bytes()
    require(sha(manifest) == FIXTURE_SHA, "Prior authorization manifest differs")
    rows = json.loads(manifest)["fixtures"]
    require(len(rows) == len({r["sha256"] for r in rows}) == 8, "Expected eight exact packages")
    sources = []
    providers = defaultdict(list)
    for i, row in enumerate(rows):
        path = Path(row["path"])
        check_path(path)
        before = stamp(path)
        require(before[2] == row["bytes"] and path.lstat().st_nlink == 1, "Package identity differs")
        with held_source(path) as stream:
            data = stream.read(row["bytes"] + 1)
        require(sha(data) == row["sha256"].lower() and stamp(path) == before,
                "Package differs from the approved fixture")
        source = dbpf.PackageIndex(BytesIO(data))
        sources.append(source)
        for key in source.entries:
            providers[key].append(i)
    return sources, providers


def resolve(sources, providers, key):
    found = providers.get(key, ())
    require(len(found) == 1, "Missing or ambiguous resource in selected subset")
    index = sources[found[0]]
    require(not index.entries[key].deleted, "Deleted fixture resource")
    return index.read_resource(key)


def ref(part, field):
    return part["reference_keys"][part["reference_indices"][field]]


def texture_key(part, providers):
    declared = ref(part, "texture")
    require(declared.startswith("3453CF95:") and part["texture_space"] == 0
            and part["uv_override"] == 2 and part["composition_method"] == 0,
            "Unqualified diffuse or UV source")
    alternate = "2BC04EDF" + declared[8:]
    # An ambiguous LRLE must never fall through to the RLE2 declaration.
    return alternate if alternate in providers else declared


def full_hair(part, region):
    lod, = [r for r in part["lods"] if r["level"] == 0]
    require(len(set(lod["mesh_keys"])) == len(lod["mesh_keys"]), "Repeated LOD0 geometry")
    full = []
    for key in lod["mesh_keys"]:
        memberships = [b for b in region["blocks"] if key in b["mesh_keys"]]
        if len(memberships) == 4 and {b["region"] for b in memberships} == {9, 10, 11, 12} and all(
                b["layer"] == 10003 and not b["replacement"] for b in memberships):
            full.append(key)
    require(full, "No unambiguous full-coverage fixture mesh")
    return full


def frame(mesh, texture, shader, image):
    w, h, alpha = image
    require(shader in SHADERS and w > 0 and h == 2*w and len(alpha) == w*h,
            "Wrong source coverage dimensions or shader")
    geom = tuple(int(t, 16) for t in mesh.split(":"))
    diffuse = tuple(int(t, 16) for t in texture.split(":"))
    require(geom[0] == 0x015A1849 and diffuse[0] in (0x2BC04EDF, 0x3453CF95),
            "Wrong MASK resource type")
    body = struct.pack("<IIQIIQIII", *geom, *diffuse, w, h, shader)
    return struct.pack("<4sI", b"MASK", len(body)+len(alpha)) + body + alpha


def coverage(geometry, image):
    w, h, pixels = image
    uv = geometry["uv_channels"][0]
    require(len(uv) == len(geometry["positions"]) and
            all(0 <= x < 1 and 0 <= y < 1 for x, y in uv), "Ambiguous UV0 sampling")
    samples = Counter()
    for u, v in uv:
        x, y = int(u*w), int(v*h)
        a = pixels[y*w + x]
        samples["opaque" if a == 255 else "transparent" if a == 0 else "partial"] += 1
        if a == 255 and 0 < x < w-1 and 0 < y < h-1 and all(
                pixels[j*w+x-1:j*w+x+2] == b"\xff\xff\xff" for j in range(y-1, y+2)):
            samples["opaque_neighborhood"] += 1
    require(samples["opaque"] + samples["partial"] > 0, "No visible source texels at UV0")
    return {k: samples[k] for k in ("transparent", "partial", "opaque", "opaque_neighborhood")}


def prepare(root, exe):
    from hairphysics import casp, dbpf, geom, regionmap, rig
    frames = []
    meta, inv, _ = ea.provider(root, ea.CATALOG)
    inv["overrides"] = dict(inv["overrides"])
    with (root / ea.PROVIDER).open("rb") as stream:
        idx = dbpf.PackageIndex(stream)
        for tag, key in ((b"RIG ", ea.RIG), (b"HEAD", ea.HEAD), (b"SCAL", ea.SCAL)):
            ea.assert_winner(inv, key)
            raw = idx.read_resource(key)
            if tag == b"RIG ":
                bones = {b["hash"] for b in rig.inspect(raw)["bones"]}
            if tag == b"HEAD":
                ea.validate_link(casp.inspect(raw), ea.SCAL, "yfHead", 3)
            if tag == b"SCAL":
                ea.geometry(raw, {int(b, 16): True for b in bones})
            frames.append(ea.frame(tag, key, raw))
    sources, providers = read_sources()
    rows, inventory = [], []
    for i, source in enumerate(sources):
        parts = {}
        for key in sorted(k for k in source.entries if k.startswith("034AEECB:")):
            parts[key] = casp.inspect(resolve(sources, providers, key))
        hair = [(key, p) for key, p in parts.items() if p["body_type"] == 2]
        inventory.append(dict(package=i, hair_swatches=len(hair), nonhair_excluded=len(parts)-len(hair)))
        if not hair:
            continue
        choices = {}
        for key, part in hair:
            require(part["age_gender_bits"] in (8312, 12408) and part["species"] == 1,
                    "Not compatible with neutral adult female human")
            atlas = texture_key(part, providers)
            require(len(providers.get(atlas, ())) == 1, "Missing or conflicting texture")
            regions = regionmap.inspect(resolve(sources, providers, ref(part, "region_map")))
            candidates = full_hair(part, regions)
            choices.setdefault(tuple(candidates), (key, part, atlas))
        for candidates, (key, part, atlas) in choices.items():
            texture = resolve(sources, providers, atlas)
            image = decode_image(exe, texture)
            w, h, alpha = image
            linked = [(mesh, resolve(sources, providers, mesh)) for mesh in candidates]
            decoded = [(mesh, data, geom.extract(data, full=True)) for mesh, data in linked]
            shaders = {int(g["metadata"]["shader_hash"], 16) for _, _, g in decoded}
            for mesh, data, g in decoded:
                m = g["metadata"]
                shader = int(m["shader_hash"], 16)
                require(shader in SHADERS and m["submeshes"] == 1, "Material not qualified")
                palette = m["decoded_tail"]["bone_hashes"]
                weighted = {palette[j] for indices, weights in zip(g["bone_indices"], g["bone_weights"])
                            for j, weight in zip(indices, weights) if weight > 0}
                require("0F97B21B" in weighted and weighted <= bones, "Missing active rig binding")
                repeats = len(g["faces"]) - len({tuple(sorted(t)) for t in g["faces"]})
                row = dict(package=i, geometry_package=providers[mesh][0], age_gender=part["age_gender_bits"],
                           repeated_faces=repeats, texture_package=providers[atlas][0],
                           shader=SHADERS[shader], material_sha256=m["material_sha256"],
                           mesh_sha256=sha(data), casp_sha256=part["sha256"], texture_sha256=sha(texture),
                           texture_type=atlas[:8], width=w, height=h, alpha_sha256=sha(alpha),
                           partial_texels=w*h-alpha.count(0)-alpha.count(255), uv0=coverage(g, image),
                           vertices=len(g["positions"]), triangles=len(g["faces"]), rig_slots=len(weighted),
                           mixed_shaders=len(shaders) != 1, live_mask_verified=False)
                rows.append(row)
                # A separate opaque detail next to glass can be an ornament.
                # Never transfer the glass coverage or motion to that geometry.
                if len(shaders) != 1 and shader != 0x5EDA9CDE:
                    row["excluded"] = "mixed_opaque_detail"
                    continue
                frames.extend([ea.frame(b"CASP", key, source.read_resource(key)),
                               frame(mesh, atlas, shader, image), ea.frame(b"GEOM", mesh, data)])
                row["frame"] = len(frames)-1
    require(stamp(root / ea.PROVIDER) == tuple(inv["files"][ea.PROVIDER]["stamp"]),
            "EA reference package changed during QA")
    return frames, dict(schema=1, game_sha256=meta["game_sha256"], package_scope=FIXTURE_SHA,
                        neutral_head="yfHead", neutral_rig="auRig", lod=0,
                        sampling="one deterministic CASP per package per full region set",
                        inventory=inventory, rows=rows, live_verified=False, raw_assets_retained=False,
                        source_mask_only=True, frame_sha256=sha(b"".join(frames)))


def probe_run(exe, frames, report, controls=False):
    check_path(exe)
    pin = source_pin(exe)
    stream = list(frames)
    if controls:
        i = next(r["frame"] for r in report["rows"] if r["shader"] == "SimGlass")
        part, mask, mesh = frames[i-2:i+1]
        # Diagnostic alterations of transient probe metadata only. No original
        # payload or installed resource is ever changed.
        wrong_shader = mask[:48] + struct.pack("<I", 0x548394B9) + mask[52:]
        wrong_mesh = mask[:12] + bytes(4) + mask[16:]
        stream.extend([part, wrong_shader, mesh, part, wrong_mesh, mesh, part, mesh])
    result = subprocess.run([str(exe), "--style-fixture-stdin"], input=b"".join(stream),
                            capture_output=True, timeout=120)
    require(result.returncode == 0 and source_pin(exe) == pin, "Probe failed or changed")
    replies = [json.loads(line) for line in result.stdout.splitlines()]
    require(len(replies) == len(stream) and all(r.get("ok") is True for r in replies[:3]),
            "Missing or rejected head/rig inputs")
    report["probe_sha256"] = pin.hex()
    for row in report["rows"]:
        if "frame" not in row:
            continue
        i = row["frame"]
        for label, reply in zip(("casp", "mask", "probe"), replies[i-2:i+1]):
            require(reply.get("live_verified") is False, "Unexpected live claim")
            metrics = ea.metrics(reply)
            for k, v in reply.items():
                if re.fullmatch(r"[a-z_]{1,48}", k) and re.search("mask|strand|coverage|rejected_paths", k):
                    if type(v) in (int, float) and math.isfinite(v) and v >= 0 or type(v) is bool:
                        metrics[k] = v
                    elif isinstance(v, str) and re.fullmatch(r"[A-Za-z0-9_]{1,64}", v):
                        metrics[k] = v
            row[label] = metrics
        if row["probe"]["ok"]:
            require(all(row["probe"][k] == row[k] for k in ("vertices", "triangles")),
                    "Rust and reference decoder disagree")
        row["source_mask_accepted"] = all(row[k]["ok"] for k in ("casp", "mask", "probe")) and (
            row["probe"].get("source_mask") is True)
    if controls:
        bad_shader, bad_mesh, absent = replies[-6], replies[-4], replies[-1]
        report["controls"] = dict(shader_mismatch=bad_shader.get("error") == "mask_identity",
                                  geom_mismatch=bad_mesh.get("error") == "mask_link",
                                  missing_mask_no_strands=absent.get("source_mask") is False and
                                  absent.get("masked_test_strands") == absent.get("moving_strands") == 0,
                                  missing_mask_status=absent.get("strand_status"))


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("--game", type=Path, required=True)
    cli.add_argument("--probe", type=Path)
    cli.add_argument("--controls", action="store_true")
    cli.add_argument("--out", type=Path)
    args = cli.parse_args()
    require(not args.controls or args.probe, "Controls require a probe")
    sys.path.insert(0, str(PROJECT / "src"))
    if args.out:
        check_path(args.out.absolute().parent)
        require(args.out.resolve().is_relative_to(PROJECT / "evidence") and
                args.out.suffix == ".json" and not args.out.exists(), "Use new private receipt")
    with decoder() as (exe, libraries):
        frames, report = prepare(args.game.absolute(), exe)
    report.update(external_cas_libraries=libraries, source_sha256=source_pin(Path(__file__)).hex())
    if args.probe:
        probe_run(args.probe.absolute(), frames, report, args.controls)
    if args.out:
        write_json(args.out, report)
    print(json.dumps(report, indent=2, allow_nan=False))


if __name__ == "__main__":
    main()
