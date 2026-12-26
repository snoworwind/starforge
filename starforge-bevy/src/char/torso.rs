use super::*;

pub(super) fn model(body: &mut JointMesh, p: &Palette, role: NpcRole) {
    use NpcRole::*;
    let mut v = Vox::default();
    let ink = enamel(0x263747);
    let shade = p.coat.mix(&ink, 0.41);
    let fold = p.coat.mix(&ink, 0.22);
    let sun = p.coat.mix(&enamel(0xffecbb), 0.22);
    let hide = enamel(0x774736);
    let tan = enamel(0xb57549);
    let brass = enamel(0xf3b758);
    let ivory = enamel(0xffedca);
    let canvas = enamel(0xd6b788);
    let sage = enamel(0x527460);

    // Lined jacket. Inset gussets leave a narrow shadow under each sleeve.
    v.fill(shade, [-9, -9, -5], [9, 11, 5]);
    v.fill(p.coat, [-9, -8, -6], [9, 11, 6]);
    v.fill(fold, [-10, -2, -5], [10, 10, 5]);
    v.fill(p.coat, [-8, 10, -5], [8, 12, 5]);
    v.fill(sun, [-8, 10, 5], [8, 11, 6]);
    v.fill(shade, [-9, -8, 5], [9, -7, 6]);
    v.fill(fold, [-9, -3, 5], [-6, -1, 6]);
    v.fill(fold, [4, -3, 5], [9, -2, 6]);
    v.fill(fold, [7, -2, 5], [9, 1, 6]);
    v.fill(sun, [-9, 7, 5], [-8, 10, 6]);
    v.fill(sun, [6, 9, 5], [9, 10, 6]);
    v.fill(shade, [-1, -8, 5], [0, 9, 6]);

    // Soft undershirt with a stepped opening. The neck moves inside the collar.
    v.fill(p.skin.mix(&hide, 0.18), [-4, 10, -4], [4, 15, 4]);
    v.fill(ink, [-5, 10, -5], [5, 13, 5]);
    for j in 0..3 {
        v.fill(ink, [-4 + j, 6 + 2 * j, 5], [4 - j, 8 + 2 * j, 6]);
    }
    v.fill(ink, [-4, 8, 5], [4, 11, 6]);
    v.fill(ink, [-2, 5, 5], [2, 8, 6]);

    match role {
        Engineer => {
            // Asymmetric storm flap, sheepskin collar and a diagnostic unit.
            v.fill(shade, [1, -3, 5], [3, 6, 6]);
            v.fill(sun, [1, -3, 5], [2, 6, 6]);
            v.fill(brass, [2, 3, 6], [3, 5, 7]);
            for x in [-7, 3] {
                v.fill(canvas, [x, 8, 5], [x + 4, 11, 7]);
                v.fill(ivory, [x, 9, 5], [x + 4, 12, 7]);
            }
            v.fill(ivory, [-5, 7, 6], [-2, 10, 7]);
            v.fill(ivory, [2, 7, 6], [5, 10, 7]);
            v.fill(canvas, [2, 6, 6], [4, 7, 7]);
            v.fill(hide, [5, -3, 6], [8, 9, 7]);
            v.fill(tan, [5, 0, 6], [6, 8, 7]);
            v.fill(ink, [4, 1, 6], [8, 6, 8]);
            v.fill(enamel(0x55717d), [4, 5, 7], [8, 6, 8]);
            v.fill(p.role, [5, 3, 7], [7, 5, 8]);
            v.dot(ivory, [5, 4, 7]);
            v.dot(brass, [6, 1, 7]);
            // Pen sleeve and two insulated tips.
            v.fill(shade, [-8, 0, 6], [-3, 4, 7]);
            v.fill(fold, [-8, 1, 6], [-3, 4, 7]);
            v.fill(sun, [-8, 3, 6], [-3, 4, 7]);
            v.fill(brass, [-7, 4, 5], [-6, 6, 6]);
            v.fill(ivory, [-5, 4, 5], [-4, 5, 6]);
        }
        Botanist => {
            // Garden apron with a stitched two-leaf sprig.
            v.fill(canvas, [-8, 8, 5], [8, 11, 6]);
            v.fill(ivory, [-7, 9, 5], [7, 11, 6]);
            v.fill(p.coat, [-4, 8, 5], [4, 11, 6]);
            v.fill(shade, [-3, 9, 6], [3, 12, 7]);
            v.fill(sun, [-4, 10, 6], [4, 12, 7]);
            v.fill(sage, [-6, -8, 6], [6, 4, 7]);
            v.fill(enamel(0x36574a), [-6, -8, 6], [6, -7, 7]);
            for x in [-6, 4] {
                v.fill(tan, [x, 3, 6], [x + 2, 11, 7]);
                v.fill(hide, [x, 3, 6], [x + 2, 5, 7]);
                v.dot(brass, [x, 4, 7]);
            }
            v.fill(ivory, [-6, 3, 6], [6, 4, 7]);
            let mint = enamel(0xcde99b);
            v.fill(mint, [-1, -2, 6], [0, 1, 7]);
            v.fill(mint, [0, 0, 6], [2, 2, 7]);
            v.dot(ivory, [2, 1, 6]);
            v.fill(p.role, [-3, 0, 6], [-1, 1, 7]);
            v.dot(mint, [-2, -1, 6]);
        }
        Settler => {
            v.fill(fold, [3, 1, 6], [8, 5, 7]);
            v.fill(sun, [3, 4, 6], [8, 5, 7]);
            v.dot(brass, [5, 3, 6]);
            sling(&mut v, false, hide, tan);
            scarf(&mut v, p.role);
        }
        Miner => {
            // Padded canvas bib and visibility tapes.
            v.fill(ink, [-8, -3, 6], [8, 5, 7]);
            v.fill(p.pants.mix(&ink, 0.4), [-7, -2, 6], [7, 4, 7]);
            for x in [-8, 4] {
                v.fill(ink, [x, 3, 6], [x + 4, 11, 7]);
                v.fill(p.role, [x + 1, 6, 6], [x + 3, 11, 7]);
                v.fill(canvas, [x, 4, 7], [x + 4, 6, 8]);
                v.fill(hide, [x + 1, 4, 7], [x + 3, 5, 8]);
                v.fill(p.role, [x, 0, 6], [x + 4, 2, 7]);
            }
            v.fill(p.coat, [-3, -1, 7], [3, 3, 8]);
            v.fill(sun, [-3, 2, 7], [3, 3, 8]);
        }
        Cartographer => {
            sling(&mut v, true, canvas, ivory);
            scarf(&mut v, p.role);
            // Suspended survey camera with a projecting objective.
            v.fill(hide, [-6, 0, 6], [2, 5, 8]);
            v.fill(ink, [-6, 0, 7], [2, 4, 8]);
            v.fill(canvas, [-6, 4, 7], [2, 5, 8]);
            v.fill(enamel(0x7c9099), [-4, 0, 8], [0, 4, 9]);
            v.fill(ink, [-3, 1, 8], [-1, 3, 10]);
            v.dot(p.role, [-3, 2, 9]);
            v.dot(ivory, [0, 3, 7]);
        }
        Traveler => {
            v.fill(p.trim, [-9, 6, 5], [9, 8, 6]);
            v.fill(shade, [-5, 8, 6], [5, 12, 7]);
            v.fill(sun, [-5, 10, 6], [5, 12, 7]);
            v.fill(ink, [-1, -3, 5], [1, 10, 7]);
            v.fill(brass, [0, 6, 6], [1, 9, 7]);
            for x in [-8, 5] {
                v.fill(ink, [x, -3, 6], [x + 3, 11, 7]);
                v.fill(p.pants, [x + 1, 2, 6], [x + 3, 10, 7]);
                v.fill(canvas, [x, 1, 6], [x + 3, 3, 8]);
                v.dot(ink, [x + 1, 2, 7]);
            }
            // Pressure collar, two latches, telemetry display and oxygen couplings.
            v.fill(enamel(0xa1bcc9), [-5, 9, 6], [5, 11, 8]);
            v.fill(p.trim, [-3, 9, 7], [3, 10, 8]);
            v.fill(ink, [-5, 0, 6], [4, 6, 8]);
            v.fill(enamel(0xa1bcc9), [-5, 5, 7], [4, 6, 8]);
            v.fill(p.trim.mix(&ink, 0.4), [-4, 2, 7], [0, 5, 8]);
            v.fill(p.trim, [-4, 3, 7], [-2, 4, 8]);
            v.dot(ivory, [-2, 4, 7]);
            v.dot(brass, [2, 2, 7]);
            v.dot(p.trim, [2, 4, 7]);
            for x in [-8, 5] {
                v.fill(enamel(0xa1bcc9), [x, 6, 6], [x + 3, 9, 8]);
                v.fill(ink, [x + 1, 6, 7], [x + 2, 8, 8]);
            }
        }
    }
    belt(&mut v, p, role);
    backpack(&mut v, p, role);
    v.finish(body);
}

