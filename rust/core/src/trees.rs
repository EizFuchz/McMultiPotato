//! Trees and huge mushrooms, and how they grow from saplings and small mushrooms.
//!
//! The largest trees have about a thousand blocks, which is too much for one tick. So nothing of a
//! tree is kept but how it was started: every part of it follows from one random number, and it is
//! worked out again for each slice. It grows from below, one slice per tick.

use crate::{
    blocks::{Block, Blocks, Direction, FALSE, Pos, Property, TRUE, flags},
    edits::{Failed, Flash},
    game::Game,
    generated::ids::block::*,
    leaves::held,
    math::{Turn, root},
    mining::Random,
    world::{Grid, World},
};

/// How many places one slice has at most, unless a single layer is larger. Everything in it has to
/// fit into what clients are told in one tick.
const SLICE: i32 = 512;

/// How a tree is arranged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    /// Four round layers around the top.
    Round,
    /// Layers that get wider further down.
    Cone,
    /// A trunk with a bend and flat layers, sometimes two of them.
    Flat,
    /// A thick trunk below a broad roof.
    Broad,
    /// Up to three branches with large round crowns, and leaves that hang down.
    Cherry,
    /// Limbs to all sides with a ball of leaves at the end of each.
    Large,
    /// A thick and very high trunk. The crown has at least so many layers, and up to so many more.
    Giant(u32, u32),
    /// The same with single branches and vines.
    Jungle,
    /// A bent trunk with loose leaves.
    Azalea,
    /// A high crown with four edges.
    Poplar,
    /// A mushroom with a cap that reaches down.
    Dome,
    /// A mushroom with a flat cap.
    Plate,
    /// A huge fungus of the Nether.
    Fungus,
}

/// A kind of tree.
#[derive(Debug)]
struct Kind {
    shape: Shape,
    log: u16,
    leaves: u16,
    /// The lowest trunk, and how much can come on top, twice.
    height: [u32; 3],
    /// How much space there has to be around the trunk: in so many layers at the bottom, this much
    /// to all sides, and that much further up.
    space: [i32; 3],
}

const fn kind(shape: Shape, log: u16, leaves: u16, height: [u32; 3], space: [i32; 3]) -> Kind {
    Kind {
        shape,
        log,
        leaves,
        height,
        space,
    }
}

static OAK: Kind = kind(Shape::Round, OAK_LOG, OAK_LEAVES, [4, 2, 0], [1, 0, 1]);
static LARGE_OAK: Kind = kind(Shape::Large, OAK_LOG, OAK_LEAVES, [3, 11, 0], [0, 0, 0]);
static BIRCH: Kind = kind(Shape::Round, BIRCH_LOG, BIRCH_LEAVES, [5, 2, 0], [1, 0, 1]);
static JUNGLE: Kind = kind(
    Shape::Round,
    JUNGLE_LOG,
    JUNGLE_LEAVES,
    [4, 8, 0],
    [1, 0, 1],
);
static GIANT_JUNGLE: Kind = kind(
    Shape::Jungle,
    JUNGLE_LOG,
    JUNGLE_LEAVES,
    [10, 2, 19],
    [1, 1, 2],
);
static SPRUCE: Kind = kind(Shape::Cone, SPRUCE_LOG, SPRUCE_LEAVES, [5, 2, 1], [2, 0, 2]);
/// One is covered with leaves nearly down to the ground, the other one only at the top.
static GIANT_SPRUCES: [Kind; 2] = [giant_spruce(13, 4), giant_spruce(3, 4)];
static ACACIA: Kind = kind(Shape::Flat, ACACIA_LOG, ACACIA_LEAVES, [5, 2, 2], [1, 0, 2]);
static CHERRY: Kind = kind(
    Shape::Cherry,
    CHERRY_LOG,
    CHERRY_LEAVES,
    [7, 1, 0],
    [1, 0, 2],
);
static DARK_OAK: Kind = kind(
    Shape::Broad,
    DARK_OAK_LOG,
    DARK_OAK_LEAVES,
    [6, 2, 1],
    [1, 0, 1],
);
static PALE_OAK: Kind = kind(
    Shape::Broad,
    PALE_OAK_LOG,
    PALE_OAK_LEAVES,
    [6, 2, 1],
    [1, 0, 1],
);
static AZALEA_TREE: Kind = kind(Shape::Azalea, OAK_LOG, AZALEA_LEAVES, [4, 2, 0], [1, 0, 1]);
static POPLARS: [Kind; 3] = [
    poplar(RED_POPLAR_LEAVES),
    poplar(ORANGE_POPLAR_LEAVES),
    poplar(YELLOW_POPLAR_LEAVES),
];
static HUGE_RED: Kind = mushroom(Shape::Dome, RED_MUSHROOM_BLOCK, [0, 0, 0]);
static HUGE_CRIMSON: Kind = fungus(CRIMSON_STEM, NETHER_WART_BLOCK);
static HUGE_WARPED: Kind = fungus(WARPED_STEM, WARPED_WART_BLOCK);
static HUGE_BROWN: Kind = mushroom(Shape::Plate, BROWN_MUSHROOM_BLOCK, [4, 0, 3]);

const fn giant_spruce(least: u32, more: u32) -> Kind {
    let shape = Shape::Giant(least, more);
    kind(shape, SPRUCE_LOG, SPRUCE_LEAVES, [13, 2, 14], [1, 1, 2])
}

const fn poplar(leaves: u16) -> Kind {
    kind(Shape::Poplar, POPLAR_LOG, leaves, [7, 4, 0], [1, 0, 2])
}

const fn mushroom(shape: Shape, cap: u16, space: [i32; 3]) -> Kind {
    kind(shape, MUSHROOM_STEM, cap, [4, 2, 0], space)
}

/// Whether a tree can grow from a block, maybe only together with three others.
const fn fungus(stem: u16, hat: u16) -> Kind {
    kind(Shape::Fungus, stem, hat, [4, 9, 0], [0, 0, 0])
}

pub(crate) fn is_sapling(block: &Block) -> bool {
    matches!(
        block.default,
        OAK_SAPLING
            | BIRCH_SAPLING
            | JUNGLE_SAPLING
            | SPRUCE_SAPLING
            | ACACIA_SAPLING
            | CHERRY_SAPLING
            | DARK_OAK_SAPLING
            | PALE_OAK_SAPLING
            | POPLAR_SAPLING
    )
}

