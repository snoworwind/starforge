// Shared by colour, shadow, depth and velocity passes. All coordinates
// use the same planet-fixed phase, including when a chart rebases.
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var<uniform> params: vec4f;
@group(constants::MATERIAL_BIND_GROUP) @binding(103) var<uniform> phases: array<vec4f,6>;

fn wind_offset(pos: vec3f, uv: vec2f, frame: u32) -> vec3f {
    let canopy = params.z > 0.5;
    // Decode the three low U bits of a canopy vertex here, before UV
    // interpolation. Bark and anchored joints have zero flex. Grass
    // uses the entire U channel and a per-blade phase in V.
    var flex = uv.x;
    if canopy {
        flex = f32(u32(uv.x * 65535.0 + 0.5) & 7u) * (1.0 / 7.0);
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
        let sway = 0.44 * sin(p + motion.w) + 0.23 * sin(p * 1.9 + cycle.y);
        let flutter = cos(p * 3.1 + cycle.z) * 0.25;
        let bend = heading * (0.57 + sway) + across * flutter;
        let offset = vec3f(bend.x, flutter * 0.38, bend.y);
        return offset * (0.16 * amp * gust);
    }
    // Flex squared is proportional to length at the tip. Keep the main
    // bend coherent within a stand. Only the fine oscillation and lateral
    // flutter vary by blade. A bent stalk loses vertical height quadratically.
    let phase = uv.y * 6.2831853;
    let wave = 0.48 * sin(p + motion.w) + 0.18 * sin(p * 1.7 + cycle.y + phase);
    let flutter = 0.21 * cos(p * 0.8 + cycle.z + phase);
    let bend = gust * (heading * (0.66 + wave) + across * flutter);
    return vec3f(bend.x, -0.11 * dot(bend, bend), bend.y) * (0.116 * amp);
}
