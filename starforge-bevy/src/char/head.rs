use super::*;

pub(super) fn model(
    head: &mut JointMesh,
    eyes: &mut JointMesh,
    p: &Palette,
    a: &Appearance,
    role: NpcRole,
) {
    let mut v = Vox::default();
    let mut gaze = Vox::default();
    face(&mut v, &mut gaze, p, role);
    hair(&mut v, p, a);
    if a.helmet {
        helmet(&mut v, p, a, role);
    } else {
        accessory(&mut v, p, role);
    }
    v.finish(head);
    gaze.finish(eyes);
}

// Positive x is the wearer's right. Use this for paired details with a flush centre seam.
fn pair(v: &mut Vox, c: Color, [x, y, z]: [i32; 3], [u, h, d]: [i32; 3]) {
    v.fill(c, [x, y, z], [u, h, d]);
    v.fill(c, [-u, y, z], [-x, h, d]);
}

fn face(v: &mut Vox, eyes: &mut Vox, p: &Palette, role: NpcRole) {
    let skin = p.skin;
    let warm = skin.mix(&enamel(0xcf5e45), 0.26);
    let shade = skin.mix(&enamel(0x421f26), 0.18);
    let ink = enamel(0x191521);
    let brow = p.hair.mix(&ink, 0.4);
    // Flat cheeks, a one-step bevel around the ears and under the chin.
    v.fill(skin, [-10, -5, -8], [10, 11, 8]);
    v.fill(skin, [-9, -6, -9], [9, 11, 9]);
    v.fill(skin, [-8, -7, -7], [8, -6, 8]);
    v.fill(skin, [-9, 11, -8], [9, 12, 8]);
    pair(v, shade, [8, -5, 8], [9, -2, 9]);
    pair(v, warm, [10, -3, -1], [11, 2, 3]);
    pair(v, skin, [10, -2, 0], [11, 2, 3]);
    pair(v, shade, [10, -2, 1], [11, 0, 2]);
    pair(v, warm, [5, -2, 8], [8, -1, 9]);
    if role == NpcRole::Botanist {
        let speck = skin.mix(&enamel(0x813a22), 0.38);
        v.dot(speck, [6, -3, 8]);
        v.dot(speck, [-6, -2, 8]);
        v.dot(speck, [-8, -3, 8]);
    }

    pair(v, brow, [3, 4, 8], [6, 5, 9]);
    let smile = skin.mix(&enamel(0x361722), 0.85);
    v.fill(smile, [-1, -4, 8], [1, -3, 9]);
    v.dot(smile, [-2, -3, 8]);
    v.dot(smile, [1, -3, 8]);

    // The eye joint sits at (0, 1, 9). Highlights face the same light source.
    pair(eyes, ink, [3, -2, 0], [5, 1, 1]);
    pair(eyes, ink.mix(&p.eye, 0.25), [3, -2, 0], [5, -1, 1]);
    for x in [-4, 4] {
        eyes.dot(enamel(0xfff4d9), [x, 0, 0]);
    }
}

