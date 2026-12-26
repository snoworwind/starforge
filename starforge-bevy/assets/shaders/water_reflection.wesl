@if(DEPTH_PREPASS && !MULTISAMPLED)
import bevy_pbr::render::{
    mesh_view_bindings::depth_prepass_texture,
    view_transformations::{depth_ndc_to_view_z, ndc_to_uv, uv_to_ndc, position_ndc_to_world},
    mesh_view_bindings::lights,
    mesh_view_types::DIRECTIONAL_LIGHT_FLAGS_SHADOWS_ENABLED_BIT,
    shadows::fetch_directional_shadow,
};

// Shared by exact voxel water and the curved ocean.
import bevy_pbr::render::{
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{alpha_discard, apply_pbr_lighting, main_pass_post_lighting_processing},
    mesh_view_bindings::view,
    forward_io::{VertexOutput, FragmentOutput},
};

struct WaterReflectionUniform {
    // xyz = normalized sun direction, w = elapsed time in seconds
    sun_dir_time: vec4<f32>,
    // rgb = linear zenith sky color, w = daylight factor (0..1)
    sky_zenith: vec4<f32>,
    // rgb = linear horizon sky color, w = lava_mode (>0.5 disables water reflection)
    sky_horizon: vec4<f32>,
    // rgb = linear sun color, w = cloud coverage (0..1)
    sun_color_cloud: vec4<f32>,
    cloud_layer: vec4<f32>, // wind offset, repeat width, effective density
    surface: vec4<f32>, // exact radius, cloud base, thickness, normalized solar illuminance
    reflection_range: vec4<f32>, // SSR fade start/end in metres
};

@group(constants::MATERIAL_BIND_GROUP) @binding(101)
var<uniform> water_params: WaterReflectionUniform;

@group(constants::MATERIAL_BIND_GROUP) @binding(102)
var cloud_density: texture_3d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(103)
var cloud_sampler: sampler;

@group(constants::MATERIAL_BIND_GROUP) @binding(104)
var opaque_scene: texture_2d<f32>;

// March in world units. Compare in linear view depth, then bisect the
// crossing to avoid pulling background colours over thin silhouettes.
@if(DEPTH_PREPASS && !MULTISAMPLED)
fn reflect_scene(start: vec3<f32>, ray: vec3<f32>, distance_to_eye: f32) -> vec4<f32> {
    let size = textureDimensions(opaque_scene);
    if any(size != textureDimensions(depth_prepass_texture)) || distance_to_eye > water_params.reflection_range.y || ray.y <= 0.01 {
        return vec4<f32>(0.0);
    }
    let clip = view.clip_from_world * vec4<f32>(start, 1.0);
    let delta = view.clip_from_world * vec4<f32>(ray, 0.0);
    var lo = 0.0;
    var hi = 0.075;
    var refining = false;
    // Retain the last valid back endpoint even if the next bisection
    // lands in sky. Count both front and back refinements.
    var candidate = vec4<f32>(0.0);
    var iterations = 0u;
    for (var i = 0u; i < 30u; i += 1u) {
        let t = select(hi, (lo + hi) * 0.5, refining);
        let p = clip + delta * t;
        if p.w < 0.05 { break; }
        let uv = ndc_to_uv(p.xy / p.w);
        let margin = min(uv, 1.0 - uv);
        if min(margin.x, margin.y) <= 0.0 { break; }
        let pixel = vec2<i32>(uv * vec2<f32>(size));
        let z = textureLoad(depth_prepass_texture, pixel, 0);
        let gap = p.w + depth_ndc_to_view_z(max(z, 0.0000001));
        if refining { iterations += 1u; }
        if z > 0.0 && gap >= 0.0 {
            hi = t;
            refining = true;
            // Only the final back endpoint contributes to the reflection.
            candidate = vec4<f32>(uv, gap, t);
        } else {
            lo = t;
            if !refining { hi = t * 1.30 + 0.11; }
        }
        if refining && (hi - lo < 0.025 || iterations >= 7u) { break; }
    }
    if !refining { return vec4<f32>(0.0); }
    let margin = min(candidate.xy, 1.0 - candidate.xy);
    let confidence = smoothstep(0.0, 0.055, min(margin.x, margin.y))
        * (1.0 - smoothstep(water_params.reflection_range.x, water_params.reflection_range.y, distance_to_eye))
        * (1.0 - smoothstep(0.10, 0.32 + candidate.w * 0.012, candidate.z))
        * smoothstep(0.015, 0.13, candidate.w);
    if confidence <= 0.0 { return vec4<f32>(0.0); }
    // Filter subpixel movement of reflected silhouettes and small lamps.
    let st = candidate.xy * vec2<f32>(size) - 0.5;
    let a = max(vec2<i32>(floor(st)), vec2<i32>(0));
    let b = min(a + 1, vec2<i32>(size) - 1);
    let f = fract(st);
    let top = mix(textureLoad(opaque_scene, a, 0).rgb,
        textureLoad(opaque_scene, vec2<i32>(b.x, a.y), 0).rgb, f.x);
    let bottom = mix(textureLoad(opaque_scene, vec2<i32>(a.x, b.y), 0).rgb,
        textureLoad(opaque_scene, b, 0).rgb, f.x);
    return vec4<f32>(mix(top, bottom, f.y), confidence);
}

