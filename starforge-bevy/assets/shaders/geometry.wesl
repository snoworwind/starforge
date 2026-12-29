// The CPU batches instances; each mesh workgroup owns up to 32 triangles of one instance.
import bevy_render::view::View;
import bevy_pbr::render::{mesh_functions, mesh_bindings::{mesh, metadata}, skinning};
@if(PREPASS_PIPELINE)
import bevy_pbr::prepass::io::{Vertex, VertexOutput, decompress_vertex};
@else
import bevy_pbr::render::forward_io::{Vertex, VertexOutput, decompress_vertex};
@if(SOL_WIND)
import package::voyage::surface::wind::{surface_uv, wind_offset, wind_normal};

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

@group(2) @binding(13) var terrain_hiz: texture_2d<f32>;

@group(2) @binding(14) var<storage, read> visible: array<vec4u>;

fn index_at(i: u32) -> u32 {
    return fetch_index(draw.first_index + i, draw.index_bits & 127u);
}
fn fetch_index(address: u32, bits: u32) -> u32 {
    if bits == 0u { return address; }
    if bits == 32u { return indices[address]; }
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
    @elif(VERTEX_NORMALS && SNORM8_NORMAL)
    v.normal = unpack4x8snorm(words[base + u32(constants::OFFSET_NORMAL)]).xyz;
    @elif(VERTEX_NORMALS && SNORM16_NORMAL) {
        let n = base + u32(constants::OFFSET_NORMAL);
        v.normal = vec3f(unpack2x16snorm(words[n]), unpack2x16snorm(words[n+1u]).x);
    }
    @elif(VERTEX_NORMALS)
    v.normal = read3(base + u32(constants::OFFSET_NORMAL));
    @if(VERTEX_UVS_A_COMPRESSED)
    v.compressed_uv = unpack2x16unorm(words[base + u32(constants::OFFSET_UV)]);
    @elif(VERTEX_UVS_A && UNORM16_UV)
    v.uv = unpack2x16unorm(words[base + u32(constants::OFFSET_UV)]);
    @elif(VERTEX_UVS_A && !VIRTUAL_LAND)
    v.uv = read2(base + u32(constants::OFFSET_UV));
    @if(VERTEX_UVS_B_COMPRESSED)
    v.compressed_uv_b = unpack2x16unorm(words[base + u32(constants::OFFSET_UV2)]);
    @elif(VERTEX_UVS_B)
    v.uv_b = read2(base + u32(constants::OFFSET_UV2));
    @if(VERTEX_TANGENTS_COMPRESSED)
    v.compressed_tangent = unpack2x16snorm(words[base + u32(constants::OFFSET_TANGENT)]);
    @elif(VERTEX_TANGENTS && SNORM16_TANGENT) {
        let t = base + u32(constants::OFFSET_TANGENT);
        v.tangent = vec4f(unpack2x16snorm(words[t]), unpack2x16snorm(words[t+1u]));
    }
    @elif(VERTEX_TANGENTS)
    v.tangent = read4(base + u32(constants::OFFSET_TANGENT));
    @if(VERTEX_COLORS && HALF_COLOR) {
        let c = base + u32(constants::OFFSET_COLOR);
        v.color = vec4f(unpack2x16float(words[c]), unpack2x16float(words[c+1u]));
    }
    @elif(VERTEX_COLORS && UNORM8_COLOR)
    v.color = unpack4x8unorm(words[base + u32(constants::OFFSET_COLOR)]);
    @elif(VERTEX_COLORS)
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
    // The spherical contribution is exactly zero throughout the flat patch.
    if distance <= draw.profile.y { return flat; }
    let direction = d / max(distance, 0.0001);
    let angle = min(distance / draw.center_radius.w, 1.45);
    let radial = vec3<f32>(direction.x * sin(angle), cos(angle), direction.y * sin(angle));
    let height = flat.y - draw.profile.x;
    let sphere = draw.center_radius.xyz + radial * (draw.center_radius.w + height);
    let blend = smoothstep(draw.profile.y, draw.profile.z, distance);
    return mix(flat, sphere, blend * draw.profile.w);
}

