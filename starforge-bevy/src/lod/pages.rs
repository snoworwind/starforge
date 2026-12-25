//! Immutable surface database inside Bevy's resident geometry slabs.
//! All addresses are relative to the tile. The allocator can relocate or
//! retire the whole page without patching a second GPU buffer or a CPU map.
use super::*;
use world::lod_cache::outer::Feature;
const MAX_INSTANCES: usize = 48;
const MAX_PAGES: usize = 32;
#[derive(Clone, Copy)]
struct Object {
    lo: Vec3,
    hi: Vec3,
    rgb: [f32; 3],
    tree: bool,
    priority: u32,
}
impl Object {
    fn center(self) -> Vec3 {
        (self.lo + self.hi) * 0.5
    }
    fn octant(self, bit: u32) -> usize {
        let v = self.center().floor().as_ivec3();
        (((v.x >> bit) & 1) | (((v.y >> bit) & 1) << 1) | (((v.z >> bit) & 1) << 2)) as usize
    }
}
#[derive(Default)]
pub(super) struct Pages {
    objects: Vec<Object>,
    // A virtual page spans 4x4 chunks. Zero denotes an unobserved texel.
    pixels: std::collections::BTreeMap<usize, [u16; 16]>,
}
fn texel(rgb: [f32; 3]) -> u16 {
    // Exact integers in a binary16 channel. 4/4/3 bits in sqrt space.
    let q = |c: f32, n: f32| (c.clamp(0., 1.).sqrt() * n).round() as u16;
    (q(rgb[0], 15.) | q(rgb[1], 15.) << 4 | q(rgb[2], 7.) << 8).max(1)
}
impl Pages {
    pub(super) fn paint(&mut self, key: LodSectionKey, x: i32, z: i32, color: [f32; 3]) {
        let side = 1usize << key.level;
        let x = x.rem_euclid(side as i32) as usize;
        let z = z.rem_euclid(side as i32) as usize;
        self.pixels.entry(z / 4 * (side / 4) + x / 4).or_default()[z % 4 * 4 + x % 4] =
            texel(color);
    }
    pub(super) fn object(
        &mut self,
        x: i32,
        z: i32,
        f: Feature,
        rgb: [f32; 3],
        ground: u16,
        tree: bool,
    ) {
        let bottom = if f.bottom == 0 && !tree {
            ground.min(f.top).saturating_sub(6)
        } else if tree {
            f.bottom.min(f.top.saturating_sub(2))
        } else {
            f.bottom
        };
        let lo = Vec3::new(
            (x * 16 + f.lo[0] as i32) as f32,
            bottom as f32,
            (z * 16 + f.lo[1] as i32) as f32,
        );
        let hi = Vec3::new(
            (x * 16 + 1 + f.hi[0] as i32) as f32,
            f.top as f32 + 0.99,
            (z * 16 + 1 + f.hi[1] as i32) as f32,
        );
        let size = hi - lo;
        let area = (size.x * size.z + (size.x + size.z) * size.y) as u32;
        let priority = (area + u32::from(f.top.saturating_sub(ground))).min(65535) << 16
            | (hash_u32(x, z, f.top.into()) & 65535);
        if self.objects.len() >= 2 * MAX_INSTANCES {
            self.objects
                .select_nth_unstable_by_key(MAX_INSTANCES, |v| std::cmp::Reverse(v.priority));
            self.objects.truncate(MAX_INSTANCES);
        }
        self.objects.push(Object {
            lo,
            hi,
            rgb,
            tree,
            priority,
        });
    }
    pub(super) fn append(
        mut self,
        level: u8,
        coarse: &[[f32; 4]],
        pos: &mut Vec<[f32; 3]>,
        normal: &mut Vec<[f32; 3]>,
        color: &mut Vec<[f32; 4]>,
        indices: &mut Vec<u32>,
    ) {
        let objects = &mut self.objects;
        if objects.len() > MAX_INSTANCES {
            objects.select_nth_unstable_by_key(MAX_INSTANCES, |v| std::cmp::Reverse(v.priority));
            objects.truncate(MAX_INSTANCES);
        }
        // Keep neighbouring instances in the same meshlet.
        objects.sort_unstable_by_key(|o| {
            (0..level + 4)
                .rev()
                .fold(0usize, |k, b| k * 8 + o.octant(b.into()))
        });
        for o in objects.iter() {
            let id = pos.len() as u32;
            pos.extend([o.lo.to_array(), o.hi.to_array()]);
            let [r, g, b] = o.rgb;
            color.extend([[r * 0.5, g * 0.5, b * 0.5, 1.], [r, g, b, 1.]]);
            shape_faces(indices, id, if o.tree { 2 } else { 6 });
        }
        let root = pos.len();
        if !objects.is_empty() {
            let mut ids = (0..objects.len()).collect::<Vec<_>>();
            let mut nodes = vec![Node::default()];
            split(objects, &mut ids, &mut nodes, 0, i32::from(level) + 3);
            for n in nodes {
                pos.push(objects[n.rep].center().to_array());
                color.push([n.mask as f32, n.first as f32, n.shift as f32, n.rep as f32]);
            }
        }
        let table = pos.len();
        let width = 1usize << (level - 2);
        if !self.pixels.is_empty() {
            let mut pages = self.pixels.into_iter().collect::<Vec<_>>();
            if pages.len() > MAX_PAGES {
                pages.select_nth_unstable_by_key(MAX_PAGES, |(i, p)| {
                    (std::cmp::Reverse(p.iter().filter(|&&c| c != 0).count()), *i)
                });
                pages.truncate(MAX_PAGES);
            }
            color.resize(table + width * width / 4, [0.; 4]);
            // Identical pages share the same physical texels.
            let mut slots = std::collections::HashMap::new();
            for (id, page) in pages {
                let offset = *slots.entry(page).or_insert_with(|| {
                    let start = color.len() - table;
                    for row in page.as_chunks::<4>().0 {
                        color.push(std::array::from_fn(|i| row[i] as f32));
                    }
                    start
                });
                color[table + id / 4][id % 4] = offset as f32;
            }
        }
        // Permanently resident parent mip. Pages with no observations,
        // spilled pages and minified samples resolve here without IO.
        for z in 1..=16 {
            for x in (1..=16).step_by(4) {
                color.push(std::array::from_fn(|j| {
                    let [r, g, b, _] = coarse[z * 18 + x + j];
                    texel([r, g, b]) as f32
                }));
            }
        }
        let end = color.len();
        color.push([
            (end - root) as f32,
            (end - table) as f32,
            width as f32,
            -1. - objects.len() as f32,
        ]);
        pos.resize(color.len(), pos[0]);
        normal.resize(color.len(), [0., 1., 0.]);
    }
}
#[derive(Clone, Copy, Default)]
struct Node {
    mask: u8,
    first: usize,
    shift: u32,
    rep: usize,
}
// Compress unary paths. Each internal node stores one real representative
// plus a mask and contiguous child range, with at most 2N-1 nodes total.
fn split(objects: &[Object], ids: &mut [usize], nodes: &mut Vec<Node>, slot: usize, mut bit: i32) {
    let rep = *ids.iter().max_by_key(|&&i| objects[i].priority).unwrap();
    nodes[slot].rep = rep;
    while bit >= 0 {
        let oct = |i: usize| objects[i].octant(bit as u32);
        let mask = ids.iter().fold(0u8, |m, &i| m | 1 << oct(i));
        if mask.count_ones() > 1 {
            let first = nodes.len();
            nodes[slot] = Node {
                mask,
                first,
                shift: bit as u32,
                rep,
            };
            nodes.resize(first + mask.count_ones() as usize, Node::default());
            for (j, group) in ids.chunk_by_mut(|a, b| oct(*a) == oct(*b)).enumerate() {
                split(objects, group, nodes, first + j, bit - 1);
            }
            break;
        }
        bit -= 1;
    }
}

