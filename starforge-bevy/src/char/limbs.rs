use super::*;

pub(super) struct Limbs {
    pub sleeve: JointMesh,
    pub thigh: JointMesh,
    pub shin: JointMesh,
    pub boot: JointMesh,
    pub arms: [JointMesh; 2],
}

fn mesh(v: Vox) -> JointMesh {
    let mut m = JointMesh::default();
    v.finish(&mut m);
    m
}

// Square cut with a single missing thread at the outside corners.
fn hem(v: &mut Vox, c: Color, [x, y, z]: [i32; 3], [w, h, d]: [i32; 3]) {
    v.fill(c, [x + 1, y, z], [w - 1, h, d]);
    v.fill(c, [x, y, z + 1], [w, h, d - 1]);
}

fn sleeve(p: &Palette, role: NpcRole) -> JointMesh {
    let mut v = Vox::default();
    let light = p.coat.mix(&enamel(0xffeac8), 0.16);
    let deep = p.coat.mix(&p.dark, 0.28);
    let tape = match role {
        NpcRole::Miner | NpcRole::Engineer => p.role,
        _ => p.trim,
    };
    hem(&mut v, deep, [-4, -13, -4], [4, 1, 4]);
    hem(&mut v, p.coat, [-4, -10, -4], [4, 2, 4]);
    hem(&mut v, light, [-4, 1, -4], [4, 2, 4]);
    v.fill(p.coat, [-3, 1, -3], [3, 2, 3]);
    // Woven band and an embroidered tab on each outside face.
    hem(&mut v, tape, [-4, -5, -4], [4, -3, 4]);
    for x in [-4, 3] {
        v.fill(deep, [x, -7, -2], [x + 1, -2, 2]);
        v.fill(p.role, [x, -5, -1], [x + 1, -3, 1]);
    }
    v.fill(light, [-3, -9, 3], [1, -8, 4]);
    v.fill(deep, [0, -10, 3], [3, -9, 4]);
    v.fill(p.coat, [-3, -11, 3], [-1, -10, 4]);
    v.fill(deep, [-3, -12, -4], [3, -8, -3]);
    mesh(v)
}

fn thigh(p: &Palette) -> JointMesh {
    let mut v = Vox::default();
    let fold = p.pants.mix(&p.dark, 0.36);
    let worn = p.pants.mix(&enamel(0xffecd0), 0.105);
    hem(&mut v, fold, [-5, -16, -4], [5, 1, 5]);
    hem(&mut v, p.pants, [-5, -12, -5], [5, 1, 5]);
    // Overlapping pocket flaps, fastened with oxidised brass.
    for x in [-5, 4] {
        v.fill(fold, [x, -11, -3], [x + 1, -4, 3]);
        v.fill(p.pants, [x, -10, -2], [x + 1, -6, 3]);
        v.fill(worn, [x, -6, -3], [x + 1, -4, 3]);
        v.dot(enamel(0xb58b52), [x, -6, 0]);
    }
    v.fill(fold, [-4, -11, 4], [-1, -10, 5]);
    v.fill(worn, [-3, -12, 4], [1, -11, 5]);
    v.fill(p.pants, [0, -14, 4], [4, -12, 5]);
    v.fill(worn, [-2, -15, 4], [2, -14, 5]);
    mesh(v)
}

