// Animated organic wind sway and sunlit subsurface translucency for Earth
// forests, shrubs and meadow grass. Roots and bark stay rigidly anchored.
import bevy_pbr::render::{
    mesh_bindings::mesh,
    mesh_functions,
    mesh_view_bindings::{view, lights},
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{alpha_discard, apply_pbr_lighting, main_pass_post_lighting_processing},
    forward_io::{Vertex, VertexOutput, FragmentOutput, decompress_vertex},
    view_transformations::position_world_to_clip,
};
@if(VISIBILITY_RANGE_DITHER)
import bevy_pbr::render::pbr_functions::visibility_range_dither;

import package::voyage::surface::wind::{wind_offset, params};
@group(constants::MATERIAL_BIND_GROUP) @binding(102) var<uniform> sun: vec4f;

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
    world_pos = vec4<f32>(world_pos.xyz + wind_offset(world_pos.xyz, uv, 0u), world_pos.w);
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
    // A blade represents a small fan of waxy fibres. Bias its shading
    // normal toward the sky so a vertical strip does not go black at
    // noon. Keep the geometric normal for shadow bias and the prepass.
    var green = 1.0;
    let eye = in.world_position.xyz-view.world_position;
    let distance2 = dot(eye,eye);
    if params.z < 0.5 {
        let wrap = 0.42 * (1.0 - abs(pbr.N.y));
        var normal = pbr.N + vec3f(0.0, wrap, 0.0);
        @if(VERTEX_COLORS) {
            // Only the opaque meadow mesh uses alpha for blade width.
            // A shallow longitudinal fold and pale vein fade below
            // pixel size. The atlas and the seed heads are untouched.
            let strength = (1.0 - smoothstep(1.0, 23.0, distance2)) * (1.0 - step(0.95, in.color.a));
            let side = in.color.a - 0.5;
            normal += vec3f(normal.z, 0.0, -normal.x) * (0.78 * side * strength);
            let vein = 1.0 - smoothstep(0.014, 0.077, abs(side));
            let pigment = vec3f(0.022, 0.031, 0.005) * (vein * strength);
            pbr.material.base_color += vec4f(pigment, 0.0);
        }
        pbr.N = normalize(normal);
    } else {
        @if(VERTEX_UVS_A) {
            green = step(0.13,in.uv.x);
            // The trunk atlas is narrow. Cylindrical grain adds slender
            // furrows to its broad scanned patches without extra fetches.
            // Whole turn counts keep the trunk seam closed. Suppress
            // detail independently when its screen footprint is too small.
            let bark_uv = vec2f((in.uv.x-0.050)/0.054,in.uv.y);
            let pixel = fwidth(bark_uv);
            if green < 0.5 && distance2 < 900.0 {
                let arc = 6.2831853*bark_uv.x;
                let y = bark_uv.y;
                let lobe = sin(7.0*arc+14.0*y);
                let fork = sin(11.0*arc-57.0*y+1.4*lobe);
                let phase = 31.0*arc + 3.2*lobe + 1.7*fork + 0.8*sin(5.0*arc+204.0*y);
                let edge = sin(phase);
                let scar = 0.5+0.5*sin(17.0*arc+346.0*y+2.2*fork);
                let far = 1.0-smoothstep(196.0,900.0,distance2);
                let span = 31.0*pixel.x + 43.0*pixel.y;
                let scale = far*(1.0-smoothstep(0.13,0.53,span));
                let split = smoothstep(0.34,0.98,edge)*(0.45+0.55*scar);
                let fleck = sin(3.0*phase+2.7*scar)*(1.0-smoothstep(0.05,0.18,span));
                let gain = 1.0 + (0.105+0.083*lobe-0.62*split+0.111*fleck)*scale;
                pbr.material.base_color = vec4f(pbr.material.base_color.rgb*gain,pbr.material.base_color.a);
                let tangent = vec3f(pbr.N.z,0.0,-pbr.N.x);
                let wall = cos(phase)*(0.13+0.37*split)+0.052*fleck;
                pbr.N = normalize(pbr.N + tangent*(scale*wall));
            }
            // A spray contains leaflets at many different angles. Blend
            // their lighting hemisphere toward the sky. Retain the bark
            // normal and the geometric normals used in the shadow pass.
            let wrap = 0.36*(1.0-abs(pbr.N.y))*green;
            pbr.N = normalize(pbr.N + vec3f(0.0,wrap,0.0));
            // Break up the highlight with the filtered atlas pigment.
            let leather = smoothstep(0.031,0.17,pbr.material.base_color.g);
            pbr.material.perceptual_roughness = mix(0.92,0.88-0.18*leather,green);
        }
    }
    var color = apply_pbr_lighting(pbr);
    // Irradiance from the sky and the lower hemisphere. The material
    // preserves its own albedo and follows daylight and eclipse strength.
    let horizon = smoothstep(-0.025,0.46,sun.y);
    let near = 1.0-smoothstep(14400.0,480000.0,distance2);
    let fill = mix(0.70,1.20,green)*(0.85+0.27*pbr.N.y)*horizon*near;
    let bounce = lights.ambient_color.rgb*(view.exposure*fill)*vec3f(1.13,1.0,0.72);
    color += vec4f(pbr.material.base_color.rgb*bounce,0.0);

    if sun.w > 0.001 {
        var leaf_mask = 1.0;
        @if(VERTEX_UVS_A) {
            leaf_mask = select(
                smoothstep(0.05, 0.69, in.uv.x),
                step(0.13, in.uv.x),
                params.z > 0.5,
            );
        }
        // sun.xyz and pbr.V are already unit directions. Scatter through
        // the thin edge of a leaf when it lies between the eye and Sun.
        let forward = max(dot(-pbr.V, sun.xyz), 0.0);
        let back = forward * forward;
        let grazing = 1.0 - abs(dot(pbr.N, pbr.V));
        let scatter = (back * back) * (0.28 + 0.72 * grazing * grazing);
        let transmission = pbr.material.base_color.rgb * vec3f(0.57, 0.78, 0.21);
        // Limit the effect under deep crown shade.
        color = vec4f(color.rgb + min(transmission, color.rgb) * (scatter * sun.w * leaf_mask), color.a);
    }
    var out: FragmentOutput;
    out.color = main_pass_post_lighting_processing(pbr, color);
    return out;
}