/// What grows from a sapling, or from four of them.
fn kind_of(sapling: u16, is_square: bool, random: &mut Random) -> Option<&'static Kind> {
    Some(match (sapling, is_square) {
        (SPRUCE_SAPLING, true) => &GIANT_SPRUCES[random.below(2) as usize],
        (JUNGLE_SAPLING, true) => &GIANT_JUNGLE,
        (DARK_OAK_SAPLING, true) => &DARK_OAK,
        (PALE_OAK_SAPLING, true) => &PALE_OAK,
        (OAK_SAPLING, _) if random.below(10) == 0 => &LARGE_OAK,
        (OAK_SAPLING, _) => &OAK,
        (BIRCH_SAPLING, _) => &BIRCH,
        (JUNGLE_SAPLING, _) => &JUNGLE,
        (SPRUCE_SAPLING, _) => &SPRUCE,
        (ACACIA_SAPLING, _) => &ACACIA,
        (CHERRY_SAPLING, _) => &CHERRY,
        (POPLAR_SAPLING, _) => &POPLARS[random.below(3) as usize],
        (AZALEA | FLOWERING_AZALEA, _) => &AZALEA_TREE,
        (RED_MUSHROOM, _) => &HUGE_RED,
        (BROWN_MUSHROOM, _) => &HUGE_BROWN,
        (CRIMSON_FUNGUS, _) => &HUGE_CRIMSON,
        (WARPED_FUNGUS, _) => &HUGE_WARPED,
        _ => return None,
    })
}

/// Where something is, as seen from the lowest log.
type Place = [i32; 3];

// What can be in a place. Logs come first, leaves only where there is space left, and what hangs on
// both of them last. Each of these groups has up to three kinds.
const UPRIGHT: u8 = 1;
const ALONG_X: u8 = 2;
const ALONG_Z: u8 = 3;
const LEAF: u8 = 4;
const BLOSSOM: u8 = 5;
/// Vines on one of the four sides of something, or shelf mushrooms of one of two ages.
const HANGING: u8 = 7;
const KINDS: u8 = 3;

/// Which places of a square layer of leaves stay empty.
#[derive(Clone, Copy)]
enum Edge {
    Full,
    /// Without the corners.
    Cut,
    /// The corners are only there half of the time.
    Loose,
    /// Only the middle and the two lines through it. For larger ones, also what is beside it.
    Cross,
    /// Without three places at each corner of a thick trunk's leaves.
    Notched,
    /// Without small triangles at the corners.
    Diamond,
    Circle,
    /// A circle around the middle of the trunk's block.
    Ball,
    /// With holes near the corners, and maybe also on all of the edge.
    Ragged(bool),
    /// With four edges, turned to one of two sides. Some layers are smaller.
    Slanted {
        is_mirrored: bool,
        is_small: bool,
    },
}

impl Edge {
    /// Whether a place stays empty. `away` is how far it is from the trunk, which can be two
    /// blocks wide.
    fn skips(self, random: &mut Random, [x, z]: [i32; 2], away: [i32; 2], radius: i32) -> bool {
        const HOLES: u32 = 4;
        let [ax, az] = away;
        let is_corner = ax == radius && az == radius;
        match self {
            Edge::Full => false,
            Edge::Cut => is_corner && radius > 0,
            Edge::Loose => is_corner && random.below(2) == 0,
            Edge::Cross => (ax > 1 || az > 1) && x != 0 && z != 0,
            Edge::Notched => {
                let is_end = |c: i32| c == -radius || c >= radius;
                is_end(x) && is_end(z)
            }
            Edge::Diamond => ax + az > 2 * radius - 2,
            Edge::Circle => ax + az >= 7 || ax * ax + az * az > radius * radius,
            Edge::Ball => (2 * ax + 1).pow(2) + (2 * az + 1).pow(2) > (2 * radius).pow(2),
            Edge::Ragged(has_gaps) => {
                if has_gaps && ax.max(az) == radius && random.below(HOLES) == 0 {
                    return true;
                }
                match radius > 2 {
                    true => is_corner || ax + az > 2 * radius - 2 && random.below(HOLES) == 0,
                    false => is_corner && random.below(HOLES) == 0,
                }
            }
            Edge::Slanted { is_small, .. } if is_small && ax.max(az) == radius => true,
            Edge::Slanted { .. } => {
                let hole = i32::from(random.below(100) < 15);
                ax + az > 2 * radius - self.cut([x, z], radius) - hole
            }
        }
    }

    /// How much is missing at a corner of a slanted layer.
    fn cut(self, [x, z]: [i32; 2], radius: i32) -> i32 {
        let Edge::Slanted {
            is_mirrored,
            is_small,
        } = self
        else {
            return 0;
        };
        let is_long = if is_mirrored { x * z < 0 } else { x * z > 0 };
        match (is_long, is_small) {
            (true, _) => radius - 1,
            (false, true) => radius + 1,
            (false, false) => radius,
        }
    }
}

/// The four ways to the sides.
const WAYS: [[i32; 2]; 4] = [[1, 0], [0, 1], [-1, 0], [0, -1]];

fn along(way: [i32; 2]) -> u8 {
    if way[0] != 0 { ALONG_X } else { ALONG_Z }
}

/// All places on the straight way from one to another.
fn line(from: Place, to: Place) -> impl Iterator<Item = Place> {
    let way = [0, 1, 2].map(|i: usize| to[i] - from[i]);
    let steps = way.iter().fold(0, |most, c| most.max(c.abs()));
    (0..=steps).map(move |step| {
        let nearest = |i: usize| match steps {
            0 => 0,
            _ => (2 * step * way[i] + steps).div_euclid(2 * steps),
        };
        [0, 1, 2].map(|i| from[i] + nearest(i))
    })
}

