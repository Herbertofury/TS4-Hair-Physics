"""Feed the release Rust test with private decoded input resources through stdin."""
import argparse
from pathlib import Path
import struct
import subprocess
import sys

import qa_style_fixtures as ea
import qa_style_cc as cc


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("--game", required=True, type=Path)
    args = cli.parse_args()
    sys.path.insert(0, str(ea.PROJECT / "src"))
    frames, _ = ea.samples(args.game.absolute())
    with cc.decoder() as (exe, _):
        more, _ = cc.prepare(args.game.absolute(), exe)
    data = [f for f in frames if f[:4] in (b"RIG ", b"SCAL", b"GEOM")]
    data.extend(f for f in more if f[:4] == b"GEOM")
    ea.require(len(data) == 14 and [f[:4] for f in data] == [b"RIG ", b"SCAL"] + [b"GEOM"] * 12,
               "Incomplete private geometry matrix")
    stream = b"".join(struct.pack("<I", len(f)-24) + f[24:] for f in data)
    result = subprocess.run(["cargo", "test", "--manifest-path", "rust/Cargo.toml",
                             "--locked", "--release", "--lib", "--", "--exact",
                             "mesh_motion_test::private_mesh_motion", "--ignored", "--nocapture"],
                            input=stream, stdout=subprocess.PIPE)
    sys.stdout.buffer.write(result.stdout)
    ea.require(result.returncode == 0 and result.stdout.count(b"case=") == 12 and
               b"1 passed" in result.stdout, "Mesh motion regression")


if __name__ == "__main__":
    main()
