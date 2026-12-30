"""Read-only full-library census and SHA-256 verification for isolated QA.

No linking, mounting, profile switching, launching, copying or ACL changes.
Only an exclusive private evidence file may be created. Direct Daily links
are never authorized by this tool. A physical snapshot must be independently
verified before activation. Snapshot equality is not deployment evidence.
"""
import argparse
from collections import Counter
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import stat

import qa_isolated_profile as qa


PROJECT = Path(__file__).resolve().parents[2]
SCHEMA = "hair-daily-inventory/1"


def ordinary(path):
    info = path.lstat()
    qa.need(not getattr(info, "st_file_attributes", 0) & 0x400
            and not stat.S_ISLNK(info.st_mode), "Redirected path refused")
    qa.need(stat.S_ISDIR(info.st_mode) or (
        stat.S_ISREG(info.st_mode) and info.st_nlink == 1 and info.st_ino),
        "Special file, unidentified file or shared hardlink refused")
    return info


def checked(path):
    path = Path(path)
    qa.need(path.is_absolute() and ".." not in path.parts, "Absolute path required")
    for parent in reversed(path.parents):
        qa.need(stat.S_ISDIR(ordinary(parent).st_mode), "Expected ordinary ancestor")
    ordinary(path)
    return path


def identity(info):
    return [info.st_dev, info.st_ino, info.st_size, info.st_mtime_ns]


def inventory(root):
    """Identity from lstat, not Windows scandir's incomplete file IDs."""
    root = checked(root)
    dirs, files, names = {}, {}, set()
    pending = [root]
    while pending:
        directory = pending.pop()
        before = ordinary(directory)
        qa.need(stat.S_ISDIR(before.st_mode), "Directory changed type")
        dirs[directory.relative_to(root).as_posix()] = identity(before)
        with os.scandir(directory) as listing:
            for entry in listing:
                path = Path(entry.path)
                name = path.relative_to(root).as_posix()
                qa.need(name.casefold() not in names and not entry.name.endswith((" ", "."))
                        and ":" not in entry.name, "Ambiguous Windows entry")
                names.add(name.casefold())
                info = ordinary(path)
                if stat.S_ISDIR(info.st_mode):
                    pending.append(path)
                else:
                    files[name] = identity(info)
        qa.need(identity(ordinary(directory)) == identity(before), "Directory changed")
    qa.need("Resource.cfg" in files, "Root Resource.cfg missing")
    return {"directories": dirs, "files": files}


def digest(tree):
    return hashlib.sha256(json.dumps(tree, sort_keys=True, separators=(",", ":"))
                          .encode("utf-8")).hexdigest()


def hash_tree(root, tree):
    hashes = {}
    for name, expected in sorted(tree["files"].items()):
        path = checked(root / name)
        with qa.held_source(path) as stream:
            opened = os.fstat(stream.fileno())
            qa.need(identity(opened) == expected and opened.st_nlink == 1,
                    "Opened identity differs from census")
            sha, size = qa.digest_stream(stream)
            qa.need(size == expected[2] and identity(ordinary(path)) == expected,
                    "File changed while hashing")
        hashes[name] = sha
    qa.need(inventory(root) == tree, "Library changed while hashing")
    return hashes


def independent(source, snapshot):
    qa.need(source != snapshot and source not in snapshot.parents
            and snapshot not in source.parents, "Overlapping roots refused")


def validate_copy(original, replica):
    qa.need(original["directories"].keys() == replica["directories"].keys()
            and original["files"].keys() == replica["files"].keys(),
            "Snapshot membership differs")
    ids = {tuple(v[:2]) for group in original.values() for v in group.values()}
    qa.need(not any(tuple(v[:2]) in ids for group in replica.values() for v in group.values()),
            "Snapshot shares original filesystem identities")
    qa.need(all(original["files"][n][2] == row[2] for n, row in replica["files"].items()),
            "Snapshot sizes differ")