fn hash21(p: vec2<f32>) -> f32 {
    let q = fract(p * vec2<f32>(123.34, 456.21));
    let r = q + dot(q, q + 45.32);
    return fract(r.x * r.y);
}

// Analytic gradient of a cubic noise patch. Each band gives both slope
// components with four corner hashes and no finite-difference samples.
fn noise_slope(p: vec2<f32>) -> vec2<f32> {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash21(i);
    let b = hash21(i + vec2<f32>(1.0, 0.0));
    let c = hash21(i + vec2<f32>(0.0, 1.0));
    let d = hash21(i + vec2<f32>(1.0, 1.0));
    let deriv = 6.0 * f * (1.0 - f);
    return deriv * vec2<f32>(mix(b-a, d-c, u.y), mix(c-a, d-b, u.x));
}

// Approximate the reflected cloud column with two slices of the actual
// weather volume. A tangent plane is sufficient above the horizon fade.
fn reflected_cloud(pos: vec3<f32>, ray: vec3<f32>, height: f32) -> f32 {
    let layer = water_params.cloud_layer;
    let dy = water_params.surface.y + height * water_params.surface.z - pos.y;
    let uv = (pos.xz + ray.xz * (dy / max(ray.y, 0.08))) / layer.z + layer.xy;
    return textureSampleLevel(cloud_density, cloud_sampler, vec3<f32>(uv.x, height, uv.y), 0.0).r;
}

// Filter each wavelength by its projected footprint, including at grazing
// incidence. The same world-space phases cross every mesh boundary.
fn wave_slope(xz: vec2<f32>, t: f32, footprint: f32) -> vec2<f32> {
    // The wavelength filters are exactly zero beyond these footprints.
    if footprint >= 10.0 { return vec2<f32>(0.0); }
    let wind = vec2<f32>(0.894, -0.448);
    let crosswind = vec2<f32>(-wind.y, wind.x);
    let p = vec2<f32>(dot(xz, wind), dot(xz, crosswind));
    let swell = noise_slope(p * vec2<f32>(0.094, 0.053) + t * vec2<f32>(-0.13, 0.027));
    var slope = swell * vec2<f32>(0.035,0.022) * (1.0 - smoothstep(2.0, 10.0, footprint));
    if footprint >= 2.6 { return wind * slope.x + crosswind * slope.y; }
    let q = p + 0.85 * swell;
    let oblique = vec2<f32>(0.81*q.x + 0.586*q.y, -0.586*q.x + 0.81*q.y);
    let chop = noise_slope(oblique * vec2<f32>(0.47, 0.23) - t * vec2<f32>(0.37, 0.091));
    slope += vec2<f32>(0.81*chop.x - 0.586*chop.y, 0.586*chop.x + 0.81*chop.y)
        * (0.052 * (1.0 - smoothstep(0.50, 2.6, footprint)));
    if footprint < 0.95 {
        let ripple = noise_slope(p * vec2<f32>(1.82, 0.81) + 0.51*chop + t*vec2<f32>(-0.65,0.29));
        slope += ripple * (0.056 * (1.0 - smoothstep(0.14, 0.95, footprint)));
    }
    slope = wind * slope.x + crosswind * slope.y;
    return slope;
}

// Four travelling surface waves. The phase gradients are in radians per
// block. Both the reflected view and the sunlight use this height field.
const KX = vec4<f32>(4.1, -2.7, 10.2, 6.4);
const KZ = vec4<f32>(1.7, 7.6, -5.3, 16.7);
const HEIGHT = vec4<f32>(0.0041, 0.0019, 0.00105, 0.00048);