fn scarf(v: &mut Vox, c: Color) {
    let shaded = c.mix(&enamel(0x552e32), 0.32);
    v.fill(shaded, [-5, 9, -5], [5, 13, 6]);
    v.fill(shaded, [-4, 8, 6], [4, 11, 8]);
    v.fill(c, [-5, 10, 5], [5, 12, 8]);
    v.fill(c, [0, 9, 7], [4, 10, 8]);
    v.fill(c, [-5, 6, 7], [-2, 10, 9]);
    v.fill(shaded, [-5, 5, 7], [-3, 6, 9]);
}

fn sling(v: &mut Vox, flip: bool, edge: Color, strap: Color) {
    for i in 0..7 {
        let x = if flip { 5 - 2 * i } else { -8 + 2 * i };
        let y = 9 - 2 * i;
        v.fill(edge, [x, y - 1, 6], [x + 3, y + 2, 7]);
        v.fill(strap, [x, y, 6], [x + 3, y + 2, 7]);
    }
}

fn belt(v: &mut Vox, p: &Palette, role: NpcRole) {
    use NpcRole::*;
    let hide = enamel(0x693c2b);
    let tan = enamel(0xab6840);
    let brass = enamel(0xeeb663);
    let ink = enamel(0x263747);
    let band = match role {
        Miner | Traveler => ink,
        _ => hide,
    };
    v.fill(band, [-10, -6, -6], [10, -3, 6]);
    v.fill(band, [-9, -6, -7], [9, -3, 7]);
    v.fill(band.mix(&brass, 0.19), [-9, -4, 6], [9, -3, 7]);
    v.fill(brass, [-2, -6, 7], [2, -3, 8]);
    v.fill(band, [-1, -5, 7], [1, -4, 8]);
    match role {
        Botanist => {
            // Stoppered specimen flask in a leather loop.
            v.fill(ink, [4, -7, 7], [8, -2, 9]);
            v.fill(enamel(0x77c8b4), [4, -6, 8], [8, -3, 9]);
            v.dot(enamel(0xffedca), [5, -4, 8]);
            v.fill(tan, [5, -2, 7], [7, -1, 9]);
            v.fill(hide, [4, -6, 9], [8, -5, 10]);
        }
        Settler => {
            v.fill(hide, [2, -8, 6], [10, -1, 9]);
            v.fill(tan, [2, -5, 8], [10, -1, 10]);
            v.fill(tan, [3, -6, 8], [9, -5, 10]);
            v.fill(hide, [5, -7, 9], [7, -4, 10]);
            v.dot(brass, [5, -5, 10]);
        }
        Engineer => {
            // A pair of driver handles, one insulated.
            v.fill(hide, [4, -8, 6], [9, -3, 9]);
            v.fill(tan, [4, -5, 8], [9, -3, 9]);
            v.fill(brass, [5, -3, 7], [6, 0, 9]);
            v.fill(enamel(0xe56736), [7, -3, 7], [9, -1, 9]);
        }
        _ => {}
    }
    let flap = if role == Miner { p.coat } else { tan };
    v.fill(hide, [-9, -7, 6], [-4, -2, 9]);
    v.fill(flap, [-9, -5, 8], [-4, -2, 9]);
    v.dot(brass, [-7, -4, 8]);
}