def evidence_path(name):
    qa.need(re.fullmatch(r"daily-[A-Za-z0-9-]+[.]json", name), "Invalid evidence name")
    return checked(PROJECT / "evidence") / name


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("operation", choices=("census", "seal", "verify", "verify-copy"))
    p.add_argument("--stage", type=Path, required=True,
                   help="Absolute path to the existing private selected-CC stage receipt")
    p.add_argument("--output", required=True, help="New daily-NAME.json in private evidence")
    p.add_argument("--baseline", help="Previously sealed daily-NAME.json")
    p.add_argument("--baseline-sha256", help="Exact SHA-256 printed by seal")
    p.add_argument("--copy", type=Path, help="Existing independent snapshot Mods directory")
    a = p.parse_args()
    receipt = checked(a.stage)
    qa.need(checked(PROJECT / "evidence") in receipt.parents, "External stage receipt refused")
    old = json.loads(receipt.read_bytes())
    qa.need(old["state"] == "COPIED_EXACT_SELECTED_CC_NO_GAME", "Invalid stage provenance")
    output = evidence_path(a.output)
    qa.need(not os.path.lexists(output), "Evidence already exists")
    profile, daily, _, _, _, marker = qa.context(
        old["profile"], old["protected"], "TS4HairPhysics-QA-Census", output)
    qa.need(marker == old["marker"] and old["fixtures"], "Disposable profile differs")
    root = checked(daily / "Mods")
    for row in old["fixtures"]:
        qa.need(root in Path(row["path"]).parents, "Prior fixture outside source")
        qa.exact(row)
    qa.need(bool(a.copy) == (a.operation == "verify-copy"), "Snapshot argument mismatch")
    if a.operation.startswith("verify"):
        qa.need(a.baseline and a.baseline_sha256, "Sealed manifest and SHA-256 required")
        raw = checked(evidence_path(a.baseline)).read_bytes()
        qa.need(hashlib.sha256(raw).hexdigest() == a.baseline_sha256.lower(),
                "Baseline digest mismatch")
        previous = json.loads(raw)
        qa.need(previous["schema"] == SCHEMA and previous["operation"] == "seal"
                and previous["source"] == str(root) and previous["marker"] == marker,
                "Baseline provenance differs")
    tree = inventory(root)
    if a.operation.startswith("verify"):
        qa.need(previous["tree"] == tree, "Source metadata differs from baseline")
    files = tree["files"]
    total = sum(row[2] for row in files.values())
    free = shutil.disk_usage(PROJECT).free
    result = dict(schema=SCHEMA, operation=a.operation, source=str(root), marker=marker,
                  file_count=len(files), directory_count=len(tree["directories"]),
                  extensions=dict(Counter(Path(n).suffix.lower() for n in files)),
                  logical_bytes=total, project_free_bytes=free,
                  logical_bytes_fit=total <= free, metadata_sha256=digest(tree),
                  source_bytes_verified=False, snapshot_bytes_verified=False,
                  daily_links_allowed=False, deployment_verified=False)
    if a.operation == "seal":
        result.update(tree=tree, hashes=hash_tree(root, tree))
    elif a.operation == "verify":
        qa.need(hash_tree(root, tree) == previous["hashes"], "Source content mismatch")
        result.update(source_bytes_verified=True, baseline_sha256=a.baseline_sha256)
    elif a.operation == "verify-copy":
        copy = checked(a.copy)
        independent(profile, copy)
        independent(daily, copy)
        replica = inventory(copy)
        validate_copy(tree, replica)
        qa.need(hash_tree(copy, replica) == previous["hashes"], "Snapshot content mismatch")
        qa.need(inventory(root) == tree, "Source changed during snapshot verification")
        result.update(snapshot_bytes_verified=True, baseline_sha256=a.baseline_sha256,
                      snapshot=str(copy), snapshot_metadata_sha256=digest(replica))
    qa.write_new(output, result)
    print(json.dumps({k: v for k, v in result.items() if k not in
                      ("marker", "source", "snapshot", "tree", "hashes")} |
                     {"receipt_sha256": qa.pin(output)["sha256"]}, indent=2))


if __name__ == "__main__":
    main()