// BEGIN SHAPE
// Output order is AB,DC. Faces 0..3 are the walls, 4/5 the lid/base,
// 6/7 the two halves of a crown. The return value 8 denotes its apex.
fn shape_corner(face:u32,j:u32) -> u32 {
    if face>=6u {return select(((face-6u)*2u+j)&3u,8u,j==3u);}
    if face==4u {return 4u+((j+1u)&3u);}
    if face==5u {return 3u-j;}
    return ((face+select(0u,1u,j<2u))&3u)+select(0u,4u,j==1u||j==2u);
}
fn shape_point(lo:vec3f,hi:vec3f,k:u32)->vec3f {
    if k==8u {return vec3f((lo.x+hi.x)*0.5,hi.y,(lo.z+hi.z)*0.5);}
    let i=k&3u;
    return select(lo,hi,vec3<bool>(i>=2u,k>=4u,i==1u||i==2u));
}
// END SHAPE
fn transform_vertex(id:u32,instance:u32)->VertexOutput {
    return emit_vertex(id,instance,0u);
}
fn emit_vertex(id:u32,instance:u32,op:u32)->VertexOutput {
    let k = op & 15u;
    let source=id+select(0u,1u,k>=4u);
    var v = decompress_vertex(load_vertex(source, instance), instance);
    {
        if op!=0u {
            let addr=(mesh[instance].first_vertex_index+id)*u32(constants::STRIDE)+u32(constants::OFFSET_POS);
            let lo=read3(addr);
            let hi=read3(addr+u32(constants::STRIDE));
            v.position=shape_point(lo,hi,k);
            @if(VERTEX_NORMALS) {
                let i=k&3u;
                let dir=vec2f(select(-1.,1.,i>=2u),select(-1.,1.,i==1u||i==2u));
                let wall=vec3f(dir.x*(hi.x-lo.x),0.,dir.y*(hi.z-lo.z));
                let n=select(wall,vec3f(dir.x,0.65,dir.y),op>=32u);
                v.normal=select(normalize(n),vec3f(0.,1.,0.),k>=4u);
            }
        }
    }
    @if(SKINNED)
    let model = skinning::skin_model(v.joint_indices, v.joint_weights, instance);
    @else
    let model = mesh_functions::get_world_from_local(instance);
    // All curved materials are generated in absolute world coordinates
    // and rendered with identity transforms in both camera and light views.
    @if(CURVED_LAND || CURVED_WATER)
    let flat = v.position;
    @else
    let flat = (model * vec4f(v.position, 1.0)).xyz;
    @if(CURVED_LAND || CURVED_WATER)
    let world = curve_position(flat);
    @elif(SOL_WIND && VERTEX_UVS_A) {
        let sway = wind_offset(flat, v.uv, 0u);
        let world = flat + sway;
    }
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
    @if(VISIBILITY_RANGE_DITHER) {
        // SOL measures coverage in exact sixteenths, independent of
        // camera distance. The mesh stage cannot access the view group's
        // vertex-only range buffer. Both depth and colour read this tag.
        let coverage = mesh[instance].tag;
        if (coverage >> 24u) == 0x53u {
            out.visibility_range_dither = i32(coverage & 63u) - 16;
        }
    }
    @if(VIRTUAL_LAND) {
        out.uv=vec2f(-1.);
        if (mesh[instance].tag>>24u)==0x48u && op==0u {
            let origin=read3(mesh[instance].first_vertex_index*6u);
            out.uv=(flat.xz-origin.xz)/16.;
        }
    }
    @elif(SOL_WIND && VERTEX_UVS_A)
    // Strip the bend code only for interpolation. Current and previous
    // displacements still read the original packed vertex.
    out.uv = surface_uv(v.uv);
    @elif(VERTEX_UVS_A)
    out.uv = v.uv;
    @if(VERTEX_UVS_B)
    out.uv_b = v.uv_b;
    @if(VERTEX_TANGENTS)
    out.world_tangent = mesh_functions::mesh_tangent_local_to_world(model, v.tangent, instance);
    @if(VERTEX_NORMALS) {
        @if(SKINNED)
        let n = skinning::skin_normals(model, v.normal);
        @elif(CURVED_LAND || CURVED_WATER)
        let n = normalize(v.normal);
        @else
        let n = mesh_functions::mesh_normal_local_to_world(v.normal, instance);
        @if(CLOUD_SHELL)
        out.world_normal = normalize(world - draw.center_radius.xyz);
        @elif(SOL_WIND && VERTEX_UVS_A)
        out.world_normal = wind_normal(n, sway);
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
        @if(CURVED_LAND || CURVED_WATER)
        out.previous_world_position = out.world_position;
        @elif(SOL_WIND && VERTEX_UVS_A) {
            let prev = previous * vec4f(v.position, 1.0);
            out.previous_world_position = vec4f(prev.xyz + wind_offset(prev.xyz, v.uv, 3u), prev.w);
        }
        @else
        out.previous_world_position = previous * vec4f(v.position, 1.0);
    }
    return out;
}

