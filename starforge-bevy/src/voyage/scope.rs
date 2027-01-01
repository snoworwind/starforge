//! North-up relief for the pilot's centre pedestal. Sample the collision
//! surface in a local azimuthal equidistant projection, off the flight thread.
use super::{DVec3, Position, nav, terrain};
use bevy::tasks::{AsyncComputeTaskPool, Task, futures::check_ready};

pub(super) const SIZE: usize = 63;
const R: usize = SIZE / 2;

#[derive(Clone, Copy)]
struct Scan {
    body: usize,
    up: DVec3,
    radius: f64,
    range: f64,
    zoom: u8,
}

impl Scan {
    fn new(p: Position, clearance: f64, zoom: u8) -> Self {
        let radius = p.radius();
        let range = (clearance * 0.74).clamp(1200., radius * 0.45) / 4_f64.powi(zoom.into());
        Self {
            body: p.body,
            up: p.up,
            radius,
            range,
            zoom,
        }
    }
    fn same_scale(self, next: Self) -> bool {
        self.body == next.body && self.zoom == next.zoom
    }
    // Bound lag while flying faster than the scan cadence. Discard old
    // sites immediately during a transfer, even on the same body.
    fn covers(self, next: Self) -> bool {
        self.same_scale(next)
            && self.up.distance(next.up) * self.radius < self.range * 0.45
            && (0.5..2.).contains(&(self.range / next.range))
    }
    fn stale(self, next: Self) -> bool {
        !self.same_scale(next)
            || self.up.distance(next.up) * self.radius > self.range * 0.035
            || (self.range / next.range - 1.).abs() > 0.12
    }

    fn build(self) -> Tile {
        let east = nav::east(self.up);
        let south = east.cross(self.up);
        let step = self.range / R as f64;
        let mut grid = [0_f32; SIZE * SIZE];
        let (mut min, mut max) = (f32::MAX, f32::MIN);
        for (i, sample) in grid.iter_mut().enumerate() {
            let x = (i % SIZE) as f64 - R as f64;
            let y = (i / SIZE) as f64 - R as f64;
            let tangent = east * x + south * y;
            let (s, c) = (tangent.length() * step / self.radius).sin_cos();
            let up = self.up * c + tangent.normalize_or_zero() * s;
            let h = terrain::height(self.body, up) as f32;
            min = min.min(h);
            max = max.max(h);
            *sample = h;
        }
        let span = (max - min).max(2.);
        let mut pixels = Vec::with_capacity(grid.len());
        for (i, &h) in grid.iter().enumerate() {
            let left = grid[i - usize::from(i % SIZE > 0)];
            let top = if i >= SIZE { grid[i - SIZE] } else { h };
            let t = (h - min) / span;
            let shade = (1. + (2. * h - left - top) * 5. / span).clamp(0.54, 1.42);
            let contour = ((h - min) * 7. / span).floor() != ((left - min) * 7. / span).floor();
            let water = self.body == 2 && h <= 0.;
            let color = if water {
                [8, 40, 73]
            } else if self.body == 2 && (left <= 0. || top <= 0.) {
                [87, 202, 228]
            } else {
                let factor = shade * if contour { 1.26 } else { 1. };
                [
                    20. + t * t * 148.,
                    66. + t * 94.,
                    70. + t * 21. - t * t * 35.,
                ]
                .map(|v| (factor * v) as u8)
            };
            pixels.push(color);
        }
        Tile {
            scan: self,
            range: self.range,
            pixels,
        }
    }
}
pub(super) struct Tile {
    scan: Scan,
    pub range: f64,
    pub pixels: Vec<[u8; 3]>,
}

#[derive(Default)]
pub(super) struct Scanner {
    ready: Option<Tile>,
    job: Option<(Scan, Task<Tile>)>,
    next: f64,
    last_scale: Option<(usize, u8)>,
}

impl Scanner {
    pub fn tile(&self) -> Option<&Tile> {
        self.ready.as_ref()
    }

    pub fn reset_if_stale(&mut self, p: Position) {
        let moved = |old: Scan| old.up.distance(p.up) * old.radius > old.range * 0.035;
        if self.ready.as_ref().is_some_and(|tile| moved(tile.scan)) {
            self.ready = None;
        }
        if self.job.as_ref().is_some_and(|(old, _)| moved(*old)) {
            self.job = None;
        }
    }

    pub fn refresh(&mut self, p: Position, agl: f64, zoom: u8, speed: f32, now: f64) -> bool {
        let mut scan = Scan::new(p, agl, zoom);
        // Don't outrun even the tightest map at full boost. Guarantee one
        // second of horizontal travel and show the effective radius.
        scan.range = scan.range.max(f64::from(speed).min(scan.radius * 0.45));
        let scale = (p.body, zoom);
        let mut changed = false;
        // A transfer or zoom must never briefly present another body's tile.
        if self.ready.as_ref().is_some_and(|t| !t.scan.covers(scan)) {
            self.ready = None;
            changed = true;
        }
        if let Some((old, job)) = &mut self.job {
            if !old.covers(scan) {
                self.job = None;
            } else if let Some(tile) = check_ready(job) {
                self.ready = Some(tile);
                self.job = None;
                changed = true;
            }
        }
        if crate::voyage::nav::landable(p.body)
            && self.job.is_none()
            && (now >= self.next || self.last_scale != Some(scale))
            && self.ready.as_ref().is_none_or(|tile| tile.scan.stale(scan))
        {
            self.job = Some((
                scan,
                AsyncComputeTaskPool::get().spawn(async move { scan.build() }),
            ));
            self.last_scale = Some(scale);
            self.next = now + 0.25;
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn survey_uses_local_geodesics_and_rejects_stale_results() {
        let mut p = Position::anchor(2);
        let orbital = Scan::new(p, p.altitude, 0);
        let mut drift = p;
        drift.advance(DVec3::X * 50.);
        // A 50 m orbital arc projects to only 29 m on the surface.
        let ground_track = drift.up.distance(p.up) * p.radius();
        assert!((29.0..29.2).contains(&ground_track));
        assert!(!orbital.stale(Scan::new(drift, drift.altitude, 0)));
        p.altitude = terrain::height(p.body, p.up) + 500.;
        let scan = Scan::new(p, 500., 0);
        let zoom = Scan::new(p, 500., 2);
        assert_eq!(scan.range, 16. * zoom.range);
        assert!(scan.stale(zoom));
        assert!(!scan.same_scale(Scan::new(Position::anchor(3), 500., 0)));
        let tile = scan.build();
        assert_eq!(tile.pixels.len(), SIZE * SIZE);
        p.advance(DVec3::X * 50.);
        assert!(scan.stale(Scan::new(p, 500., 0)));
        let mut scanner = Scanner {
            ready: Some(tile),
            ..Default::default()
        };
        scanner.reset_if_stale(p);
        assert!(scanner.tile().is_none());
        scanner.ready = Some(zoom.build());
        assert!(!zoom.covers(Scan::new(p, 500., 2)));
        assert!(scanner.refresh(Position::anchor(6), 1000., 0, 0., 1.));
        assert!(scanner.tile().is_none() && scanner.job.is_none());
    }
}