fn shin(p: &Palette, role: NpcRole) -> JointMesh {
    let mut v = Vox::default();
    let fold = p.pants.mix(&p.dark, 0.26);
    let leather = p.boots.mix(&enamel(0xac6641), 0.38);
    let cuff = match role {
        NpcRole::Miner | NpcRole::Botanist => -5,
        _ => -8,
    };
    hem(&mut v, fold, [-4, -14, -4], [4, 1, 4]);
    hem(&mut v, p.pants, [-4, cuff, -4], [4, 0, 4]);
    // Reinforced cloth over the knee, tucked trousers above the gaiter.
    hem(&mut v, fold, [-4, -4, 2], [4, 1, 5]);
    v.fill(p.pants.mix(&p.trim, 0.09), [-3, -3, 4], [3, 0, 5]);
    v.fill(fold, [-3, cuff + 1, 3], [1, cuff + 2, 4]);
    hem(&mut v, p.boots, [-4, -14, -4], [4, cuff, 4]);
    hem(&mut v, leather, [-5, cuff - 2, -5], [5, cuff, 5]);
    v.fill(p.dark, [-2, cuff - 2, 4], [2, cuff, 5]);
    v.fill(enamel(0xd3a862), [-1, cuff - 2, 4], [1, cuff, 5]);
    mesh(v)
}

fn boot(p: &Palette) -> JointMesh {
    let mut v = Vox::default();
    let rubber = p.boots.mix(&enamel(0x171e29), 0.60);
    let leather = p.boots.mix(&enamel(0xae6a43), 0.38);
    let worn = leather.mix(&enamel(0xffcb8b), 0.25);
    // Split tread, low toe cap and a raised tongue with flat laces.
    hem(&mut v, rubber, [-5, -2, -5], [5, 0, 8]);
    v.cut([-5, -2, -1], [5, -1, 1]);
    hem(&mut v, p.boots, [-5, 0, -5], [5, 3, 8]);
    hem(&mut v, leather, [-5, 2, -5], [5, 5, 5]);
    hem(&mut v, leather, [-5, 2, 4], [5, 3, 8]);
    v.fill(worn, [-3, 2, 7], [0, 3, 8]);
    v.dot(worn, [1, 2, 7]);
    v.fill(rubber, [-2, 2, 4], [2, 5, 5]);
    v.fill(worn, [-3, 4, 4], [3, 5, 5]);
    v.fill(worn, [-2, 3, 5], [2, 4, 6]);
    v.fill(rubber, [-2, 0, -5], [2, 2, -4]);
    mesh(v)
}

fn arm(p: &Palette, role: NpcRole, side: i32) -> JointMesh {
    let mut v = Vox::default();
    let lining = p.coat.mix(&p.dark, 0.30);
    let suede = p.boots.mix(&enamel(0xb87546), 0.50);
    let palm = suede.mix(&p.dark, 0.32);
    let cuff = p.trim.mix(&enamel(0xffe5b7), 0.15);
    hem(&mut v, lining, [-4, -8, -4], [4, 1, 4]);
    hem(&mut v, p.coat, [-4, -6, -4], [4, -1, 4]);
    v.fill(lining, [-3, -6, 3], [1, -5, 4]);
    v.fill(lining, [-3, -4, -4], [3, 0, -3]);
    hem(&mut v, cuff, [-4, -8, -4], [4, -6, 4]);
    // Leather wrist binding with a small brass keeper.
    hem(&mut v, palm, [-3, -10, -3], [3, -8, 3]);
    v.fill(suede, [-3, -10, 3], [3, -8, 4]);
    v.fill(enamel(0xd5a558), [-1, -10, 3], [1, -8, 4]);
    hem(&mut v, palm, [-3, -15, -3], [3, -10, 3]);
    hem(&mut v, suede, [-3, -14, -3], [3, -10, 3]);
    let thumb_x = if side > 0 { -3 } else { 0 };
    v.fill(
        suede.mix(&enamel(0xffc184), 0.20),
        [thumb_x, -13, 2],
        [thumb_x + 3, -10, 4],
    );
    if side < 0 {
        // A flat waving palm reads clearly against the sleeve. The fingertips
        // step down towards the pinky. Keep them on the forearm mesh.
        v.cut([-3, -15, -3], [3, -12, 3]);
        v.fill(suede, [-3, -14, -1], [3, -11, 2]);
        v.fill(palm, [-3, -15, -1], [3, -14, 2]);
        let tip = suede.mix(&enamel(0xffd294), 0.29);
        for (x, y) in [(-3, -15), (-1, -16), (1, -16)] {
            v.fill(tip, [x, y, -1], [x + 2, -13, 1]);
            v.fill(suede, [x, y, 1], [x + 1, -13, 2]);
        }
        v.fill(tip, [2, -13, 1], [4, -11, 3]);
    } else {
        match role {
            NpcRole::Engineer => wrench(&mut v, p),
            NpcRole::Botanist => seedling(&mut v),
            NpcRole::Miner => pick(&mut v, p),
            NpcRole::Settler => parcel(&mut v),
            NpcRole::Cartographer => scope(&mut v, p),
            NpcRole::Traveler => {
                // Wrist-mounted mining lens, guarded by two ceramic rails.
                let ceramic = p.coat.mix(&enamel(0xf4eddb), 0.6);
                v.fill(p.dark, [-3, -13, -5], [3, -1, -3]);
                v.fill(ceramic, [-3, -10, -6], [3, -2, -4]);
                v.fill(p.dark, [-2, -9, -6], [2, -3, -5]);
                v.fill(p.trim, [-1, -8, -6], [1, -4, -5]);
                v.fill(p.dark, [-2, -15, -5], [2, -11, -3]);
                v.fill(p.trim, [-1, -16, -5], [1, -14, -3]);
            }
        }
    }
    mesh(v)
}

