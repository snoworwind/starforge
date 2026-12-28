//! The other ships on the radio have their own landing footprints. Keep
//! their presentation local to this view. Neither a received altitude nor a
//! peer joining the squad may edit collision data or the pilot's journal.
use super::*;

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub(in crate::voyage) struct Pads {
    pub home: Option<Landing>,
    visitors: [Option<Landing>; 7],
}

impl From<Option<Landing>> for Pads {
    fn from(home: Option<Landing>) -> Self {
        Self { home, ..default() }
    }
}

impl Pads {
    pub fn near(
        &self,
        eye: Position,
        home: Option<Landing>,
        mode: Mode,
        ships: impl Iterator<Item = (Position, bool)>,
    ) -> Self {
        let mut next = Self::from(home);
        if eye.body >= 5 || eye.altitude > 40_000. {
            return next;
        }
        let mut used = 0;
        // A walking eye may be tens of metres above the original rock.
        // Keep the local support and its 144 m shoulder until the walker
        // has left them, even if a peer joins, takes off or disconnects.
        // Mode::Walk also covers the bridge, lifts and the ground under
        // our own hull. Our flat 47 m centre always wins there. Leave
        // seven metres of margin for the camera and walker movement.
        let protect_walker = mode == Mode::Walk && home.is_none_or(|s| s.distance(eye.up) > 40.);
        if protect_walker {
            for stand in self.visitors() {
                if stand.radius == eye.radius()
                    && stand.distance(eye.up) < 164.
                    && next.distance(stand.center) >= 96.
                {
                    next.visitors[used] = Some(stand);
                    used += 1;
                }
            }
        }
        // The radio roster is ordered by peer id. The first ship owns an
        // overlapping stand. A quiet parked ship never rebuilds a patch in
        // response to the sequence numbers or its crew's movement.
        for (ship, landed) in ships {
            if used == next.visitors.len() {
                break;
            }
            if ship.body != eye.body || next.distance(ship.up) < 96. {
                continue;
            }
            let range = ship.up.distance(eye.up) * eye.radius();
            if range > 5400. || (protect_walker && range < 164.) {
                continue;
            }
            let old = self
                .visitors()
                .find(|s| s.radius == eye.radius() && s.distance(ship.up) < 0.02);
            if (!landed || range > 4800.) && old.is_none() {
                continue;
            }
            let stand = old.unwrap_or_else(|| Landing::at(ship));
            let lift = ship.altitude - stand.level - f64::from(ships::GROUND_CLEARANCE);
            // Keep the old pad through a vertical takeoff. Release it
            // once the aircraft has cleared the stand or flown away.
            if lift < -0.1 || lift > if landed { 0.1 } else { 80. } {
                continue;
            }
            // A remote pad rising into a low pass must never put the
            // cockpit or the keel under terrain absent from local physics.
            // The 144 m skirt plus the longest hull overhang fit inside
            // this guard. A centred local apron already protects the hull.
            if mode == Mode::Flight
                && home.is_none_or(|s| s.distance(eye.up) > 5.)
                && range < if old.is_some() { 192. } else { 230. }
                && eye.altitude < stand.level + 120.
            {
                continue;
            }
            next.visitors[used] = Some(stand);
            used += 1;
        }
        // Reordering the held and live sets must not invalidate a mesh.
        next.visitors[..used].sort_unstable_by(|a, b| {
            let (a, b) = (a.unwrap().center, b.unwrap().center);
            a.x.total_cmp(&b.x)
                .then(a.y.total_cmp(&b.y))
                .then(a.z.total_cmp(&b.z))
        });
        next
    }

