// Additional linear atlas aligned with the procedural 16x16 block tiles.
import bevy_pbr::render::{
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{alpha_discard, apply_pbr_lighting, main_pass_post_lighting_processing, calculate_tbn_mikktspace},
    mesh_view_bindings::view,
    forward_io::{VertexOutput, FragmentOutput},
};
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var relief_map: texture_2d<f32>;
struct SurfaceUniform {
    sun_wet: vec4<f32>,
    tint_strength: vec4<f32>,
    terrain_sky: vec4<f32>,
    wave: vec4<f32>,
    echo: vec4<f32>,
}
@group(constants::MATERIAL_BIND_GROUP) @binding(102) var<uniform> lighting: SurfaceUniform;

// Walk texel boundaries rather than sampling a filtered ramp. The first
// intersection can be a floor (zero side normal) or a vertical riser.
struct ReliefHit {
    uv_wall: vec4<f32>,
    properties: vec4<f32>,
    cell: vec2<i32>,
}
fn relief_hit(origin: vec2<f32>, slope: vec2<f32>) -> ReliefHit {
    let tile = floor(origin / 16.0) * 16.0;
    let stride = sign(slope);
    let dt = 1.0 / max(abs(slope), vec2<f32>(0.00001));
    var cell = floor(origin);
    var next = select(fract(origin), 1.0 - fract(origin), slope >= vec2<f32>(0.0)) * dt;
    var entered = 0.0;
    var wall = vec2<f32>(0.0);
    for (var i = 0; i < 10; i += 1) {
        let sample = textureLoad(relief_map, vec2<i32>(cell), 0);
        let depth = sample.r;
        if depth < entered {
            return ReliefHit(vec4<f32>(cell + 0.5, wall), sample, vec2<i32>(cell));
        }
        if depth <= min(next.x, next.y) {
            return ReliefHit(vec4<f32>(clamp(origin + slope * depth, cell + 0.001, cell + 0.999), 0.0, 0.0), sample, vec2<i32>(cell));
        }
        let axis = select(vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), next.x < next.y);
        entered = min(next.x, next.y);
        wall = -stride * axis;
        cell -= wall;
        if any(cell < tile) || any(cell >= tile + 16.0) { break; }
        next += axis * dt;
    }
    return ReliefHit(vec4<f32>(origin, 0.0, 0.0), vec4<f32>(0.0), vec2<i32>(-1));
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    let sun_wet = lighting.sun_wet;
    let tint_strength = lighting.tint_strength;
    var surface = in;
    var local_sky = 0.0;
    @if(VERTEX_COLORS) {
        // Only opaque terrain stores sky access above alpha 1. Glass
        // and alpha-tested foliage retain their original coverage.
        local_sky = clamp(in.color.a - 1.0, 0.0, 1.0);
        surface.color = vec4<f32>(in.color.rgb, min(in.color.a, 1.0));
    }
    var side = vec3<f32>(0.0);
    var properties = vec4<f32>(0.0, 1.0, 0.0, 0.0);
    @if(VERTEX_UVS_A && VERTEX_TANGENTS) {
        // Derivatives must stay outside divergent control flow.
        let size = vec2<f32>(textureDimensions(relief_map));
        let uv = in.uv * size;
        let span = fwidth(uv);
        if textureNumLevels(relief_map) > 1u {
            let width = max(span.x, span.y);
            let eye = view.world_position - in.world_position.xyz;
            let fade = (1.0 - smoothstep(5.0, 16.0, length(eye)))
                * (1.0 - smoothstep(0.55, 1.5, width));
            if fade > 0.0 && is_front {
                let tbn = calculate_tbn_mikktspace(in.world_normal, in.world_tangent);
                let local = transpose(tbn) * normalize(eye);
                let hit = relief_hit(uv, -local.xy * (1.333 * fade / max(local.z, 0.20)));
                surface.uv = hit.uv_wall.xy / size;
                side = tbn * vec3<f32>(hit.uv_wall.zw, 0.0) * fade;
                // Nonzero fade implies width < 1.5, so the original mip is
                // always zero. Reuse all channels of the final height fetch.
                let cell = vec2<i32>(surface.uv * size);
                properties = hit.properties;
                if any(cell != hit.cell) || hit.cell.x < 0 {
                    properties = textureLoad(relief_map, cell, 0);
                }
            } else {
                let level = clamp(floor(log2(max(1.0, width))), 0.0, 4.0);
                properties = textureLoad(relief_map, vec2<i32>(uv / exp2(level)), i32(level));
            }
        }
    }
    var pbr = pbr_input_from_standard_material(surface, is_front);
    pbr.material.base_color = alpha_discard(pbr.material.flags, pbr.material.alpha_cutoff, pbr.material.base_color);
    pbr.N = normalize(pbr.N + 1.45 * side);
    pbr.diffuse_occlusion *= properties.g;
    // Open rock darkens first. Occluded pits keep a rougher, porous
    // finish than exposed flats. Direct sky access is zero under roofs.
    let exposure = smoothstep(0.04, 0.92, local_sky);
    let wet = sun_wet.w * smoothstep(0.05, 0.88, in.world_normal.y)
        * mix(0.14, 1.0, exposure) * mix(0.53, 1.0, properties.g);
    let albedo = pbr.material.base_color.rgb * (1.0 - 0.30 * wet * properties.b);
    pbr.material.base_color = vec4<f32>(albedo, pbr.material.base_color.a);
    pbr.material.perceptual_roughness = mix(pbr.material.perceptual_roughness, 0.20, wet * (0.84 - 0.42 * properties.b));
    var out: FragmentOutput;
    let lit = apply_pbr_lighting(pbr);
    // Thin foliage and ice transmit a small, tinted fraction of backlight.
    let back = max(0.0, -dot(pbr.world_normal, sun_wet.xyz));
    let scatter = albedo * tint_strength.rgb * tint_strength.w * properties.a * back * 0.29;
    let sky_access = max(0.0, local_sky - lighting.terrain_sky.w);
    let skylight = albedo * lighting.terrain_sky.rgb * sky_access * properties.g;
    var radiance = lit.rgb + scatter + skylight;
    // Survey overlays use exposed linear light before distance fog. The
    // front follows actual geometry, including cliffs and cave walls.
    if lighting.wave.w > 0.0 {
        let lag = lighting.wave.z - distance(in.world_position.xz, lighting.wave.xy);
        let crest = 1.0 - smoothstep(0.04, 0.43, abs(lag));
        let tail = smoothstep(0.0, 0.45, lag) * (1.0 - smoothstep(0.45, 3.6, lag));
        radiance += vec3<f32>(0.026, 0.67, 0.86) * (crest + 0.19 * tail) * lighting.wave.w;
    }
    if lighting.echo.w > 0.0 {
        // Only the exposed faces of the actual ore voxel are highlighted.
        // The HUD carries the bearing when the vein is still underground.
        let delta = abs(in.world_position.xyz - in.world_normal * 0.02 - lighting.echo.xyz);
        if max(max(delta.x, delta.y), delta.z) < 0.5 {
            let border = max(max(delta.x * delta.y, delta.y * delta.z), delta.z * delta.x);
            let edge = smoothstep(0.195, 0.235, border);
            radiance += vec3<f32>(1.0, 0.46, 0.08) * (0.09 + 0.83 * edge) * lighting.echo.w;
        }
    }
    out.color = main_pass_post_lighting_processing(pbr, vec4<f32>(radiance, lit.a));
    return out;
}