pub(super) fn outfit(p: &Palette, role: NpcRole) -> Limbs {
    Limbs {
        sleeve: sleeve(p, role),
        thigh: thigh(p),
        shin: shin(p, role),
        boot: boot(p),
        arms: [arm(p, role, -1), arm(p, role, 1)],
    }
}

fn wrench(v: &mut Vox, p: &Palette) {
    let steel = enamel(0x96acb9);
    let edge = enamel(0xe0e7de);
    let iron = enamel(0x445766);
    // Long offset shank and insulated two-tone grip.
    v.fill(iron, [1, -19, 3], [4, -5, 6]);
    v.fill(steel, [1, -18, 5], [4, -6, 6]);
    v.fill(p.role, [1, -16, 5], [4, -9, 6]);
    v.fill(iron, [2, -14, 5], [3, -10, 6]);
    v.fill(edge, [1, -9, 5], [2, -6, 6]);
    v.fill(steel, [2, -7, 3], [5, -4, 6]);
    // Mouth of an open-ended spanner. Keep the centre clear.
    v.fill(iron, [0, -5, 3], [8, -2, 6]);
    v.fill(steel, [-1, -4, 3], [9, -1, 6]);
    v.fill(steel, [-1, -1, 3], [2, 2, 6]);
    v.fill(steel, [6, -1, 3], [9, 2, 6]);
    v.fill(edge, [0, 2, 3], [2, 3, 6]);
    v.fill(edge, [6, 2, 3], [8, 3, 6]);
    v.fill(edge, [-1, -2, 5], [0, 2, 6]);
    v.fill(edge, [2, -2, 5], [6, -1, 6]);
    v.fill(iron, [6, -1, 3], [7, 2, 5]);
    v.fill(enamel(0xd9a14a), [3, -4, 5], [5, -2, 6]);
    // Fingers wrap over the handle as a single square mass.
    v.fill(enamel(0x945936), [2, -14, 2], [5, -11, 5]);
}

