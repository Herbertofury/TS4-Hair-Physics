"""Build a private, read-only static EA hair topology catalog from configured client packages.

Run with python -B tools/build_ea_catalog.py --game <installation> --log <direct trace>
--out <new private evidence directory> --legacy <project root>. Never infers live
actor or outfit ownership from a size, digest, name, or shader.
"""
import argparse
from collections import Counter, defaultdict
import csv
import fnmatch
import hashlib
import json
from pathlib import Path
import re
import stat
import struct
import sys

from probe_real_geom_profiles import mesh_segments

CASP = 0x034AEECB
GEOM = 0x015A1849
RESOURCE_LIMIT = 128 << 20
PACK = re.compile(r"(?:EP|GP|SP|FP)[0-9]+", re.I)
CLIENT = re.compile(r"Client(?:Delta|Full)Build[0-9]+\.package", re.I)


def sha(data):
    return hashlib.sha256(data).hexdigest()


def stamp(path):
    s = path.lstat()
    if getattr(s, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT or path.is_symlink():
        raise ValueError("Linked path: " + str(path))
    return s.st_dev, s.st_ino, s.st_size, s.st_mtime_ns


def check_path(path):
    for part in reversed([path, *path.parents]):
        stamp(part)


def configured(root):
    """Only declared ClientFullBuild and ClientDeltaBuild packages. No recursive discovery."""
    check_path(root)
    dirs = [root / "Data" / "Client"]
    for parent in (root, root / "Delta"):
        if not parent.exists():
            continue
        check_path(parent)
        dirs.extend(sorted(x for x in parent.iterdir() if PACK.fullmatch(x.name)))
    for folder in dirs:
        check_path(folder)
        cfg = folder / ("Resource.cfg" if folder == dirs[0] else "ResourceClient.cfg")
        stamp(cfg)
        raw = cfg.read_bytes()
        priority = None
        patterns = []
        for line in raw.decode("utf-8-sig").splitlines():
            parts = line.strip().split()
            if len(parts) < 2:
                continue
            if parts[0].lower() == "priority":
                priority = int(parts[1])
            if parts[0].lower() == "packedfile" and re.match("client", parts[1], re.I):
                patterns.append((parts[1].lower(), priority))
        for path in sorted(folder.iterdir()):
            if not CLIENT.fullmatch(path.name):
                continue
            stamp(path)
            matching = {p for pattern, p in patterns if fnmatch.fnmatchcase(path.name.lower(), pattern)}
            if len(matching) != 1 or None in matching:
                raise ValueError("Ambiguous or missing configured priority: " + str(path))
            yield path, matching.pop(), sha(raw)


def selected_index(stream, dbpf):
    """Stream fixed-width DBPF index rows without allocating unrelated resources.
    Delegate other valid layouts to the established package reader.
    """
    header = stream.read(96)
    h = struct.unpack("<24I", header)
    count, offset, size = h[9], h[16] or h[10], h[11]
    file_size = stream.seek(0, 2)
    if header[:4] != b"DBPF" or h[1] != 2 or h[2] not in (0, 1):
        raise ValueError("Unsupported DBPF header")
    if not count and size in (0, 4):
        return {}, sha(header), len(header)
    if not 4 <= size <= RESOURCE_LIMIT or offset < 96 or offset + size > file_size:
        raise ValueError("Invalid DBPF index bounds")
    stream.seek(offset)
    index = stream.read(size)
    flags = struct.unpack_from("<I", index)[0]
    n = flags.bit_count()
    digest = hashlib.sha256(header)
    digest.update(index)
    if flags & ~7 or size != 4 + n * 4 + count * (32 - n * 4):
        full = dbpf.PackageIndex(stream)
        rows = {k: v for k, v in full.entries.items() if k[:8] in ("034AEECB", "015A1849")}
        return rows, digest.hexdigest(), 96 + size + full.bytes_read
    shared = iter(struct.unpack_from(f"<{n}I", index, 4))
    defaults = [next(shared) if flags & (1 << i) else None for i in range(3)]
    rows = {}
    for row in struct.iter_unpack(f"<{8-n}I", memoryview(index)[4+4*n:]):
        kind = defaults[0] if flags & 1 else row[0]
        if kind not in (CASP, GEOM):
            continue
        fields = iter(row)
        t, group, hi = [next(fields) if x is None else x for x in defaults]
        lo, start, packed, mem, code = fields
        if not packed & 0x80000000:
            raise ValueError("Unexpected variable-width DBPF row")
        stored = packed & 0x7fffffff
        compression = code & 0xffff
        key = dbpf.tgi(t, group, (hi << 32) | lo)
        if key in rows:
            raise ValueError("Duplicate DBPF key: " + key)
        if compression != 0xffe0 and (
                start < 96 or start + stored > file_size
                or (start < offset + size and start + stored > offset)):
            raise ValueError("Invalid payload bounds: " + key)
        rows[key] = dbpf.ResourceEntry(key, start, stored, mem, compression)
    return rows, digest.hexdigest(), 96 + size


def read_payload(stream, entry, dbpf):
    # Reuse the existing bounded zlib/RefPack decoder with a single validated row.
    reader = dbpf.PackageIndex.__new__(dbpf.PackageIndex)
    reader.stream = stream
    reader.resource_budget = RESOURCE_LIMIT
    reader.entries = {entry.key: entry}
    reader.bytes_read = 0
    return reader.read_resource(entry.key)


def write_json(path, value):
    with path.open("x", encoding="utf-8") as stream:
        json.dump(value, stream, separators=(",", ":"), sort_keys=True)


def observed(log):
    seen = Counter()
    if log:
        stamp(log)
        with log.open("r", encoding="utf-8") as stream:
            for line in stream:
                if not line.startswith("THP_DRAW "):
                    continue
                values = dict(item.split("=", 1) for item in line.split()[1:])
                match = re.fullmatch(r"\d+:36\+0/(\d+):\d+", values["vb"])
                if match and int(match[1]) and int(match[1]) % 36 == 0:
                    seen[int(values["count"]), int(match[1]) // 36] += 1
    return seen


def geom_info(raw):
    offset = 0 if raw.startswith(b"GEOM") else 44
    if offset and (raw[44:48] != b"GEOM" or struct.unpack_from("<II", raw, 36) != (44, len(raw)-44)):
        raise ValueError("Unverified wrapper")
    seg = mesh_segments(raw, offset)
    width, count = seg["index_width"], seg["index_count"]
    if count % 3 or count == 0 or width not in (2, 4) or not seg["vertex_stride"]:
        raise ValueError("Unsupported face layout")
    start = seg["index_offset"]
    indices = raw[start:start + seg["index_extent"]]
    if len(indices) != count * width or seg["vertex_extent"] % seg["vertex_stride"]:
        raise ValueError("Truncated geometry")
    vertices = seg["vertex_extent"] // seg["vertex_stride"]
    if width == 4:
        values = struct.unpack(f"<{count}I", indices)
        if max(values) > 65535:
            raise ValueError("Requires 32-bit indices")
        indices = struct.pack(f"<{count}H", *values)
    return dict(index_count=count, index_width=width, vertices=vertices,
                index_sha256=seg["index_sha256"], dx16_sha256=sha(indices),
                vertex_stride=seg["vertex_stride"], vertex_sha256=seg["vertex_sha256"],
                raw_sha256=sha(raw), version=struct.unpack_from("<I", raw, offset+4)[0])



def verify_targets(root, out, dbpf, casp):
    """Replay target packages with the independent full parser, no guessed load order."""
    from hairphysics import geom
    read = lambda filename: json.loads((out / filename).read_text(encoding="utf-8"))
    summary = read("summary.json")
    inventory = read("inventory.json")
    links = read("links.json")
    unresolved = read("unresolved.json")
    targets = summary["targets"]
    blocked = read("ea-index-negative-r1.json")["unrelated_matches"]
    package_tasks = defaultdict(set)
    for target in targets:
        package_tasks[target["package"]].add(target["tgi"])
        for casp_key, _, _, _, name in links[target["tgi"]]:
            package_tasks[name].add(casp_key)
    current = {p.relative_to(root).as_posix(): (p, priority, cfg) for p, priority, cfg in configured(root)}
    if current.keys() != inventory["files"].keys():
        raise ValueError("Package set changed since inventory")
    for name, (path, priority, cfg) in current.items():
        before = inventory["files"][name]
        if (list(stamp(path)) != before["stamp"] or priority != before["priority"]
                or cfg != before["config_sha256"]):
            raise ValueError("Package identity or priority changed: " + name)
    verified, parts = {}, {}
    for name, keys in package_tasks.items():
        path = current[name][0]
        with path.open("rb") as stream:
            selected, index_hash, _ = selected_index(stream, dbpf)
            full = dbpf.PackageIndex(stream)
            want = {k: v for k, v in full.entries.items() if k.startswith(("034AEECB:", "015A1849:"))}
            if index_hash != inventory["files"][name]["header_index_sha256"] or selected != want:
                raise ValueError("Full index disagreement: " + name)
            for key in sorted(keys):
                raw = full.read_resource(key)
                if key.startswith("034AEECB:"):
                    parts[(name, key)] = casp.inspect(raw)
                else:
                    decoded = geom.extract(raw)
                    faces = decoded["faces"]
                    packed = b"".join(struct.pack("<3H", *triangle) for triangle in faces)
                    verified[(name, key)] = (len(decoded["positions"]), 3*len(faces), sha(packed), sha(raw))
        if list(stamp(path)) != inventory["files"][name]["stamp"]:
            raise ValueError("Package changed during verification: " + name)
    for target in targets:
        key = target["tgi"]
        if verified[target["package"],key] != tuple(target[k] for k in
                ("vertices", "index_count", "dx16_sha256", "raw_sha256")):
            raise ValueError("GEOM parity failure: " + key)
        for cid, level, label, age_gender, name in links[key]:
            part = parts[name,cid]
            if (part["body_type"] != 2 or label != part["name"] or age_gender != part["age_gender_bits"]
                    or not any(l["level"] == level and key in l["mesh_keys"] for l in part["lods"])):
                raise ValueError("CASP parity failure: " + cid)
    with (out/"ea-hair-index-r1.csv").open(encoding="utf-8", newline="") as stream:
        rows = list(csv.DictReader(stream))
    counts = Counter(row["dx16_sha256"] for row in rows)
    if len(rows) != summary["static_hair_geoms"]:
        raise ValueError("Hair count mismatch")
    requested = {(n,v) for n,v,_ in summary["observed_sizes"]}
    exact = {(r["index_count"],r["vertices"]) for r in targets} & requested
    names = []
    for r in rows:
        k = r["tgi"]
        digest = r["dx16_sha256"]
        if int(r["dx16_multiplicity"]) != counts[digest]:
            raise ValueError("Topology collision count mismatch: " + k)
        if r["hair_only"] != "1" and digest not in blocked:
            raise ValueError("Missing negative control: " + k)
        label = links[k][0][2]
        pair = int(r["index_count"]), int(r["vertices"])
        # Labels are fixture navigation aids only. They never certify material or motion.
        if (pair in exact or (links[k][0][1] == 0 and
                re.search(r"braid|loose|wavylong|ponytail", label, re.I))):
            names.append(dict(tgi=k, name=label, age_gender=links[k][0][3], lod=links[k][0][1],
                              index_count=pair[0], vertices=pair[1], dx16_sha256=digest,
                              blocked=int(counts[digest] > 1 or digest in blocked),
                              observed_extent=int(pair in requested)))
    if names:
        with (out/"style-candidates.csv").open("x", encoding="utf-8", newline="") as stream:
            writer = csv.DictWriter(stream,fieldnames=list(names[0]))
            writer.writeheader()
            writer.writerows(names)
    status = dict(verified_packages=len(package_tasks), verified_geoms=len(verified),
                  verified_casps=len(parts), static_candidates=len(names),
                  matched_extents=sorted(exact), unmatched_extents=sorted(requested-exact),
                  negative_digests=len(blocked), conflicting_hair_digests=sum(v>1 for v in counts.values()),
                  missing_link_examples={k:links[k][0] for k in unresolved["missing"]},
                  source_sha256=sha(Path(__file__).read_bytes()),
                  static_only=True, live_ownership=False)
    write_json(out/"verification.json", status)
    print(status)


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--game", type=Path, required=True)
    ap.add_argument("--legacy", type=Path, required=True)
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--log", type=Path)
    ap.add_argument("--verify-only", action="store_true",
                    help="Verify an existing inventory and create new private style and parity receipts")
    ap.add_argument("--max-payload-mib", type=int, default=5120)
    args = ap.parse_args()
    sys.path.insert(0, str(args.legacy / "src"))
    from hairphysics import dbpf, casp
    root = args.game.absolute()
    out = args.out.resolve(strict=False)
    check_path(out.parent)
    if out.is_relative_to(root) or not out.is_relative_to(args.legacy.resolve() / "evidence"):
        raise ValueError("Output must be in private project evidence")
    if args.verify_only:
        check_path(out)
        return verify_targets(root, out, dbpf, casp)
    out.mkdir()
    observed_sizes = observed(args.log)
    focus = set(observed_sizes) | {(16302,4359), (16302,4365)}
    files, selected, overrides, failures = {}, defaultdict(list), [], []
    for path, priority, config_sha in configured(root):
        rel = path.relative_to(root).as_posix()
        before = stamp(path)
        with path.open("rb") as stream:
            entries, index_sha, index_bytes = selected_index(stream, dbpf)
        if stamp(path) != before:
            raise ValueError("Source changed during indexing")
        files[rel] = dict(priority=priority, config_sha256=config_sha, stamp=before,
                          header_index_sha256=index_sha, index_bytes=index_bytes,
                          selected_rows=len(entries))
        for key, entry in entries.items():
            selected[key].append((priority, rel, entry))
    by_package = defaultdict(list)
    ties, deletions = set(), set()
    for key, rows in selected.items():
        top = max(row[0] for row in rows)
        finalists = [row for row in rows if row[0] == top]
        if len(rows) > 1:
            overrides.append((key, [(p, name, e.deleted) for p, name, e in rows]))
        if len(finalists) > 1:
            ties.add(key)
        for _, name, entry in finalists:
            if entry.deleted:
                deletions.add(key)
            else:
                by_package[name].append(entry)
    payload_bytes = sum(e.stored_size for group in by_package.values() for e in group)
    write_json(out/"inventory.json", dict(files=files, payload_bytes=payload_bytes, overrides=overrides,
               equal_priority=sorted(ties), tombstones=sorted(deletions)))
    print("inventory",len(files),len(selected),len(overrides),len(ties),len(deletions),payload_bytes,flush=True)
    if payload_bytes > args.max_payload_mib * (1 << 20):
        raise ValueError("Bounded I/O budget exceeded")
    del selected, overrides
    links, negative_keys = defaultdict(list), set()
    geoms, digests, target_rows = [], defaultdict(list), []
    casps = Counter()
    def resources(predicate):
        for rel, group in by_package.items():
            wanted = sorted((e for e in group if predicate(e)), key=lambda e:e.offset)
            if not wanted:
                continue
            path = root / rel
            if stamp(path) != files[rel]["stamp"]:
                raise ValueError("Source changed")
            with path.open("rb") as stream:
                for entry in wanted:
                    try:
                        raw = read_payload(stream, entry, dbpf)
                    except (ValueError, KeyError) as err:
                        failures.append((rel, entry.key, str(err)))
                        continue
                    yield rel, entry, raw
    for rel, entry, raw in resources(lambda e:e.key.startswith("034AEECB:")):
        try:
            part = casp.inspect(raw)
        except (ValueError, struct.error) as err:
            failures.append((rel,entry.key,str(err)))
            continue
        casps[part["body_type"]] += 1
        for lod in part["lods"]:
            for mesh in lod["mesh_keys"]:
                if part["body_type"] != 2 or entry.key in ties:
                    negative_keys.add(mesh)
                if part["body_type"] == 2:
                    links[mesh].append((entry.key,lod["level"],part["name"],part["age_gender_bits"],rel))
    print("CASPs",sum(casps.values()),"hair",casps[2],"linked",len(links),"errors",len(failures),flush=True)
    def rank(e):
        if not e.key.startswith("015A1849:"):
            return -1
        if e.key not in links:
            return 2
        return 0 if 280000 <= e.memory_size <= 420000 else 1
    for phase in (0,1,2):
        for rel, entry, raw in resources(lambda e:rank(e)==phase):
            key = entry.key
            try:
                info = geom_info(raw)
            except (ValueError, struct.error, IndexError) as err:
                failures.append((rel,key,str(err)))
                continue
            hair_only = key in links and key not in ties and key not in negative_keys
            digest = info["dx16_sha256"]
            digests[digest].append((key,rel,hair_only))
            if key not in links:
                continue
            row = dict(tgi=key, package=rel, hair_only=int(hair_only), **info)
            geoms.append(row)
            if (info["index_count"],info["vertices"]) in focus or info["index_count"]==16302:
                target_rows.append(row)
                print("static_candidate",key,rel,info["index_count"],info["vertices"],digest,
                      links[key][0][:4],flush=True)
        print("phase",phase,"hair GEOMs",len(geoms),"observed extents",len(target_rows),
              "issues",len(failures),flush=True)
    for rel, desc in files.items():
        if stamp(root / rel) != desc["stamp"]:
            raise ValueError("Source changed: " + rel)
    missing = set(links)-{row["tgi"] for row in geoms}
    blocked = {}
    for row in geoms:
        digest = row["dx16_sha256"]
        matches = digests[digest]
        row["dx16_multiplicity"] = sum(k in links for k, _, _ in matches)
        ambiguous = [item for item in matches if not item[2]]
        if ambiguous:
            blocked[digest] = ambiguous
    if not geoms:
        raise ValueError("No hair mesh records")
    with (out/"ea-hair-index-r1.csv").open("x", encoding="utf-8", newline="") as stream:
        writer = csv.DictWriter(stream, fieldnames=list(geoms[0]))
        writer.writeheader()
        writer.writerows(geoms)
    write_json(out/"ea-index-negative-r1.json",dict(unrelated_matches=blocked))
    write_json(out/"links.json", links)
    write_json(out/"unresolved.json",dict(missing=sorted(missing),failures=failures))
    report = dict(packages=len(files), casps=sum(casps.values()), hair_casps=casps[2],
                  static_hair_geoms=len(geoms), geoms_examined=sum(map(len,digests.values())),
                  ambiguous_keys=len(ties), missing=len(missing), failures=len(failures),
                  unique_unblocked=sum(r["dx16_multiplicity"]==1 and r["dx16_sha256"] not in blocked for r in geoms),
                  payload_bytes=payload_bytes,index_bytes=sum(f["index_bytes"] for f in files.values()),
                  live_identity=False, installed_entitlements_verified=False,
                  source_metadata_unchanged=True, observed_sizes=[[n,v,c] for (n,v),c in observed_sizes.items()])
    print(report,flush=True)
    report["targets"] = [dict(**r, first_link=links[r["tgi"]][0], link_count=len(links[r["tgi"]]),
                              blocked=r["dx16_sha256"] in blocked or r["dx16_multiplicity"]!=1) for r in target_rows]
    write_json(out/"summary.json",report)
    verify_targets(root, out, dbpf, casp)


if __name__=="__main__":
    main()
