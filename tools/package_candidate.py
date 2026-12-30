"""Package only project-owned source and exact approved binary artifacts.
Not a game-runtime release gate. Never include user profiles, CC, host DLLs or telemetry."""
import argparse
import hashlib
import json
import subprocess
import pathlib
import stat
import zipfile

ALLOWED = {"README.md", "AGENTS.md", "CMakeLists.txt", ".gitignore", ".github",
           "docs", "include", "native", "rust", "src", "tests", "tools"}
SKIP = {".git", "target", "out", "build", "__pycache__", ".pytest_cache", ".local"}
EXTENSIONS = {".rs", ".toml", ".lock", ".cpp", ".c", ".hpp", ".h", ".md", ".py",
              ".ps1", ".json", ".yml", ".yaml", ".txt", ".gitignore", ".cmake", ".inc", ".hlsl"}

def digest(data):
    return hashlib.sha256(data).hexdigest()

def regular(path):
    if path.is_symlink() or not path.is_file():
        raise ValueError("Only regular files are allowed")
    return path.read_bytes()

def info(name):
    row = zipfile.ZipInfo(name, (1980, 1, 1, 0, 0, 0))
    row.create_system = 3
    row.external_attr = (stat.S_IFREG | 0o644) << 16
    row.compress_type = zipfile.ZIP_DEFLATED
    return row

def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--repo", type=pathlib.Path, required=True)
    ap.add_argument("--out", type=pathlib.Path, required=True)
    ap.add_argument("--artifact", nargs=3, action="append", metavar=("PATH", "SHA256", "NAME"), default=[])
    ap.add_argument("--revision", required=True)
    args = ap.parse_args()
    root = args.repo.resolve(strict=True)
    if args.out.exists() or args.out.resolve() == root or root in args.out.resolve().parents:
        raise ValueError("Use a new output outside source checkout")
    rows = {}
    # Pin source list and bytes even during concurrent edits.
    def git(*args):
        return subprocess.check_output(["git", "-C", str(root), *args])

    revision = git("rev-parse", "--verify", "--end-of-options",
                   args.revision + "^{commit}").decode().strip()
    for entry in git("ls-tree", "-rz", revision).split(b"\0"):
        if not entry:
            continue
        meta, raw_name = entry.split(b"\t", 1)
        mode, kind, oid = meta.decode().split()
        rel = pathlib.PurePosixPath(raw_name.decode())
        if (mode not in {"100644", "100755"} or kind != "blob" or
                rel.parts[0] not in ALLOWED or SKIP.intersection(rel.parts) or
                rel.suffix.lower() not in EXTENSIONS and rel.name != ".gitignore"):
            raise ValueError(f"Review unapproved source entry {rel}")
        rows["source/" + rel.as_posix()] = git("cat-file", "blob", oid)
    for raw, sha, name in args.artifact:
        if (pathlib.PurePosixPath(name).name != name or pathlib.PureWindowsPath(name).name != name
                or pathlib.Path(name).suffix.lower() not in {".dll", ".addon64", ".exe"}):
            raise ValueError("Invalid packaged binary basename")
        data = regular(pathlib.Path(raw))
        if digest(data) != sha.lower() or not data.startswith(b"MZ"):
            raise ValueError("Exact approved PE binary identity mismatch")
        key = "candidate/" + name
        if key in rows:
            raise ValueError("Duplicate binary archive name")
        rows[key] = data
    manifest = {"state": "PORTABLE_SOURCE_BINARY_CANDIDATE_NOT_GAMEPLAY_RELEASE",
        "revision": revision, "actual_in_game_hair_deformation_proven": False,
        "includes_user_content": False, "includes_third_party_host_binary": False,
        "runtime_artifact_roles": {"ts4_hair_physics.dll": "portable core candidate; not activated in game",
          "ts4hp_reshade_observer_r1.addon64": "observer-only native actual API/DX11/draw/present proof; no hair identity or deformation",
          "ts4hp_reshade_identity_candidate_r2.addon64": "experimental source-identity candidate only",
          "ts4hp_draw_probe.addon64": "R3 diagnostic only",
          "ts4hp_pose_probe.addon64": "R4 deferred diagnostic only"},
        "do_not_install_both_observers_or_automatically_activate": True,
        "members": [{"name": k, "bytes": len(v), "sha256": digest(v)} for k, v in sorted(rows.items())]}
    rows["manifest.json"] = (json.dumps(manifest, sort_keys=True, indent=2) + "\n").encode()
    with zipfile.ZipFile(args.out, "x", compression=zipfile.ZIP_DEFLATED, compresslevel=9) as archive:
        for name, data in sorted(rows.items()):
            archive.writestr(info(name), data, compresslevel=9)
    with zipfile.ZipFile(args.out) as archive:
        if sorted(archive.namelist()) != sorted(rows) or archive.testzip() is not None:
            raise ValueError("Archive membership/CRC mismatch")
        if any(archive.read(name) != data for name, data in rows.items()):
            raise ValueError("Archive byte readback mismatch")
    print(json.dumps({"state": manifest["state"], "sha256": digest(args.out.read_bytes()),
                      "bytes": args.out.stat().st_size, "files": len(rows)}))

if __name__ == "__main__":
    main()
