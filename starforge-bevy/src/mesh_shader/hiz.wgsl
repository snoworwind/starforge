// Reverse Z: a region only occludes up to the farthest covered sample.
// A clear pixel (0) anywhere in a cell therefore keeps it open.
@group(0) @binding(0) var depth: texture_depth_2d;
@group(0) @binding(1) var level: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<r32float, write>;

@compute @workgroup_size(8, 8)
fn first(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= textureDimensions(dst)) { return; }
    let p = id.xy * 2u;
    let q = min(p + 1u, textureDimensions(depth) - 1u);
    let z = min(min(textureLoad(depth, p, 0), textureLoad(depth, q, 0)),
                min(textureLoad(depth, vec2u(p.x,q.y), 0), textureLoad(depth, vec2u(q.x,p.y), 0)));
    textureStore(dst, id.xy, vec4f(z));
}

@compute @workgroup_size(8, 8)
fn reduce(@builtin(global_invocation_id) id: vec3u) {
    let size = textureDimensions(dst);
    if any(id.xy >= size) { return; }
    let lo = id.xy * 2u;
    // A hardware mip rounds down. Fold odd trailing rows/columns into
    // the final cell, matching the clamped lookups in geometry.wesl.
    let end = select(lo + 2u, textureDimensions(level), id.xy + 1u == size);
    var z = 1.0;
    for (var y = lo.y; y < end.y; y++) {
        for (var x = lo.x; x < end.x; x++) {
            z = min(z, textureLoad(level, vec2u(x,y), 0).r);
        }
    }
    textureStore(dst, id.xy, vec4f(z));
}
