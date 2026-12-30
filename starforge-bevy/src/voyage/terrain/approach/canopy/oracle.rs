//! Independent static test of the *whole* swept solid in double precision.
//! Move the triangle backwards by the travel vector, plus an optional
//! downward extrusion for rock. Intersect that convex prism with the box.
//! No time sampling, spatial bins, interval clipper or branch hierarchy.
use super::*;

pub(in crate::voyage::terrain::approach) fn overlap(
    tri: [Vec3; 3],
    center: Vec3,
    rotation: Quat,
    half: Vec3,
    travel: Vec3,
    rock: bool,
) -> bool {
    let inv = rotation.as_dquat().normalize().inverse();
    let tri = tri.map(|p| inv * (p.as_dvec3() - center.as_dvec3()));
    let d = inv * travel.as_dvec3();
    let up = if rock { inv * DVec3::Y } else { DVec3::ZERO };
    let [a, b, c] = tri;
    let box_axes = [DVec3::X, DVec3::Y, DVec3::Z];
    let face = |n: DVec3| {
        let radius = n.abs().dot(half.as_dvec3()) + 1e-11 * n.length();
        let [x, y, z] = tri.map(|p| n.dot(p));
        let motion = n.dot(d);
        let vertical = up.dot(n);
        let tol = n.length() * 1e-12;
        (vertical > tol || x.min(y).min(z) - motion.max(0.) <= radius)
            && (vertical < -tol || x.max(y).max(z) - motion.min(0.) >= -radius)
    };
    if !face((b - a).cross(c - a)) || !face(d.cross(up)) || !box_axes.into_iter().all(face) {
        return false;
    }
    for edge in [b - a, c - b, a - c, d, up] {
        if !box_axes.into_iter().all(|axis| face(axis.cross(edge)))
            || !face(edge.cross(d))
            || !face(edge.cross(up))
        {
            return false;
        }
    }
    true
}
