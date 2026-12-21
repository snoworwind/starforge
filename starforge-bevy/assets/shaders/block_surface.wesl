// Additional linear atlas aligned with the procedural 16x16 block tiles.
import bevy_pbr::render::{
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{alpha_discard, apply_pbr_lighting, main_pass_post_lighting_processing, calculate_tbn_mikktspace},
    mesh_view_bindings::view,
    forward_io::{VertexOutput, FragmentOutput},
};
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var relief_map: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(102) var<uniform> sun_wet: vec4<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(103) var<uniform> tint_strength: vec4<f32>;

// Walk texel boundaries rather than sampling a filtered ramp. The first
// intersection can be a floor (zero side normal) or a vertical riser.
fn relief_hit(origin: vec2<f32>, slope: vec2<f32>) -> vec4<f32> {
    let tile = floor(origin / 16.0) * 16.0;
    let stride = sign(slope);
    let dt = 1.0 / max(abs(slope), vec2<f32>(0.00001));
    var cell = floor(origin);
    var next = select(fract(origin), 1.0 - fract(origin), slope >= vec2<f32>(0.0)) * dt;
    var entered = 0.0;
    var wall = vec2<f32>(0.0);
    for (var i = 0; i < 10; i += 1) {
        let depth = textureLoad(relief_map, vec2<i32>(cell), 0).r;
        if depth < entered {
            return vec4<f32>(cell + 0.5, wall);
        }
        if depth <= min(next.x, next.y) {
            return vec4<f32>(clamp(origin + slope * depth, cell + 0.001, cell + 0.999), 0.0, 0.0);
        }
        let axis = select(vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), next.x < next.y);
        entered = min(next.x, next.y);
        wall = -stride * axis;
        cell -= wall;
        if any(cell < tile) || any(cell >= tile + 16.0) { break; }
        next += axis * dt;
    }
    return vec4<f32>(origin, 0.0, 0.0);
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    var surface = in;
    var side = vec3<f32>(0.0);
    var properties = vec4<f32>(0.0, 1.0, 0.0, 0.0);
    @if(VERTEX_UVS_A && VERTEX_TANGENTS) {
        let eye = view.world_position - in.world_position.xyz;
        let tbn = calculate_tbn_mikktspace(in.world_normal, in.world_tangent);
        let local = transpose(tbn) * normalize(eye);
        let size = vec2<f32>(textureDimensions(relief_map));
        let uv = in.uv * size;
        let span = fwidth(uv);
        let fade = (1.0 - smoothstep(5.0, 16.0, length(eye)))
            * (1.0 - smoothstep(0.55, 1.5, max(span.x, span.y)));
        // Classic atlas has no mip chain. Keep it locked to its original UVs.
        if textureNumLevels(relief_map) > 1u && fade > 0.0 && is_front {
            let hit = relief_hit(uv, -local.xy * (1.333 * fade / max(local.z, 0.20)));
            surface.uv = hit.xy / size;
            side = tbn * vec3<f32>(hit.zw, 0.0) * fade;
        }
        if textureNumLevels(relief_map) > 1u {
            let level = clamp(floor(log2(max(1.0, max(span.x, span.y)))), 0.0, 4.0);
            properties = textureLoad(relief_map, vec2<i32>(surface.uv * size / exp2(level)), i32(level));
        }
    }
    var pbr = pbr_input_from_standard_material(surface, is_front);
    pbr.material.base_color = alpha_discard(pbr.material.flags, pbr.material.alpha_cutoff, pbr.material.base_color);
    pbr.N = normalize(pbr.N + 1.45 * side);
    pbr.diffuse_occlusion *= properties.g;
    let wet = sun_wet.w * smoothstep(0.05, 0.88, in.world_normal.y);
    let albedo = pbr.material.base_color.rgb * (1.0 - 0.30 * wet * properties.b);
    pbr.material.base_color = vec4<f32>(albedo, pbr.material.base_color.a);
    pbr.material.perceptual_roughness = mix(pbr.material.perceptual_roughness, 0.20, wet * (0.84 - 0.42 * properties.b));
    var out: FragmentOutput;
    let lit = apply_pbr_lighting(pbr);
    // Thin foliage and ice transmit a small, tinted fraction of backlight.
    let back = max(0.0, -dot(pbr.world_normal, sun_wet.xyz));
    let scatter = albedo * tint_strength.rgb * tint_strength.w * properties.a * back * 0.29;
    out.color = main_pass_post_lighting_processing(pbr, vec4<f32>(lit.rgb + scatter, lit.a));
    return out;
}
