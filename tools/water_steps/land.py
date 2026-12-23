"""Reads what waterscan wrote (see README.md)."""
from pathlib import Path

import numpy as np

COLUMN = np.dtype([("water", "<i2"), ("bed", "<i2"), ("ground", "<i2"), ("biome", "<u2"), ("block", "<u2"), ("cover", "<u2"), ("top", "<i2"),
                   ("kind", "u1"), ("moves", "u1")])
DRY = np.iinfo(np.int16).min


class Patch:
    """One rectangle of made land: `col[x, z]` holds the columns, (x0, z0) is its corner in blocks."""

    def __init__(self, box, col, biomes, blocks):
        self.cx, self.cz, self.nx, self.nz = box
        self.x0, self.z0, self.col, self.biomes, self.blocks = self.cx * 16, self.cz * 16, col, biomes, blocks


def names(prefix):
    parts = Path(f"{prefix}.names").read_text(encoding="utf-8").split("\n\n")
    return [p.strip("\n").split("\n") for p in parts]


def patches(prefix):
    """The patches of `waterscan land`, one after the other, so that a long list does not fill the memory."""
    biomes, blocks = names(prefix)
    boxes = [tuple(map(int, line.split())) for line in Path(f"{prefix}.patches").read_text().splitlines()]
    data = np.memmap(f"{prefix}.bin", COLUMN, "r")
    at = 0
    for box in boxes:
        w, d = box[2] * 16, box[3] * 16
        yield Patch(box, np.array(data[at:at + w * d]).reshape(w, d), biomes, blocks)
        at += w * d
    if at != len(data):
        raise ValueError(f"{prefix}.bin holds {len(data)} columns, its list says {at}")
