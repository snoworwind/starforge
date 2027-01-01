// Scene-linear HDR, after bloom and before AgX. The camera's exposure is
// already in the source. Estimate a local base in stops without readback.
import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;

struct LocalExposure {
    strength: f32,
    voyage: u32,
}
@group(0) @binding(0) var scene: texture_2d<f32>;
@group(0) @binding(1) var scene_sampler: sampler;
@group(0) @binding(2) var<uniform> settings: LocalExposure;

fn stops(rgb: vec3<f32>) -> f32 {
    return log2(max(dot(rgb, vec3<f32>(0.2126, 0.7152, 0.0722)), 0.0000152587890625));
}

// Spatial falloff is supplied by the ring. Reject large luminance steps
// across window frames and silhouettes so a bright sky cannot dim a wall.
fn meter(uv: vec2<f32>, center: f32) -> vec2<f32> {
    let sample_ev = stops(textureSampleLevel(scene, scene_sampler, uv, 0.0).rgb);
    let delta = sample_ev - center;
    let weight = 1.0 / (1.0 + 0.22 * delta * delta);
    return vec2<f32>(sample_ev * weight, weight);
}

@fragment
fn fragment(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let pixel = textureSampleLevel(scene, scene_sampler, in.uv, 0.0);
    let ev = stops(pixel.rgb);
    let size = vec2<f32>(textureDimensions(scene));
    let step_uv = max(1.0, size.y / 360.0) / size;
    var accum = vec2<f32>(ev, 1.0) * 2.0;
    // Three rotated rings with resolution-relative radii.
    for (var i = 0; i < 4; i++) {
        let axis = array<vec2<f32>, 4>(vec2<f32>(1,0), vec2<f32>(0,1),
            vec2<f32>(-1,0), vec2<f32>(0,-1))[i];
        let side = vec2<f32>(-axis.y, axis.x);
        accum += meter(in.uv + step_uv * axis, ev);
        accum += meter(in.uv + step_uv * (axis + side) * 3.0, ev) * 0.8;
        accum += meter(in.uv + step_uv * (axis * 10.0 + side * 4.0), ev) * 0.5;
    }
    let base = accum.x / accum.y;
    // Keep black and near-black unlit areas intact, retain emissive peaks,
    // and apply one RGB gain to preserve chromaticity.
    let shadow = (1.0 - smoothstep(-6.8, -2.4, base)) * smoothstep(-12.0, -7.8, ev);
    let highlight = smoothstep(-1.7, 1.8, base) * (1.0 - smoothstep(2.0, 6.0, ev));
    var adjustment = 1.45 * shadow - 0.48 * highlight;
    if settings.voyage != 0u {
        // Recover local contrast inside bright cloud banks and shaded
        // ridges. Suppress the residual across high-contrast silhouettes
        // and keep stars and unlit space out of the detail pass.
        let delta = ev - base;
        let range = smoothstep(-8.0,-4.0,ev)*(1.0-smoothstep(1.5,4.0,ev));
        let detail = delta/(1.0+1.6*delta*delta);
        // Mild optical falloff, measured in stops. Protect the central
        // flight instruments and let emissive peaks retain their energy.
        let offset = in.uv*2.0-1.0;
        let edge = smoothstep(0.32,2.0,dot(offset,offset));
        adjustment += range*(0.34*detail-0.26*edge);
    }
    let gain = exp2(settings.strength * adjustment);
    return vec4<f32>(pixel.rgb * gain, pixel.a);
}
