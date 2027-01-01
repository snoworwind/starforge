//! Fluvial valleys, glacial troughs and wind-blown sand on Earth. All
//! displacements and material weights share planet-fixed sample points.
use super::*;

mod alpine;
pub(super) mod relief;

pub(super) fn current(n: DVec3, p: DVec3, mut r: Region) -> Sample {
    relief::local::refine(&mut r);
    dry_depressions(&mut r);
    let Some((local, weight)) = relief::lookup(p, &r) else {
        return sample::<false>(n, p, r);
    };
    if weight >= 1. {
        return local;
    }
    let mut outer = sample::<false>(n, p, r);
    outer.land = outer.land.lerp(local.land, weight);
    let w = weight as f32;
    outer.ice = outer.ice.lerp(local.ice, w);
    outer.sand = outer.sand.lerp(local.sand, w);
    // End the water table before the measured heights give way to
    // procedural hills. Only the damp banks continue across the join.
    outer.field = outer.field.lerp(local.field.min(1.), w)
        + (local.field - 1.).max(0.) * rise(0.992, 1., weight) as f32;
    outer.grain = outer.grain.lerp(local.grain, w);
    outer
}

// The sea mesh assumes a single zero level. Some arid inland basins
// would otherwise turn into open sea. Compress the lowest elevations
// there, joining the original heights with unit slope at 128 metres.
// The geographic falloffs stay inside the surrounding watershed.
fn dry_depressions(r: &mut Region) {
    if r.h >= 128. || !(-51.0..=45.).contains(&r.lat) {
        return;
    }
    let (lat, lon, dy, dx) = match (r.lat, r.lon) {
        (34.9..=37.7, -118.2..=-115.5) => (36.3, -116.85, 1.36, 1.32), // Death Valley
        (41.2..=44.4, 86.0..=93.) => (42.8, 89.5, 1.57, 3.4),          // Turpan
        (27.0..=31., 25.0..=31.) => (29.1, 28., 1.75, 2.9),            // Qattara
        (-50.6..=-48.7, -70.0..=-67.4) => (-49.65, -68.7, 0.9, 1.25),  // Laguna del Carbón
        _ => return,
    };
    let d2 = ((r.lat - lat) / dy).powi(2) + ((r.lon - lon) / dx).powi(2);
    let dry = 8. + (r.h + 112.).max(0.).powi(2) / 480.;
    r.h = r.h.lerp(dry, rise(1., 0.57, d2));
}

