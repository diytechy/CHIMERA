# Open water in steps

Finds biomes whose open water climbs with the ground instead of lying level (HomeHub WI-574). A game client is not needed:
the land is made by the Rust generator of the MinecraftKeeper repository, which must be checked out next to this one.

| File | Job |
|---|---|
| `src/main.rs` | `waterscan`: makes land and writes, for every column, where its open water and its ground stand |
| `pick.py` | chooses patches of 4 by 4 chunks for every biome that appears on the surface |
| `water_steps.py` | reports which biomes have water in steps |
| `land.py` | reads what `waterscan` wrote |

## Running it

Python needs numpy and scipy. Every output holds positions of a world, so write it to a scratch folder, not into the
repository. `<tables>` is the generator's folder of tables (`block_props.tsv` is read from it).

```
set CARGO_TARGET_DIR=<scratch>\target
cargo build --release --manifest-path tools\water_steps\Cargo.toml
waterscan cells <pack folder> <seed> 4 <scratch>\world -20000 -20000 20000 20000 32
python tools\water_steps\pick.py <scratch>\world -20000 -20000 32 <scratch>\world.txt 5
waterscan land <pack folder> <seed> 4 <scratch>\land <tables> features <scratch>\world.txt
python tools\water_steps\water_steps.py <scratch>\land --csv <scratch>\land.csv --worst <scratch>\worst.txt
```

The `5` is the number of patches per biome; `pick.py` takes an optional list of biomes after it, and `water_steps.py --only BIOME` prints one biome alone. After a
change to one biome's water, those two are enough.

## What it calls a fault

Two neighbouring columns of open water whose surfaces stand at different heights are a **step**. A step is a **fall**, and
intended, if it holds a block of flowing water (`water[level=1]` to `[level=8]`), or if it is 3 blocks or higher and lies between two level pools of at least 24 columns each. Every
other step is a **fault**: a surface that creeps up or down by a block, or a sheet of water on a steep slope. A biome has
water in steps when more than 1 in 100 of its neighbouring pairs of water columns are faults, and at least 20 are.

`would move` counts the columns whose water would change or run out once something wakes it, by Java's rule for flowing
water. Generated water sleeps until a block beside it changes, so this is not seen at first; it is seen when somebody
builds there.

Rivers climb on purpose, so they are listed apart from still water and never count as faulty.

## What it cannot judge

- **Water set by `ocean.sampler`** (sinkholes, volcanoes, prismatic springs, lava fields, rivers), with a generator from
  before HomeHub WI-576: it never read the key, and left such water out or put it at a fixed height.
- **Ice**: a frozen surface is ground to this tool.
