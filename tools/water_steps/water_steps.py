"""Finds open water that lies in steps, per biome, in land made by `waterscan land`.

water_steps.py <prefix> [<prefix> ...] [--csv out.csv] [--worst out.txt] [--only BIOME,BIOME] [--all]

What counts (README.md says why):
  open water   the first thing under the sky, plants and trees aside, is water
  pool         neighbouring columns of open water with the same surface
  step         two neighbouring columns of open water with different surfaces
  fall         a step that is meant: moving water stands in it, or it is 3 blocks or higher between two pools of 24 columns or more
  fault        every other step
A biome has water in steps when more than 1 in 100 of its neighbouring pairs is a fault, and at least 20 pairs are.
Exit code 1 if any biome judged has it. Biomes whose water the Rust generator does not place yet are listed, not judged.
"""
import argparse
import csv
import sys

import numpy as np
from scipy import ndimage

import land

FALL = 3
POOL = 24
SHARE, PAIRS = .01, 20
# The pack gives the height of the water in these by `ocean.sampler`, which the Rust generator does not read (HomeHub WI-576).
UNREAD = ("SINKHOLE", "VOLCANO", "PRISMATIC", "LAVA_FIELDS", "CRATER", "RIVER", "SPRING")


def unread(name):
    return any(w in name for w in UNREAD)


def judge(col):
    """Per column: is it open water, the size of its pool; per axis: the steps, and which of them are falls."""
    wet = col["kind"] != 255
    top = col["water"].astype(np.int32)
    pool = np.zeros(col.shape, np.int32)
    size = np.zeros(1, np.int64)
    for y in np.unique(top[wet]):
        label, n = ndimage.label(wet & (top == y))
        pool[label > 0] = label[label > 0] + len(size) - 1
        size = np.concatenate([size, np.bincount(label.ravel(), minlength=n + 1)[1:]])
    big = size[pool] >= POOL
    out = []
    for axis in (0, 1):
        a = tuple(slice(None, -1) if i == axis else slice(None) for i in (0, 1))
        b = tuple(slice(1, None) if i == axis else slice(None) for i in (0, 1))
        pair = wet[a] & wet[b]
        high = np.abs(top[a] - top[b])
        step = pair & (high > 0)
        upper = np.where(top[a] > top[b], col["kind"][a], col["kind"][b])
        fall = step & ((upper != 0) | ((high >= FALL) & big[a] & big[b]))
        out.append((a, pair, step, fall, high))
    return wet, size[pool], out


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("prefix", nargs="+")
    p.add_argument("--csv")
    p.add_argument("--worst", help="where each biome's most stepped patch lies (positions: keep it out of the repository)")
    p.add_argument("--only")
    p.add_argument("--all", action="store_true", help="print the biomes without a fault too")
    a = p.parse_args()
    only = set(a.only.split(",")) if a.only else None
    keys = ("columns", "water", "pairs", "faults", "falls", "highest", "moves", "chunks")
    sums, worst = {}, {}
    for prefix in a.prefix:
        for patch in land.patches(prefix):
            wet, _, axes = judge(patch.col)
            n = len(patch.biomes)
            count = lambda mask, ids: np.bincount(ids[mask], minlength=n)
            ids = patch.col["biome"]
            row = {"columns": np.bincount(ids.ravel(), minlength=n), "water": count(wet, ids), "moves": count(wet & (patch.col["moves"] > 0), ids)}
            row["pairs"] = sum(count(pair, ids[at]) for at, pair, *_ in axes)
            row["faults"] = sum(count(step & ~fall, ids[at]) for at, _, step, fall, _ in axes)
            row["falls"] = sum(count(fall, ids[at]) for at, _, _, fall, _ in axes)
            for b in np.nonzero(row["columns"])[0]:
                name = patch.biomes[b]
                s = sums.setdefault(name, dict.fromkeys(keys, 0))
                for k, v in row.items():
                    s[k] += int(v[b])
                s["highest"] = max([s["highest"]] + [int(high[step & ~fall & (ids[at] == b)].max(initial=0)) for at, _, step, fall, high in axes])
                if row["faults"][b] > worst.get(name, (0,))[0]:
                    bad = np.zeros(ids.shape, bool)
                    for at, _, step, fall, _ in axes:
                        bad[at] |= step & ~fall & (ids[at] == b)
                    where = np.argwhere(bad)
                    x, z = where[np.abs(where - np.median(where, 0)).sum(1).argmin()]
                    worst[name] = (int(row["faults"][b]), int(patch.x0 + x), int(patch.col["water"][x, z]), int(patch.z0 + z))
    rows = []
    for name, s in sums.items():
        if only and name not in only:
            continue
        share = s["faults"] / s["pairs"] if s["pairs"] else 0
        verdict = "not measured" if unread(name) else "steps" if share > SHARE and s["faults"] >= PAIRS else "level" if s["water"] else "no open water"
        rows.append(dict(biome=name, verdict=verdict, share=round(100 * share, 2), **{k: s[k] for k in keys if k != "chunks"}))
    order = {"steps": 0, "not measured": 1, "level": 2, "no open water": 3}
    rows.sort(key=lambda r: (order[r["verdict"]], -r["share"], r["biome"]))
    head = ("biome", "verdict", "share", "columns", "water", "pairs", "faults", "falls", "highest", "moves")
    print(f"{'biome':34}{'verdict':>14}{'faults %':>9}{'columns':>9}{'water':>8}{'pairs':>8}{'faults':>8}{'falls':>7}{'highest':>8}{'would move':>11}")
    for r in rows:
        if a.all or only or r["verdict"] == "steps":
            print(f"{r['biome']:34}{r['verdict']:>14}{r['share']:9}{r['columns']:9}{r['water']:8}{r['pairs']:8}{r['faults']:8}{r['falls']:7}{r['highest']:8}{r['moves']:11}")
    print({v: sum(r["verdict"] == v for r in rows) for v in order})
    if a.csv:
        with open(a.csv, "w", newline="") as f:
            w = csv.DictWriter(f, head)
            w.writeheader()
            w.writerows(rows)
    if a.worst:
        with open(a.worst, "w", newline="\n") as f:
            f.writelines(f"{r['biome']} {' '.join(map(str, worst[r['biome']]))}\n" for r in rows if r["biome"] in worst)
    return any(r["verdict"] == "steps" for r in rows)


if __name__ == "__main__":
    sys.exit(main())