/// The baseline river field is also used to recover old ship and walker
/// positions. Select that revision at compile time, only during loading.
#[inline(always)]
pub(super) fn sample<const PREVIOUS: bool>(n: DVec3, p: DVec3, r: Region) -> Sample {
    let h = r.h;
    let mut surface = Sample {
        land: 0.,
        ice: 0.,
        sand: 0.,
        tint: Vec3::ZERO,
        field: 0.,
        grain: 0.,
        fines: 0.,
    };
    if h <= 0. {
        surface.land = if PREVIOUS {
            coast::level(n, p, h, 0.)
        } else {
            shore(p, h, r.grade, 0.)
        };
        return surface;
    }
    let q = turn(p);
    let basin = texture(q / 2970.);
    let fold = detail(p / 1620.);
    let bend = texture(q / 186.);
    let warp = 731. * basin + 156. * fold + 36. * bend;
    let divide = p + DVec3::new(0.68, -0.81, 0.51) * warp;
    let branch = detail(turn(divide) / 3520.);
    let trunk = detail(divide / 13800.) + 0.17 * branch;
    let valley = rise(0., 0.33, trunk.abs());
    let bank = rise(0., 0.38, branch.abs());
    let field = detail(divide / 354.);
    let grain = texture(q / 10.8);
    let pebble = texture(turn(q) / 1.83);
    let grade = if PREVIOUS {
        rise(0.003, 0.033, r.grade)
    } else {
        rise(0.018, 0.154, r.grade)
    };
    let alpine = rise(1000., 3700., h + 1110. * n.y.abs().powi(4));
    let mount = (0.1 + 0.62 * grade + 0.79 * alpine) * rise(0., 590., h);
    let spine = detail(turn(divide) / 7320.) + 0.25 * branch;
    let ridge = (0.28 - spine.abs()) * 529.;
    let incision = (valley - 0.60) * 305. + valley * (ridge + (bank - 0.57) * 120. + 23. * field);
    // Incision follows the trunk, then its branches. Talus accumulates
    // on exposed slopes while alluvial flats lose small-scale roughness.
    let crag = (0.30 - (detail(turn(divide) / 1170.) + field * 0.23).abs()) * 115.;
    let talus = (0.30 - field.abs()) * 11. + grain * 1.31 + 0.21 * pebble;
    let channel = (0.37 + 0.63 * valley) * (0.55 + 0.45 * bank);
    let rumple = texture(q / 6190.) * 244.;
    let mut relief =
        mount * (rumple + incision + channel * crag) + (0.23 + mount * channel) * talus;

    // Use the DEM rather than a rendered normal to keep the same snow and
    // sand boundaries on both sides of every resolution change.
    let mut exposed = valley;
    let snow = snowline(n.y.abs(), r.lat, r.lon);
    if !PREVIOUS && h > 80. && h > snow - 2300. {
        // Patagonian maritime ice fields feed long, low outlet glaciers.
        // Above the polar circles expansive, gently sloping ice sheets
        // obscure the mountain drainage underneath.
        let maritime =
            rise(42., 49., -r.lat) * rise(59., 54., -r.lat) * rise(8., 2., (r.lon + 73.).abs());
        // The Greenland ice sheet drains well below the climatic snow
        // line along its western margin. Use a broad, tilted interior
        // with a feathered edge. Leave rock at low, steep fjord mouths.
        let inland = if r.lat > 59. && (-63. ..-17.).contains(&r.lon) {
            let y = (r.lat - 71.) / 11.5;
            let x = (r.lon + 41. - 4. * y) / 14.;
            rise(1., 0.39, x * x + y * y) * rise(115., 615., h)
        } else {
            0.
        };
        let cold = h - snow + 1360. * maritime + 640. * inland + rumple * 0.58;
        let feed = rise(-790., 215., cold) * rise(80., 460., h);
        if feed > 0. {
            let sheet =
                rise(0.895, 0.96, n.y.abs()).max(inland) * (1. - grade * (1. - 0.46 * inland));
            // Broaden the entire flank into a U, keeping a continuous
            // slope through the break between the trough and its wall.
            let width = 0.039 + 0.028 * feed + 0.017 * basin;
            let wall = rise(width, 0.395, trunk.abs());
            let spur = rise(0.047, 0.44, branch.abs());
            // Buttresses extend farther down the flank than the peaks.
            // Leave the ice sheet and the central trough undisturbed.
            exposed = valley.lerp(wall * (1.55 - 0.55 * wall) * (1. - sheet), feed);
            let rock = wall * (0.43 + 0.57 * spur);
            let headwall = (wall - 0.67) * 331.
                + wall * (1.18 * ridge + (spur - 0.56) * 158.)
                + rock * (1.38 * crag + 36. * field);

            // Ice gathered in a tributary tapers to a narrower tongue.
            // A low medial debris ridge follows the union of both flows.
            let main = trunk.abs() - width + 0.015 * field + 0.010 * bend;
            let side = branch.abs() + 0.028 * fold + 0.025 * bend;
            let feeder = (1. - rise(0.012, 0.09, side)) * (1. - rise(0.10, 0.27, trunk.abs()));
            let floor = (1. - rise(-0.01, 0.057, main)).max(feeder);
            // Lateral moraine deposits break up at a confluence, with
            // larger heaps below the rockier parts of the valley wall.
            let rubble = rise(-0.46, 0.33, 0.72 * field + 0.51 * bend + 0.28 * fold);
            let margin = (1. - rise(0., 0.038, (main - 0.018).abs())) * (1. - feeder) * rubble;
            let strand = 1. - rise(0., 0.014, (trunk + 0.026 * branch + 0.007 * bend).abs());
            let debris = 6. * margin + 1.7 * strand * floor;

            // Crevasses concentrate at shear margins and bend across
            // converging ice. Use continuous fracture lines rather than
            // isolated negative spikes on a sparse lattice.
            let stress = (branch * 21. + trunk * 17. + 0.18 * bend).abs();
            let crack = 1. - rise(0., 0.23, (stress - stress.round()).abs());
            let fissures = (0.29 + margin) * crack * (0.7 + 0.25 * field);
            let ice_cap = rumple * 0.31 + 1.7 * field + 0.24 * grain;
            let carved = mount * (rumple + headwall) + (0.21 + mount * rock) * talus + debris
                - floor * fissures;
            relief = relief.lerp(carved.lerp(ice_cap, sheet), feed);
            let clean = floor * (1. - 0.61 * margin) * (1. - 0.26 * strand);
            // Snow covers high ice plateaus. Expose bluer compression ice
            // towards low outlet glaciers and shear margins.
            let exposure = 0.31 + 0.57 * rise(1740., 460., h) + 0.058 * bend;
            surface.ice = (feed * clean.lerp(exposure, sheet)) as f32;
        }
    }
    if !PREVIOUS && h > 930. {
        // The rugged belt starts lower where the regional DEM already
        // has steep slopes. Its weight vanishes smoothly in the foothills.
        let belt = rise(930., 2100., h + (h - 930.) * grade * 0.57);
        let uplift = belt * (0.79 + 0.21 * grade) * exposed;
        relief += uplift * alpine::relief(fold, spine, branch, crag, field, bend);
    }
    if !PREVIOUS {
        // Ribbed watersheds on continental slopes. The wide fracture
        // bends the finer runnels into its low points. Reduce amplitudes
        // in deep valleys and where perennial ice smooths the surface.
        let spine = (spine + 0.17 * fold + 0.064 * field).abs();
        let raised = rise(0.57, 0.09, spine);
        let slope = mount * (0.26 + 0.74 * exposed) * (1. - f64::from(surface.ice));
        let side = field - 0.31 * branch + 0.20 * bend;
        let flutes = 0.28 - (bend - 0.26 * side + 0.058 * grain).abs();
        let chute = rise(0.24, 0., (side + 0.19 * fold).abs());
        let bench = raised * (46. + 26. * fold) - 26. - 23. * chute;
        relief += slope * (bench + (4. + raised * 14.) * flutes + 0.63 * grain + 0.19 * pebble);
        surface.grain = (slope * (0.39 * bend + 0.30 * fold - 0.36 * chute)) as f32;
    }
    if !PREVIOUS {
        // The survey already resolves valleys several kilometres across.
        // Retain only short spurs and ledges on their walls. Upslope
        // convex shoulders shed rock, concave shelves collect sediment.
        let rugged = rise(0.018, 0.37, r.grade);
        let hollow = rise(-0.12, 0.18, r.bowl);
        let talus = rise(0.31, 0.09, r.grade) * hollow;
        let bare = 1. - 0.87 * f64::from(surface.ice);
        let wall = rugged * bare * (1. - 0.7 * talus);
        let ribs = (field + bend * 0.24 + grain * 0.018).abs();
        let channel = rise(0.15, 0., ribs);
        let head = rise(0.46, 0.12, (branch + fold * 0.23).abs());
        let fracture = (0.39 - (bend + field * 0.22 + grain * 0.13).abs()) * 12.;
        let gulch = (0.32 - ribs) * 32. - channel * (3. + 13. * head);
        let alluvium = talus * (2.7 * bend + 0.57 * grain);
        relief = relief * (0.017 + 0.073 * wall)
            + wall * (gulch + fracture + 8.6 * field)
            + (0.18 + wall) * (grain * 1.9 + pebble * 0.22)
            + alluvium;
        surface.grain += (0.32 * talus + 0.48 * wall * (bend - channel)) as f32;
    }
    if grade < 1. && h < 3400. {
        let climate = vegetation::Climate::at(r.lat, r.lon);
        let arid = climate.dune_aridity(p, h as f32);
        // Reuse the catchment that cut the highlands. The tributaries
        // wander more as they enter broad, gently sloping plains. Their
        // beds remain dry land, including at the lowest terrace.
        if !PREVIOUS && arid < 0.76 && h > 7. && h < 2080. && h < snow - 630. {
            let plain = rise(7., 42., h)
                * rise(2080., 1110., h)
                * rise(0.76, 0.54, f64::from(arid))
                * rise(1., 0.17, grade)
                * rise(0.24, 0., f64::from(surface.ice))
                * rise(630., 1250., snow - h);
            let meander =
                texture((q + DVec3::new(0.41, -0.88, 0.23) * (88. * field + 31. * bend)) / 712.);
            let stem = (trunk + 0.085 * meander + 0.024 * bend).abs();
            let creek = (branch + 0.12 * meander + 0.042 * field + 0.025 * bend).abs();
            let flood = rise(0.21, 0.025, stem).max(0.68 * rise(0.168, 0.023, creek));
            let swale = rise(0.081, 0.008, stem).max(0.79 * rise(0.061, 0.004, creek));
            let bed = rise(0.034, 0.008, stem).max(0.87 * rise(0.029, 0.003, creek));
            let levee = rise(0.018, 0.054, stem) * rise(0.105, 0.054, stem);
            let banks = (0.93 - flood * 0.68) * (16. * meander + 5.8 * field + 1.1 * bend);
            let hill = (fold * 10. + 5. * basin + 8. * meander) * (1. - 0.6 * flood);
            let incision = 11. * flood + 5. * swale + 2.1 * bed;
            let deposition = levee * (2.6 + 1.8 * field) + 0.5 * grain;
            relief += plain * (hill + banks - incision + deposition);
            surface.field = (plain * (0.25 * flood + 0.32 * swale + 0.43 * bed)) as f32;
            let stain = plain * (0.64 * meander + 0.42 * fold + 0.21 * field - 0.43 * flood);
            surface.grain = surface.grain * (1. - plain as f32) + stain as f32;
            if !PREVIOUS {
                // Old cut banks and crescent gravel bars abut moist
                // channels. Reuse the meander so the bands close naturally.
                let cut = (creek - 0.08 + 0.21 * meander + 0.048 * bend).abs();
                let bar = rise(0.089, 0.018, cut) * (1. - bed);
                let shelf = rise(0.018, 0.049, stem + 0.014 * bend);
                relief += plain
                    * (2.6 * (bar - 0.23) + 2.7 * (shelf - 0.90) + 0.44 * grain + 0.089 * pebble);
                surface.grain += (plain * (0.51 * bar + 0.37 * bend - 0.21 * swale)) as f32;
            }
        }
        let sand = rise(0.66, 0.92, f64::from(arid)) * (1. - grade) * (1. - rise(2600., 3400., h));
        if sand > 0. && PREVIOUS {
            let wind = q.dot(DVec3::new(0.74, 0.4, 0.49));
            let dunes = 16. * drift(wind / 167. + field * 0.24)
                + 0.55 * drift(wind / 6.5 + field + grain * 0.13);
            relief = relief * (1. - 0.63 * sand) + sand * dunes;
        } else if sand > 0. {
            // Crescentic ridges develop upwind of a sharper slip face.
            // Lock the two transport axes to the globe. Shift the horns
            // along each row independently to avoid a regular dune grid.
            let supply = rise(-0.73, 0.39, basin - 0.55 * fold + 0.17 * field);
            let mobile = sand * (0.25 + 0.75 * supply) * rise(26., 88., h);
            let wind = p.dot(SAND_DRIFT);
            let cross = p.dot(SAND_DRIFT.cross(DVec3::new(0.64, 0.72, -0.27)));
            let u = wind / 740. + 0.28 * basin + 0.11 * fold + 0.029 * field + 0.013 * bend;
            let row = u.floor();
            let seed = hash(IVec3::new(row as i32, 37, 291));
            let v = cross / 790. + f64::from(seed & 1023) / 1024. + 0.21 * fold + 0.058 * field;
            let offset = 2. * (v - v.floor()) - 1.;
            let wing = ease(offset * offset);
            let brim = 0.42 + 0.164 * wing + f64::from(seed >> 24) / 1510.;
            let length = 0.168 - 0.079 * wing;
            let dune = slip(u - row, brim, length);
            let mass = (1. - 0.81 * wing) * (49. + 9. * field + 3. * bend);
            let crest = mass * dune;

            // Wind veers around the horns, splitting smaller ridges at
            // the foot. Preserve strips of stony ground between lobes.
            let fork = 0.89 * field + 0.24 * bend + 0.28 * wing * dune;
            let lower = (wind + 0.17 * cross) / 216. + 0.76 * fold + 0.36 * fork;
            let upper = (wind - 0.49 * cross) / 137. + 0.51 * basin - 0.52 * fork;
            let spur = slip(lower - lower.floor(), 0.63, 0.205);
            let rib = slip(upper - upper.floor(), 0.58, 0.23);
            let switch = rise(-0.51, 0.37, field + 0.35 * fold + 0.38 * bend);
            let toes = (9.8 * spur).lerp(6.7 * rib, switch) + 1.9 * rib * spur;
            let fins = toes * (1. - 0.86 * dune);
            let ripple = drift(wind / 10.5 + 1.08 * bend + 0.13 * grain);
            let bed = crest + fins;
            let cover = rise(2.1, 12., bed + 4.8 * supply + 2.2 * bend - 2.4 * field);
            let dunes = (bed - 12.) * (0.74 + 0.26 * supply) + 0.21 * ripple * cover;
            relief = relief * (1. - 0.82 * mobile) + mobile * dunes;
            surface.sand = (mobile * (0.105 + 0.895 * cover)) as f32;
            if !PREVIOUS {
                // Megadune backbones carry shorter, branching secondary
                // slip faces. Vary their supply across adjacent hollows,
                // leaving disrupted gravel ribbons between sand tongues.
                let back = (wind - 0.32 * cross) / 1260. + 0.38 * basin + 0.139 * fold;
                let high = slip(back - back.floor(), 0.76, 0.19);
                let twist = 0.23 * field + 0.17 * bend + 0.078 * grain;
                let lee = (wind + 0.08 * cross) / 61. + twist + 0.87 * fork;
                let curls = slip(lee - lee.floor(), 0.55, 0.275);
                let slope = 1. - 0.73 * dune;
                let ridge = 0.39 * crest + fins * (0.56 + high) + (high - 0.29) * 52.;
                relief += mobile * (ridge + slope * ((curls - 0.26) * 2.7 + 0.11 * grain));
                let scoured = rise(0.08, 0.32, (fork + 0.19 * grain).abs());
                surface.sand *= (1. - 0.24 * slope * (1. - scoured) * (1. - cover)) as f32;
            }
        }
    }
    if !PREVIOUS && r.survey > 0. {
        // Short-baseline surveys already include the ravines, talus and
        // sand accumulations. Add weathering and small ledges only.
        let ledge = 2.5 * (0.34 - (bend + 0.16 * grain).abs());
        let skin = ledge * grade + (0.42 + grade) * grain + 0.13 * pebble;
        relief = relief.lerp(skin + 0.035 * relief, r.survey);
    }
    if !PREVIOUS && h > 50. && r.grade > 0.045 {
        // Fluted bedrock exposed on scarps between survey posts.
        // Anchor the creases to the same field as the drainage network.
        let bedrock = rise(0.045, 0.32, r.grade)
            * rise(50., 350., h)
            * (1. - f64::from(surface.sand.max(surface.ice)).clamp(0., 1.));
        let fracture = (bend + 0.26 * fold + 0.12 * grain).abs();
        let crest = 0.36 - (0.85 * field + 0.30 * bend).abs();
        let ribs = (0.31 - fracture) * 17. + crest * 39. + 1.8 * grain;
        relief += bedrock * ribs.clamp(-28., 21.) * (1. - 0.68 * r.survey);
    }
    let delta = relief.max(-0.87 * h.max(80.));
    surface.land = if PREVIOUS {
        coast::level(n, p, h, delta)
    } else {
        shore(p, h, r.grade, delta)
    };
    surface
}

