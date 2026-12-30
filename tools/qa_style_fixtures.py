"""Stream original EA neutral-bind fixtures privately to geom_profile_probe.

Use --game <installed root> --probe <geom_profile_probe.exe> [--out <receipt>].
The only alternative, --verify-assets, checks providers without running Rust.
Never stages a profile, stores mesh data, or certifies live actor ownership.
Fixture names are human review labels, never classifier or solver inputs.
"""
import argparse
import json
import math
from pathlib import Path
import re
import struct
import subprocess
import sys

from build_ea_catalog import check_path, configured, geom_info, sha, stamp, write_json
from pack_live_catalog import HEADER, MAGIC, ROW, VERSION, channel_map, source_pin
from verify_skin_pattern import pattern

PROJECT = Path(__file__).resolve().parents[2]
CATALOG = PROJECT / "evidence/ea-catalog/live-r1.bin"
PROVIDER = "Data/Client/ClientDeltaBuild0.package"
RIG = "8EAF13DE:00000000:D057FCC534C1BCBB"  # fnv64("aurig")
HEAD = "034AEECB:00000000:0000000000001B41"
SCAL = "015A1849:00D1B738:3E68F8B6F44DA2AA"  # yfHead exterior, excludes oral mesh
HEAD_HASH = 0x0F97B21B
FIXTURES = (
    ("pony", "yfHair_PonyTailTight_Black", "366B", "0008FF7F:DA17DDEBCE640583"),
    ("pony", "yfHair_EF06PonytailStraightBangs_Auburn", "2C537", "00A23497:E626458CF7A80FCD"),
    ("pony", "yfHair_PonytailLowParted_Auburn", "C60D", "0002E51E:B3931AE34E05B519"),
    ("short", "yfHair_ShortStraightPixie_Black", "85D6", "00C79A66:8146241C8E619E72"),
    ("loose", "yfHair_LongStraight_Black", "3A8D", "00D7FDAF:57549FBE984376AB"),
    ("loose", "yfHair_LongWavy_Black", "4277", "00B60DC4:1C824C6E97A7BF5A"),
    ("braid", "yfHair_BraidFishtail_black", "AA5D", "00460F87:8BAA9B20E1FA974F"),
)


def require(value, message):
    if not value:
        raise ValueError(message)


def frame(tag, key, data):
    tgi = tuple(int(x, 16) for x in key.split(":"))
    require(tag in (b"RIG ", b"HEAD", b"SCAL", b"CASP", b"GEOM")
            and 0 < len(data) <= (128 << 20) - 16, "Invalid resource frame")
    return struct.pack("<4sIIIQ", tag, len(data) + 16, *tgi) + data


def metrics(reply):
    """Persist bounded scalar diagnostics only. Never accept geometry arrays."""
    require(isinstance(reply, dict) and reply.get("live_verified") is False
            and type(reply.get("ok")) is bool, "Invalid fixture response")
    allowed = {"vertices", "triangles", "compatible_rigs", "anchors", "mobile", "guides",
               "detected_style", "tie", "tail_length", "chain_checks", "peak_displacement",
               "native_fallback", "live_verified", "ok", "error", "chain_failures", "root_error",
               "residual", "tail_peak_displacement", "tail_checks","opaque_test_strands","masked_test_strands","source_mask","moving_strands","rejected_paths","strand_status"}
    result = {}
    for key in allowed.intersection(reply):
        value = reply[key]
        if key in ("error", "detected_style", "strand_status"):
            require(isinstance(value, str) and re.fullmatch(r"[A-Za-z0-9_]{1,64}", value),
                    "Expected a symbolic diagnostic")
        elif key in ("ok", "live_verified", "tie", "source_mask"):
            require(type(value) is bool, "Invalid verdict")
        else:
            require(type(value) in (int, float) and math.isfinite(value) and value >= 0,
                    "Expected a nonnegative scalar metric")
        result[key] = value
    return result


