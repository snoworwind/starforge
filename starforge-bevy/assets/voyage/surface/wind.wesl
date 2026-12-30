// Shared by colour, shadow, depth and velocity passes. All coordinates
// use the same planet-fixed phase, including when a chart rebases.
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var<uniform> params: vec4f;
@group(constants::MATERIAL_BIND_GROUP) @binding(103) var<uniform> phases: array<vec4f,6>;

// The integer part selects the atlas cell. Three low bits of each
// UNORM16 channel remain as exact binary fractions after the division.
fn canopy_bins(uv: vec2f) -> vec2f {
    return round(uv * 65535.0) * (1.0 / 8.0);
}

// Keep the alpha footprint independent of bend strength. The low
// three bits of each canopy coordinate belong to the wind only.
// Grass uses its complete UV pair for blade motion and leaf detail.
fn surface_uv(uv: vec2f) -> vec2f {
    if params.z < 0.5 { return uv; }
    let bin = floor(canopy_bins(uv));
    return (bin * 8.0 + 3.5) / 65535.0;
}

fn wind_offset(pos: vec3f, uv: vec2f, frame: u32) -> vec3f {
    let canopy = params.z > 0.5;
    // Recover the six-bit stiffness of a canopy vertex before UV
    // interpolation. Bark and anchored joints have zero flex. Grass
    // uses the entire U channel and a per-blade phase in V.
    var flex = uv.x;
    if canopy {
        // Recover (u_low << 3) | v_low from (u_low, v_low) / 8.
        flex = dot(fract(canopy_bins(uv)), vec2f(64.0, 8.0)) * (1.0 / 63.0);
    }
    if flex <= 0.001 { return vec3f(0.0); }
    // The shadow camera is not the observer. Use the same local origin
    // for all passes so that swaying crowns match their silhouettes.
    let range2 = dot(pos, pos);
    if range2 >= 420.0 * 420.0 { return vec3f(0.0); }
    let fade = 1.0 - smoothstep(120.0, 420.0, sqrt(range2));
    let flow = phases[frame];
    let motion = phases[frame + 1u];
    let cycle = phases[frame + 2u];

    // The gust travels through trees and pasture on the same wavefront.
    // Project its heading into the local tangent plane. Where it points
    // straight up, lose lateral force smoothly without normalizing zero.
    let heading = flow.xz * inverseSqrt(max(dot(flow.xz, flow.xz), 0.0009));
    let across = vec2f(-heading.y, heading.x);
    let g = dot(pos, flow.xyz);
    let front = g + flow.w;
    let gust = 0.60 + 0.35 * sin(front) + 0.20 * sin(g * 2.13 + cycle.x);
    let p = dot(pos, motion.xyz);
    let amp = params.y * fade * flex * flex;
    if canopy {
        // Wind::advance supplies +3.45 and -1.15 rad/s. The integer
        // combination below cancels time and survives both phase wraps.
        // A stationary proxy for sheltered pockets slows inner branches
        // more than exposed tips and steers the flow around either side.
        let diversion = sin(p * 1.9 + cycle.y + 3.0 * front);
        let shelter = (1.0 - diversion * diversion) * (0.29 - 0.145 * flex);
        // A slower crest moves downwind (+1.55 - 2*1.15 rad/s).
        // The free end takes longer to load than its supporting branch.
        let surge = sin(p + motion.w + 2.0 * front + 0.48 * flex);
        let drag = 0.596 + 0.42 * surge + 0.14 * gust;
        var crosswind = 0.23 * diversion * drag + 0.10 * surge;
        var roll = 0.0;
        if range2 < 3600.0 {
            // Shake the leaf tips out of phase with the wood. Twist and
            // lift share a third harmonic but recoil in opposite directions.
            let flutter = cos(p * 3.1 + cycle.z - front + 0.58 * surge - 0.84 * flex);
            let square = flutter * flutter;
            let recoil = 0.18 * square - 0.09;
            let ripple = flutter * (0.291 - 0.188 * square);
            let tip = (1.0 - smoothstep(225.0, 3600.0, range2)) * flex * gust;
            crosswind += tip * (ripple + recoil);
            roll = 0.8 * tip * (ripple - recoil);
        }
        let bend = heading * drag + across * crosswind;
        // At unit strength gust <= 1.15, drag <= 1.177 and absolute
        // crosswind <= 0.701. Stay below Tree::crown_bounds margins
        // (0.32 m horizontally and 0.12 m vertically) at full flex.
        let lift = roll - 0.11 * gust * dot(bend, bend);
        return vec3f(bend.x, lift, bend.y) * (0.16 * amp * gust * (1.0 - shelter));
    }
    // Flex squared is proportional to length at the tip. Keep the main
    // bend coherent within a stand. Only the fine oscillation and lateral
    // flutter vary by blade. A bent stalk loses vertical height quadratically.
    let phase = uv.y * 6.2831853;
    let wave = 0.48 * sin(p + motion.w) + 0.18 * sin(p * 1.7 + cycle.y + phase);
    let flutter = 0.21 * cos(p * 0.8 + cycle.z + phase);
    let ripple = (1.0 - smoothstep(16.0, 625.0, range2))
        * flex * gust * 0.09 * (2.0 * wave * wave - 0.35);
    let bend = gust * (heading * (0.66 + wave) + across * (flutter + ripple));
    return vec3f(bend.x, -0.11 * dot(bend, bend), bend.y) * (0.116 * amp);
}

// Rotate the shading frame with the existing displacement. A short
// grass blade turns farther than a long branch at equal deflection.
// The Cayley rotation preserves angles between unit normals and
// leaves Bevy's zero normal for degenerate vertices untouched.
fn wind_normal(normal: vec3f, displacement: vec3f) -> vec3f {
    if dot(displacement, displacement) == 0.0 { return normal; }
    let tilt = displacement.xz * select(1.225, 0.67, params.z > 0.5);
    let axis = vec3f(tilt.y, 0.73 * displacement.y, -tilt.x);
    let turn = cross(axis, normal);
    let scale = 2.0 / (1.0 + dot(axis, axis));
    return normal + (turn + cross(axis, turn)) * scale;
}