#[cfg(test)]
pub(crate) fn probe() -> Vec<u32> {
    let mut pages = Pages::default();
    let key = LodSectionKey {
        level: 5,
        x: -1,
        z: -1,
        ..default()
    };
    pages.paint(key, -32, -32, [1., 0., 0.]);
    pages.paint(key, -28, -32, [1., 0., 0.]);
    for i in 0..8 {
        let lo = Vec3::new(
            -16. + (i & 1) as f32 * 8.,
            (i & 2) as f32 * 4.,
            -16. + (i & 4) as f32 * 2.,
        );
        pages.objects.push(Object {
            lo,
            hi: lo + Vec3::splat(2.),
            rgb: [1.; 3],
            priority: i,
            tree: true,
        });
    }
    let mut p = vec![[0.; 3]];
    let mut n = vec![[0., 1., 0.]];
    let mut c = vec![[1.; 4]];
    let mut indices = vec![];
    pages.append(
        5,
        &[[0., 1., 0., 1.]; 324],
        &mut p,
        &mut n,
        &mut c,
        &mut indices,
    );
    // 1 anchor, 16 endpoints, 9 nodes, 16 table rows, one deduplicated
    // physical page and 64 coarse rows precede the directory.
    assert_eq!(c[110], [93., 84., 8., -9.]);
    assert_eq!(c[17], [255., 1., 3., 7.]);
    let mut m = finish_mesh(p, n, c, indices).unwrap();
    prepare_grid(&mut m);
    resident_quads(&mut m);
    for (i, op) in m.indices().unwrap().iter().step_by(4).enumerate() {
        assert_eq!(op, 0xc000 | (i / 2) << 3 | (6 + i % 2));
    }
    pack_attributes(&mut m);
    let bytes = m.create_packed_vertex_buffer_data();
    assert_eq!(bytes.len(), m.count_vertices() * 24);
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&b| u32::from_le_bytes(b))
        .collect()
}

#[test]
fn resident_octants_and_deduplicated_texture() {
    probe();
}