// Local shelves straddle sea level continuously. The survey sets the
// position of islands and inlets, erosion only perturbs their edges.
fn shore(p: DVec3, h: f64, grade: f64, delta: f64) -> f64 {
    let base = h + delta * rise(0., 44., h);
    if h.abs() >= 90. {
        return base;
    }
    let cliff = rise(0.01, 0.21, grade);
    let q = turn(p);
    let crease = texture(q / 36.);
    let outcrop = detail((p + DVec3::new(0.41, -0.83, 0.39) * crease * 24.) / 155.);
    let shelf = (4. + 18. * cliff) * outcrop + (0.9 + 3.8 * cliff) * crease;
    let grit = texture(q / 6.) * (0.26 + 0.83 * cliff) + texture(p / 1.3) * 0.072;
    base + (shelf + grit) * rise(90., 12., h.abs())
}

/// A gentle convex stoss side, a narrow lee side and flat pavement
/// downwind. Both ends of a row meet with zero value and slope, so
/// adjacent rows can differ in height, length and phase without a seam.
#[inline]
fn slip(t: f64, crest: f64, lee: f64) -> f64 {
    let h = (t / crest).min(1. - (t - crest) / lee).max(0.);
    h * h * (2. - h)
}

#[test]
fn dune_rows_rejoin_at_zero_and_leave_a_sharper_lee_slope() {
    for (ridge, lee) in [(0.42, 0.168), (0.76, 0.089), (0.63, 0.205), (0.58, 0.23)] {
        assert_eq!(slip(0., ridge, lee), 0.);
        assert_eq!(slip(1., ridge, lee), 0.);
        assert_eq!(slip(ridge, ridge, lee), 1.);
        let stoss = 1. - slip(ridge - 0.025, ridge, lee);
        let face = 1. - slip(ridge + 0.025, ridge, lee);
        assert!(face > 2. * stoss);
        assert!(slip(1e-6, ridge, lee) < 1e-9);
    }
}
