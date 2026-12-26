//! Shared bearings for the suit scanner, docking and space combat.
//! Use the actual camera basis so free-look, banking and cockpit agree.
use super::{
    ALERT, AMBER, HudRuntime, MINT, WELL,
    hud::{badge, projected},
};
use crate::space::{ShipState, SpaceGame, station_mesh::station_model_for_seed};
use bevy::prelude::{Camera, GlobalTransform, Vec3};
use bevy_egui::egui::{Color32, Painter, Pos2, Rect, Stroke, Vec2, vec2};

fn edge(screen: Rect, direction: Vec2) -> (Pos2, Vec2) {
    let dir = if direction.length_sq() < 1e-6 {
        Vec2::X
    } else {
        direction.normalized()
    };
    let axes = (screen.size() * vec2(0.36, 0.255)).max(Vec2::splat(1.));
    let r = 1. / (dir / axes).length();
    (screen.center() + dir * r, dir)
}

#[derive(Clone, Copy)]
enum Kind {
    Station,
    Closed,
    Danger,
    Ore,
    Warp,
}

fn beacon(
    paint: &Painter,
    screen: Rect,
    camera: (&Camera, &GlobalTransform),
    point: Vec3,
    kind: Kind,
    text: Option<String>,
) {
    let (cam, tf) = camera;
    let local = tf.rotation().inverse() * (point - tf.translation());
    if !local.is_finite() || local.length_squared() < 1e-6 {
        return;
    }
    let color = match kind {
        Kind::Station => MINT,
        Kind::Danger | Kind::Closed => ALERT,
        Kind::Ore | Kind::Warp => AMBER,
    };
    let bounds = screen.shrink2(screen.size() * vec2(0.095, 0.22));
    let projected = projected(cam, tf, screen, point).filter(|_| local.z < 0.);
    let pos = if let Some(pos) = projected.filter(|p| bounds.contains(*p)) {
        let radius = if matches!(kind, Kind::Danger) {
            12.
        } else {
            10.
        };
        let x = Vec2::X * radius;
        let y = Vec2::Y * radius;
        for stroke in [Stroke::new(3.75, WELL), Stroke::new(1.65, color)] {
            match kind {
                Kind::Station | Kind::Closed => {
                    paint.circle_stroke(pos, radius, stroke);
                    if matches!(kind, Kind::Closed) {
                        let slash = (x - y) * 0.75;
                        paint.line_segment([pos - slash, pos + slash], stroke);
                    }
                    for d in [x, -x, -y] {
                        paint.line_segment([pos + d * 0.75, pos + d * 1.4], stroke);
                    }
                }
                Kind::Danger => {
                    for d in [x, -x] {
                        paint.line_segment([pos + d - y * 0.58, pos + d + y * 0.58], stroke);
                        for h in [y, -y] {
                            paint.line_segment(
                                [pos + d + h * 0.58, pos + d * 0.65 + h * 0.91],
                                stroke,
                            );
                        }
                    }
                }
                Kind::Ore | Kind::Warp => {
                    for d in [x, -x] {
                        for h in [y, -y] {
                            paint.line_segment([pos + d, pos + h], stroke);
                        }
                    }
                }
            }
        }
        pos
    } else {
        // Behind the camera, projection would reflect both axes. Give a
        // stable turn instruction even at exactly 180 degrees.
        let dir = projected.map_or_else(|| vec2(local.x, -local.y), |p| p - screen.center());
        let (pos, dir) = edge(screen, dir);
        let side = vec2(-dir.y, dir.x);
        for stroke in [Stroke::new(5., WELL), Stroke::new(2.5, color)] {
            for sign in [-1., 1.] {
                paint.line_segment([pos - dir * 5. + side * sign * 6., pos + dir * 5.], stroke);
            }
        }
        pos
    };
    if let Some(text) = text {
        let above = matches!(kind, Kind::Ore | Kind::Danger);
        let width = screen.width().min(190.);
        let mut at = pos + vec2(0., if above { -28. } else { 29. });
        let room = (screen.width() - width).max(0.) * 0.5;
        at.x = screen.center().x + (at.x - screen.center().x).clamp(-room, room);
        badge(paint, at, width, text, 12., color);
    }
}

