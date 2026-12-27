// Animated organic wind sway and sunlit subsurface translucency for Earth
// forests, shrubs and meadow grass. Roots and bark stay rigidly anchored.
import bevy_pbr::render::{
    mesh_bindings::mesh,
    mesh_functions,
    mesh_view_bindings::view,
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{alpha_discard, apply_pbr_lighting, main_pass_post_lighting_processing},
    forward_io::{Vertex, VertexOutput, FragmentOutput, decompress_vertex},
    view_transformations::position_world_to_clip,
};
@if(VISIBILITY_RANGE_DITHER)
import bevy_pbr::render::pbr_functions::visibility_range_dither;

// params: (time, wind_strength, mode [0=meadow, 1=canopy], 0)
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var<uniform> params: vec4f;
// sun: (sun_dir.xyz, translucency_strength)
@group(constants::MATERIAL_BIND_GROUP) @binding(102) var<uniform> sun: vec4f;

fn wind_offset(world_pos: vec3f, uv: vec2f) -> vec3f {
    let t = params.x;
    let mode = params.z;
    // Meadow stores [0..1] blade flex in uv.x and per-blade phase in uv.y.
    // Canopy bark sits at uv.x < 0.13; leaves/needles occupy uv.x >= 0.15.
    let flex = select(uv.x, step(0.13, uv.x), mode > 0.5);
    if flex <= 0.001 {
        return vec3f(0.0);
    }
    // Fade displacement gently at long range so distant silhouettes stay calm.
    let dist = distance(world_pos, view.world_position);
    let fade = 1.0 - smoothstep(120.0, 420.0, dist);
    if fade <= 0.001 {
        return vec3f(0.0);
    }
    let gust_phase = dot(world_pos.xz, vec2f(0.075, 0.048)) - t * 1.15;
    let gust = 0.65 + 0.35 * sin(gust_phase) + 0.22 * sin(gust_phase * 2.13 + 1.4);
    if mode > 0.5 {
        let phase = dot(world_pos.xyz, vec3f(0.31, 0.19, 0.27));
        let sway = sin(t * 1.55 + phase) * 0.65 + sin(t * 3.45 + phase * 1.9) * 0.35;
        let flutter = cos(t * 4.8 + phase * 3.1) * 0.28;
        let amp = params.y * 0.145 * gust * fade;
        return vec3f(sway * amp, flutter * amp * 0.38, (sway * 0.55 + flutter * 0.45) * amp);
    } else {
        let phase = dot(world_pos.xz, vec2f(0.95, 0.72)) + uv.y * 6.2831853;
        let bend = flex * flex;
        let wave = sin(t * 2.45 + phase) * 0.72 + sin(t * 5.2 + phase * 1.7) * 0.28;
        let cross_w = cos(t * 1.85 + phase * 0.8) * 0.36;
        let amp = params.y * 0.088 * gust * bend * fade;
        return vec3f(wave * amp, -abs(wave) * amp * 0.22, cross_w * amp);
    }
}

@vertex
fn vertex(vertex_in: Vertex) -> VertexOutput {
    var out: VertexOutput;
    let vertex = decompress_vertex(vertex_in, vertex_in.instance_index);
    let world_from_local = mesh_functions::get_world_from_local(vertex_in.instance_index);

@if(VERTEX_NORMALS)
    out.world_normal = mesh_functions::mesh_normal_local_to_world(
        vertex.normal,
        vertex_in.instance_index
    );

    var uv = vec2f(0.0);
@if(VERTEX_UVS_A) {
    uv = vertex.uv;
    out.uv = vertex.uv;
}
@if(VERTEX_UVS_B)
    out.uv_b = vertex.uv_b;

@if(VERTEX_POSITIONS) {
    var world_pos = mesh_functions::mesh_position_local_to_world(
        world_from_local,
        vec4<f32>(vertex.position, 1.0)
    );
    world_pos = vec4<f32>(world_pos.xyz + wind_offset(world_pos.xyz, uv), world_pos.w);
    out.world_position = world_pos;
    out.position = position_world_to_clip(world_pos.xyz);
}

@if(VERTEX_TANGENTS)
    out.world_tangent = mesh_functions::mesh_tangent_local_to_world(
        world_from_local,
        vertex.tangent,
        vertex_in.instance_index
    );

@if(VERTEX_COLORS)
    out.color = vertex.color;

@if(VERTEX_OUTPUT_INSTANCE_INDEX)
    out.instance_index = vertex_in.instance_index;

@if(VISIBILITY_RANGE_DITHER)
    out.visibility_range_dither = mesh_functions::get_visibility_range_dither_level(
        vertex_in.instance_index, world_from_local[3]);

    return out;
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) front: bool) -> FragmentOutput {
    @if(VISIBILITY_RANGE_DITHER)
    visibility_range_dither(in.position, in.visibility_range_dither);
    var pbr = pbr_input_from_standard_material(in, front);
    pbr.material.base_color = alpha_discard(
        pbr.material.flags,
        pbr.material.alpha_cutoff,
        pbr.material.base_color,
    );
    var color = apply_pbr_lighting(pbr);

    // Subtle warm chlorophyll translucency only when leaves/blades are genuinely backlit by the sun.
    let s_gain = sun.w;
    if s_gain > 0.001 {
        var leaf_mask = 1.0;
        @if(VERTEX_UVS_A) {
            leaf_mask = select(
                smoothstep(0.15, 0.90, in.uv.x),
                step(0.13, in.uv.x),
                params.z > 0.5,
            );
        }
        if leaf_mask > 0.01 {
            let view_dir = normalize(view.world_position - in.world_position.xyz);
            let sun_dir = normalize(sun.xyz);
            let back = pow(clamp(dot(-view_dir, sun_dir), 0.0, 1.0), 4.0);
            let grazing = 0.25 + 0.75 * pow(1.0 - abs(dot(pbr.N, view_dir)), 2.0);
            let sss_tint = pbr.material.base_color.rgb * vec3f(0.18, 0.22, 0.06);
            color = vec4f(
                color.rgb + sss_tint * (back * grazing * s_gain * leaf_mask),
                color.a,
            );
        }
    }

    var out: FragmentOutput;
    out.color = main_pass_post_lighting_processing(pbr, color);
    return out;
}