fn hair(v: &mut Vox, p: &Palette, a: &Appearance) {
    let style = a.hair_style.as_str();
    if style == "none" {
        return;
    }
    let base = p.hair;
    let root = base.mix(&enamel(0x211521), 0.32);
    let low = base.mix(&enamel(0x301c24), 0.17);
    let light = base.mix(&enamel(0xffcf85), 0.15);
    let tie = p.trim;
    let loose = style == "long";
    let crest = style == "mohawk";
    // Nape and temple locks stay clear of the ears.
    v.fill(low, [-10, -3, -9], [10, 10, -3]);
    v.fill(root, [-8, -4, -9], [8, 2, -7]);
    if crest {
        v.fill(low, [-10, 6, -8], [10, 12, 7]);
        pair(v, low, [9, 3, -8], [10, 8, 4]);
        v.fill(base, [-3, 0, -10], [3, 12, -8]);
        if !a.helmet {
            v.fill(base, [-3, 11, -9], [3, 14, 9]);
            v.fill(light, [-3, 13, 3], [3, 14, 8]);
            v.fill(base, [-3, 8, 8], [3, 13, 10]);
        }
        return;
    }

    v.fill(base, [-10, -2, -10], [10, 10, -5]);
    v.fill(low, [-9, -4, -10], [9, -2, -7]);
    pair(v, base, [9, 1, -8], [11, 11, 7]);
    pair(v, low, [9, -2, -8], [11, 3, -1]);
    pair(v, low, [9, 0, 3], [11, 5, 7]);
    pair(v, base, [8, 1, 7], [10, 10, 9]);
    v.fill(base, [-10, 9, -9], [10, 13, 9]);
    // Swept fringe with a small exposed part above the right brow.
    v.fill(base, [-9, 7, 8], [9, 12, 10]);
    v.fill(base, [-8, 6, 8], [2, 9, 10]);
    v.fill(base, [-9, 5, 8], [-6, 7, 10]);
    v.fill(base, [6, 6, 8], [9, 10, 10]);
    if !a.helmet {
        v.fill(low, [-8, 12, -7], [8, 13, 8]);
        v.fill(base, [-8, 12, -5], [3, 14, 9]);
        v.fill(base, [4, 12, -6], [9, 13, 8]);
        v.fill(light, [-4, 13, 5], [2, 14, 7]);
        v.fill(base, [-7, 8, 10], [1, 12, 11]);
        v.fill(base, [-4, 11, 9], [4, 13, 10]);
        v.fill(light, [-6, 10, 10], [-3, 11, 11]);
        v.fill(low, [-9, 4, 8], [-8, 7, 10]);
        v.fill(base, [-10, 2, 7], [-8, 6, 9]);
        v.fill(light, [7, 9, 9], [9, 10, 10]);
        v.fill(low, [10, 4, -6], [11, 9, -4]);
        v.fill(light, [10, 8, 1], [11, 10, 5]);
    }

    if loose {
        v.fill(low, [-10, -10, -10], [10, 2, -5]);
        v.fill(base, [-9, -11, -11], [8, 8, -9]);
        v.fill(low, [-4, -10, -11], [-2, 6, -10]);
        v.fill(base, [-6, -12, -10], [-1, -6, -7]);
        pair(v, base, [9, -9, -8], [11, 4, 0]);
        pair(v, base, [9, -7, 4], [11, 3, 8]);
        pair(v, low, [9, -8, 4], [10, 0, 6]);
    } else if style == "pony" || style == "bun" {
        let y = if a.helmet { 1 } else { 6 };
        v.fill(root, [-5, y - 3, -12], [5, y + 3, -9]);
        v.fill(tie, [-4, y - 3, -13], [4, y + 3, -11]);
        v.fill(base, [-4, y - 3, -18], [4, y + 4, -13]);
        v.fill(base, [-5, y - 2, -17], [5, y + 3, -14]);
        v.fill(light, [-3, y + 3, -16], [2, y + 4, -14]);
        if style == "pony" {
            v.fill(low, [-3, y - 7, -19], [4, y - 1, -15]);
            v.fill(base, [-2, y - 9, -19], [5, y - 4, -16]);
            v.fill(base, [1, y - 10, -20], [6, y - 7, -17]);
            v.fill(light, [0, y - 7, -19], [3, y - 6, -18]);
        } else {
            v.fill(low, [-3, y - 2, -19], [3, y + 2, -18]);
        }
    }
}