/// The limb of a large oak that ends in some layer: its end, and how high up at the trunk it
/// starts. `tall` is two more than the height of the trunk.
fn limb(random: &mut Random, tall: i32, layer: i32) -> Option<(Place, i32)> {
    if (layer as f32) < tall as f32 * 0.3 {
        return None;
    }
    let half = tall as f32 / 2.0;
    let off = half - layer as f32;
    let width = root(half * half - off * off) / 2.0;
    let reach = width * (random.up_to(1.0) + 0.328);
    let [x, z] = Turn(random.below(1 << 16) as u16).way();
    let whole = |c: f32| crate::math::floor(c * reach + 0.5);
    let end = [whole(x), layer - 1, whole(z)];
    let away = root((end[0] * end[0] + end[2] * end[2]) as f32);
    let start = (end[1] as f32 - away * 0.381) as i32;
    Some((end, start.min(trunk_of_large(tall))))
}

fn trunk_of_large(tall: i32) -> i32 {
    (tall as f32 * 0.618) as i32
}

/// Draws a tree, in the same way whenever the random number is the same.
struct Sketch<'a> {
    random: Random,
    draw: &'a mut dyn FnMut(Place, u8),
}

impl Sketch<'_> {
    /// An upright trunk.
    fn trunk(&mut self, height: i32) {
        (0..height).for_each(|y| (self.draw)([0, y, 0], UPRIGHT));
    }

    fn way(&mut self) -> usize {
        self.random.below(4) as usize
    }

    /// Draws a layer of leaves. Around a thick trunk, it is one block wider to the south-east.
    fn layer(&mut self, [x, y, z]: Place, radius: i32, is_thick: bool, edge: Edge) {
        for dx in -radius..=radius + i32::from(is_thick) {
            for dz in -radius..=radius + i32::from(is_thick) {
                let away = [dx, dz].map(|c: i32| match is_thick {
                    true => c.abs().min((c - 1).abs()),
                    false => c.abs(),
                });
                if !edge.skips(&mut self.random, [dx, dz], away, radius) {
                    (self.draw)([x + dx, y, z + dz], LEAF);
                }
            }
        }
    }

    #[inline(never)]
    fn round(&mut self, height: i32) {
        self.trunk(height);
        for y in 0..4 {
            let edge = if y == 0 { Edge::Cut } else { Edge::Loose };
            self.layer([0, height - y, 0], 1 + y / 2, false, edge);
        }
    }

    #[inline(never)]
    fn cone(&mut self, height: i32) {
        let radius = 2 + self.random.below(2) as i32;
        let above = self.random.below(3) as i32;
        let below = (height - 1 - self.random.below(2) as i32).max(4);
        self.trunk(height);
        // The radius now, the largest one so far, and the one to start again from.
        let (mut now, mut most, mut start) = (self.random.below(2) as i32, 1, 0);
        for y in (-below..=above).rev() {
            self.layer([0, height + y, 0], now, false, Edge::Cut);
            if now >= most {
                (now, start, most) = (start, 1, (most + 1).min(radius));
            } else {
                now += 1;
            }
        }
    }

    /// Two flat layers at the end of a branch.
    fn flat_crown(&mut self, [x, y, z]: Place, radius: i32) {
        self.layer([x, y - 1, z], radius, false, Edge::Cut);
        self.layer([x, y, z], 1, false, Edge::Cross);
        self.layer([x, y, z], radius - 1, false, Edge::Cross);
    }

    #[inline(never)]
    fn flat(&mut self, height: i32) {
        let way = self.way();
        let bend = height - self.random.below(4) as i32 - 1;
        let lean = 3 - self.random.below(3) as i32;
        let steps = |y: i32| (y - bend + 1).clamp(0, lean);
        for y in 0..height {
            let [x, z] = WAYS[way].map(|c| c * steps(y));
            (self.draw)([x, y, z], UPRIGHT);
        }
        let [x, z] = WAYS[way].map(|c| c * steps(height - 1));
        self.flat_crown([x, height, z], 3);

        let other = self.way();
        if other == way {
            return;
        }
        let from = bend - self.random.below(2) as i32 - 1;
        let most = 1 + self.random.below(3) as i32;
        let (mut long, mut end) = (0, None);
        for y in (from..height).take(most as usize).filter(|&y| y >= 1) {
            long += 1;
            let [x, z] = WAYS[other].map(|c| c * long);
            (self.draw)([x, y, z], UPRIGHT);
            end = Some([x, y + 1, z]);
        }
        if let Some(end) = end {
            self.flat_crown(end, 2);
        }
    }

    #[inline(never)]
    fn broad(&mut self, height: i32) {
        let way = WAYS[self.way()];
        let bend = height - self.random.below(4) as i32;
        let lean = 2 - self.random.below(3) as i32;
        let top = height - 1;
        let steps = |y: i32| (y - bend + 1).clamp(0, lean);
        for y in 0..height {
            let [x, z] = way.map(|c| c * steps(y));
            for (dx, dz) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                (self.draw)([x + dx, y, z + dz], UPRIGHT);
            }
        }
        let [x, z] = way.map(|c| c * steps(top));
        self.layer([x, top - 1, z], 2, true, Edge::Full);
        self.layer([x, top, z], 3, true, Edge::Notched);
        self.layer([x, top + 1, z], 2, true, Edge::Diamond);
        if self.random.below(2) == 0 {
            self.layer([x, top + 2, z], 0, true, Edge::Full);
        }
        // Short logs beside the trunk, each with leaves of its own.
        for x in -1..=2 {
            for z in -1..=2 {
                let is_trunk = (0..=1).contains(&x) && (0..=1).contains(&z);
                if is_trunk || self.random.below(3) > 0 {
                    continue;
                }
                let long = 2 + self.random.below(3) as i32;
                (1..=long).for_each(|y| (self.draw)([x, top - y, z], UPRIGHT));
                self.layer([x, top - 1, z], 2, false, Edge::Cut);
                self.layer([x, top, z], 1, false, Edge::Full);
            }
        }
    }

    /// The leaves at the end of a cherry's branch.
    fn cherry_crown(&mut self, [x, middle, z]: Place) {
        const RADIUS: i32 = 3;
        self.layer([x, middle + 2, z], RADIUS - 2, false, Edge::Ragged(false));
        self.layer([x, middle + 1, z], RADIUS - 1, false, Edge::Ragged(false));
        self.layer([x, middle, z], RADIUS, false, Edge::Ragged(false));
        for (y, radius, has_gaps) in [(middle - 1, RADIUS, true), (middle - 2, RADIUS - 1, false)] {
            // Which places at the edge have leaves, as one bit for each.
            let mut edge = 0u64;
            let bit = |x: i32, z: i32| 1u64 << ((x + RADIUS) * 8 + z + RADIUS);
            let random = &mut self.random;
            for dx in -radius..=radius {
                for dz in -radius..=radius {
                    let away = [dx.abs(), dz.abs()];
                    if !Edge::Ragged(has_gaps).skips(random, [dx, dz], away, radius) {
                        edge |= bit(dx, dz);
                        (self.draw)([x + dx, y, z + dz], LEAF);
                    }
                }
            }
            // Some of them hang down by one or two blocks.
            for (way, [wx, wz]) in WAYS.into_iter().enumerate() {
                let [sx, sz] = WAYS[(way + 1) % 4];
                for step in -radius..radius {
                    let (dx, dz) = (sx * radius + wx * step, sz * radius + wz * step);
                    let hangs = |down: i32| dx.abs() + dz.abs() + middle - 1 - y + down < 7;
                    if edge & bit(dx, dz) == 0 || random.below(6) > 0 || !hangs(1) {
                        continue;
                    }
                    (self.draw)([x + dx, y - 1, z + dz], LEAF);
                    if random.below(3) == 0 && hangs(2) {
                        (self.draw)([x + dx, y - 2, z + dz], LEAF);
                    }
                }
            }
        }
    }

    /// Draws the branch of a cherry from a place at the trunk, and the leaves at its end.
    fn cherry_branch(&mut self, height: i32, way: usize, from: i32, is_long: bool) {
        let to = height - 1 - self.random.below(2) as i32;
        let is_long = is_long || to < from;
        let long = 2 + self.random.below(3) as i32 + i32::from(is_long);
        let way = WAYS[way];
        let (mut out, mut y) = (0, from);
        let place = |out: i32, y: i32| [way[0] * out, y, way[1] * out];
        for _ in 0..1 + i32::from(is_long) {
            out += 1;
            (self.draw)(place(out, y), along(way));
        }
        while (out, y) != (long, to) {
            let (up, left) = ((to - y).abs(), (long - out).abs());
            let goes_up = self.random.below((up + left) as u32) < up as u32;
            let log = match goes_up {
                true => {
                    y += (to - y).signum();
                    UPRIGHT
                }
                false => {
                    out += (long - out).signum();
                    along(way)
                }
            };
            (self.draw)(place(out, y), log);
        }
        self.cherry_crown(place(out, y + 1));
    }

    #[inline(never)]
    fn cherry(&mut self, height: i32) {
        let first = height - 4 - self.random.below(2) as i32;
        let second = height - 5;
        let second = second + i32::from(second >= first);
        let branches = 1 + self.random.below(3);
        let trunk = match branches {
            1 => first + 1,
            2 => first.max(second) + 1,
            _ => height,
        };
        self.trunk(trunk);
        if branches == 3 {
            self.cherry_crown([0, trunk, 0]);
        }
        let way = self.way();
        self.cherry_branch(height, way, first, first < trunk - 1);
        if branches > 1 {
            self.cherry_branch(height, (way + 2) % 4, second, second < trunk - 1);
        }
    }

    /// Draws a large oak without the `blocked` limbs, which are noted as one bit for each layer.
    #[inline(never)]
    fn large(&mut self, height: i32, blocked: u32) {
        let tall = height + 2;
        let highest = tall - 5;
        let trunk = trunk_of_large(tall);
        self.trunk(trunk + 1);
        for layer in (-1..=highest).rev() {
            // The highest leaves are right above the trunk.
            let (end, start) = match layer == -1 {
                true => ([0, highest, 0], trunk),
                false => match limb(&mut self.random, tall, layer) {
                    Some(limb) => limb,
                    None => continue,
                },
            };
            let is_blocked = layer >= 0 && blocked >> layer & 1 == 1;
            // Those that start close to the ground are left out.
            if is_blocked || (start as f32) < tall as f32 * 0.2 {
                continue;
            }
            let base = [0, start, 0];
            if base != end {
                for place in line(base, end) {
                    let [x, z] = [place[0].abs(), place[2].abs()];
                    let log = match x.max(z) {
                        0 => UPRIGHT,
                        most if most == x => ALONG_X,
                        _ => ALONG_Z,
                    };
                    (self.draw)(place, log);
                }
            }
            for y in 0..=4 {
                let radius = if y == 0 || y == 4 { 2 } else { 3 };
                self.layer([end[0], end[1] + y, end[2]], radius, false, Edge::Ball);
            }
        }
    }

    /// A trunk of two by two blocks, which ends with a single one.
    fn thick_trunk(&mut self, height: i32) {
        self.trunk(height);
        for y in 0..height - 1 {
            for [x, z] in [[1, 0], [1, 1], [0, 1]] {
                (self.draw)([x, y, z], UPRIGHT);
            }
        }
    }

    /// Draws a giant spruce. Whether a layer is `even` in the world decides about its width.
    #[inline(never)]
    fn giant(&mut self, height: i32, layers: i32, is_even: impl Fn(i32) -> bool) {
        self.thick_trunk(height);
        let mut last = 0;
        for y in height - layers..=height {
            let depth = height - y;
            let radius = (depth * 7) / (layers * 2);
            let wider = i32::from(depth > 0 && radius == last && is_even(y));
            self.layer([0, y, 0], radius + wider, true, Edge::Circle);
            last = radius;
        }
    }

    /// Draws round layers that get wider further down, and the vines that hang from them.
    fn hanging_crown(&mut self, top: Place, radius: i32, layers: i32, is_thick: bool) {
        const LONGEST: i32 = 5;
        for down in 0..layers {
            let middle = [top[0], top[1] - down, top[2]];
            self.layer(middle, radius + down, is_thick, Edge::Circle);
        }
        let wide = i32::from(is_thick);
        let has_leaf = |[x, down, z]: Place| {
            let radius = radius + down;
            let [ax, az] = [x, z].map(|c| c.abs().min((c - wide).abs()));
            down < layers && ax + az < 7 && ax * ax + az * az <= radius * radius
        };
        for down in 0..layers {
            let reach = radius + down;
            for x in -reach..=reach + wide {
                for z in -reach..=reach + wide {
                    if !has_leaf([x, down, z]) {
                        continue;
                    }
                    for (side, way) in (HANGING..).zip(WAYS) {
                        if self.random.below(4) > 0 {
                            continue;
                        }
                        let (x, z) = (x + way[0], z + way[1]);
                        let places = (down..down + LONGEST).map(|down| [x, down, z]);
                        for [_, down, _] in places.take_while(|&place| !has_leaf(place)) {
                            (self.draw)([top[0] + x, top[1] - down, top[2] + z], side);
                        }
                    }
                }
            }
        }
    }

    #[inline(never)]
    fn jungle(&mut self, height: i32) {
        self.thick_trunk(height);
        for y in 0..height {
            for (side, way) in (HANGING..).zip(WAYS) {
                for along in 0..=1 {
                    // Two blocks away to the south and east, and one to the north and west.
                    let [x, z] = [0, 1].map(|i: usize| match way[i] {
                        0 => along,
                        c => (3 * c + 1) / 2,
                    });
                    if self.random.below(3) > 0 {
                        (self.draw)([x, y, z], side);
                    }
                }
            }
        }
        self.hanging_crown([0, height, 0], 3, 3, true);
        let mut y = height - 2 - self.random.below(4) as i32;
        while y > height / 2 {
            let way = Turn(self.random.below(1 << 16) as u16).way();
            let out = |long: i32| way.map(|c| (1.5 + c * long as f32) as i32);
            for long in 0..5 {
                let [x, z] = out(long);
                let y = y - 3 + long / 2;
                (self.draw)([x, y, z], UPRIGHT);
                for (side, way) in (HANGING..).zip(WAYS) {
                    if self.random.below(3) > 0 {
                        (self.draw)([x + way[0], y, z + way[1]], side);
                    }
                }
            }
            let [x, z] = out(4);
            let layers = 2 + self.random.below(2) as i32;
            self.hanging_crown([x, y, z], 1, layers, false);
            y -= 2 + self.random.below(4) as i32;
        }
    }

    #[inline(never)]
    fn azalea(&mut self, height: i32) {
        const LOWEST_LEAVES: i32 = 3;
        let way = WAYS[self.way()];
        let (mut x, mut z) = (0, 0);
        let top = height - 1;
        let bend = 1 + self.random.below(2) as i32;
        for i in 0..=top + 1 + bend {
            let moves = match i <= top {
                true => i + 1 >= top + self.random.below(2) as i32,
                false => i > top + 1,
            };
            if moves {
                (x, z) = (x + way[0], z + way[1]);
            }
            let y = i.min(top + 1);
            (self.draw)([x, y, z], UPRIGHT);
            let leaves = if i >= LOWEST_LEAVES { 50 } else { 0 };
            for _ in 0..leaves {
                let mut off =
                    |most| self.random.below(most) as i32 - self.random.below(most) as i32;
                let place = [x + off(3), y + off(2), z + off(3)];
                let is_blossom = self.random.below(4) == 0;
                (self.draw)(place, if is_blossom { BLOSSOM } else { LEAF });
            }
        }
    }

    #[inline(never)]
    fn poplar(&mut self, height: i32) {
        let bare = height - 4;
        self.trunk(height);
        let mut ways = WAYS;
        for i in 0..1 + self.random.below(4) {
            ways.swap(i as usize, (i + self.random.below(4 - i)) as usize);
            let way = ways[i as usize];
            (self.draw)([way[0], bare - 1, way[1]], along(way));
        }
        let radius = match self.random.below(12) {
            0..5 => 4,
            5..10 => 5,
            10 => 6,
            _ => 7,
        };
        let is_mirrored = self.random.below(2) == 0;
        let layers = 5 + self.random.below(2) as i32;
        for y in -1..layers {
            let radius = match layers - y {
                1 => radius - 2,
                2 | 3 => radius - 1,
                _ if y == 0 => radius - 1,
                _ if y == -1 => (radius - 2).clamp(1, 2),
                _ => radius,
            };
            let edge = Edge::Slanted {
                is_mirrored,
                is_small: layers - y <= 2,
            };
            if layers - y == 4 {
                // Logs reach into the widest layer.
                for way in WAYS {
                    for long in 1..=radius - 4 {
                        let [x, z] = way.map(|c| c * long);
                        (self.draw)([x, bare + y, z], along(way));
                    }
                }
            }
            self.layer([0, bare + y, 0], radius, false, edge);
        }
        // Shelf mushrooms at the bottom of some trunks, on two sides of it.
        if self.random.below(10) < 4 {
            let side = self.way();
            let mut last = None;
            for y in 0..4 {
                let sides = [side, (side + 1) % 4];
                let new = sides.into_iter().find(|&side| {
                    self.random.below(4) == 0 && last != Some(side) // never above each other
                });
                if let Some(side) = new {
                    let [x, z] = WAYS[side];
                    (self.draw)([x, y, z], HANGING + self.random.below(2) as u8);
                }
                last = new;
            }
        }
    }

    #[inline(never)]
    fn mushroom(&mut self, height: i32, is_dome: bool) {
        self.trunk(height);
        match is_dome {
            true => {
                self.layer([0, height, 0], 1, false, Edge::Full);
                for y in height - 3..height {
                    for [wx, wz] in WAYS {
                        for side in -1..=1 {
                            let place = [wx * 2 + wz * side, y, wz * 2 + wx * side];
                            (self.draw)(place, LEAF);
                        }
                    }
                }
            }
            false => self.layer([0, height, 0], 3, false, Edge::Cut),
        }
    }

    /// A fungus of the Nether: a hat with a soft edge that lights shine through. Vines hang from
    /// the crimson one.
    #[inline(never)]
    fn fungus(&mut self, height: i32, has_vines: bool) {
        const MOST: i32 = 3;
        const WIDE: i32 = 2 * MOST + 1;
        self.trunk(height);
        let hat = (5 + self.random.below(1 + height as u32 / 3) as i32).min(height);
        let start = height - hat;
        // The height of the last block in each column.
        let mut last = [-1i8; (WIDE * WIDE) as usize];
        for y in start..=height {
            let radius: i32 = if hat > 8 && y < start + 4 {
                3
            } else if y < height - self.random.below(3) as i32 {
                2
            } else {
                1
            };
            for x in -radius..=radius {
                for z in -radius..=radius {
                    let edges = u8::from(x.abs() == radius) + u8::from(z.abs() == radius);
                    let is_inside = edges == 0 && y != height;
                    let last = &mut last[((z + MOST) * WIDE + x + MOST) as usize];
                    // In thousandths: lights, the hat itself, and vines below it.
                    let chances = match edges {
                        _ if y < start + 3 && is_inside => continue,
                        // The edge below the rest goes straight down where it began.
                        _ if y < start + 3 && y > start && i32::from(*last) == y - 1 => {
                            [0, 1000, 0]
                        }
                        _ if y < start + 3 => [0, 150, 91],
                        _ if is_inside => [100, 200, 100],
                        2 => [10, 700, 83],
                        _ => [0, 980, 70], // and very few lights
                    };
                    let [light, block, vines] = chances;
                    if self.random.below(1000) < light {
                        (self.draw)([x, y, z], BLOSSOM);
                        *last = y as i8;
                        continue;
                    }
                    if self.random.below(1000) >= block {
                        continue;
                    }
                    (self.draw)([x, y, z], LEAF);
                    let space = y - 1 - i32::from(*last);
                    *last = y as i8;
                    if has_vines && space > 0 && (x, z) != (0, 0) && self.random.below(1000) < vines
                    {
                        let long = 1 + self.random.below(5) as i32;
                        let long = long * if self.random.below(7) == 0 { 2 } else { 1 };
                        let long = (long + 1).min(space);
                        for part in 1..=long {
                            let kind = u8::from(part == long);
                            (self.draw)([x, y - part, z], HANGING + kind);
                        }
                    }
                }
            }
        }
    }
}

