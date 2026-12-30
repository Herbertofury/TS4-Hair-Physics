"""Exact static bind signature. Never infer an actor, palette or pose from a hash."""
import hashlib
import numpy as np
from probe_real_geom_profiles import mesh_segments


def signature(data, index):
    offset = 0 if data.startswith(b"GEOM") else 44
    meta = mesh_segments(data, offset)
    stride, columns = 0, {}
    for kind, encoding, size in meta["layout"]:
        if kind in (1, 4, 5):
            if kind in columns or (encoding, size) != ((1, 12) if kind == 1 else (2, 4)):
                raise ValueError("Unsupported packed identity channel")
            columns[kind] = stride
        stride += size
    if len(columns) != 3 or not stride or len(index)!=32:
        raise ValueError("Incomplete packed source")
    n = meta["vertex_extent"] // stride
    if not 1 <= n <= 250000:
        raise ValueError("Invalid vertex count")
    def channel(key, dtype, count):
        return np.ndarray((n, count), dtype=dtype, buffer=data,
                          offset=meta["vertex_offset"] + columns[key],
                          strides=(stride, np.dtype(dtype).itemsize))
    xyz = channel(1, "<f4", 3)
    projected = np.rint(xyz[:, [0,2,1]] * np.float32(8192.0))
    projected[:,1] *= -1
    if not np.isfinite(projected).all() or np.any(np.abs(projected) > 32767):
        raise ValueError("Unrepresentable position")
    position = hashlib.sha256(projected.astype("<i2").tobytes(order="C")).digest()
    slots, weights = channel(4, "u1", 4), channel(5, "u1", 4)
    total = weights.sum(axis=1)
    if np.any((total < 250) | (total > 260)):
        raise ValueError("Unqualified weight sum")
    active = weights > 0
    first = np.full(256, n*4, dtype=np.int32)
    order = np.flatnonzero(active)
    np.minimum.at(first, slots[active], order)
    unique = int(np.count_nonzero(first < n*4))
    if not 1 <= unique <= 60:
        raise ValueError("Unsupported active palette")
    remap = np.zeros(256, dtype=np.uint8)
    remap[np.argsort(first)[:unique]] = np.arange(1, unique+1, dtype=np.uint8)
    pattern = np.empty((n,4,2), dtype=np.uint8)
    pattern[:,:,0] = np.where(active, remap[slots], 0)
    pattern[:,:,1] = weights
    skin = hashlib.sha256(pattern).digest()
    return position, skin, hashlib.sha256(index+position+skin).digest()