fn wave_phase(p: vec2<f32>, t: f32) -> vec4<f32> {
    return KX * p.x + KZ * p.y - vec4<f32>(1.86, 2.51, 3.19, 4.23) * t;
}

fn ripple_normal(p: vec2<f32>, t: f32, footprint: f32) -> vec2<f32> {
    if footprint * length(vec2f(KX.x, KZ.x)) >= 2.2 { return vec2f(0.0); }
    let phase = wave_phase(p, t);
    let filter_width = footprint * sqrt(KX * KX + KZ * KZ);
    let band = 1.0 - smoothstep(vec4<f32>(0.55), vec4<f32>(2.2), filter_width);
    let slope = -HEIGHT * cos(phase) * band;
    return vec2<f32>(dot(slope, KX), dot(slope, KZ));
}

// Approximate the change in area of a refracted pencil of sunlight.
// For small slopes its footprint at depth d has Jacobian I + scale * H,
// where H is the surface height Hessian. Bound the gain at ray crossings.
fn caustic_focus(receiver: vec3<f32>, depth: f32, sun: vec3<f32>, t: f32) -> f32 {
    let eta = 0.7502;
    let light = refract(-sun, vec3<f32>(0.0, 1.0, 0.0), eta);
    let distance_in_water = depth / max(-light.y, 0.65);
    let entry = receiver.xz - light.xz * distance_in_water;
    let curvature = -HEIGHT * sin(wave_phase(entry, t));
    let scale = distance_in_water * (-light.y - eta * sun.y);
    let xx = 1.0 + scale * dot(curvature, KX * KX);
    let zz = 1.0 + scale * dot(curvature, KZ * KZ);
    let xz = scale * dot(curvature, KX * KZ);
    let area = abs(xx * zz - xz * xz);
    let gain = 1.0 / max(area, 0.42) - 1.0;
    return clamp(0.52 * gain, -0.16, 0.38) * exp(-0.15 * distance_in_water);
}

// Estimate the receiving plane from the opaque depth texture at the
// refracted pixel, not from derivatives of the distorted water surface.
@if(DEPTH_PREPASS && !MULTISAMPLED && VERTEX_UVS_A)
fn receiver_light(pos: vec3<f32>, pixel: vec2<i32>, dims: vec2<u32>, sun: vec3<f32>) -> f32 {
    if any(pixel + 1 >= vec2<i32>(dims)) { return 0.0; }
    let dx = pixel + vec2<i32>(1, 0);
    let dy = pixel + vec2<i32>(0, 1);
    let zx = textureLoad(depth_prepass_texture, dx, 0);
    let zy = textureLoad(depth_prepass_texture, dy, 0);
    if min(zx, zy) <= 0.0 { return 0.0; }
    let uvx = (vec2<f32>(dx) + 0.5) / vec2<f32>(dims);
    let uvy = (vec2<f32>(dy) + 0.5) / vec2<f32>(dims);
    let x = position_ndc_to_world(vec3<f32>(uv_to_ndc(uvx), zx)) - pos;
    let y = position_ndc_to_world(vec3<f32>(uv_to_ndc(uvy), zy)) - pos;
    if max(dot(x,x), dot(y,y)) > 0.04 { return 0.0; }
    let n = cross(y, x);
    let toward_light = -refract(-sun, vec3<f32>(0.0, 1.0, 0.0), 0.7502);
    return clamp(dot(n, toward_light) / max(length(n), 0.0000001), 0.0, 1.0);
}

@if(DEPTH_PREPASS && !MULTISAMPLED && VERTEX_UVS_A)
fn sun_visibility(pos: vec3<f32>, sun: vec3<f32>, pixel: vec2<f32>) -> f32 {
    for (var i = 0u; i < lights.n_directional_lights; i += 1u) {
        if dot(lights.directional_lights[i].direction_to_light, sun) > 0.98
            && (lights.directional_lights[i].flags & DIRECTIONAL_LIGHT_FLAGS_SHADOWS_ENABLED_BIT) != 0u {
            let point = vec4<f32>(pos, 1.0);
            return fetch_directional_shadow(i, point, sun, (view.view_from_world * point).z, pixel);
        }
    }
    return 1.0;
}

