// Multi-directional animated ocean ripples, aerated surf foam and Fresnel sheen.
import bevy_pbr::render::{
    mesh_view_bindings::view,
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing, calculate_tbn_mikktspace},
    forward_io::{VertexOutput, FragmentOutput},
};
@if(VISIBILITY_RANGE_DITHER)
import bevy_pbr::render::pbr_functions::visibility_range_dither;

@group(constants::MATERIAL_BIND_GROUP) @binding(101) var ripples: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(102) var ripple_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(103) var<uniform> params: vec4f;

fn unpack_xy(uv: vec2f) -> vec2f {
    return textureSample(ripples, ripple_sampler, uv).rg * 2.0 - vec2f(1.0);
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) front: bool) -> FragmentOutput {
    @if(VISIBILITY_RANGE_DITHER)
    visibility_range_dither(in.position, in.visibility_range_dither);
    var pbr = pbr_input_from_standard_material(in, front);
    @if(VERTEX_UVS_A && VERTEX_TANGENTS) {
        let t = params.x;
        let dist = distance(in.world_position.xyz, view.world_position);
        let close = 1.0 - smoothstep(140.0, 2600.0, dist);
        let micro = 1.0 - smoothstep(25.0, 420.0, dist);
        // Three oblique, non-collinear wave trains eliminate conveyor-belt scrolling.
        let uv_a = in.uv + vec2f(0.029, 0.013) * t;
        let uv_b = vec2f(in.uv.x * 0.72 - in.uv.y * 0.69, in.uv.x * 0.69 + in.uv.y * 0.72) * 1.43
            + vec2f(-0.021, 0.031) * t;
        let uv_c = vec2f(in.uv.x * -0.45 + in.uv.y * 0.89, in.uv.x * -0.89 - in.uv.y * 0.45) * 3.15
            + vec2f(0.037, -0.026) * t;
        let n_a = unpack_xy(uv_a);
        let n_b = unpack_xy(uv_b);
        var slope = (n_a * 0.64 + n_b * 0.48) * (0.38 + 0.62 * close);
        if micro > 0.0 {
            let n_c = unpack_xy(uv_c);
            slope += n_c * (0.28 * micro);
        }
        var foam = 0.0;
        @if(VERTEX_UVS_B) {
            foam = clamp((in.uv_b.y - 0.25) * 2.0, 0.0, 1.0);
        }
        // Damping ripples inside thick surf foam while adding subtle animated froth.
        let froth = smoothstep(-0.15, 0.65, n_a.x + n_b.y) * foam;
        pbr.material.base_color = vec4f(
            mix(pbr.material.base_color.rgb, vec3f(0.84, 0.93, 0.94), froth * 0.28),
            pbr.material.base_color.a,
        );
        let tbn = calculate_tbn_mikktspace(in.world_normal, in.world_tangent);
        let wave_strength = mix(1.0, 0.34, foam);
        pbr.N = normalize(tbn * vec3f(slope * wave_strength, 1.0));
        // Keep open water crisp and mirror-like at grazing angles while foam stays diffuse.
        let view_dir = normalize(view.world_position - in.world_position.xyz);
        let ndotv = max(dot(pbr.N, view_dir), 0.0);
        let fresnel = pow(1.0 - ndotv, 4.0);
        let open_rough = mix(0.11, 0.055, fresnel);
        pbr.material.perceptual_roughness = mix(open_rough, 0.72, foam);
    }
    var out: FragmentOutput;
    out.color = main_pass_post_lighting_processing(pbr, apply_pbr_lighting(pbr));
    return out;
}
