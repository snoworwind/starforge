// A wind-aligned radiating sheet. The hull's support normals are continuous
// even where the curved bow rolls onto the cooler, open wake.
import bevy_pbr::render::{
    mesh_view_bindings::view,
    forward_io::{VertexOutput, FragmentOutput},
};

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> plasma: vec4f;

// Carry the phase and its two screen gradients together. Warping one
// filtered wave by another must not take derivatives of fwidth results.
fn phase_at(value: f32) -> vec3f {
    return vec3f(value, dpdx(value), dpdy(value));
}

fn band_weight(phase: vec3f) -> f32 {
    return 1.0 - smoothstep(0.85, 3.0, abs(phase.y) + abs(phase.z));
}

// The filter width is constant over a pixel. Propagate the local sine
// derivative analytically to the finer filaments.
fn warp(phase: vec3f) -> vec3f {
    return vec3f(sin(phase.x), cos(phase.x) * phase.yz) * band_weight(phase);
}

fn band(phase: vec3f) -> f32 {
    return sin(phase.x) * band_weight(phase);
}

@fragment
fn fragment(in: VertexOutput) -> FragmentOutput {
    let ray = normalize(view.world_position - in.world_position.xyz);
    let mu = abs(dot(ray, normalize(in.world_normal)));
    // A thin transparent skin has a discontinuity at its silhouette. Give
    // the shock a finite falloff and feather subpixel edges under minification.
    let soft = smoothstep(0.075, 0.48 + min(0.25, fwidth(mu)), mu);
    let path = soft * (1.13 - 0.34 * smoothstep(0.42, 1.0, mu));

    let a = in.color.x;
    let along = in.color.y;
    let t = plasma.x;
    let heat = plasma.y;
    // Integer turns close the seam across azimuth. Pin the stagnation
    // region and advect filaments downstream, not around the hull.
    let azimuth = phase_at(a);
    let axis = phase_at(along);
    let clock = vec3f(t, 0.0, 0.0);
    let curl = warp(6.0*azimuth - 4.0*axis + 0.6*clock);
    let phase = azimuth + 0.027 * curl + 0.015 * warp(13.0*azimuth + 11.0*axis - 3.6*clock);
    let lanes = band(17.0*phase + 1.4*curl);
    let eddies = band(37.0*phase + 17.0*axis - 6.7*clock);
    let fine = band(79.0*phase + 22.0*axis - 10.4*clock);
    let plume = smoothstep(-0.36, 0.28, along);
    let strength = smoothstep(-0.87, -0.06, along);
    let variation = strength * (0.32 * lanes + 0.19 * eddies + 0.155 * fine);
    let stream = max(0.0, 1.0 + variation * (0.85 + 0.9 * plume));
    let flux = heat * (1.0 - 0.85 * smoothstep(-0.08, 0.54, along));
    let hot = clamp(flux * (0.9 + 0.29 * variation), 0.0, 1.0);
    let warm = mix(vec3f(1.09, 0.077, 0.021), vec3f(1.78, 0.56, 0.12), hot);
    let tint = mix(warm, vec3f(2.18, 1.56, 1.04), smoothstep(0.58, 1.0, hot));
    let intensity = in.color.z * in.color.w * stream * path * heat;
    var out: FragmentOutput;
    // Zero alpha with a premultiplied pass adds light without darkening
    // the cloud deck or the actual hull seen through the sheet.
    out.color = vec4f(tint * intensity, 0.0);
    return out;
}
