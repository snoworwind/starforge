//! Motorized safety reel in SI units. The drum tracks unstretched cable,
//! independent of guide placement, body motion and the backpack's rotation.
use super::{SUIT_SPEED, TETHER_LENGTH, Vec3};

// A suited astronaut plus the maneuvering pack. The automatic clutch feeds
// more slowly than a 12 m/s boosted drift, so a sprint can load the absorber.
const MASS: f32 = 160.;
pub(super) const DECEL: f32 = 8.;
const FREQUENCY: f32 = 8.;
const SPRING: f32 = FREQUENCY * FREQUENCY;
const DAMPER: f32 = 2. * FREQUENCY;
const STROKE: f32 = 0.6;
const POSITION_EPSILON: f32 = 0.00002;
// Allow for rounding of ship-local positions on outbound recovery legs.
const RECOVERY_SPEED: f32 = ReelStatus::MAX_FEED - 0.01;

#[derive(Clone, Copy, Default)]
pub(super) struct Reel {
    // Keep the fractional drum turns even when a single timestep winds
    // less than a float ULP at full extension.
    paid_out: f64,
    // A pending shell may need a longer, unobstructed routing.
    reserve: f32,
    rate: f32,
    tension: f32,
    peak: f32,
    impulse: f32,
    peak_time: f32,
    pub(super) waiting: bool,
}

#[derive(Clone, Copy, Debug)]
pub(in crate::voyage) struct ReelStatus {
    /// Unstretched cable outside the drum, in metres.
    pub paid_out: f32,
    /// Metres per second, positive for payout and negative for take-up.
    pub rate: f32,
    /// Backpack tension in newtons. Impacts use the substep average.
    pub tension: f32,
    /// Largest load this frame. Overloads latch briefly for the HUD.
    pub peak: f32,
    /// Scalar integral of tensile force in newton-seconds this frame.
    pub impulse: f32,
    /// Excess cable beyond the current route, in metres.
    pub slack: f32,
    /// Recovery is paused until a longer cable path can be deployed.
    pub waiting: bool,
}

impl ReelStatus {
    pub const MAX_FEED: f32 = 10.;
    pub const MAX_TAKE_UP: f32 = 14.;
    pub const SLACK: f32 = 0.24;
    pub const WARNING: f32 = 2200.;
}

// Only committed substeps enter the readout. Trial turns and failed
// cable projections can execute multiple motor solves in a single tick.
#[derive(Default)]
pub(super) struct FrameLoad {
    peak: f32,
    impulse: f32,
}

impl FrameLoad {
    pub fn sample(&mut self, reel: Reel) {
        self.peak = self.peak.max(reel.peak).max(reel.tension);
        // The clutch may engage or release within this tick. A live
        // tension sample alone cannot recover its momentum transfer.
        self.impulse += reel.impulse;
    }
}

impl Reel {
    #[cfg(test)]
    pub(super) fn at(length: f32) -> Self {
        Self {
            paid_out: length.into(),
            ..Self::default()
        }
    }

    pub(super) fn status(self, length: f32) -> ReelStatus {
        ReelStatus {
            paid_out: self.paid_out as f32,
            rate: self.rate,
            tension: self.tension,
            peak: self.peak.max(self.tension),
            impulse: self.impulse,
            waiting: self.waiting,
            slack: (self.paid_out as f32 - length).max(0.),
        }
    }

    // The HUD reports the signed change over the displayed frame, even
    // when the motor reached its requested length between substeps.
    pub(super) fn finish_frame(&mut self, before: Self, dt: f32, load: FrameLoad) {
        // Keep a brief load spike legible without treating it as a
        // sustained pull. The next tick uses only the live motor state.
        self.peak_time = (before.peak_time - dt).max(0.);
        self.peak = if self.peak_time > 0. {
            load.peak.max(before.peak)
        } else {
            load.peak
        };
        if load.peak >= ReelStatus::WARNING && load.peak >= self.peak {
            self.peak_time = 0.55;
        }
        self.impulse = load.impulse;
        let rate = ((self.paid_out - before.paid_out) / f64::from(dt)) as f32;
        self.rate = rate.clamp(-ReelStatus::MAX_TAKE_UP, ReelStatus::MAX_FEED);
    }

    // Shortening the geometric route releases slack, not an instantaneous
    // jump of the motor. A longer replacement can request more cable while
    // the suit waits on the old side of a corner.
    pub(super) fn wind(&mut self, target: f32, dt: f32) {
        self.wind_to(f64::from(target), dt);
    }