/// A tree that is growing.
#[derive(Clone, Copy)]
pub(crate) struct Tree {
    kind: &'static Kind,
    /// Where its lowest log is, or the most north-western one of four.
    at: Pos,
    height: i32,
    /// What everything else follows from.
    seed: u32,
    /// The limbs of a large oak that have no space.
    blocked: u32,
    /// The box around all of it, as seen from the lowest log.
    from: Place,
    to: Place,
    /// The next layer to build.
    next: i32,
}

impl Tree {
    fn is_thick(&self) -> bool {
        matches!(
            self.kind.shape,
            Shape::Broad | Shape::Giant(..) | Shape::Jungle
        )
    }

    fn is_mushroom(&self) -> bool {
        matches!(self.kind.shape, Shape::Dome | Shape::Plate)
    }

    fn place(&self, [x, y, z]: Place) -> Pos {
        Pos {
            x: self.at.x + x,
            y: self.at.y + y,
            z: self.at.z + z,
        }
    }

    /// Where a block is, as seen from the lowest log.
    fn seen(&self, at: Pos) -> Place {
        [at.x - self.at.x, at.y - self.at.y, at.z - self.at.z]
    }

    /// Whether there was a sapling in a place, or what it stood on.
    fn is_base(&self, [x, y, z]: Place) -> bool {
        let wide = i32::from(self.is_thick());
        y <= 0 && (0..=wide).contains(&x) && (0..=wide).contains(&z)
    }