fn helmet(v: &mut Vox, p: &Palette, a: &Appearance, role: NpcRole) {
    use NpcRole::*;
    let shell = match role {
        Engineer => enamel(0xefe1c2),
        Miner => enamel(0xe6a339),
        Settler => p.coat,
        Botanist => enamel(0xe6c988),
        Cartographer => p.coat.mix(&enamel(0xe5dfd3), 0.45),
        Traveler => p.coat.mix(&enamel(0xfff0d9), 0.52),
    };
    let edging = shell.mix(&enamel(0x564034), 0.26);
    let band = p.dark;
    let trim = p.coat.mix(&band, 0.15);
    // Stacked crown with a single rolled rim. The back falls below the band.
    v.fill(edging, [-11, 4, -11], [11, 9, -6]);
    v.fill(shell, [-12, 7, -10], [12, 13, 10]);
    v.fill(shell, [-11, 7, -11], [11, 13, 11]);
    v.fill(shell, [-11, 13, -9], [11, 15, 9]);
    v.fill(shell, [-9, 13, -10], [9, 15, 10]);
    v.fill(shell, [-9, 15, -8], [9, 16, 8]);
    v.fill(trim, [-12, 6, -10], [12, 7, 11]);
    v.fill(trim, [-10, 6, 11], [10, 7, 12]);
    v.fill(edging, [-11, 7, 10], [11, 8, 12]);
    v.fill(shell, [-10, 7, 11], [10, 8, 12]);
    // Rear clasp and straps of stowed optics.
    pair(v, band, [11, 9, -10], [12, 12, 10]);
    v.fill(band, [-11, 9, -11], [11, 12, -10]);
    v.fill(trim, [-3, 8, -12], [3, 13, -11]);
    v.fill(p.role, [-2, 10, -12], [2, 11, -11]);
    pair(v, trim, [6, 14, -8], [8, 16, 8]);
    pair(v, trim, [6, 13, 8], [8, 15, 10]);
    pair(v, trim, [6, 13, -10], [8, 15, -8]);
    pair(v, shell, [6, 14, 3], [8, 16, 4]);
    pair(v, band, [9, 13, -6], [11, 14, -2]);
    // Hinged ear pieces.
    pair(v, band, [10, -2, -2], [12, 8, 5]);
    pair(v, trim, [12, 3, 0], [13, 9, 3]);
    pair(v, shell, [12, -1, -1], [13, 5, 4]);
    pair(v, trim, [13, 0, 0], [14, 4, 3]);
    pair(v, p.role, [13, 1, 0], [14, 3, 3]);

    match role {
        Miner => lamp(v, p, 0, 11, 11),
        Cartographer => {
            lamp(v, p, 5, 11, 11);
            v.fill(band, [12, 8, -6], [13, 17, -5]);
            v.fill(p.role, [12, 16, -6], [13, 18, -5]);
        }
        Engineer => goggles(v, p, a),
        Traveler => {
            // Open face port. The glass is represented by paired, recessed
            // edge reflections so the wearer's eyes always read through it.
            let lens = parse_color(&a.visor, [255, 179, 71]);
            let shine = lens.mix(&enamel(0xfff9e7), 0.62);
            pair(v, shell, [10, -5, -4], [12, 7, 9]);
            pair(v, shell, [9, -4, 8], [11, 6, 11]);
            pair(v, band, [8, -3, 9], [10, 6, 12]);
            pair(v, lens, [8, -2, 11], [9, 5, 12]);
            pair(v, shine, [8, 3, 11], [9, 5, 12]);
            pair(v, shell, [7, -6, 6], [11, -4, 10]);
            v.fill(band, [-8, -7, 8], [8, -5, 11]);
            v.fill(shell, [-7, -7, 9], [7, -6, 12]);
            v.fill(p.trim, [-3, -7, 11], [3, -6, 12]);
            v.fill(band, [-9, 5, 10], [9, 7, 12]);
            v.fill(lens, [-8, 5, 11], [8, 6, 12]);
            v.fill(shine, [-7, 5, 11], [-3, 6, 12]);
            v.fill(p.trim, [-2, 12, -11], [2, 13, 11]);
            v.fill(p.trim, [-2, 13, -10], [2, 15, 10]);
            v.fill(p.trim, [-2, 15, -8], [2, 16, 8]);
            pair(v, p.trim, [13, 0, 0], [14, 3, 3]);
            v.fill(band, [-6, 4, -12], [6, 8, -10]);
            v.fill(p.trim, [-4, 5, -12], [4, 6, -11]);
        }
        Settler => {
            v.fill(trim, [-4, 8, 11], [4, 13, 12]);
            pair(v, p.role, [1, 10, 11], [3, 12, 12]);
            v.fill(p.role, [-1, 9, 11], [1, 11, 12]);
        }
        Botanist => flower(v, p, -9, 9, 12),
    }
}

