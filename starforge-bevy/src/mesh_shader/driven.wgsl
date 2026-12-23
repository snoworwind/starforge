// Each workgroup classifies up to 64 meshlets of one terrain mesh.
struct Job {
    instance: u32, first_index: u32, bounds: u32, stride: u32,
    start: u32, faces: u32, flags: u32, batch: u32,
}
struct Camera { clip_from_world: mat4x4f }
struct Draw {
    offset: u32, batches: u32, screen: vec2f,
    center_radius: vec4f, profile: vec4f,
}
var<immediate> draw: Draw;
@group(0) @binding(0) var<uniform> camera: Camera;
@group(0) @binding(1) var terrain_hiz: texture_2d<f32>;
@group(0) @binding(2) var<storage,read> words: array<u32>;
@group(0) @binding(3) var<storage,read> jobs: array<Job>;
@group(0) @binding(4) var<storage,read> headers: array<vec4u>;
@group(0) @binding(5) var<storage,read_write> masks: array<vec4u>;
@group(0) @binding(6) var<storage,read_write> commands: array<vec4u>;
@group(0) @binding(7) var<storage,read_write> output_list: array<vec4u>;

fn point(p: u32) -> vec3f {
    return bitcast<vec3f>(vec3u(words[p],words[p+1u],words[p+2u]));
}

var<workgroup> live: array<atomic<u32>,2>;
@compute @workgroup_size(64)
fn classify(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) lane: u32) {
    let id = draw.offset + group.x;
    let job = jobs[id];
    let index = job.start + lane;
    if index * 16u < job.faces {
        let p = job.bounds + index * 2u * job.stride;
        let a = point(p);
        let b = point(p + job.stride);
        if !outside((a+b)*0.5, (b-a)*0.5, (job.flags & 256u) != 0u, false, draw.screen) {
            atomicOr(&live[lane/32u], 1u << (lane%32u));
        }
    }
    workgroupBarrier();
    if lane == 0u {
        masks[id] = vec4u(atomicLoad(&live[0]), atomicLoad(&live[1]), 0u, 0u);
    }
}

// Exclusive scan in source order. No inter-workgroup spinlocks or atomic
// append races at overlapping faces. Always overwrite even a zero draw.
@compute @workgroup_size(64)
fn scan(@builtin(global_invocation_id) gid: vec3u) {
    if gid.x >= draw.batches { return; }
    let h = headers[gid.x];
    var count = 0u;
    for (var i = h.x; i < h.y; i++) {
        let m = masks[i].xy;
        masks[i].z = h.z + count;
        count += countOneBits(m.x) + countOneBits(m.y);
    }
    commands[gid.x] = vec4u(count, 1u, 1u, 0u);
}

@compute @workgroup_size(64)
fn scatter(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) lane: u32) {
    let id = draw.offset + group.x;
    let m = masks[id];
    let mask = m[lane/32u];
    let bit = 1u << (lane%32u);
    if (mask & bit) == 0u { return; }
    let rank = countOneBits(mask & (bit-1u)) + select(0u,countOneBits(m.x),lane>=32u);
    let j = jobs[id];
    let face = (j.start + lane)*16u;
    output_list[m.z+rank] = vec4u(j.instance, j.first_index + face*select(6u,4u,(j.flags&512u)!=0u),
        min(j.faces-face,16u)*2u, (face * 4u) | (j.flags & 63u));
}