    /// Tells all parts of the tree and the ground below it, some places more than once.
    #[inline(never)]
    fn draw(&self, draw: &mut dyn FnMut(Place, u8)) {
        if !self.is_mushroom() && self.kind.shape != Shape::Fungus {
            let wide = i32::from(self.is_thick());
            (0..=wide).for_each(|x| (0..=wide).for_each(|z| draw([x, -1, z], UPRIGHT)));
        }
        let random = Random::new(self.seed);
        let mut sketch = Sketch { random, draw };
        let height = self.height;
        match self.kind.shape {
            Shape::Round => sketch.round(height),
            Shape::Cone => sketch.cone(height),
            Shape::Flat => sketch.flat(height),
            Shape::Broad => sketch.broad(height),
            Shape::Cherry => sketch.cherry(height),
            Shape::Large => sketch.large(height, self.blocked),
            Shape::Giant(least, more) => {
                let layers = (least + sketch.random.below(more + 1)) as i32;
                sketch.giant(height, layers, |y| (self.at.y + y) & 1 == 0);
            }
            Shape::Jungle => sketch.jungle(height),
            Shape::Azalea => sketch.azalea(height),
            Shape::Poplar => sketch.poplar(height),
            Shape::Dome => sketch.mushroom(height, true),
            Shape::Plate => sketch.mushroom(height, false),
            Shape::Fungus => sketch.fungus(height, self.kind.leaves == NETHER_WART_BLOCK),
        }
    }