fn goggles(v: &mut Vox, p: &Palette, a: &Appearance) {
    let lens = parse_color(&a.visor, [75, 182, 185]).mix(&enamel(0x205066), 0.30);
    let gleam = lens.mix(&enamel(0xd6ffff), 0.66);
    let rim = p.dark.mix(&enamel(0x3b291d), 0.22);
    pair(v, rim, [8, 9, 9], [12, 12, 12]);
    v.fill(rim, [-2, 10, 11], [2, 12, 13]);
    pair(v, rim, [1, 8, 11], [9, 14, 13]);
    pair(v, lens, [2, 9, 12], [8, 13, 13]);
    pair(v, lens.mix(&rim, 0.35), [2, 9, 12], [8, 10, 13]);
    for x in [-6, 4] {
        v.fill(gleam, [x, 12, 12], [x + 2, 13, 13]);
        v.dot(gleam, [x + 2, 11, 12]);
    }
    pair(v, enamel(0xc9944b), [9, 10, 11], [11, 12, 12]);
}

fn lamp(v: &mut Vox, p: &Palette, x: i32, y: i32, z: i32) {
    v.fill(p.dark, [x - 3, y - 3, z - 2], [x + 3, y + 3, z + 2]);
    v.fill(p.role, [x - 2, y - 2, z + 2], [x + 2, y + 2, z + 3]);
    v.fill(
        enamel(0xfff1bc),
        [x - 1, y - 1, z + 2],
        [x + 1, y + 1, z + 3],
    );
}

fn flower(v: &mut Vox, p: &Palette, x: i32, y: i32, z: i32) {
    let leaf = p.role.mix(&enamel(0x498137), 0.55);
    let cream = enamel(0xffefd2);
    v.fill(leaf, [x - 1, y, z - 3], [x + 2, y + 2, z]);
    v.fill(leaf, [x + 1, y + 1, z - 1], [x + 4, y + 3, z + 1]);
    v.fill(leaf, [x + 3, y + 2, z - 1], [x + 5, y + 4, z + 1]);
    v.fill(leaf, [x - 3, y - 1, z - 3], [x, y + 1, z]);
    v.fill(cream, [x - 2, y - 1, z], [x + 2, y + 1, z + 1]);
    v.fill(cream, [x - 1, y - 2, z], [x + 1, y + 2, z + 1]);
    v.fill(enamel(0xffb434), [x - 1, y - 1, z], [x + 1, y + 1, z + 2]);
}

fn accessory(v: &mut Vox, p: &Palette, role: NpcRole) {
    use NpcRole::*;
    let leather = enamel(0x6b4431);
    let brass = enamel(0xe0a154);
    match role {
        Botanist => flower(v, p, -9, 8, 11),
        Settler => {
            // Soft courier cap with a short peak.
            v.fill(p.coat, [-11, 10, -9], [11, 14, 10]);
            v.fill(p.coat, [-10, 14, -8], [10, 15, 9]);
            v.fill(leather, [-11, 8, -8], [11, 10, 11]);
            v.fill(p.coat, [-10, 8, 10], [10, 9, 13]);
            v.fill(brass, [-2, 10, 10], [2, 13, 11]);
            v.fill(p.trim, [-1, 11, 10], [1, 12, 11]);
        }
        Miner => {
            v.fill(leather, [-11, 9, -10], [11, 12, 11]);
            lamp(v, p, 0, 10, 11);
        }
        Cartographer => {
            v.fill(leather, [9, 0, 0], [12, 5, 4]);
            v.fill(p.trim, [12, 1, 1], [13, 4, 3]);
            v.fill(leather, [10, 5, 1], [11, 10, 3]);
            v.fill(brass, [10, 10, 1], [11, 11, 3]);
            v.fill(leather, [9, 8, 3], [11, 10, 9]);
            lamp(v, p, 7, 9, 10);
        }
        Engineer => {
            // A graphite pencil tucked behind the ear.
            v.fill(brass, [-12, 2, -4], [-10, 3, 6]);
            v.fill(p.dark, [-12, 2, 5], [-10, 3, 6]);
        }
        Traveler => {}
    }
}