def provider(root, catalog):
    for path in (root / "Game/Bin/TS4_x64.exe", catalog, catalog.with_suffix(".json"),
                 catalog.parent / "inventory.json"):
        check_path(path)
    meta = json.loads(catalog.with_suffix(".json").read_bytes())
    raw = catalog.read_bytes()
    inventory = (catalog.parent / "inventory.json").read_bytes()
    header = HEADER.unpack_from(raw)
    require(sha(raw) == meta["sha256"] and sha(inventory) == meta["inputs"]["inventory.json"]
            and source_pin(root / "Game/Bin/TS4_x64.exe").hex() == meta["game_sha256"]
            and header[:3] == (MAGIC, VERSION, ROW.size)
            and len(raw) == HEADER.size + header[3] * ROW.size
            and sha(raw[HEADER.size:]) == header[-1].hex(), "Catalog or game identity changed")
    rows = {r[4:7]: r for r in ROW.iter_unpack(raw[HEADER.size:])}
    require(len(rows) == header[3], "Ambiguous catalog identity")
    inv = json.loads(inventory)
    files = inv["files"]
    live = {p.relative_to(root).as_posix(): (p, priority, cfg) for p, priority, cfg in configured(root)}
    require(live.keys() == files.keys(), "Configured packages changed")
    # The pre-existing catalog resolved GEOM/CASP only. Check auRig separately.
    # DBPF's instance-low word is always explicit, even with shared fields.
    low = struct.pack("<I", int(RIG[-8:], 16))
    from hairphysics import dbpf
    for name, (path, priority, cfg) in live.items():
        expected = files[name]
        require(list(stamp(path)) == expected["stamp"] and priority == expected["priority"]
                and cfg == expected["config_sha256"], "Configured provider changed")
        if priority < files[PROVIDER]["priority"]:
            continue
        with path.open("rb") as stream:
            h = stream.read(96)
            fields = struct.unpack("<24I", h)
            require(fields[11] <= 128 << 20, "Oversized index")
            stream.seek(fields[16] or fields[10])
            index = stream.read(fields[11])
            require(sha(h + index) == expected["header_index_sha256"], "Index changed")
            if name != PROVIDER and low in index:
                require(RIG not in dbpf.PackageIndex(stream).entries, "Ambiguous or superseded rig")
    return meta, inv, rows


def assert_winner(inv, key):
    require(key not in inv["equal_priority"] and key not in inv["tombstones"],
            "Unresolved or deleted resource")
    candidates = inv["overrides"].get(key)
    if candidates:
        highest = max(row[0] for row in candidates)
        require([row[1:] for row in candidates if row[0] == highest] == [[PROVIDER, False]],
                "Fixture is not the unique winning provider")


def validate_link(part, key, name, body):
    require(part["name"] == name and part["species"] == 1 and part["age_gender_bits"] == 8312
            and part["body_type"] == body and
            sum(lod["mesh_keys"].count(key) for lod in part["lods"] if lod["level"] == 0) == 1,
            "Expected unique adult female human LOD0 association")


def geometry(raw, bones):
    from hairphysics import geom
    decoded = geom.extract(raw)
    _, slots = channel_map(raw)
    weighted = set(slots.values())
    require(HEAD_HASH in weighted and weighted <= bones.keys(), "Incompatible bind palette")
    points = decoded["positions"]
    # Reject scale/origin mismatch before the Rust nearest-surface test. These
    # extents are for fixture qualification only, never an attachment model.
    top = max(p[1] for p in points)
    require(1.85 < top < 1.95, "Hat variant or incompatible authored bind space")
    return dict(vertices=len(points), triangles=len(decoded["faces"]), active_joints=len(weighted),
                vertical_span=round(top - min(p[1] for p in points), 6))


def samples(root, catalog=CATALOG):
    sys.path.insert(0, str(PROJECT / "src"))
    from hairphysics import casp, dbpf, rig
    meta, inv, rows = provider(root, catalog)
    inv["overrides"] = dict(inv["overrides"])
    package = root / PROVIDER
    frames, records = [], []
    with package.open("rb") as stream:
        index = dbpf.PackageIndex(stream)

        def add(tag, key):
            assert_winner(inv, key)
            data = index.read_resource(key)
            frames.append(frame(tag, key, data))
            records.append(dict(tag=tag.decode().strip(), tgi=key, sha256=sha(data)))
            return data

        rig_data = rig.inspect(add(b"RIG ", RIG))
        bones = {int(b["hash"], 16): b["name"] for b in rig_data["bones"]}
        require(bones.get(HEAD_HASH) == "b__Head__" and len(bones) == 165, "Unexpected auRig hierarchy")
        records[-1]["bones"] = len(bones)
        head = casp.inspect(add(b"HEAD", HEAD))
        validate_link(head, SCAL, "yfHead", 3)
        records[-1]["name"] = "yfHead"
        scalp = geometry(add(b"SCAL", SCAL), bones)
        require(scalp["vertices"] == 1533, "Head GEOM changed")
        records[-1].update(scalp)
        for role, label, part_id, mesh in FIXTURES:
            key = "015A1849:" + mesh
            part = casp.inspect(add(b"CASP", dbpf.tgi(0x034AEECB, 0, int(part_id, 16))))
            validate_link(part, key, label, 2)
            records[-1]["name"] = label
            data = add(b"GEOM", key)
            info = geom_info(data)
            row = rows[tuple(int(v, 16) for v in key.split(":"))]
            require((row[0].hex(), row[1].hex(), row[2].hex(), row[7], row[8]) ==
                    (info["dx16_sha256"], sha(data), pattern(data)[0], info["index_count"], info["vertices"])
                    and row[9] & 1, "Verified catalog and original mesh disagree")
            records[-1].update(name=label, review_role=role, **geometry(data, bones))
    require(all(list(stamp(root / n)) == e["stamp"] for n, e in inv["files"].items()),
            "Source changed during fixture read")
    report = dict(schema=1, game_sha256=meta["game_sha256"], catalog_sha256=meta["sha256"],
                  stream_sha256=sha(b"".join(frames)), source_sha256=source_pin(Path(__file__)).hex(),
                  records=records, static_neutral_bind_only=True, live_verified=False,
                  raw_mesh_retained=False, probe_executed=False)
    return frames, report