    /// The block that belongs in a place, for something from [`draw`](Self::draw).
    fn state(&self, at: Pos, part: u8) -> u16 {
        let place @ [x, y, z] = self.seen(at);
        let log = Block::of(self.kind.log);
        match part {
            UPRIGHT if y < 0 => match self.kind.shape {
                Shape::Azalea => ROOTED_DIRT,
                _ => DIRT,
            },
            UPRIGHT if self.is_mushroom() => {
                let state = log.with(self.kind.log, Property::Up, FALSE);
                log.with(state, Property::Down, FALSE)
            }
            LEAF if self.is_mushroom() => self.cap(place),
            UPRIGHT => self.kind.log,
            ALONG_X => log.with(self.kind.log, Property::Axis, 0),
            ALONG_Z => log.with(self.kind.log, Property::Axis, 2),
            LEAF => held(self.kind.leaves),
            BLOSSOM if self.kind.shape == Shape::Fungus => SHROOMLIGHT,
            BLOSSOM => held(FLOWERING_AZALEA_LEAVES),
            HANGING if self.kind.shape == Shape::Fungus => WEEPING_VINES_PLANT,
            _ if self.kind.shape == Shape::Fungus => {
                // It doesn't get any longer.
                Block::of(WEEPING_VINES).with(WEEPING_VINES, Property::Age, 25)
            }
            _ if self.kind.shape == Shape::Poplar => {
                let side = match (x, z) {
                    (1.., _) => Direction::East,
                    (..=-1, _) => Direction::West,
                    (_, 1..) => Direction::South,
                    _ => Direction::North,
                };
                let shelf = Block::of(SHELF_MUSHROOM);
                let state = shelf.with_facing(SHELF_MUSHROOM, side);
                shelf.with(state, Property::Age, part - HANGING)
            }
            _ => {
                // They hold on to what is on their other side.
                let sides = [
                    Property::West,
                    Property::North,
                    Property::East,
                    Property::South,
                ];
                let side = sides[usize::from(part - HANGING)];
                Block::of(VINE).with(VINE, side, TRUE)
            }
        }
    }