    fn visitors(&self) -> impl Iterator<Item = Landing> + '_ {
        self.visitors.iter().map_while(|s| *s)
    }

    // Keep one parked hull per usable support plane, including the
    // small gap beyond the 78 m collision guard between ships in flight.
    pub fn admits(&self, n: DVec3, nearby: bool) -> bool {
        if nearby {
            // The walker or a low pass may have postponed this stand.
            return self.supports(n);
        }
        self.home.is_none_or(|s| s.distance(n) >= 96.)
            && !self
                .visitors()
                .any(|s| (0.02..96.).contains(&s.distance(n)))
    }

    pub(super) fn supports(&self, n: DVec3) -> bool {
        self.visitors().any(|s| s.distance(n) < 0.02)
    }

    pub(super) fn all(&self) -> impl Iterator<Item = Landing> + '_ {
        self.home.into_iter().chain(self.visitors())
    }

    pub(super) fn distance(&self, n: DVec3) -> f64 {
        self.all()
            .map(|s| s.distance(n))
            .fold(f64::INFINITY, f64::min)
    }

    pub(super) fn adjust(&self, n: DVec3, raw: f64) -> f64 {
        if self.visitors[0].is_none() {
            return self.home.map_or(raw, |s| s.adjust(n, raw));
        }
        // A pair of overlapping *skirts* blends smoothly, irrespective of
        // roster order. Inside either gear footprint its own plane wins.
        let mut sum = raw;
        let mut weight = 1.;
        for s in self.all() {
            let d = s.center.distance_squared(n) * s.radius * s.radius;
            if d < 144. * 144. {
                if d <= 47. * 47. {
                    return s.level;
                }
                let w = ease((d.sqrt() - 47.) / 97.).recip() - 1.;
                sum += w * s.level;
                weight += w;
            }
        }
        sum / weight
    }

    pub fn height(&self, body: usize, n: DVec3) -> f64 {
        if self.visitors[0].is_none() {
            return local_height(body, n, self.home);
        }
        if body == 2 {
            return self.adjust(n, bed(body, surface(body, n).1)).max(0.);
        }
        self.adjust(n, height(body, n))
    }

    // Derive the floating origin from the rendered stand for a visitor on
    // foot. The physical walk and persistence remain in the owner's chart.
    pub fn eye(&self, log: &Journal) -> Position {
        let mut eye = log.eye();
        if log.ground()
            && log.walker.is_some()
            && self.home.is_none_or(|s| s.distance(eye.up) > 47.)
            && self.visitors().any(|s| s.distance(eye.up) < 144.)
        {
            eye.altitude = self.height(eye.body, eye.up);
        }
        eye
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parked(body: usize) -> Position {
        let mut ship = sites::orbit(body, 0);
        ship.altitude = height(body, ship.up) + f64::from(ships::GROUND_CLEARANCE);
        ship
    }

    #[test]
    fn a_low_flyby_cannot_raise_terrain_into_the_cockpit() {
        let mut ship = sites::orbit(1, 1);
        ship.altitude = height(1, ship.up) + f64::from(ships::GROUND_CLEARANCE);
        let mut eye = ship;
        eye.advance(DVec3::new(-79.015, 0., 12.515));
        eye.altitude = clearance_floor(eye, 0., None) + 7.;
        let empty = Pads::default();
        let low = empty.near(eye, None, Mode::Flight, std::iter::once((ship, true)));
        assert_eq!(low, empty);
        let cockpit = eye.world() + eye.frame() * ships::COCKPIT.as_dvec3();
        assert!(cockpit.length() - eye.radius() > low.height(1, cockpit.normalize()));
        eye.altitude += 540.;
        let high = empty.near(eye, None, Mode::Flight, std::iter::once((ship, true)));
        assert_eq!(high.visitors().count(), 1);
        let mut rising = ship;
        rising.altitude += 45.;
        let airborne = high.near(eye, None, Mode::Flight, std::iter::once((rising, false)));
        assert_eq!(airborne, high);
        rising.altitude += 42.;
        assert_eq!(
            high.near(eye, None, Mode::Flight, std::iter::once((rising, false))),
            empty
        );
    }

    #[test]
    fn radio_changes_cannot_drop_a_walker_through_a_live_stand() {
        let mut visitor = sites::orbit(1, 1);
        visitor.altitude = height(1, visitor.up) + f64::from(ships::GROUND_CLEARANCE);
        let mut host = visitor;
        host.advance(-DVec3::X * 320.);
        let site = Some(Landing::at(host));
        let empty = Pads::from(site);
        let roster = || std::iter::once((visitor, true));
        let ready = empty.near(host, site, Mode::Landed, roster());
        assert_ne!(ready, empty);
        for offset in [-70., 65.] {
            let mut walker = visitor;
            walker.advance(DVec3::X * offset);
            let kept = ready.near(walker, site, Mode::Walk, std::iter::empty());
            assert_eq!(kept, ready);
            assert_eq!(empty.near(walker, site, Mode::Walk, roster()), empty);
            assert_eq!(kept.near(host, site, Mode::Walk, std::iter::empty()), empty);
        }
    }

    #[test]
    fn a_walker_on_our_apron_can_receive_a_neighbour_on_a_steep_slope() {
        for (body, index) in [(1, 1), (4, 2)] {
            let mut visitor = sites::orbit(body, index);
            visitor.altitude = height(body, visitor.up) + f64::from(ships::GROUND_CLEARANCE);
            let mut ship = visitor;
            ship.advance(-DVec3::X * 100.);
            let home = Landing::at(ship);
            let empty = Pads::from(Some(home));
            let mut walker = ship;
            walker.advance(DVec3::X * 29.);
            let roster = || std::iter::once((visitor, true));
            let occupied = empty.near(walker, Some(home), Mode::Walk, roster());
            assert!(occupied.admits(visitor.up, true));
            assert!(!occupied.admits(ship.up, true));
            assert!(!occupied.admits(ship.up, false));
            assert!(!empty.admits(visitor.up, true));
            assert!(empty.admits(visitor.up, false));
            assert_eq!(occupied.height(body, walker.up), home.level);
            assert_eq!(occupied.height(body, visitor.up), height(body, visitor.up));
            walker.advance(DVec3::X * 28.);
            assert_eq!(empty.near(walker, Some(home), Mode::Walk, roster()), empty);
            let held = occupied.near(walker, Some(home), Mode::Walk, std::iter::empty());
            assert_eq!(held, occupied);
            assert_eq!(
                held.near(ship, Some(home), Mode::Walk, std::iter::empty()),
                empty
            );
        }
    }

    #[test]
    fn joining_leaving_and_radio_jitter_respect_the_local_apron() {
        let visitor = parked(1);
        let mut eye = visitor;
        eye.advance(-DVec3::X * 256.);
        let home = Some(Landing::at(eye));
        let first = Pads::from(home).near(
            eye,
            home,
            Mode::Landed,
            [visitor, visitor, parked(3)].into_iter().map(|s| (s, true)),
        );
        assert_eq!(first.visitors().count(), 1);
        let mut moving = visitor;
        moving.advance(DVec3::Z * 0.009);
        let updated = first.near(eye, home, Mode::Landed, std::iter::once((moving, true)));
        assert_eq!(first, updated);
        assert_eq!(first.height(1, eye.up), height(1, eye.up));
        assert_eq!(first.height(1, visitor.up), height(1, visitor.up));
        let old = Plan::new(eye, first, None);
        assert!(!old.needs(Plan::new(eye, updated, Some(old))));
        let empty = first.near(eye, home, Mode::Landed, std::iter::empty());
        assert!(old.needs(Plan::new(eye, empty, Some(old))));
        moving.altitude += 1000.;
        assert_eq!(
            first.near(eye, home, Mode::Landed, std::iter::once((moving, true))),
            empty
        );
        assert_eq!(
            first.near(eye, home, Mode::Landed, std::iter::once((eye, true))),
            empty
        );
    }

    // Measure support against the triangles in the submitted mesh. The
    // height function alone misses interpolation across coarse rings.
    fn support(mesh: &Mesh, at: Vec3) -> f32 {
        let v = mesh
            .attribute(Mesh::ATTRIBUTE_POSITION)
            .unwrap()
            .as_float3()
            .unwrap();
        let mut ids = mesh.indices().unwrap().iter();
        while let (Some(i), Some(j), Some(k)) = (ids.next(), ids.next(), ids.next()) {
            let [a, b, c] = [i, j, k].map(|n| Vec3::from_array(v[n]));
            let (t, u, p) = ((b - a).xz(), (c - a).xz(), (at - a).xz());
            let det = t.perp_dot(u);
            let x = p.perp_dot(u) / det;
            let y = t.perp_dot(p) / det;
            if x >= -1e-5 && y >= -1e-5 && x + y <= 1.00001 {
                return a.y + x * (b.y - a.y) + y * (c.y - a.y);
            }
        }
        panic!("no terrain under {at:?}")
    }

    #[test]
    fn a_visitor_stands_on_six_feet_on_the_aphrodite_highlands() {
        for (body, index, distance) in [
            (1, 0, 256.),
            (1, 1, 256.),
            (3, 0, 256.),
            (1, 1, 100.),
            (4, 2, 100.),
        ] {
            let mut ship = sites::orbit(body, index);
            ship.altitude = height(body, ship.up) + f64::from(ships::GROUND_CLEARANCE);
            let mut eye = ship;
            eye.advance(-DVec3::X * distance);
            let home = Some(Landing::at(eye));
            let pads = Pads::default().near(eye, home, Mode::Landed, std::iter::once((ship, true)));
            let mesh = build(Plan::new(eye, pads, None)).ground;
            let origin = eye.up * eye.radius();
            let frame = eye.frame().transpose();
            let mut worst = 0f32;
            for s in [-1., 1.] {
                for (x, z) in [(4.849, -21.975), (7.138, -2.388), (10.842, 20.988)] {
                    let foot = ship.world()
                        + ship.frame() * DVec3::new(x * s, -f64::from(ships::GROUND_CLEARANCE), z);
                    let q = (frame * (foot - origin)).as_vec3();
                    worst = worst.max((support(&mesh, q) - q.y).abs());
                }
            }
            assert!(worst < 0.005, "body {body}: {worst} m");
            let mut log = Journal::new(body);
            log.ship = eye;
            land(&mut log);
            let mut walker = ship;
            walker.advance(13. * DVec3::Z);
            log.walker = Some(walker);
            assert_eq!(pads.eye(&log).altitude, height(body, ship.up));
            assert_eq!(log.walker.unwrap().altitude, walker.altitude);
        }
    }
}