    pub(super) fn reserve_wire(&mut self, length: f32) {
        self.reserve = if length > 0. && length <= TETHER_LENGTH {
            length + ReelStatus::SLACK
        } else {
            0.
        };
    }

    fn wind_to(&mut self, target: f64, dt: f32) {
        let target = target.max(f64::from(self.reserve));
        let dt = f64::from(dt);
        let demand = target.clamp(0., f64::from(TETHER_LENGTH)) - self.paid_out;
        let delta = demand.clamp(
            -f64::from(ReelStatus::MAX_TAKE_UP) * dt,
            f64::from(ReelStatus::MAX_FEED) * dt,
        );
        self.paid_out += delta;
        self.rate = (delta / dt) as f32;
        self.tension = 0.;
        self.peak = 0.;
        self.impulse = 0.;
        self.waiting = false;
    }

    pub(super) fn follow(&mut self, length: f32, dt: f32) {
        // Stow the service loop over two metres before reaching the
        // terminal brake. Match drum and suit speed at both boundaries
        // and keep the take-up gradient at most 0.18 m per metre.
        let stopping = SUIT_SPEED * SUIT_SPEED / (2. * DECEL);
        let remaining = TETHER_LENGTH - length - stopping - 1.;
        let reserve = ReelStatus::SLACK * super::smooth(remaining / 2.);
        self.wind_to(f64::from(length) + f64::from(reserve), dt);
    }

    // A constrained turn needs less cable than its unconstrained trial.
    // Apply the rate limit once from the original drum position. Do not
    // report residual tension if real slack remains after the correction.
    pub(super) fn settle(&mut self, before: Self, length: f32, dt: f32) {
        if length < self.deployed() && self.tension > 0. {
            let pull = *self;
            *self = before;
            self.wind(length, dt);
            // Restoring slack ends the pull, but does not refund an
            // impulse that already changed the pilot's momentum.
            self.impulse = pull.impulse;
            self.peak = pull.peak.max(pull.tension);
            if self.deployed() <= length {
                self.tension = pull.tension;
            }
        }
    }

    pub(super) fn deployed(self) -> f32 {
        self.paid_out as f32
    }

    pub(super) fn reach(self) -> f32 {
        (self.deployed() + STROKE).min(TETHER_LENGTH)
    }

    // At a rigid stop, transport the tangent through the angle swept
    // by the last span. Simply projecting onto the new tangent loses a
    // factor of cos(angle) every tick. Parallel transport preserves its
    // norm and discards only the outward radial component. Use doubles
    // so the impulse is not dominated by float spacing at small dt.
    pub(super) fn redirect(&mut self, from: Vec3, to: Vec3, velocity: &mut Vec3, dt: f32) -> bool {
        let a = from.as_dvec3().normalize_or_zero();
        let b = to.as_dvec3().normalize_or_zero();
        let v = velocity.as_dvec3();
        let radial = a.dot(v);
        if radial < -0.00001 || b.dot(v) <= 0. || a.dot(b) <= 0. {
            return false;
        }
        let tangent = v - a * radial;
        let along = tangent.dot(b);
        let next = tangent - (a + b) * (along / (1. + a.dot(b)));
        // Integrate the magnitude of the pull, including the initial
        // radial catch. A vector difference measures the chord and
        // undercounts the load during a tight turn around a short leg.
        // The component normal to the sweep plane is unchanged.
        // Here along = in-plane tangent speed times sin(angle).
        let sine = a.cross(b).length();
        let turn = if sine > 0. {
            along.abs() * sine.atan2(a.dot(b)) / sine
        } else {
            0.
        };
        self.impulse = MASS * (radial.max(0.) + turn) as f32;
        self.tension = self.impulse / dt;
        *velocity = next.as_vec3();
        true
    }