    /// A piece of the cap of a mushroom, which shows its colour only on the outside.
    fn cap(&self, [x, y, z]: Place) -> u16 {
        let is_dome = self.kind.shape == Shape::Dome;
        let is_edge = |along: i32, across: i32| match is_dome {
            true => along > 0,
            // At the cut corners, the piece beside them is an outer one as well.
            false => along == 3 || along == 2 && across.abs() == 3,
        };
        let block = Block::of(self.kind.leaves);
        let sides = [
            (Property::East, is_edge(x, z)),
            (Property::West, is_edge(-x, z)),
            (Property::South, is_edge(z, x)),
            (Property::North, is_edge(-z, x)),
            (Property::Up, !is_dome || y >= self.height - 1),
            (Property::Down, false),
        ];
        sides.iter().fold(self.kind.leaves, |state, &(side, is)| {
            block.with(state, side, if is { TRUE } else { FALSE })
        })
    }

    /// How much space there has to be to all sides in some layer.
    fn space(&self, y: i32) -> i32 {
        let [low, near, far] = self.kind.space;
        match self.kind.shape {
            Shape::Broad if y >= self.height - 1 => 2,
            Shape::Dome if (self.height - 3..=self.height).contains(&y) => 2,
            _ if y < low => near,
            _ => far,
        }
    }

    /// Plans a tree whose lowest log is in some place. `None` if it has not enough space.
    #[inline(never)]
    fn plan<F: Flash>(
        kind: &'static Kind,
        at: Pos,
        world: &mut World<F>,
        random: &mut Random,
    ) -> Result<Option<Self>, Failed> {
        const LOWEST_LARGE: i32 = 4;
        let [least, more, even_more] = kind.height;
        let height = least + random.below(more + 1) + random.below(even_more + 1);
        let mut tree = Self {
            kind,
            at,
            height: height as i32,
            seed: random.below(u32::MAX),
            blocked: 0,
            from: [0; 3],
            to: [0; 3],
            next: 0,
        };
        let is_mushroom = tree.is_mushroom();
        let is_fungus = kind.shape == Shape::Fungus;
        if (is_mushroom || is_fungus) && random.below(12) == 0 {
            tree.height *= 2;
        }

        // The check goes one layer higher than the trunk.
        let layers = tree.height + 1 + i32::from(!is_mushroom);
        let reach = (0..layers).fold(0, |most, y| most.max(tree.space(y)));
        let corner = tree.place([-reach, 0, -reach]);
        let size = [2 * reach + 1, layers, 2 * reach + 1];
        let space = world.survey(corner, size, &|state| {
            let block = Block::of(state);
            let is_free = match is_mushroom {
                true => state == AIR || block.get(state, Property::Steps).is_some(),
                false => block.has(flags::GIVES_WAY) || block.has(flags::LOG),
            };
            u8::from(is_free)
        })?;
        let is_open = |y: i32| {
            let reach = tree.space(y);
            let mut places =
                (-reach..=reach).flat_map(|x| (-reach..=reach).map(move |z| [x, y, z]));
            places.all(|place| tree.is_base(place) || space.get(tree.place(place)) == 1)
        };
        if is_fungus {
            // It doesn't ask for space.
        } else if let Some(blocked) = (0..layers).find(|&y| !is_open(y)) {
            let left = blocked - 2;
            if kind.shape != Shape::Large || left < LOWEST_LARGE {
                return Ok(None);
            }
            tree.height = tree.height.min(left);
        }
        if !tree.place([0, tree.height + 1, 0]).is_in_world() {
            return Ok(None);
        }
        if kind.shape == Shape::Large {
            tree.blocked = tree.blocked_limbs(world);
        }

        let (mut from, mut to) = ([0; 3], [0; 3]);
        tree.draw(&mut |place, _| {
            from = [0, 1, 2].map(|i| place[i].min(from[i]));
            to = [0, 1, 2].map(|i| place[i].max(to[i]));
        });
        Ok(Some(Self {
            from,
            to,
            next: from[1],
            ..tree
        }))
    }

    /// Finds the limbs of a large oak that something is in the way of, as one bit for each layer.
    #[inline(never)]
    fn blocked_limbs<F: Flash>(&self, world: &mut World<F>) -> u32 {
        /// There has to be space for the leaves as well.
        const LEAVES: i32 = 5;
        let tall = self.height + 2;
        let mut random = Random::new(self.seed);
        let mut blocked = 0;
        for layer in (0..=tall - LEAVES).rev() {
            let Some((end, start)) = limb(&mut random, tall, layer) else {
                continue;
            };
            let top = [end[0], end[1] + LEAVES, end[2]];
            let mut places = line([0, start, 0], end).chain(line(end, top));
            let is_free = places.all(|place| {
                let block = Block::of(world.block(self.place(place)));
                self.is_base(place) || block.has(flags::GIVES_WAY) || block.has(flags::LOG)
            });
            blocked |= u32::from(!is_free) << layer;
        }
        blocked
    }
}

/// Whether trees and mushrooms can stand on a block, which giant spruces turn into podzol.
fn is_soil(state: u16) -> bool {
    matches!(
        Block::of(state).default,
        DIRT | COARSE_DIRT
            | ROOTED_DIRT
            | MUD
            | MUDDY_MANGROVE_ROOTS
            | MOSS_BLOCK
            | PALE_MOSS_BLOCK
            | GRASS_BLOCK
            | PODZOL
            | MYCELIUM
    )
}

