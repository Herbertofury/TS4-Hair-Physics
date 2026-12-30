"""Build a closed, in-memory catalog of resolved custom hair test sources.

This inventory is deliberately separate from the base-game catalog. All GEOM
records participate in index collision detection, including unrelated clothing.
The selected sources come from the evaluated full-hair region and swatch pairs.
This cannot be used to certify the user's complete effective Mods inventory.
"""
from collections import Counter, defaultdict
import hashlib
import struct

import pack_live_catalog as packing
import qa_style_cc as cc
from qa_style_fixtures import require


def key(frame):
    kind, group, instance = struct.unpack_from("<IIQ", frame, 8)
    return f"{kind:08X}:{group:08X}:{instance:016X}"


def build(game_sha, pairs):
    from hairphysics import casp, regionmap
    sources, providers = cc.read_sources()
    refs = defaultdict(list)
    excluded = set()
    signatures = Counter()
    for code in sorted(providers):
        if code.startswith("015A1849:"):
            info = packing.geom_info(cc.resolve(sources, providers, code))
            signatures[info["dx16_sha256"]] += 1
        elif code.startswith("034AEECB:"):
            raw = cc.resolve(sources, providers, code)
            part = casp.inspect(raw)
            for lod in part["lods"]:
                for mesh in lod["mesh_keys"]:
                    if part["body_type"] == 2:
                        refs[mesh].append((code, lod["level"], hashlib.sha256(raw).hexdigest(),
                                           part["age_gender_bits"], providers[code][0]))
                    else:
                        excluded.add(mesh)

    unique = {}
    for part, geo in pairs:
        pk, gk = key(part), key(geo)
        require(cc.resolve(sources, providers, pk) == part[24:] and
                cc.resolve(sources, providers, gk) == geo[24:], "CC resource differs from inventory")
        desc = casp.inspect(part[24:])
        require(desc["body_type"] == 2 and gk not in excluded, "Mixed or unrelated part")
        regions = regionmap.inspect(cc.resolve(sources, providers, cc.ref(desc, "region_map")))
        require(gk in cc.full_hair(desc, regions), "Unverified full-hair geometry")
        data = geo[24:]
        info = {k: str(v) for k, v in packing.geom_info(data).items()}
        require(signatures[info["dx16_sha256"]] == 1, "Ambiguous custom geometry")
        links = [r for r in refs[gk] if r[1] == 0]
        require(sum(r[0] == pk for r in links) == 1, "Missing or duplicate CASP link")
        packed = packing.pack(dict(info, tgi=gk), data, links)
        require(unique.setdefault(gk, packed) == packed, "Conflicting CC recolor")

    rows = sorted(unique.values())
    require(rows and all(a[:32] < b[:32] for a, b in zip(rows, rows[1:])), "Repeated index")
    body = b"".join(rows)
    digest = packing.digest(body)
    content = packing.digest(b"THP-CC-test-v1" + bytes.fromhex(cc.FIXTURE_SHA) + digest)
    return packing.HEADER.pack(b"THPCC001", packing.VERSION, packing.ROW.size, len(rows), 2,
                               bytes.fromhex(game_sha), content, digest) + body