    // Resolve radial travel and velocity together. A change of attitude
    // can exhaust the elastic stroke before the damper has time to react.
    pub(super) fn constrain(
        &mut self,
        old: f32,
        length: f32,
        outward: f32,
        swing: f32,
        dt: f32,
    ) -> (f32, f32) {
        let mut impulse = 0.;
        let mut correction = 0.;
        let stretch = length.min(TETHER_LENGTH) - self.deployed();
        if stretch >= 0. && outward > 0. {
            if stretch > 0. {
                let start = old - (self.paid_out - f64::from(self.rate) * f64::from(dt)) as f32;
                let relative = outward + swing / dt - self.rate;
                (impulse, correction, self.peak) = absorb(start, stretch, relative, outward, dt);
            }
            // Preserve the stopping distance before the rigid end. Only
            // the translational part of a turn spends that distance.
            // An inward turn gives back real stopping room. If the
            // old position rounded a few microns past the stopping
            // curve, absorb that rounding in position rather than
            // reporting a spurious impulse as speed approaches zero.
            let room = (TETHER_LENGTH - old - swing.min(0.)).max(0.);
            let stopping = outward * outward / (2. * DECEL);
            // Coast to the switching point before applying the brake.
            // A half-step catch spends only a quarter of a full step's
            // correction. A stop early in this tick leaves zero travel
            // for its remainder. Only a pre-existing overspeed (e.g.
            // thrust against the brake) requires an additional impulse.
            let limit = if stopping > room + POSITION_EPSILON {
                (2. * DECEL * room).sqrt()
            } else {
                outward
            };
            // Within a position ULP the remaining coast can round
            // to zero on every tick. Finish this low-speed stop.
            let coast = if room <= POSITION_EPSILON && outward * dt <= POSITION_EPSILON {
                0.
            } else {
                (room - stopping).max(0.) / outward
            };
            let active = (dt - coast).max(0.);
            let time = active.min(limit / DECEL);
            let brake = outward - limit + DECEL * time;
            if brake > impulse {
                impulse = brake;
                correction = (outward - limit) * dt * 0.5 + DECEL * time * (active - time * 0.5);
                if time > 0. {
                    self.peak = self.peak.max(MASS * DECEL);
                }
            }
        }
        // A turn about the backpack fitting can consume free travel
        // without adding radial momentum. Move the centre accordingly.
        let speed = (outward - impulse).max(0.);
        let reserve = speed * speed / (2. * DECEL);
        // Subtract the long span before adding the short reserve. The
        // last few microns of stopping distance would otherwise round
        // to the end stop and prematurely discard all remaining speed.
        let budget = swing.max(0.) + if impulse > 0. { POSITION_EPSILON } else { 0. };
        correction += (length - TETHER_LENGTH - correction + reserve).clamp(0., budget);
        let excess = length - self.reach();
        if excess >= correction {
            let limit = if self.reach() == TETHER_LENGTH {
                0.
            } else {
                self.rate.max(0.)
            };
            impulse = impulse.max(outward - limit);
        }
        self.impulse = MASS * impulse;
        self.tension = self.impulse / dt;
        (correction.max(excess), impulse)
    }

    // Accelerate with the suit jets, then coast and brake without having
    // to fire against a pulling winch. Solve the spring-damper for the
    // motor target in double precision: at 120 m a few microns of drum
    // roundoff would turn into a noisy force after division by dt.
    pub(super) fn recover(&mut self, old: f32, length: f32, assist: f32, dt: f32) -> bool {
        let (k, c, t) = (f64::from(SPRING), f64::from(DAMPER), f64::from(dt));
        let gap = self.paid_out - f64::from(old);
        let previous = (-gap).max(0.);
        let pull = if length > old {
            0.
        } else {
            0.5 * f64::from(assist.clamp(0., DECEL))
        };
        // A shortcut can leave metres of slack. Run at full take-up
        // until the first contact with the moving suit. Only the rest
        // of the tick is available to accelerate it through the cable.
        let closing = f64::from(ReelStatus::MAX_TAKE_UP) + f64::from(length - old) / t;
        let active = if gap <= 0. {
            t
        } else if closing > 0. {
            (t - gap / closing).max(0.)
        } else {
            0.
        };
        // Exact constant-force command for k x + c x' = pull. At zero
        // command this unloads the spring without pushing back.
        let blend = -(-k * active / c).exp_m1();
        let preload = previous + (pull / k - previous) * blend;
        self.wind_to(f64::from(length) - preload, dt);
        let stretch = f64::from(length) - self.paid_out;
        if length > self.reach() || (length > old && stretch > previous + 1e-7) {
            // A new guide must be reached by feeding real cable. Avoid
            // an artificial impulse from a jump in the geometric length.
            self.waiting = true;
            return false;
        }
        if stretch > 0. && active > 0. {
            if (stretch - preload).abs() <= 1e-12 {
                self.tension = MASS * pull as f32;
                self.impulse = self.tension * active as f32;
            } else {
                // Saturated drive or reserved cable. With constant drum
                // speed, force is linear in time. Integrate only its
                // positive part if the clutch opens partway through.
                let damping = c * (stretch - previous) / active;
                let start = k * previous + damping;
                let end = k * stretch + damping;
                let peak = start.max(end).max(0.);
                let low = start.min(end);
                let loaded = if low < 0. {
                    active * peak / (peak - low)
                } else {
                    active
                };
                self.tension = MASS * end.max(0.) as f32;
                self.peak = MASS * peak as f32;
                self.impulse = MASS * (0.5 * (peak + low.max(0.)) * loaded) as f32;
            }
        }
        true
    }

