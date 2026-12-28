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
        // The chart wraps every 2304 m (128 water tiles), the clock
        // every hour. Integer windings close both cycles in every layer.
        let hour = params.x / 3600.0;
        let dist = distance(in.world_position.xyz, view.world_position);
        let close = 1.0 - smoothstep(140.0, 2600.0, dist);
        let micro = 1.0 - smoothstep(25.0, 420.0, dist);
        let chart = in.uv / 128.0;
        let uv_a = in.uv + vec2f(104.0, 47.0) * hour;
        let uv_b = mat2x2f(132.0, 126.0, -126.0, 132.0) * chart
            + vec2f(-76.0, 112.0) * hour;
        let uv_c = mat2x2f(-181.0, -359.0, 359.0, -181.0) * chart
            + vec2f(133.0, -94.0) * hour;
        let n_a = unpack_xy(uv_a);
        // Transform the rotated wave gradients back to the mesh frame.
        let n_b = mat2x2f(0.723, -0.690, 0.690, 0.723) * unpack_xy(uv_b);
        var slope = (n_a * 0.64 + n_b * 0.48) * (0.38 + 0.62 * close);
        let dx = dpdx(uv_c);
        let dy = dpdy(uv_c);
        if micro > 0.0 {
            let n_c = textureSampleGrad(ripples, ripple_sampler, uv_c, dx, dy).rg * 2.0 - vec2f(1.0);
            slope += mat2x2f(-0.450, 0.893, -0.893, -0.450) * n_c * (0.28 * micro);
        }
        var foam = 0.0;
        @if(VERTEX_UVS_B) {
            // The depth field carries each advancing crest toward land.
            // Break it up with the two wave trains and fade the modulation
            // before its spacing falls below the projected pixel size.
            let depth = in.uv_b.x;
            let coverage = in.uv_b.y;
            let resolved = 1.0 - smoothstep(0.16, 1.15, fwidth(depth));
            if coverage > 0.0 {
                let chop = n_a.x + n_b.y;
                let crest = cos(depth * 2.45 + hour * (600.0 * 6.2831853) + 1.7 * chop);
                let lace = smoothstep(-0.24, 0.56, chop + crest * 0.45);
                foam = clamp(coverage * (1.0 + resolved * (0.48 * lace - 0.22)), 0.0, 1.0);
                pbr.material.base_color = vec4f(
                    mix(pbr.material.base_color.rgb, vec3f(0.75, 0.895, 0.883), foam), 1.0);
            }
        }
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