def evaluate(records):
    results = []
    for row in records:
        if row["tag"] != "GEOM":
            continue
        reply = row["probe"]
        positive = row["review_role"] == "pony"
        if reply.get("ok") is not True:
            results.append(dict(name=row["name"], expected_ponytail=positive, detected=None,
                                tie_matches=False, error=reply.get("error", "probe_rejected")))
            continue
        require(reply.get("live_verified") is False and type(reply.get("tie")) is bool and
                reply.get("vertices") == row["vertices"] and reply.get("triangles") == row["triangles"],
                "Probe geometry or evidence boundary differs")
        for k in ("chain_checks", "anchors", "mobile", "guides", "chain_failures", "native_fallback", "compatible_rigs"):
            require(type(reply[k]) is int and reply[k] >= 0, "Malformed probe count")
        require(all(k in reply for k in ("tail_length", "peak_displacement", "root_error", "residual")),
                "Missing motion metrics")
        case = dict(name=row["name"], expected_ponytail=positive, detected=reply["tie"],
                    tie_matches=reply["tie"] == positive)
        if positive:
            case["moving_tail_observed"] = bool(reply["tie"] and reply["tail_length"] >= .1 and reply["native_fallback"] == 0 and
                reply["anchors"] and reply["mobile"] and reply["guides"] and
                240 <= reply.get("tail_checks", 0) <= reply["chain_checks"] and reply.get("tail_peak_displacement", 0) > 0 and
                reply["chain_checks"] == 240 * reply["guides"] and
                reply["root_error"] == 0 and reply["chain_failures"] == 0)
        results.append(case)
    return results


def run_probe(probe, frames, report):
    check_path(probe)
    pin = source_pin(probe).hex()
    result = subprocess.run([str(probe), "--style-fixture-stdin"], input=b"".join(frames),
                            capture_output=True, timeout=90)
    require(source_pin(probe).hex() == pin, "Probe changed during run")
    require(result.returncode == 0, "Probe exited %d: %s" %
            (result.returncode, result.stderr.decode("utf-8", "replace")[:500]))
    lines = result.stdout.splitlines()
    require(len(lines) == len(frames), "Expected one response per frame")
    for row, line in zip(report["records"], lines):
        row["probe"] = metrics(json.loads(line))
    report.update(probe_executed=True, probe_sha256=pin, cases=evaluate(report["records"]))


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--game", type=Path, required=True)
    p.add_argument("--catalog", type=Path, default=CATALOG)
    choice = p.add_mutually_exclusive_group(required=True)
    choice.add_argument("--probe", type=Path)
    choice.add_argument("--verify-assets", action="store_true")
    p.add_argument("--out", type=Path)
    args = p.parse_args()
    if args.out:
        out = args.out.absolute()
        check_path(out.parent)
        require(out.resolve().is_relative_to(PROJECT / "evidence") and out.suffix == ".json"
                and not out.exists(), "New private evidence JSON required")
    frames, report = samples(args.game.absolute(), args.catalog.absolute())
    if args.probe:
        run_probe(args.probe.absolute(), frames, report)
    if args.out:
        write_json(out, report)
    print(json.dumps(report, indent=2, allow_nan=False))


if __name__ == "__main__":
    main()