    // Rest-to-rest triangular or trapezoidal profile, integrated across
    // phase boundaries. Reach each corner at zero speed before changing
    // direction. Allow even an outward leg to stay within the drum rate.
    pub(super) fn travel(speed: f32, remaining: f32, dt: f32) -> (f32, f32) {
        if remaining <= 0. {
            return (0., 0.);
        }
        let (v, d, t) = (
            f64::from(speed.min(RECOVERY_SPEED)),
            f64::from(remaining),
            f64::from(dt),
        );
        let cap = f64::from(SUIT_SPEED.min(RECOVERY_SPEED));
        // A rounded position may be a fraction of a micron ahead of
        // the braking curve. Resolve this in displacement below. Dividing
        // by the tiny last span would amplify it into a spurious jerk.
        let mut a = f64::from(DECEL);
        if v * v > 2. * a * (d + f64::from(POSITION_EPSILON)) {
            a = v * v / (2. * d);
        }
        let peak = (a * d + 0.5 * v * v).sqrt().min(cap).max(v);
        let ramp = (peak - v) / a;
        let coast = ((d - (peak * peak - 0.5 * v * v) / a) / peak).max(0.);
        let total = ramp + coast + peak / a;
        if t >= total {
            (remaining, 0.)
        } else if t < ramp {
            ((t * (v + 0.5 * a * t)) as f32, (v + a * t) as f32)
        } else if t < ramp + coast {
            (
                ((v + peak) * ramp * 0.5 + peak * (t - ramp)) as f32,
                peak as f32,
            )
        } else {
            let left = total - t;
            let travel = (d - 0.5 * a * left * left).max(0.) as f32;
            let speed = if travel == remaining {
                0.
            } else {
                (a * left) as f32
            };
            (travel, speed)
        }
    }
}

// Exact passive catch. A slack line engages part-way through a tick.
// For positive extension x the critical response is
// x(t) = (x0 + (u0 + ω x0) t) exp(-ωt). Disengage at the first zero
// tensile force; a jacket cannot push, and its clutch dissipates any
// residual energy instead of accelerating the pilot back at the hull.
fn absorb(start: f32, stretch: f32, relative: f32, outward: f32, dt: f32) -> (f32, f32, f32) {
    let w = f64::from(FREQUENCY);
    let x = f64::from(start.max(0.));
    let u = f64::from(relative);
    let initial = 2. * u + w * x;
    if initial <= 0. || outward <= 0. || stretch <= 0. {
        return (0., 0., 0.);
    }
    let active = f64::from(dt) * f64::from(stretch) / f64::from(stretch - start.min(0.));
    let b = u + w * x;
    let mut t = active.min(initial / (w * b));
    let transfer = |time: f64| u - (u - w * b * time) * (-w * time).exp();
    let mut impulse = transfer(t).max(0.);
    if impulse > f64::from(outward) {
        // The pilot stops before the spring unloads. Freeze radial
        // travel there. Clipping only velocity would let the spring pull
        // the pilot backwards for the rest of this tick. Transfer is
        // monotone up to the first zero of the tensile force.
        impulse = f64::from(outward);
        if relative == outward {
            t = u / (w * b);
        } else {
            let mut low = 0.;
            for _ in 0..16 {
                let mid = (low + t) * 0.5;
                if transfer(mid) < impulse {
                    low = mid;
                } else {
                    t = mid;
                }
            }
        }
    }
    let decay = (-w * t).exp();
    let displacement = x + u * t - (x + b * t) * decay + impulse * (active - t);
    let peak = f64::from(MASS) * w * initial;
    (
        impulse as f32,
        displacement.clamp(0., impulse * active) as f32,
        peak as f32,
    )
}

#[cfg(test)]
mod tests;
