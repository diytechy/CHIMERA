"""Chooses land to look at: for every biome that occurs at the ground, `places` patches of 4 by 4 chunks in its thick of it.

pick.py <prefix of waterscan cells> <x0> <z0> <step> <patches.txt> [places=6] [biomes, comma separated]
"""
import sys

import numpy as np
from scipy import ndimage

import land

SIDE = 64  # blocks along a patch


def main():
    prefix, x0, z0, step, out = sys.argv[1], int(sys.argv[2]), int(sys.argv[3]), int(sys.argv[4]), sys.argv[5]
    places = int(sys.argv[6]) if len(sys.argv) > 6 else 6
    only = set(sys.argv[7].split(",")) if len(sys.argv) > 7 else None
    biomes = land.names(prefix)[0]
    flat = np.fromfile(prefix + ".bin", "<u2")
    size = int(round(len(flat) ** .5))
    if size * size != len(flat):
        sys.exit(f"{prefix}.bin is not a square map: give `waterscan cells` a square area")
    grid = flat.reshape(size, size)
    rng = np.random.default_rng(1)
    chosen, thin = {}, []
    for b in np.unique(grid):
        if only and biomes[b] not in only:
            continue
        here = grid == b
        # Prefer the inside of the biome, and take places far from one another.
        share = ndimage.uniform_filter(here.astype(np.float32), max(1, SIDE // step))
        at = np.argwhere(here & (share >= min(.95, share[here].max() * .9)))
        at = at[rng.permutation(len(at))[:400]]
        got = []
        while len(got) < places and len(at):
            far = np.min([np.abs(at - g).max(1) for g in got], 0) if got else np.ones(len(at))
            k = int(far.argmax())
            if got and far[k] * step < 2 * SIDE:
                break
            got.append(at[k])
        for g in got:
            x, z = x0 + g[0] * step, z0 + g[1] * step
            chosen[(int(x) - SIDE // 2) >> 4, (int(z) - SIDE // 2) >> 4] = biomes[b]
        if len(got) < places:
            thin.append(f"{biomes[b]} {len(got)}")
    with open(out, "w", newline="\n") as f:
        f.writelines(f"{cx} {cz} {SIDE // 16} {SIDE // 16}\n" for cx, cz in sorted(chosen))
    print(f"{len(np.unique(grid))} biomes at the ground, {len(chosen)} patches, {len(chosen) * (SIDE // 16) ** 2} chunks; fewer than {places} places: {', '.join(thin) or 'none'}")


if __name__ == "__main__":
    main()
