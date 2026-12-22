// The CPU batches instances; each mesh workgroup owns up to 32 triangles of one instance.
import bevy_render::view::View;
import bevy_pbr::render::{mesh_functions, mesh_bindings::mesh, skinning};
@if(PREPASS_PIPELINE)
import bevy_pbr::prepass::io::{Vertex, VertexOutput, decompress_vertex};
@else
import bevy_pbr::render::forward_io::{Vertex, VertexOutput, decompress_vertex};

enable wgpu_mesh_shader;

struct Draw {
    first_index: u32,
    triangles: u32,
    index_bits: u32,
    first_instance: u32,
    center_radius: vec4f,
    profile: vec4f,
}
var<immediate> draw: Draw;
@group(2) @binding(10) var<uniform> camera: View;
@group(2) @binding(11) var<storage, read> words: array<u32>;
@group(2) @binding(12) var<storage, read> indices: array<u32>;

fn index_at(i: u32) -> u32 {
    let address = draw.first_index + i;
    if draw.index_bits == 0u { return address; }
    if draw.index_bits == 32u { return indices[address]; }
    return (indices[address / 2u] >> ((address & 1u) * 16u)) & 65535u;
}

fn read2(i: u32) -> vec2f {
    return bitcast<vec2f>(vec2u(words[i], words[i+1u]));
}
fn read3(i: u32) -> vec3f {
    return vec3f(read2(i), bitcast<f32>(words[i+2u]));
}
fn read4(i: u32) -> vec4f {
    return vec4f(read2(i), read2(i+2u));
}

fn load_vertex(id: u32, instance: u32) -> Vertex {
    var v: Vertex;
    v.instance_index = instance;
    let base = (mesh[instance].first_vertex_index + id) * u32(constants::STRIDE);
    let p = base + u32(constants::OFFSET_POS);
    @if(VERTEX_POSITIONS_COMPRESSED)
    v.compressed_position = vec4f(unpack2x16snorm(words[p]), unpack2x16snorm(words[p+1u]));
    @else
    v.position = read3(p);
    @if(VERTEX_NORMALS_COMPRESSED)
    v.compressed_normal = unpack2x16snorm(words[base + u32(constants::OFFSET_NORMAL)]);
    @elif(VERTEX_NORMALS)
    v.normal = read3(base + u32(constants::OFFSET_NORMAL));
    @if(VERTEX_UVS_A_COMPRESSED)
    v.compressed_uv = unpack2x16unorm(words[base + u32(constants::OFFSET_UV)]);
    @elif(VERTEX_UVS_A)
    v.uv = read2(base + u32(constants::OFFSET_UV));
    @if(VERTEX_UVS_B_COMPRESSED)
    v.compressed_uv_b = unpack2x16unorm(words[base + u32(constants::OFFSET_UV2)]);
    @elif(VERTEX_UVS_B)
    v.uv_b = read2(base + u32(constants::OFFSET_UV2));
    @if(VERTEX_TANGENTS_COMPRESSED)
    v.compressed_tangent = unpack2x16snorm(words[base + u32(constants::OFFSET_TANGENT)]);
    @elif(VERTEX_TANGENTS)
    v.tangent = read4(base + u32(constants::OFFSET_TANGENT));
    @if(VERTEX_COLORS)
    v.color = read4(base + u32(constants::OFFSET_COLOR));
    @if(SKINNED) {
        let j = base + u32(constants::OFFSET_JOINTS);
        @if(JOINTS16)
        v.joint_indices = vec4u(words[j] & 65535u, words[j] >> 16u, words[j+1u] & 65535u, words[j+1u] >> 16u);
        @else
        v.joint_indices = vec4u(words[j], words[j+1u], words[j+2u], words[j+3u]);
        v.joint_weights = read4(base + u32(constants::OFFSET_WEIGHTS));
    }
    return v;
}
fn curve_position(flat: vec3<f32>) -> vec3<f32> {
    let d = flat.xz - draw.center_radius.xz;
    let distance = length(d);
    let direction = d / max(distance, 0.0001);
    let angle = min(distance / draw.center_radius.w, 1.45);
    let radial = vec3<f32>(direction.x * sin(angle), cos(angle), direction.y * sin(angle));
    let height = flat.y - draw.profile.x;
    let sphere = draw.center_radius.xyz + radial * (draw.center_radius.w + height);
    let blend = smoothstep(draw.profile.y, draw.profile.z, distance);
    return mix(flat, sphere, blend * draw.profile.w);
}

