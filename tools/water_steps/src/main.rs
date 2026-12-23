//! Makes land of a pack and writes down, for every column, where its open water stands. `water_steps.py` judges it.
//!
//! waterscan cells <pack> <seed> <threads> <out> <x0> <z0> <x1> <z1> <step>        the biome at the ground, on a grid of points
//! waterscan land  <pack> <seed> <threads> <out> <tables> <terrain|features> <patches.txt>   finished land, one patch per line: cx cz nx nz
//!
//! `cells` writes <out>.bin (u16 per point, x major) and <out>.names. `land` writes <out>.bin, <out>.patches and <out>.names;
//! the layout is `RECORD` below. Both hold positions, so they belong in a scratch folder.
use chimera::blocks::type_of;
use chimera::features::decorate::{Decorator, Shared};
use chimera::gen::{Chunk, Worker, HEIGHT, MIN_Y};
use std::io::Write;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// Bytes per column: water top, water bottom, ground (i16 each), biome, ground block, top block (u16 each), top (i16),
/// kind of the water's top cell (0 source, 1..7 flowing, 8 falling, 255 none), cells of that water that would move when woken (u8 each).
const RECORD: usize = 16;
const NONE: i16 = i16::MIN;
/// Leaves a plant, a petal or a lily on the water open to the sky; leaves and trunks above it do not count as a roof either.
const SOFT: [&str; 40] = [
    "air", "leaves", "_log", "_wood", "vine", "short_grass", "tall_grass", "fern", "flower", "sapling", "seagrass", "kelp", "bush", "lily", "torch",
    "mushroom", "petals", "dripleaf", "roots", "sprouts", "bamboo", "sugar_cane", "poppy", "dandelion", "tulip", "orchid", "daisy", "allium", "bluet",
    "lilac", "peony", "rose", "lichen", "web", "litter", "pickle", "coral", "cane", "chain", "cocoa",
];
/// What flowing water washes away or enters.
const WASHED: [&str; 32] = [
    "air", "vine", "short_grass", "tall_grass", "fern", "flower", "sapling", "bush", "torch", "red_mushroom", "brown_mushroom", "petals", "roots", "sprouts", "poppy",
    "dandelion", "tulip", "orchid", "daisy", "allium", "bluet", "lilac", "peony", "rose", "lichen", "web", "litter", "carpet", "snow", "cocoa", "wheat", "rail",
];

#[derive(Clone, Copy, Default)]
struct Kind {
    /// 0 source, 1..7 flowing, 8 falling; 255 for anything that is not plain water. A plant that stands in water counts as a source.
    water: u8,
    air: bool,
    soft: bool,
    washed: bool,
}

fn kind_of(name: &str) -> Kind {
    let base = type_of(name).trim_start_matches("minecraft:");
    let logged = name.contains("waterlogged=true") || ["seagrass", "tall_seagrass", "kelp", "kelp_plant", "bubble_column"].contains(&base);
    let water = if base == "water" {
        name.split("level=").nth(1).and_then(|s| s.trim_end_matches(']').split(',').next()).and_then(|s| s.parse::<u8>().ok()).unwrap_or(0).min(8)
    } else if logged {
        0
    } else {
        255
    };
    let soft = base != "grass_block" && !base.contains("mushroom_block") && !base.contains("coral_block") && SOFT.iter().any(|s| base.contains(s));
    let whole = ["grass_block", "snow_block", "powder_snow", "mushroom_stem", "rooted_dirt", "mangrove_roots", "muddy_mangrove_roots", "sculk_vein"];
    let washed = water == 255 && !whole.contains(&base) && !base.contains("leaves") && !base.contains("_block") && WASHED.iter().any(|s| base.contains(s));
    Kind { water, air: base.ends_with("air"), soft: soft || water != 255, washed }
}

/// A patch of finished chunks, addressed by block.
struct Land {
    nx: usize,
    nz: usize,
    chunks: Vec<Chunk>,
}

impl Land {
    fn block(&self, x: usize, y: usize, z: usize) -> u16 {
        self.chunks[(x >> 4) * self.nz + (z >> 4)].blocks[((x & 15) * 16 + (z & 15)) * HEIGHT + y]
    }
}