fn backpack(v: &mut Vox, p: &Palette, role: NpcRole) {
    use NpcRole::*;
    let ink = enamel(0x263747);
    let metal = enamel(0x617889);
    let hide = enamel(0x744432);
    let tan = enamel(0xb0754b);
    let canvas = enamel(0xe1bd84);
    let ivory = enamel(0xffedca);
    let brass = enamel(0xeeb663);
    let shade = p.coat.mix(&ink, 0.28);

    v.fill(ink, [-7, -4, -8], [7, 9, -6]);
    match role {
        Engineer => {
            // Battery casing with recessed vent slots and side-mounted relay.
            v.fill(ink, [-7, -5, -12], [7, 10, -7]);
            v.fill(metal, [-6, -4, -13], [6, 9, -12]);
            v.fill(shade, [-6, -4, -13], [6, 2, -12]);
            v.fill(p.coat, [-6, 3, -13], [6, 9, -12]);
            for y in [4, 6] {
                v.fill(ink, [-4, y, -13], [2, y + 1, -12]);
            }
            v.fill(p.role, [3, 4, -13], [5, 7, -12]);
            v.dot(ivory, [3, 6, -13]);
            v.fill(brass, [-3, 1, -14], [3, 3, -13]);
            v.fill(ink, [-9, 2, -11], [-7, 10, -7]);
            v.fill(metal, [-9, 10, -11], [-8, 15, -10]);
            v.dot(brass, [-9, 15, -11]);
        }
        Botanist => {
            // Wicker collecting basket. Broad, stepped leaves break the top edge.
            v.fill(hide, [-7, -5, -12], [7, 6, -7]);
            v.fill(tan, [-7, -3, -13], [7, 6, -7]);
            v.fill(canvas, [-8, 5, -14], [8, 7, -7]);
            v.fill(hide, [-6, 6, -13], [6, 7, -8]);
            v.fill(canvas, [-7, -3, -13], [7, -2, -12]);
            for x in [-5, 3] {
                v.fill(hide, [x, -4, -14], [x + 2, 6, -13]);
                v.fill(brass, [x, 3, -14], [x + 2, 4, -13]);
            }
            let deep = enamel(0x285847);
            let leaf = enamel(0x6aa443);
            let lime = enamel(0xb4d965);
            v.fill(deep, [-4, 7, -12], [-2, 13, -10]);
            v.fill(leaf, [-5, 10, -12], [-3, 14, -10]);
            v.fill(lime, [-5, 13, -12], [-4, 15, -10]);
            v.fill(leaf, [-7, 9, -12], [-4, 11, -10]);
            v.fill(lime, [-8, 10, -12], [-6, 12, -10]);
            v.fill(p.role, [-3, 8, -13], [0, 10, -11]);
            v.fill(leaf, [-1, 9, -13], [1, 11, -11]);
            v.fill(deep, [3, 7, -12], [4, 11, -10]);
            v.fill(leaf, [4, 8, -12], [6, 10, -10]);
            v.fill(ivory, [2, 11, -12], [5, 13, -10]);
            v.dot(brass, [3, 11, -13]);
        }
        Miner => {
            v.fill(ink, [-6, -5, -11], [6, 9, -8]);
            for x in [-7, 1] {
                v.fill(metal, [x + 1, -5, -13], [x + 5, 10, -9]);
                v.fill(p.role, [x, -3, -13], [x + 6, 8, -8]);
                v.fill(p.role.mix(&ivory, 0.23), [x + 1, -3, -14], [x + 5, 8, -13]);
                for y in [-2, 5] {
                    v.fill(ink, [x, y, -14], [x + 6, y + 2, -8]);
                }
            }
        }
        Traveler => {
            // EVA unit. The dark backing plate follows the waist and the
            // downward nozzles line up with the player's two exhaust sockets.
            let ceramic = p.coat.mix(&ivory, 0.6);
            let graphite = p.pants.mix(&ink, 0.55);
            v.fill(graphite, [-8, -5, -13], [8, 10, -7]);
            v.fill(metal, [-7, -3, -14], [7, 11, -8]);
            v.fill(ink, [-4, -4, -15], [4, 10, -9]);
            v.fill(ceramic, [-4, 4, -16], [4, 10, -10]);
            v.fill(p.trim, [-3, 4, -16], [3, 5, -15]);
            // Inlaid orbital patch and cooling fins on the service hatch.
            v.fill(ink, [-2, 6, -16], [2, 9, -15]);
            v.fill(p.trim, [-1, 6, -16], [1, 9, -15]);
            v.dot(ivory, [1, 8, -16]);
            for y in [-3, -1, 1] {
                v.fill(metal, [-3, y, -16], [3, y + 1, -15]);
            }
            for x in [-9, 4] {
                v.fill(graphite, [x + 1, -8, -13], [x + 4, 12, -9]);
                v.fill(ceramic, [x, -2, -14], [x + 5, 10, -9]);
                v.fill(ceramic, [x + 1, -2, -15], [x + 4, 10, -8]);
                v.fill(p.coat, [x + 1, -1, -15], [x + 4, 7, -14]);
                v.fill(p.trim, [x, 6, -15], [x + 5, 8, -8]);
                v.fill(ink, [x, -4, -15], [x + 5, -2, -8]);
                v.fill(metal, [x, -7, -14], [x + 5, -5, -9]);
                v.fill(brass, [x, -6, -14], [x + 5, -5, -9]);
                v.fill(p.trim, [x + 1, -8, -13], [x + 4, -7, -10]);
            }
        }
        Settler | Cartographer => {
            let flap = if role == Settler { tan } else { p.coat };
            v.fill(hide, [-7, -5, -12], [7, 8, -7]);
            v.fill(flap, [-7, 2, -13], [7, 9, -8]);
            v.fill(flap, [-5, 1, -13], [5, 2, -12]);
            v.fill(canvas, [-6, -4, -13], [6, 0, -12]);
            for x in [-5, 3] {
                v.fill(hide, [x, -4, -14], [x + 2, 9, -13]);
                v.fill(brass, [x, 0, -14], [x + 2, 2, -13]);
            }
            match role {
                Cartographer => {
                    v.fill(canvas, [5, -5, -14], [9, 12, -10]);
                    for y in [-5, 10] {
                        v.fill(hide, [5, y, -14], [9, y + 2, -10]);
                    }
                    v.fill(p.role, [5, 3, -14], [9, 5, -10]);
                }
                Settler => {
                    v.fill(ivory, [-3, 4, -13], [3, 8, -12]);
                    v.fill(p.role, [-1, 5, -13], [1, 7, -12]);
                    v.dot(tan, [-2, 6, -13]);
                    v.dot(tan, [1, 6, -13]);
                }
                _ => unreachable!(),
            }
        }
    }
}