fn seedling(v: &mut Vox) {
    let clay = enamel(0xc3633c);
    let rim = enamel(0xf19a5b);
    let moss = enamel(0x35754a);
    let leaf = enamel(0x71b950);
    let sun = enamel(0xb6dc60);
    v.fill(enamel(0x79412f), [-2, -13, 4], [5, -12, 11]);
    v.fill(clay, [-3, -12, 3], [6, -8, 12]);
    v.fill(rim, [-4, -8, 2], [7, -6, 13]);
    v.fill(enamel(0x53382c), [-3, -7, 3], [6, -6, 12]);
    v.fill(enamel(0xffe3ad), [0, -11, 11], [4, -9, 12]);
    v.dot(moss, [1, -10, 11]);
    v.fill(moss, [1, -6, 7], [3, 2, 9]);
    // Two stepped leaves with a lighter, emerging leaf at the tip.
    v.fill(moss, [-3, -4, 6], [1, -2, 10]);
    v.fill(leaf, [-5, -3, 5], [-1, -1, 10]);
    v.fill(sun, [-6, -2, 6], [-4, 0, 9]);
    v.fill(leaf, [3, -2, 6], [7, 0, 10]);
    v.fill(leaf, [5, -1, 5], [9, 1, 9]);
    v.fill(sun, [7, 1, 6], [10, 2, 9]);
    v.fill(leaf, [0, 1, 6], [3, 4, 9]);
    v.fill(sun, [-1, 3, 6], [2, 5, 8]);
    v.fill(enamel(0xa06640), [-2, -14, 2], [5, -12, 8]);
}

fn pick(v: &mut Vox, p: &Palette) {
    let wood = enamel(0xac673c);
    let iron = enamel(0x53606c);
    let steel = enamel(0xa5b5b8);
    v.fill(wood, [1, -20, 3], [4, 0, 6]);
    v.fill(enamel(0xe99853), [3, -19, 5], [4, -4, 6]);
    v.fill(iron, [1, -20, 3], [4, -18, 6]);
    v.fill(p.role, [1, -9, 3], [4, -7, 6]);
    v.fill(iron, [-4, -4, 3], [9, -1, 6]);
    v.fill(steel, [-4, -2, 3], [9, -1, 6]);
    v.fill(iron, [8, -5, 3], [12, -2, 6]);
    v.fill(steel, [9, -3, 3], [12, -2, 6]);
    v.fill(iron, [11, -6, 3], [14, -4, 6]);
    v.fill(steel, [13, -7, 4], [15, -5, 6]);
    v.fill(steel, [-6, -5, 2], [-4, -2, 7]);
    v.fill(p.role, [0, -5, 2], [5, 0, 7]);
    v.dot(iron, [2, -3, 6]);
    v.fill(enamel(0x945936), [2, -14, 2], [5, -11, 5]);
}

fn parcel(v: &mut Vox) {
    let kraft = enamel(0xd49b56);
    let cord = enamel(0xffe7b8);
    v.fill(kraft, [-4, -13, 3], [7, -5, 10]);
    v.fill(enamel(0xe5b772), [-4, -7, 3], [7, -5, 10]);
    v.fill(cord, [0, -13, 3], [2, -5, 10]);
    v.fill(cord, [-4, -10, 3], [7, -9, 10]);
    v.fill(enamel(0xa93c26), [0, -11, 10], [3, -8, 11]);
    v.fill(enamel(0xa06640), [-2, -14, 2], [5, -12, 8]);
}

fn scope(v: &mut Vox, p: &Palette) {
    let navy = enamel(0x293746);
    let brass = enamel(0xd39c4f);
    // Survey sight with raised adjustment screw and recessed blue objective.
    v.fill(navy, [1, -14, 3], [4, -6, 6]);
    v.fill(brass, [1, -10, 3], [4, -8, 6]);
    v.fill(navy, [1, -7, 1], [5, -3, 11]);
    v.fill(p.role, [0, -8, 4], [6, -2, 9]);
    v.fill(brass, [2, -2, 5], [5, -1, 8]);
    hem(v, brass, [-1, -9, 9], [7, -1, 12]);
    v.fill(navy, [0, -8, 11], [6, -2, 12]);
    v.fill(enamel(0x3f8cad), [1, -7, 11], [5, -3, 12]);
    v.fill(enamel(0xc5f5f3), [1, -5, 11], [3, -4, 12]);
    v.fill(enamel(0x945936), [2, -14, 2], [5, -11, 5]);
}