/// True if the water in this cell changes, or runs into a neighbour, once something wakes it: Java's rule for flowing water.
fn moves(land: &Land, kinds: &[Kind], x: usize, y: usize, z: usize) -> bool {
    let at = |x: usize, y: usize, z: usize| kinds[land.block(x, y, z) as usize];
    let here = at(x, y, z).water;
    let below = at(x, y - 1, z);
    let sides = [at(x - 1, y, z), at(x + 1, y, z), at(x, y, z - 1), at(x, y, z + 1)];
    if here != 0 {
        let sources = sides.iter().filter(|k| k.water == 0).count();
        let solid_below = below.water == 0 || (below.water == 255 && !below.washed);
        let best = sides.iter().filter(|k| k.water != 255).map(|k| if k.water == 8 { 8 } else { 8 - k.water }).max().unwrap_or(0);
        let wanted = if sources >= 2 && solid_below { 0 } else if at(x, y + 1, z).water != 255 { 8 } else if best > 1 { 9 - best } else { 254 };
        if wanted != here {
            return true;
        }
    }
    if below.washed {
        return true;
    }
    let runs_down = below.water != 255;
    let sideways = here == 0 || !runs_down;
    let next = if here == 8 { 1 } else { here + 1 };
    sideways && next < 8 && sides.iter().any(|k| k.washed)
}

/// `biome` answers with the biome that made the ground at a block. The chunk's own list knows only every fourth column.
fn records(land: &Land, kinds: &[Kind], mut biome: impl FnMut(usize, usize, usize) -> u16) -> Vec<u8> {
    let (w, d) = (land.nx * 16, land.nz * 16);
    let mut out = Vec::with_capacity(w * d * RECORD);
    for x in 0..w {
        for z in 0..d {
            let kind = |y: usize| kinds[land.block(x, y, z) as usize];
            let top = (0..HEIGHT).rev().find(|&y| !kind(y).air).unwrap_or(0);
            // Down through plants and trees to the first thing that is water or ground.
            let first = (0..=top).rev().find(|&y| kind(y).water != 255 || !kind(y).soft).unwrap_or(0);
            let ground = (0..=first).rev().find(|&y| !kind(y).soft).unwrap_or(0);
            let (mut water_top, mut water_bottom, mut k, mut moving) = (NONE, NONE, 255u8, 0usize);
            if kind(first).water != 255 {
                let bottom = (0..=first).rev().take_while(|&y| kind(y).water != 255).last().unwrap();
                water_top = first as i16 + MIN_Y as i16;
                water_bottom = bottom as i16 + MIN_Y as i16;
                k = kind(first).water;
                if x > 0 && z > 0 && x + 1 < w && z + 1 < d {
                    moving = (bottom.max(1)..=first.min(HEIGHT - 2)).filter(|&y| moves(land, kinds, x, y, z)).count();
                }
            }
            for v in [water_top, water_bottom, ground as i16 + MIN_Y as i16] {
                out.extend_from_slice(&v.to_le_bytes());
            }
            for v in [biome(x, first, z), land.block(x, ground, z), land.block(x, top, z)] {
                out.extend_from_slice(&v.to_le_bytes());
            }
            out.extend_from_slice(&(top as i16 + MIN_Y as i16).to_le_bytes());
            out.push(k);
            out.push(moving.min(255) as u8);
        }
    }
    out
}

