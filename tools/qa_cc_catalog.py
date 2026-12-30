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
from packed_identity import signature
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
    incomplete = set()
    candidate_keys = {key(geo) for _,geo in pairs}
    indices = {packing.geom_info(geo[24:])["dx16_sha256"] for _,geo in pairs}
    keyed = {}
    for code in sorted(providers):
        if code.startswith("015A1849:"):
            data = cc.resolve(sources, providers, code)
            index = packing.geom_info(data)["dx16_sha256"]
            if index in indices:
                try:
                    _, weights, combined = signature(data, bytes.fromhex(index))
                except ValueError:
                    incomplete.add(index)
                else:
                    signatures[combined] += 1
                    if code in candidate_keys:
                        keyed[code] = weights, combined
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
        require(info["dx16_sha256"] not in incomplete and gk in keyed, "Incomplete collision bucket")
        weights, combined = keyed[gk]
        require(signatures[combined] == 1, "Ambiguous custom geometry")
        links = [r for r in refs[gk] if r[1] == 0]
        require(sum(r[0] == pk for r in links) == 1, "Missing or duplicate CASP link")
        packed = packing.pack(dict(info, tgi=gk), data, links)
        require(packed[64:96] == weights, "Palette-label disagreement")
        packed = combined + packed[32:]
        require(unique.setdefault(gk, packed) == packed, "Conflicting CC recolor")

    rows = sorted(unique.values())
    require(rows and all(a[:32] < b[:32] for a, b in zip(rows, rows[1:])), "Repeated index")
    body = b"".join(rows)
    digest = packing.digest(body)
    content = packing.digest(b"THP-CC-test-v2" + bytes.fromhex(cc.FIXTURE_SHA) + digest)
    return packing.HEADER.pack(b"THPCC002", 2, packing.ROW.size, len(rows), 2,
                               bytes.fromhex(game_sha), content, digest) + body