pub(super) fn survey(
    paint: &Painter,
    screen: Rect,
    eye: Vec3,
    runtime: &HudRuntime,
    camera: (&Camera, &GlobalTransform),
) {
    let Some(echo) = runtime.scan.as_deref().and_then(|scan| scan.focus()) else {
        return;
    };
    let delta = echo.center() - eye;
    let name = crate::data::block_by_id(echo.block_id).name;
    beacon(
        paint,
        screen,
        camera,
        echo.center(),
        Kind::Ore,
        Some(format!(
            "{name}  {:.0} m  {:+.0} m",
            delta.length(),
            delta.y
        )),
    );
}

pub(super) fn orbital(
    paint: &Painter,
    screen: Rect,
    ship: &ShipState,
    game: &SpaceGame,
    runtime: &HudRuntime,
    camera: (&Camera, &GlobalTransform),
) {
    let origin = ship.pos.as_vec3();
    if let Some(lock) = &game.warp_lock {
        beacon(
            paint,
            screen,
            camera,
            origin + crate::space::galaxy_dir(lock.seed) * 5000.,
            Kind::Warp,
            None,
        );
    } else {
        let station =
            station_model_for_seed(game.galaxy.seed).hover_point(Vec3::from(game.galaxy.station));
        let dist = origin.distance(station);
        let defense = runtime.defense.as_deref().filter(|d| d.active());
        let kind = if defense.is_some() {
            Kind::Closed
        } else {
            Kind::Station
        };
        let text = if let Some(shield) = defense {
            format!("封港 · 护盾 {:.1} s", shield.remaining)
        } else if game.dock_cd > 0. && dist < 150. {
            format!("离港保护  {:.1} s", game.dock_cd)
        } else if dist < 250. {
            format!("泊位  {:.0} u  高差 {:+.0}", dist, station.y - origin.y)
        } else {
            format!("空间站  {:.0} u", dist)
        };
        beacon(paint, screen, camera, station, kind, Some(text));
    }
    let danger = runtime
        .visitors
        .iter()
        .filter(|(v, _)| v.hostile && v.hp > 0.)
        .map(|(_, tf)| (tf.translation.distance_squared(origin), tf.translation))
        .filter(|(d2, _)| *d2 < 300. * 300.)
        .min_by(|a, b| a.0.total_cmp(&b.0));
    if let Some((d2, point)) = danger {
        beacon(
            paint,
            screen,
            camera,
            point,
            Kind::Danger,
            Some(format!("敌舰  {:.0} u", d2.sqrt())),
        );
    }
}

/// Pitch ticks on the banked horizon. The fixed sight identifies level
/// flight during a landing even when the landscape has no clear horizon.
pub(super) fn attitude(paint: &Painter, screen: Rect, ship: &ShipState) {
    if screen.height() < 410. || screen.width() < 480. {
        return;
    }
    let center = screen.center();
    let (s, c) = ship.cam_roll.sin_cos();
    let axis = vec2(c, s);
    let down = vec2(-s, c);
    let scale = (screen.height() / 75.).clamp(4., 15.);
    let pitch = ship.pitch.to_degrees();
    let base = (pitch / 5.).round() as i32;
    for i in base - 2..=base + 2 {
        let delta = pitch - (i * 5) as f32;
        if delta.abs() > 10. {
            continue;
        }
        let pos = center + down * (delta * scale);
        let color = if i == 0 {
            AMBER
        } else {
            Color32::from_white_alpha(165)
        };
        for dir in [-1., 1.] {
            let start = pos + axis * (dir * 38.);
            let end = start + axis * dir * if i == 0 { 35. } else { 15. };
            for stroke in [Stroke::new(3., WELL), Stroke::new(1.4, color)] {
                paint.line_segment([start, end], stroke);
                if i != 0 {
                    paint.line_segment([end, end + down * i.signum() as f32 * 4.], stroke);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn off_screen_bearings_are_finite_inside_safe_area() {
        for size in [vec2(320., 240.), vec2(1920., 1080.), vec2(3440., 1440.)] {
            let screen = Rect::from_min_size(Pos2::new(11., 37.), size);
            for direction in [Vec2::ZERO, Vec2::X, -Vec2::Y, vec2(-0.6, 0.32)] {
                let (pos, dir) = edge(screen, direction);
                assert!(screen.shrink(15.).contains(pos));
                assert!(dir.dot(direction) >= 0.);
            }
        }
    }
}