// Only tagged terrain uses absolute vertex coordinates and identity transforms.
// Bound the full curved image of the flat box, including the transition band.
fn hidden_terrain(instance: u32, base: u32, flags: u32) -> bool {
    var center: vec3f;
    var radius: vec3f;
    let faces = (flags >> 8u) & 0x007fffffu;
    if faces != 0u {
        // base is the original mesh-local index, even across dispatch splits.
        let slot = mesh[instance].first_vertex_index + faces * 4u + (base / 64u) * 2u;
        let p = slot * u32(constants::STRIDE) + u32(constants::OFFSET_POS);
        let lower = read3(p);
        let upper = read3(p + u32(constants::STRIDE));
        center = (lower + upper) * 0.5;
        radius = (upper - lower) * 0.5;
    } else {
        let bounds = metadata[mesh[instance].metadata_index];
        center = bounds.aabb_center;
        radius = bounds.aabb_half_extents;
    }
    @if(CURVED_LAND || CURVED_WATER)
    let curved = true;
    @else
    let curved = false;
    return outside(center, radius, curved, (flags & 128u) != 0u, camera.viewport.zw);
}

// BEGIN SHARED VISIBILITY
fn outside(origin: vec3f, half_size: vec3f, curved: bool, clip_only: bool, screen: vec2f) -> bool {
    var center = origin;
    var radius = half_size + vec3f(0.25);
    if curved {
        let d = length(abs(center.xz - draw.center_radius.xz) + radius.xz);
        if d > draw.profile.y {
            let r = draw.center_radius.w;
            let angle = d / r;
            if angle >= 1.45 { return false; }
            let h = abs(center.y - draw.profile.x) + radius.y;
            let pad = (d * angle * angle / 6.0 + h * angle) * draw.profile.w;
            let half_drop = (r + h) * angle * angle * 0.25 * draw.profile.w;
            center.y -= half_drop;
            radius += vec3f(pad, half_drop, pad);
        }
    }

    // Interval projection encloses all eight corners. Leave boxes intersecting
    // the near plane to normal clipping, and expand the rectangle for rounding.
    let m = camera.clip_from_world;
    let c = m * vec4f(center, 1.0);
    let e = abs(m[0]) * radius.x + abs(m[1]) * radius.y + abs(m[2]) * radius.z;
    let lo = c - e;
    let hi = c + e;
    if hi.w < 0.0 { return true; }
    if clip_only {
        // Reject only boxes entirely behind the eye or outside a side
        // plane. The maximum W encloses the entire perspective interval.
        // Keep Z unrestricted for directional shadows and near crossings.
        if lo.w <= 0.0 { return false; }
        let limit = hi.w * (vec2f(1.0) + 4.0 / max(screen, vec2f(1.0)));
        return any(lo.xy > limit) || any(hi.xy < -limit);
    }
    if lo.w <= 0.0 || hi.z >= lo.w || hi.z <= 0.0 { return false; }
    let a = min(lo.xy / lo.w, lo.xy / hi.w);
    let b = max(hi.xy / lo.w, hi.xy / hi.w);

    let p = (vec2f(a.x, -b.y) * 0.5 + 0.5) * screen - 2.0;
    let q = (vec2f(b.x, -a.y) * 0.5 + 0.5) * screen + 2.0;
    if any(q < vec2f(0.0)) || any(p >= screen) { return true; }
    let left = vec2u(max(p, vec2f(0.0))) / 2u;
    let right = vec2u(min(q, screen - 1.0)) / 2u;
    let span = right - left;
    var mip = min(firstLeadingBit(max(max(span.x, span.y), 1u) * 2u - 1u), textureNumLevels(terrain_hiz) - 1u);
    // A finer level can still fit the same four taps depending on tile
    // alignment. Test the actual endpoints, never just the rectangle size.
    if mip > 0u {
        let finer = vec2u(mip - 1u);
        if all((right >> finer) - (left >> finer) <= vec2u(1u)) {
            mip -= 1u;
        }
    }
    // Each compute lane can select a different mip. Derive its exact
    // dimensions from the uniform base extent, including one-texel axes.
    let end = max(textureDimensions(terrain_hiz, 0) >> vec2u(mip), vec2u(1u)) - 1u;
    let l = min(left >> vec2u(mip), end);
    let h = min(right >> vec2u(mip), end);
    if any(h - l > vec2u(1u)) { return false; }
    let z = min(min(textureLoad(terrain_hiz, l, mip).x, textureLoad(terrain_hiz, h, mip).x),
                min(textureLoad(terrain_hiz, vec2u(l.x, h.y), mip).x,
                    textureLoad(terrain_hiz, vec2u(h.x, l.y), mip).x));
    return z > hi.z / lo.w + 0.0000005;
}

