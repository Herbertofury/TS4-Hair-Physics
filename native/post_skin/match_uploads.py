"""Join a private R4 observation log to static EA/CC fixtures. No runtime claims."""
from collections import Counter, defaultdict
import csv
import hashlib
import io
import json
import pathlib
import re
import sys

BUFFER = re.compile(r"(\d+):(\d+):(\d+)\+(\d+)/(\d+):(\d+)")
HASH = re.compile("[0-9a-f]{64}")


def catalog(ea, negative, cc, associations):
    by_hash = defaultdict(list)
    blocked = set(negative["unrelated_matches"])
    for r in csv.DictReader(io.StringIO(ea)):
        digest = r["dx16_sha256"]
        if r["hair_only"] != "1" or int(r["dx16_multiplicity"]) != 1:
            blocked.add(digest)
        by_hash[digest].append(("EA", r["tgi"], int(r["index_count"]), 2, int(r["vertices"])))
    links = {(r["key"], r["sha256"]): r["hair"] for r in associations["geoms"]}
    for r in cc["rows"]:
        digest = r["index_sha256"]
        if not links.get((r["tgi"], r["raw_sha256"])):
            blocked.add(digest)
        by_hash[digest].append(("CC", r["tgi"], r["index_count"], r["index_width"], r["vertices"]))
    return by_hash, blocked


def match(row, by_hash, blocked):
    digest = row["index_sha"]
    if not HASH.fullmatch(digest):
        return "no_full_upload", None
    candidates = by_hash.get(digest, ())
    if digest in blocked or len(candidates) > 1:
        return "ambiguous_or_negative", None
    if not candidates:
        return "unlisted", None
    source, key, count, width, vertices = candidates[0]
    ib = tuple(map(int, BUFFER.fullmatch(row["ib"]).groups()))
    vb = tuple(map(int, BUFFER.fullmatch(row["vb"]).groups()))
    if tuple(int(row[k]) for k in ("count", "base", "first", "inst", "start")) != (count, 0, 0, 1, 0):
        return "partial_or_instanced", None
    if not all(ib[:2]) or ib[2:5] != (width, 0, width * count) or ib[5] not in (1, 2, 3):
        return "unverified_index_extent", None
    if not vb[0] or vb[2:5] != (36, 0, vertices * 36) or row["packed"] != "1":
        return "packed_extent_unverified", None
    return "static_upload_candidate", {"source": source, "tgi": key, "frame": int(row["f"]),
        "index_generation": ib[0], "vertex_generation": vb[0], "stage": int(row["vs"]),
        "deferred_recording": row["def"] == "1"}


def main(log, private, source):
    paths = [log, private/"ea-hair-index-r1.csv", private/"ea-index-negative-r1.json",
             source, private/"association-rust-r2.json"]
    raw = [p.read_bytes() for p in paths]
    index = catalog(raw[1].decode("utf-8-sig"), *(json.loads(v) for v in raw[2:]))
    counts = Counter()
    candidates = []
    for line in raw[0].decode("utf-8", "replace").splitlines():
        if " TS4HP_R4 f=" not in line:
            continue
        fields = dict(s.split("=", 1) for s in line.split(" TS4HP_R4 ", 1)[1].split() if "=" in s)
        reason, row = match(fields, *index)
        counts[reason] += 1
        if row:
            candidates.append(row)
    print(json.dumps({"runtime_qualified": False, "source_hashes": {
        p.name: hashlib.sha256(v).hexdigest() for p, v in zip(paths, raw)},
        "counts": counts, "candidates": candidates}, indent=2))


if __name__ == "__main__":
    if len(sys.argv) != 4:
        raise SystemExit("match_uploads.py OBSERVER_LOG PRIVATE_RECEIPTS_DIR real-geom-source-identity.json")
    main(*(pathlib.Path(arg) for arg in sys.argv[1:]))