fn transform_vertex(id: u32, instance: u32) -> VertexOutput {
    let v = decompress_vertex(load_vertex(id, instance), instance);
    @if(SKINNED)
    let model = skinning::skin_model(v.joint_indices, v.joint_weights, instance);
    @else
    let model = mesh_functions::get_world_from_local(instance);
    let flat = (model * vec4f(v.position, 1.0)).xyz;
    @if(CURVED_LAND || CURVED_WATER)
    let world = curve_position(flat);
    @else
    let world = flat;
    var out: VertexOutput;
    out.world_position = vec4f(world, 1.0);
    out.position = camera.clip_from_world * out.world_position;
    @if(UNCLIPPED_DEPTH_ORTHO_EMULATION) {
        out.unclipped_depth = out.position.z;
        out.position.z = min(out.position.z, 1.0);
    }
    @if(VERTEX_OUTPUT_INSTANCE_INDEX)
    out.instance_index = instance;
    @if(VERTEX_UVS_A)
    out.uv = v.uv;
    @if(VERTEX_UVS_B)
    out.uv_b = v.uv_b;
    @if(VERTEX_TANGENTS)
    out.world_tangent = mesh_functions::mesh_tangent_local_to_world(model, v.tangent, instance);
    @if(VERTEX_NORMALS) {
        @if(SKINNED)
        let n = skinning::skin_normals(model, v.normal);
        @else
        let n = mesh_functions::mesh_normal_local_to_world(v.normal, instance);
        @if(CLOUD_SHELL)
        out.world_normal = normalize(world - draw.center_radius.xyz);
        @else
        out.world_normal = n;
        @if(CURVED_LAND || CURVED_WATER) {
            let ny = max(abs(n.y), 0.05) * select(-1.0, 1.0, n.y >= 0.0);
            let tx = curve_position(flat + vec3f(1.0, -n.x / ny, 0.0)) - world;
            let tz = curve_position(flat + vec3f(0.0, -n.z / ny, 1.0)) - world;
            out.world_normal = normalize(cross(tz, tx));
        }
    }
    @if(VERTEX_COLORS)
    out.color = v.color;
    @if(CURVED_LAND && !TRANSPARENT_SURFACE && VERTEX_COLORS && !PREPASS_PIPELINE) {
        let distance_xz = distance(flat.xz, draw.center_radius.xz);
        let fade = smoothstep(0.65 * draw.profile.y, 2.5 * draw.profile.y, distance_xz);
        out.color = vec4f(v.color.rgb * mix(v.color.a, 1.0, fade), 1.0);
    }
    @if(PREPASS_PIPELINE && MOTION_VECTOR_PREPASS) {
        @if(SKINNED && HAS_PREVIOUS_SKIN)
        let previous = skinning::skin_prev_model(v.joint_indices, v.joint_weights, instance);
        @else
        let previous = mesh_functions::get_previous_world_from_local(instance);
        out.previous_world_position = previous * vec4f(v.position, 1.0);
        @if(CURVED_LAND || CURVED_WATER)
        out.previous_world_position = vec4f(curve_position(out.previous_world_position.xyz), 1.0);
    }
    return out;
}

struct Primitive {
    @builtin(triangle_indices) indices: vec3u,
}
struct Output {
    @builtin(vertices) vertices: array<VertexOutput, 96>,
    @builtin(primitives) primitives: array<Primitive, 32>,
    @builtin(vertex_count) vertex_count: u32,
    @builtin(primitive_count) primitive_count: u32,
}
var<workgroup> result: Output;

@mesh(result)
@workgroup_size(32)
fn emit_geometry(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) lane: u32) {
    let start = group.x * 32u;
    let count = min(32u, draw.triangles - start);
    if lane == 0u {
        result.vertex_count = count * 3u;
        result.primitive_count = count;
    }
    if lane < count {
        let first = lane * 3u;
        for (var corner = 0u; corner < 3u; corner++) {
            let index = index_at(start * 3u + first + corner);
            result.vertices[first + corner] = transform_vertex(index, draw.first_instance + group.y);
        }
        result.primitives[lane].indices = vec3u(first, first + 1u, first + 2u);
    }
}
