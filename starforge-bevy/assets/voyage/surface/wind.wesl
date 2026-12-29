// Shared by colour, shadow, depth and velocity passes. All coordinates
// use the same planet-fixed phase, including when a chart rebases.
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var<uniform> params: vec4f;
@group(constants::MATERIAL_BIND_GROUP) @binding(103) var<uniform> phases: array<vec4f,6>;

// Keep the alpha footprint independent of bend strength. The low
// three bits of each canopy coordinate belong to the wind only.
// Grass uses its complete UV pair for blade motion and leaf detail.
fn surface_uv(uv: vec2f) -> vec2f {
    if params.z < 0.5 { return uv; }
    let bin = vec2u(uv * 65535.0 + 0.5) >> vec2u(3u);
    return (vec2f(bin) * 8.0 + 3.5) / 65535.0;
}

fn wind_offset(pos: vec3f, uv: vec2f, frame: u32) -> vec3f {
    let canopy = params.z > 0.5;
    // Recover the six-bit stiffness of a canopy vertex before UV
    // interpolation. Bark and anchored joints have zero flex. Grass
    // uses the entire U channel and a per-blade phase in V.
    var flex = uv.x;
    if canopy {
        let code = vec2u(uv * 65535.0 + 0.5) & vec2u(7u);
        flex = f32((code.x << 3u) | code.y) * (1.0 / 63.0);
    }
    if flex <= 0.001 { return vec3f(0.0); }
    // The shadow camera is not the observer. Use the same local origin
    // for all passes so that swaying crowns match their silhouettes.
    let fade = 1.0 - smoothstep(120.0, 420.0, length(pos));
    if fade <= 0.001 { return vec3f(0.0); }
    let flow = phases[frame];
    let motion = phases[frame + 1u];
    let cycle = phases[frame + 2u];

    // The gust travels through trees and pasture on the same wavefront.
    // Project its heading into the local tangent plane. Where it points
    // straight up, lose lateral force smoothly without normalizing zero.
    let heading = flow.xz * inverseSqrt(max(dot(flow.xz, flow.xz), 0.0009));
    let across = vec2f(-heading.y, heading.x);
    let g = dot(pos, flow.xyz);
    let gust = 0.60 + 0.35 * sin(g + flow.w) + 0.20 * sin(g * 2.13 + cycle.x);
    let p = dot(pos, motion.xyz);
    let amp = params.y * fade * flex * flex;
    if canopy {
        // Slow branch loading, then a tip flutter in the wake of each
        // gust. Integer harmonics remain continuous across phase wraps.
        let surge = sin(p + motion.w);
        let wake = sin(p * 1.9 + cycle.y);
        let sway = 0.44 * surge + 0.23 * wake;
        let flutter = cos(p * 3.1 + cycle.z);
        let close = 1.0 - smoothstep(225.0, 3600.0, dot(pos, pos));
        let recoil = close * flex * (gust * gust) * (2.0 * flutter * flutter - 1.0);
        // The free edge of a leaflet flutters faster than the rachis.
        // A third harmonic stays periodic at the world phase seam and
        // needs no extra trig or per-vertex phase attribute.
        let ripple = close * flex * gust * flutter * (3.0 - 4.0 * flutter * flutter);
        let twist = 0.23 * flutter + 0.13 * recoil + 0.052 * ripple;
        let bend = heading * (0.57 + sway + 0.055 * recoil) + across * twist;
        // A loaded branch loses a little height. The finer motion is
        // shared by coincident sockets in all colour and depth passes.
        let lift = 0.10 * flutter + 0.095 * recoil + 0.054 * ripple - 0.11 * dot(bend, bend);
        return vec3f(bend.x, lift, bend.y) * (0.16 * amp * gust);
    }
    // Flex squared is proportional to length at the tip. Keep the main
    // bend coherent within a stand. Only the fine oscillation and lateral
    // flutter vary by blade. A bent stalk loses vertical height quadratically.
    let phase = uv.y * 6.2831853;
    let wave = 0.48 * sin(p + motion.w) + 0.18 * sin(p * 1.7 + cycle.y + phase);
    let flutter = 0.21 * cos(p * 0.8 + cycle.z + phase);
    let ripple = (1.0 - smoothstep(16.0, 625.0, dot(pos, pos)))
        * flex * gust * 0.09 * (2.0 * wave * wave - 0.35);
    let bend = gust * (heading * (0.66 + wave) + across * (flutter + ripple));
    return vec3f(bend.x, -0.11 * dot(bend, bend), bend.y) * (0.116 * amp);
}

// Rotate the shading frame with the existing displacement. A short
// grass blade turns farther than a long branch at equal deflection.
// The small-angle rotation is second order to keep glints from pulsing.
// No second wind evaluation in either the mesh or the vertex path.
fn wind_normal(normal: vec3f, displacement: vec3f) -> vec3f {
    if dot(displacement, displacement) < 1e-12 { return normal; }
    let tilt = displacement.xz * select(2.45, 1.34, params.z > 0.5);
    let axis = vec3f(tilt.y, 1.46 * displacement.y, -tilt.x);
    let turn = cross(axis, normal);
    return normalize(normal + turn + 0.5 * cross(axis, turn));
}