// END SHARED VISIBILITY

// BEGIN DEPTH LOOKUP
fn depth_entry(start: u32, meshes: u32, index: u32) -> vec4u {
    // Per-instance depth descriptors store exclusive meshlet ends.
    // Find the first end greater than this group, including tail groups.
    var lo = start;
    var hi = lo + meshes - 1u;
    while lo < hi {
        let mid = (lo + hi) >> 1u;
        if visible[mid].w <= index {
            lo = mid + 1u;
        } else {
            hi = mid;
        }
    }
    let entry = visible[lo];
    let faces = entry.z & 0x007fffffu;
    let remaining = entry.w - index;
    let face = ((faces + 15u) / 16u - remaining) * 16u;
    return vec4u(entry.xyz, face);
}
// END DEPTH LOOKUP

// BEGIN RESIDENT TREE
// One record uses the two binary16 pairs after position and packed normal.
// The CPU encodes only exact integers. Absolute tile origins may be negative.
fn db_row(slot:u32)->vec4f {
    let p=slot*6u+4u;
    return vec4f(unpack2x16float(words[p]),unpack2x16float(words[p+1u]));
}
fn choose_voxel(root:u32, target_id:u32, cell:vec3i, pixels_per_metre:f32)->bool{
    var node=root;
    for(var depth=0u;depth<11u;depth++){
        let n=vec4u(db_row(node));
        if n.w==target_id {return true;}
        if n.x==0u || f32(2u<<n.z)*pixels_per_metre<5.0 {return false;}
        let p=(bitcast<vec3u>(cell)>>vec3u(n.z))&vec3u(1u);
        let child=1u<<(p.x+2u*p.y+4u*p.z);
        if (n.x&child)==0u {return false;}
        node=root+n.y+countOneBits(n.x&(child-1u));
    }
    return false;
}
// END RESIDENT TREE