impl<F: Flash> Game<'_, F> {
    /// Lets a tree grow from a sapling or a huge mushroom from a small one, if there is space for
    /// it. Returns whether it does.
    ///
    /// On its own, because it needs a lot of the stack.
    #[inline(never)]
    pub(crate) fn plant(&mut self, at: Pos, sapling: u16) -> Result<bool, Failed> {
        if self.later.tree.is_some() {
            return Ok(false); // one after the other
        }
        let mut is_same = |x: i32, z: i32| {
            let at = Pos {
                x: at.x + x,
                z: at.z + z,
                ..at
            };
            Block::of(self.world.block(at)).default == sapling
        };
        let corners = [(0, 0), (0, -1), (-1, 0), (-1, -1)];
        let square = corners.into_iter().find(|&(x, z)| {
            [(0, 0), (1, 0), (0, 1), (1, 1)]
                .iter()
                .all(|(dx, dz)| is_same(x + dx, z + dz))
        });
        let Some(kind) = kind_of(sapling, square.is_some(), &mut self.random) else {
            return Ok(false);
        };
        let is_thick = matches!(kind.shape, Shape::Broad | Shape::Giant(..) | Shape::Jungle);
        let (x, z) = square.filter(|_| is_thick).unwrap_or((0, 0));
        let at = Pos {
            x: at.x + x,
            z: at.z + z,
            ..at
        };
        if matches!(kind.shape, Shape::Dome | Shape::Plate)
            && !is_soil(self.world.block(at.next(Direction::Down)))
        {
            return Ok(false);
        }
        let Some(tree) = Tree::plan(kind, at, &mut self.world, &mut self.random)? else {
            return Ok(false);
        };
        self.build_tree(tree)?;
        Ok(true)
    }

    /// Goes on with a tree that was started in an earlier tick.
    pub(crate) fn go_on_with(&mut self, tree: Tree) -> Result<(), Failed> {
        match tree.next <= tree.to[1] {
            true => self.build_tree(tree),
            false => self.spread_podzol(&tree),
        }
    }

    /// Builds the next slice of a tree.
    #[inline(never)]
    fn build_tree(&mut self, mut tree: Tree) -> Result<(), Failed> {
        const FREE: u8 = 1;
        const SOIL: u8 = 2;
        let wide = [0, 2].map(|i: usize| tree.to[i] - tree.from[i] + 1);
        let layers = (SLICE / (wide[0] * wide[1])).clamp(1, tree.to[1] - tree.next + 1);
        let corner = tree.place([tree.from[0], tree.next, tree.from[2]]);
        let size = [wide[0], layers, wide[1]];
        let is_mushroom = tree.is_mushroom();
        let mut space = self.world.survey(corner, size, &|state| {
            let block = Block::of(state);
            match block.default {
                GRASS_BLOCK | FARMLAND | MYCELIUM => SOIL,
                // Mushrooms grow into nearly the same things.
                SHELF_MUSHROOM if is_mushroom => 0,
                _ => u8::from(block.has(flags::GIVES_WAY)) * FREE,
            }
        })?;
        let groups = match tree.kind.shape {
            Shape::Jungle => 4,
            Shape::Poplar | Shape::Fungus => 3,
            _ => 2,
        };
        for group in 0..groups {
            let first = group * KINDS + 1;
            let mut plan = Grid::new(corner, size);
            tree.draw(&mut |place, part| {
                if !(first..first + KINDS).contains(&part) {
                    return;
                }
                let at = tree.place(place);
                let is_free = match place[1] {
                    -1 => tree.kind.shape == Shape::Azalea || space.get(at) == SOIL,
                    _ => space.get(at) == FREE || tree.is_base(place) && part == UPRIGHT,
                };
                if is_free && plan.get(at) == 0 && at.is_in_world() {
                    plan.set(at, part - first + 1);
                }
            });
            plan.iter().for_each(|(at, _)| space.set(at, 0));
            self.put_all(&plan, &|at, number| tree.state(at, number - 1 + first))?;
        }
        tree.next += layers;
        if tree.next <= tree.to[1] || matches!(tree.kind.shape, Shape::Giant(..)) {
            self.later.tree = Some(tree);
        }
        Ok(())
    }

    fn put_all(&mut self, grid: &Grid, state: &dyn Fn(Pos, u8) -> u16) -> Result<(), Failed> {
        self.world.fill_with(grid, state)?;
        self.show_with(grid, state);
        Ok(())
    }

    /// Turns the ground around a giant spruce into podzol.
    #[inline(never)]
    fn spread_podzol(&mut self, tree: &Tree) -> Result<(), Failed> {
        /// How far it can get from the most north-western log, to the north or west.
        const REACH: i32 = 5;
        const WIDE: i32 = 13;
        const LAYERS: i32 = 6;
        const OPEN: u8 = 1;
        const SOIL: u8 = 2;
        let corner = tree.place([-REACH, -3, -REACH]);
        // Round spots, as one bit for each place in each row.
        let mut spots = [0u16; WIDE as usize];
        let mut spot = |x: i32, z: i32| {
            for dz in -2..=2i32 {
                let row = if dz.abs() == 2 { 0b01110 } else { 0b11111 };
                let Ok(z) = usize::try_from(z + dz + REACH) else {
                    continue;
                };
                if let Some(spots) = spots.get_mut(z) {
                    *spots |= ((row << (x + REACH)) >> 2) as u16;
                }
            }
        };
        for (x, z) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            for (dx, dz) in [(-1, -1), (2, -1), (-1, 2), (2, 2)] {
                spot(x + dx, z + dz);
            }
            for _ in 0..5 {
                let [dx, dz] = [(); 2].map(|_| self.random.below(8) as i32);
                if dx % 7 == 0 || dz % 7 == 0 {
                    spot(x + dx - 3, z + dz - 3);
                }
            }
        }
        let ground = self
            .world
            .survey(corner, [WIDE, LAYERS, WIDE], &|state| match state {
                AIR => OPEN,
                _ if is_soil(state) => SOIL,
                _ => 0,
            })?;
        let mut plan = Grid::new(corner, [WIDE, LAYERS, WIDE]);
        for (z, row) in (-REACH..).zip(spots) {
            for x in (-REACH..WIDE - REACH).filter(|x| row >> (x + REACH) & 1 == 1) {
                for y in (-3..=2).rev() {
                    let at = tree.place([x, y, z]);
                    match ground.get(at) {
                        SOIL => plan.set(at, 1),
                        OPEN => continue,
                        _ if y >= 0 => continue,
                        _ => {}
                    }
                    break;
                }
            }
        }
        self.put_all(&plan, &|_, _| PODZOL)
    }
}