// Start at the undistorted receiver. Project a Snell ray for the estimated
// water column, shortening it near screen edges to avoid sampling off-screen.
// Reject foreground silhouettes and recover the actual receiver from depth.
@if(DEPTH_PREPASS && !MULTISAMPLED && VERTEX_UVS_A)
fn through_water(pos: vec3<f32>, normal: vec3<f32>, incident: vec3<f32>,
    coord: vec2<f32>, column: f32, footprint: f32, solar: f32) -> vec4<f32> {
    let dims = textureDimensions(opaque_scene);
    if any(dims != textureDimensions(depth_prepass_texture)) || column < 0.01 {
        return vec4<f32>(0.0);
    }
    let size = vec2<f32>(dims);
    let uv = coord / size;
    let z = textureLoad(depth_prepass_texture, vec2<i32>(coord), 0);
    if z <= 0.0 { return vec4<f32>(0.0); }
    let base = position_ndc_to_world(vec3<f32>(uv_to_ndc(uv), z));
    let thickness = pos.y - base.y;
    if thickness <= 0.0 { return vec4<f32>(0.0); }
    let ray = refract(incident, normal, 0.7502);
    let travel = min(column, thickness) / max(0.35, -ray.y);
    let projected = view.clip_from_world * vec4<f32>(pos + ray * travel, 1.0);
    let shift = ndc_to_uv(projected.xy / max(projected.w, 0.01)) - uv;
    let margin = select(uv, 1.0 - uv, shift > vec2<f32>(0.0));
    let limit = margin / max(abs(shift), vec2<f32>(0.00001));
    // Compress the displacement towards the edge without clamping a row
    // of fragments to the same texel. Keep fine wave distortion visible.
    let span = min(limit.x, limit.y);
    let bend = span / (1.0 + span);
    let offset = shift * bend * 0.58 + normal.xz * vec2<f32>(-0.075, 0.096)
        * min(1.0, travel) * smoothstep(0.0, 0.075, min(margin.x, margin.y));
    var sample_pixel = vec2<i32>(coord);
    var bed = base;
    for (var step = 0; step < 3; step += 1) {
        let pixel = vec2<i32>((uv + offset * exp2(-f32(step))) * size);
        if any(pixel < vec2<i32>(0)) || any(pixel >= vec2<i32>(dims)) { continue; }
        let depth = textureLoad(depth_prepass_texture, pixel, 0);
        if depth <= 0.0 { continue; }
        let hit_uv = (vec2<f32>(pixel) + 0.5) / size;
        let hit = position_ndc_to_world(vec3<f32>(uv_to_ndc(hit_uv), depth));
        if hit.y < pos.y && distance(hit, pos) < 1.0 + 2.0 * travel {
            bed = hit;
            sample_pixel = pixel;
            break;
        }
    }

    let depth = min(pos.y - bed.y, column + 0.5);
    let path = min(distance(bed, pos), depth / max(0.35, -ray.y) + 0.45);
    let trans = exp(-path * vec3<f32>(0.78, 0.36, 0.25));
    let sun = water_params.sun_dir_time.xyz;
    let energy = min(1.0, 1.65 * solar) * smoothstep(0.02, 0.32, sun.y)
        * (1.0 - smoothstep(4.0, 9.0, path)) * (1.0 - smoothstep(0.024, 0.090, footprint));
    var focus = 0.0;
    var shaft = 0.0;
    if energy > 0.001 {
        let visibility = sun_visibility(bed, sun, coord);
        let incidence = receiver_light(bed, sample_pixel, dims, sun);
        focus = energy * visibility * incidence
            * caustic_focus(bed, pos.y - bed.y, sun, water_params.sun_dir_time.w);
        shaft = energy * mix(visibility, sun_visibility(mix(pos, bed, 0.45), sun, coord), 0.60);
    }
    let floor_color = textureLoad(opaque_scene, sample_pixel, 0).rgb;
    let scatter = vec3<f32>(0.009, 0.135, 0.185) * (0.04 + 0.52 * water_params.sky_zenith.w + 0.44 * shaft);
    // Only redistribute light on the submerged material. A black or
    // shadowed receiver cannot acquire a luminous caustic overlay.
    let color = floor_color * trans * (0.68 * (1.0 + focus)) + scatter * (1.0 - trans);
    return vec4<f32>(color, 1.0);
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    // Vertex alpha stores column depth, not opacity. Restore the material's
    // alpha before Bevy samples the atlas (also used by volcanic lava).
    var surface = in;
    @if(VERTEX_UVS_A)
    surface.color.a = 0.72;
    @else
    surface.color.a = 1.0;
    var pbr_input = pbr_input_from_standard_material(surface, is_front);
    pbr_input.material.base_color = alpha_discard(
        pbr_input.material.flags, pbr_input.material.alpha_cutoff, pbr_input.material.base_color
    );
    var out: FragmentOutput;
    let world_pos = in.world_position.xyz;
    let pixel = fwidth(world_pos.xz);
    let footprint = max(pixel.x, pixel.y);
    // Transparent distant water is composited after the atmospheric veil.
    // Once fully fogged, reveal the same veiled bed as the adjoining shore.
    // Restore water above the cloud deck as the atmospheric sight range grows.
    let deck = water_params.surface.y;
    let air = 1.0 - smoothstep(deck, deck + max(1.0, water_params.surface.z), view.world_position.y);
    let to_eye = view.world_position - world_pos;
    let eye_distance = length(to_eye);
    let visibility_far = 1.0 - air * smoothstep(3000.0, 3840.0, eye_distance);
    // Straight-alpha blending with zero weight leaves the target unchanged.
    if visibility_far <= 0.0 {
        out.color = vec4f(0.0);
        return out;
    }
    if water_params.sky_horizon.w > 0.5 {
        out.color = main_pass_post_lighting_processing(pbr_input, apply_pbr_lighting(pbr_input));
        out.color.a *= visibility_far;
        return out;
    }

    let time = water_params.sun_dir_time.w;
    let sun_dir = normalize(water_params.sun_dir_time.xyz);
    let daylight = clamp(water_params.sky_zenith.w, 0.0, 1.0);
    let cloud_cov = clamp(water_params.sun_color_cloud.w, 0.0, 1.0);
    let V = normalize(to_eye);
    let geom_n = normalize(in.world_normal);
    let slope = wave_slope(world_pos.xz, time, footprint);
    var wave = vec3<f32>(slope.x, 0.0, slope.y);
    // Fade the atlas and bottom transmission before the square LOD cutout.
    @if(VERTEX_UVS_A)
    let edge = max(8.0, water_params.surface.x - 8.0);
    @if(VERTEX_UVS_A)
    let detail = 1.0 - smoothstep(edge * 0.35, edge, eye_distance);
    // Atlas normals are discontinuous at texels. Only continuous waves
    // steer rays. Retain the broad slope for the transmitted image.
    var refraction_normal = normalize(geom_n + wave);
    @if(VERTEX_UVS_A) {
        // Broad refraction and capillary waves both have zero weight outside detail.
        if detail > 0.0 {
            let pool = 1.0 - smoothstep(2.0, 7.0, in.color.a * 15.0);
            let r = ripple_normal(world_pos.xz, time, footprint);
            let ripples = vec3<f32>(r.x, 0.0, r.y);
            let current = noise_slope(world_pos.xz * vec2<f32>(0.54, 0.84) + time * vec2<f32>(-0.19, 0.26));
            let broad = wave * 0.23 + vec3<f32>(current.x, 0.0, current.y) * 0.031;
            refraction_normal = normalize(geom_n + broad + ripples * 0.64);
            // Fade the capillary band before the distant ocean mesh takes over.
            wave = mix(wave, broad + ripples * 0.78, pool * detail);
        }
    }
    let N = normalize(geom_n + wave * smoothstep(0.4, 0.9, geom_n.y));
    let ndotv = clamp(dot(N, V), 0.0, 1.0);
    // Air to water (IOR 1.333). Snell's law bounds the slant path even
    // at the horizon, unlike dividing the water column by the view cosine.
    // Broaden reflections at medium angles for the small voxel scale.
    let fresnel = mix(0.0204 + 0.9796 * pow(1.0 - ndotv, 5.0),
        0.038 + 0.962 * pow(1.0 - ndotv, 2.85), 1.0 - smoothstep(28.0, 72.0, eye_distance));
    let depth = clamp(in.color.a, 0.0, 1.0) * 15.0;
    let path = depth * inverseSqrt(1.0 - 0.5625 * (1.0 - ndotv * ndotv));
    // Beer-Lambert transmission of the shelf into blue-green deep water.
    // Both the curved ocean and exact mesh use the same column convention.
    let transmission = exp(-path * vec3<f32>(0.51, 0.22, 0.14));
    let deep = vec3<f32>(0.006, 0.032, 0.076);
    let shelf = vec3<f32>(0.112, 0.54, 0.46);
    let body = deep + (shelf - deep) * transmission;
    let solar = water_params.surface.w * smoothstep(-0.025, 0.09, sun_dir.y);
    var opacity = 1.0;
    // Local shadows and lamps recede before the shadow-casting chunk
    // boundary. The distant ocean does not need a second PBR specular lobe.
    var lit = body * mix(0.055, 0.90, daylight);
    @if(VERTEX_UVS_A) {
        let albedo = mix(body, pbr_input.material.base_color.rgb, 0.16 * detail);
        // Alpha blending can only transmit a scalar fraction of the seabed.
        let visibility = dot(transmission, vec3<f32>(0.21, 0.72, 0.07));
        opacity -= detail * 0.84 * visibility * (1.0 - fresnel);
        pbr_input.material.base_color = vec4<f32>(albedo, 1.0);
        pbr_input.N = select(-N, N, is_front);
        if detail > 0.0 {
            lit = mix(lit, apply_pbr_lighting(pbr_input).rgb, detail);
        }
    }

    @if(DEPTH_PREPASS && !MULTISAMPLED && VERTEX_UVS_A) {
        let near = detail * (1.0 - smoothstep(28.0, 52.0, eye_distance))
            * (1.0 - smoothstep(7.0, 11.0, depth));
        if is_front && geom_n.y > 0.9 && near > 0.0 {
            let transmitted = through_water(world_pos, refraction_normal, -V, in.position.xy, depth, footprint, solar);
            let weight = near * transmitted.a;
            // Blend in premultiplied space to keep the far transition continuous.
            let a = mix(opacity, 1.0, weight);
            lit = mix(lit * (opacity - fresnel), transmitted.rgb * (1.0 - fresnel), weight)
                / max(0.0001, a - fresnel);
            opacity = a;
        }
    }
    let R = reflect(-V, N);
    let ry = max(R.y, 0.0);

    // 1. Sky dome reflection gradient (zenith -> horizon)
    let sky_grad = mix(
        water_params.sky_horizon.rgb,
        water_params.sky_zenith.rgb,
        pow(ry, 0.55)
    );

    // 2. Reflected volumetric cumulus clouds across the sky dome
    var mask = 0.0;
    if water_params.cloud_layer.w > 0.0 && ry > 0.05 {
        let lower = reflected_cloud(world_pos, R, 0.22);
        let upper = reflected_cloud(world_pos, R, 0.35);
        let threshold = mix(0.62, 0.18, cloud_cov);
        mask = smoothstep(threshold, threshold + 0.28, max(lower, upper))
            * smoothstep(0.05, 0.24, ry) * min(1.0, water_params.cloud_layer.w * 9.0);
    }
    let cloud_light = mix(water_params.sky_horizon.rgb * 0.65,
        water_params.sun_color_cloud.rgb * solar, 0.58);
    let sky = mix(sky_grad, cloud_light, mask);

    // Broaden the sun path as fine slopes become subpixel.
    let alignment = clamp(dot(R, sun_dir), 0.0, 1.0);
    let filtered = smoothstep(0.2, 2.5, footprint);
    let sharpness = mix(920.0, 96.0, filtered);
    // Scale peak with sharpness to preserve the integrated sparkle at distance.
    let glint = pow(alignment, sharpness) * (0.026 * sharpness)
        + 0.60 * pow(alignment, 30.0);
    var reflection = sky + water_params.sun_color_cloud.rgb * glint * solar * (1.0 - 0.94 * mask);
    @if(DEPTH_PREPASS && !MULTISAMPLED) {
        if is_front && fresnel > 0.024 && eye_distance < 96.0 {
            let hit = reflect_scene(world_pos + geom_n * 0.018, R, eye_distance);
            reflection = mix(reflection, hit.rgb, hit.a);
        }
    }
    // Straight alpha multiplies RGB by opacity in the blend stage. Only
    // the transmitted seabed and water body should share (1 - Fresnel).
    // Restore the full reflected fraction, including in clear shallows.
    let rgb = mix(lit, reflection, fresnel / max(opacity, 0.001));
    out.color = main_pass_post_lighting_processing(pbr_input, vec4<f32>(rgb, opacity * visibility_far));
    return out;
}