fn visible_voxel(instance:u32, tag:u32, id:u32, ordinal:u32)->bool {
    let base=mesh[instance].first_vertex_index;
    let header=base+((tag>>9u)&32767u)-1u;
    let root=header-u32(db_row(header).x);
    let p=(base+id)*6u;
    let center=(read3(p)+read3(p+6u))*0.5;
    let m=camera.clip_from_world;
    let focal=length(vec3f(m[0].y,m[1].y,m[2].y))*camera.viewport.w*0.5;
    let w=(m*vec4f(curve_position(center),1.)).w;
    let indirect=draw.index_bits==64u || draw.index_bits==65u;
    let pressure=select((draw.index_bits>>8u)&15u,draw.first_instance,indirect);
    // Raise the refinement threshold from 5 to 10 or 15 pixels under
    // sustained pressure. Keep each root representative in every pass.
    let scale=1.+f32(pressure)*0.25;
    return choose_voxel(root,ordinal,vec3i(floor(center)),focal/(max(w,0.01)*scale));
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
    var count = min(32u, draw.triangles - start);
    var instance = draw.first_instance + group.y;
    var first = draw.first_index + start * 3u;
    var flags = draw.index_bits;
    var bits = flags & 127u;
    var local_base = 0u;
    // 64 is reserved for the compacted list. Each entry addresses its own
    // original instance, meshlet, and index format within the shared slabs.
    if draw.index_bits == 64u {
        let entry = visible[draw.first_index + group.x];
        instance = entry.x;
        first = entry.y;
        count = entry.z;
        bits = entry.w & 63u;
        local_base = entry.w & ~63u;
    } else if flags == 65u {
        let entry = depth_entry(draw.first_index, draw.triangles, group.x);
        let faces = entry.z & 0x007fffffu;
        let face = entry.w;
        instance = entry.x;
        bits = entry.z >> 24u;
        flags = 0x80000080u | (faces << 8u) | bits;
        first = entry.y + face * select(6u,4u,(mesh[instance].tag>>24u)==0x48u);
        count = min(faces - face, 16u) * 2u;
        local_base = face * 4u;
    }
    // QUAD_TAG in mesh_shader.rs. Dispatch splits are multiples of 32
    // triangles, so even a partial final workgroup starts on a face boundary.
    if mesh[instance].tag == 0x51554144u {
        var base = local_base;
        if draw.index_bits != 64u && draw.index_bits != 65u {
            base = fetch_index(first, bits);
        }
        if (flags & 0x80000000u) != 0u && hidden_terrain(instance, base, flags) {
            if lane == 0u {
                result.vertex_count = 0u;
                result.primitive_count = 0u;
            }
            return;
        }
        let vertices = count * 2u;
        if lane == 0u {
            result.vertex_count = vertices;
            result.primitive_count = count;
        }
        // Two contiguous waves of loads. Preserve the original triangle
        // order, winding, UV seams and choice of ambient-occlusion diagonal.
        if lane < vertices {
            result.vertices[lane] = transform_vertex(base + lane, instance);
        }
        if lane + 32u < vertices {
            result.vertices[lane + 32u] = transform_vertex(base + lane + 32u, instance);
        }
        if lane < count {
            let i = first + lane * 3u;
            result.primitives[lane].indices = vec3u(
                fetch_index(i, bits), fetch_index(i + 1u, bits), fetch_index(i + 2u, bits)
            ) - vec3u(base);
        }
        return;
    }
    // GRID_TAG uses ABC, BDC. Read AB and DC only, even for fans,
    // opposite diagonals, landmark walls and transparent water.
    let tag = mesh[instance].tag;
    if (tag >> 24u) == 0x48u {
        // A split dispatch has a shorter range and no absolute group ID.
        // Fail open in that case. Never sample camera depth in a prepass.
        let batched=draw.index_bits==64u || draw.index_bits==65u;
        if draw.index_bits==65u || (!batched && (tag & 511u) == ((draw.triangles+31u)/32u)) {
            let group_id=select(group.x,local_base/64u,batched);
            let slot = mesh[instance].first_vertex_index + ((tag>>9u)&32767u) + 2u*group_id;
            let p = slot*u32(constants::STRIDE)+u32(constants::OFFSET_POS);
            let lo = read3(p);
            let hi = read3(p+u32(constants::STRIDE));
            let clip = (flags & 0x80000000u)==0u || (flags & 128u)!=0u;
            if outside((lo+hi)*0.5,(hi-lo)*0.5,true,clip,camera.viewport.zw) {
                if lane == 0u {
                    result.vertex_count = 0u;
                    result.primitive_count = 0u;
                }
                return;
            }
        }
        if lane == 0u {
            result.vertex_count = count * 2u;
            result.primitive_count = count;
        }
        if lane < count {
            let p = (lane / 2u) * 4u;

            let v0 = p + (lane % 2u) * 2u;
            let odd = (lane & 1u) != 0u;
            let pair = select(draw.first_index + start*2u,first,batched) + lane*2u;
            var a: u32;
            var b: u32;
            if bits == 16u && (pair & 1u) == 0u {
                let packed = indices[pair / 2u];
                a = packed & 65535u;
                b = packed >> 16u;
            } else {
                a = fetch_index(pair, bits);
                b = fetch_index(pair + 1u, bits);
            }
            let tri = select(vec3u(0u,1u,3u),vec3u(1u,2u,3u),odd);
            if (a & 32768u)!=0u {
                if (a&16384u)!=0u && !visible_voxel(instance,tag,b,(a>>3u)&2047u) {
                    result.primitives[lane].indices=vec3u(0u);
                    return;
                }
                let face=a&7u;
                let op=select(16u,32u,face>=6u);
                let j=(lane&1u)*2u;
                result.vertices[v0]=emit_vertex(b,instance,op|shape_corner(face,j));
                result.vertices[v0+1u]=emit_vertex(b,instance,op|shape_corner(face,j+1u));
            } else {
                result.vertices[v0] = transform_vertex(a, instance);
                result.vertices[v0+1u] = transform_vertex(b, instance);
            }
            result.primitives[lane].indices = tri + vec3u(p);
        }
        return;
    }
    if lane == 0u {
        result.vertex_count = count * 3u;
        result.primitive_count = count;
    }
    if lane < count {
        let local = lane * 3u;
        for (var corner = 0u; corner < 3u; corner++) {
            let index = index_at(start * 3u + local + corner);
            result.vertices[local + corner] = transform_vertex(index, draw.first_instance + group.y);
        }
        result.primitives[lane].indices = vec3u(local, local + 1u, local + 2u);
    }
}
