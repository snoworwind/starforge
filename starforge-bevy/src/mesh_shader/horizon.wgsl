// Threaded preorder. One lane owns one root, including its disjoint output range.
struct Camera { clip_from_world: mat4x4f }
struct Node { lo: vec3f, jump: u32, hi: vec3f, end: u32 }
@group(0) @binding(0) var<uniform> camera: Camera;
@group(0) @binding(1) var depth: texture_2d<f32>;
@group(0) @binding(2) var<storage,read> nodes: array<Node>;
@group(0) @binding(3) var<storage,read_write> requests: array<atomic<u32>>;

fn priority(node: Node) -> u32 {
    var low = vec3f(1e20);
    var high = vec3f(-1e20);
    var crossing = false;
    var in_front = false;
    for (var i=0u; i<8u; i++) {
        let p = select(node.lo, node.hi, (vec3u(i)&vec3u(1u,2u,4u))!=vec3u(0u));
        let clip = camera.clip_from_world * vec4f(p,1.);
        in_front = in_front || clip.w > 0.001;
        crossing = crossing || clip.w <= 0.001;
        let ndc = clip.xyz / max(clip.w,0.001);
        low = min(low,ndc);
        high = max(high,ndc);
    }
    if !in_front { return 0u; }
    if crossing { return 65535u; }
    if any(low > vec3f(1.)) || any(high < vec3f(-1.,-1.,0.)) { return 0u; }
    let a = clamp(vec2f(low.x,-high.y)*0.5+0.5,vec2f(0.),vec2f(1.));
    let b = clamp(vec2f(high.x,-low.y)*0.5+0.5,vec2f(0.),vec2f(1.));
    let pixels = (b-a)*vec2f(textureDimensions(depth))*2.;
    let span = max(pixels.x,pixels.y);
    if span < 2. { return 0u; }
    let mip = min(u32(ceil(log2(max(span*0.5,1.)))),textureNumLevels(depth)-1u);
    // Different roots can select different levels within one wave.
    let dims = vec2i(max(textureDimensions(depth,0) >> vec2u(mip), vec2u(1u)));
    let first = clamp(vec2i(a*vec2f(dims))-1,vec2i(0),dims-1);
    let last = min(vec2i(b*vec2f(dims))+1,dims-1);
    var z = 1.;
    for (var y=first.y;y<=last.y;y++) {
        for (var x=first.x;x<=last.x;x++) {
            z = min(z,textureLoad(depth,vec2i(x,y),i32(mip)).r);
        }
    }
    if high.z + 0.000005 < z { return 0u; }
    return u32(clamp(1.+sqrt(pixels.x*pixels.y),1.,65534.));
}

@compute @workgroup_size(32)
fn traverse(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= nodes[0].end { return; }
    var cursor = nodes[id.x].jump;
    let stop = nodes[cursor].end;
    while cursor < stop {
        let n = nodes[cursor];
        let p = priority(n);
        // Each branch owns one half-word. Preserve full 16-bit priority.
        atomicOr(&requests[8u+cursor/2u],p<<((cursor&1u)*16u));
        if p != 0u && (n.end & 0x80000000u) != 0u {
            // Hi-Z base is half resolution. The norm of the projection
            // row recovers focal length independently of view rotation.
            let m = camera.clip_from_world;
            let focal = length(vec3f(m[0].y,m[1].y,m[2].y))*f32(textureDimensions(depth,0).y);
            let clip = m*vec4f((n.lo+n.hi)*0.5,1.);
            let w = clip.w;
            let px = focal*f32(n.end & 255u)/max(w,0.001);
            // Reject padded boxes behind the eye and tiny edge slivers.
            if w > 0.001 && all(abs(clip.xy) < vec2f(0.97*w)) && px > 5. && p >= 32u {
                let focus = 1. - 0.35*length(clip.xy/w);
                // Parallel insertion network. Every slot retains the larger
                // key and forwards only the displaced one to the next slot.
                // Low bits break ties deterministically within this plan.
                var key = (u32(clamp(px*focus*256.,1.,65535.))<<16u) | cursor;
                for (var i=0u;i<8u && key!=0u;i++) {
                    let old = atomicMax(&requests[i],key);
                    key = min(old,key);
                }
            }
        }

        cursor = select(n.jump,cursor+1u,p!=0u);
    }
}