fn arg<T: std::str::FromStr>(a: &[String], i: usize) -> T {
    a.get(i).and_then(|s| s.parse().ok()).unwrap_or_else(|| {
        eprintln!("argument {i} is missing or not understood; the head of src/main.rs shows the commands");
        std::process::exit(2)
    })
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (mode, pack, seed, threads, out): (String, String, i64, usize, String) = (arg(&a, 1), arg(&a, 2), arg(&a, 3), arg(&a, 4), arg(&a, 5));
    let w = chimera::world::load(std::path::Path::new(&pack)).expect("the pack does not load");
    let clock = std::time::Instant::now();
    let next = AtomicUsize::new(0);
    let mut names = w.biomes.iter().map(|b| b.id.clone()).collect::<Vec<_>>().join("\n") + "\n";
    if mode == "cells" {
        let (x0, z0, x1, z1, step): (i32, i32, i32, i32, i32) = (arg(&a, 6), arg(&a, 7), arg(&a, 8), arg(&a, 9), arg(&a, 10));
        let (nx, nz) = (((x1 - x0) / step) as usize, ((z1 - z0) / step) as usize);
        // Squares of 1,024 blocks: the biomes are made in squares of some hundred blocks, and a worker keeps only its last few.
        let side = (1024 / step).max(1) as usize;
        let (across, down) = (nx.div_ceil(side), nz.div_ceil(side));
        let grid = Mutex::new(vec![0u16; nx * nz]);
        std::thread::scope(|s| {
            for _ in 0..threads {
                std::thread::Builder::new().stack_size(64 << 20).spawn_scoped(s, || {
                    let mut wk = Worker::new(&w, seed);
                    loop {
                        let k = next.fetch_add(1, Ordering::Relaxed);
                        if k >= across * down { break }
                        let (i0, j0) = (k / down * side, k % down * side);
                        let square: Vec<(usize, u16)> = (i0..(i0 + side).min(nx)).flat_map(|i| (j0..(j0 + side).min(nz)).map(move |j| (i, j)))
                            .map(|(i, j)| (i * nz + j, wk.base_biome(x0 + i as i32 * step, z0 + j as i32 * step) as u16)).collect();
                        let mut g = grid.lock().unwrap();
                        for (at, b) in square { g[at] = b; }
                    }
                }).unwrap();
            }
        });
        let bytes: Vec<u8> = grid.into_inner().unwrap().iter().flat_map(|v| v.to_le_bytes()).collect();
        std::fs::write(format!("{out}.bin"), bytes).unwrap();
        println!("{} points in {:.1} s", nx * nz, clock.elapsed().as_secs_f64());
    } else {
        let (tables, stage, list): (String, String, String) = (arg(&a, 6), arg(&a, 7), arg(&a, 8));
        let patches: Vec<Vec<i32>> = std::fs::read_to_string(&list).expect("the list of patches").lines().filter(|l| !l.trim().is_empty())
            .map(|l| l.split_whitespace().map(|v| v.parse().expect("a number")).collect()).collect();
        let props = std::fs::read_to_string(format!("{tables}/block_props.tsv")).expect("block_props.tsv");
        let shared = Shared::new(&w, &props, 1024);
        let made: Vec<Mutex<Vec<u8>>> = patches.iter().map(|_| Mutex::new(Vec::new())).collect();
        std::thread::scope(|s| {
            for _ in 0..threads {
                std::thread::Builder::new().stack_size(256 << 20).spawn_scoped(s, || {
                    let mut maker = Decorator::new(&w, &shared, seed);
                    let mut plain = Worker::new(&w, seed);
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some(p) = patches.get(i) else { break };
                        let (nx, nz) = (p[2] as usize, p[3] as usize);
                        let chunks = (0..nx * nz).map(|k| {
                            let (cx, cz) = (p[0] + (k / nz) as i32, p[1] + (k % nz) as i32);
                            if stage == "terrain" { plain.generate(cx, cz) } else { maker.decorate(cx, cz).chunk }
                        }).collect();
                        let kinds: Vec<Kind> = (0..shared.blocks.len()).map(|b| kind_of(&shared.blocks.info(b as u16).name)).collect();
                        let (x0, z0) = (p[0] * 16, p[1] * 16);
                        plain.clear_columns_for_scan();
                        let biome = |x: usize, y: usize, z: usize| w.biome_ids[plain.biome_id(x0 + x as i32, y as i32 + MIN_Y, z0 + z as i32)] as u16;
                        *made[i].lock().unwrap() = records(&Land { nx, nz, chunks }, &kinds, biome);
                    }
                }).unwrap();
            }
        });
        let mut file = std::io::BufWriter::new(std::fs::File::create(format!("{out}.bin")).unwrap());
        for m in made { file.write_all(&m.into_inner().unwrap()).unwrap(); }
        std::fs::write(format!("{out}.patches"), patches.iter().map(|p| format!("{} {} {} {}\n", p[0], p[1], p[2], p[3])).collect::<String>()).unwrap();
        names.push('\n');
        for b in 0..shared.blocks.len() { names.push_str(&format!("{}\n", shared.blocks.info(b as u16).name)); }
        let n: i32 = patches.iter().map(|p| p[2] * p[3]).sum();
        println!("{n} chunks in {:.1} s on {threads} threads", clock.elapsed().as_secs_f64());
    }
    std::fs::write(format!("{out}.names"), names).unwrap();
}
