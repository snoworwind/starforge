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
    surface: vec4<f32>, // exact radius, cloud base, thickness, reserved
};

@group(constants::MATERIAL_BIND_GROUP) @binding(101)
var<uniform> water_params: WaterReflectionUniform;

@group(constants::MATERIAL_BIND_GROUP) @binding(102)
var cloud_density: texture_3d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(103)
var cloud_sampler: sampler;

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
    let wind = vec2<f32>(0.894, -0.448);
    let crosswind = vec2<f32>(-wind.y, wind.x);
    let p = vec2<f32>(dot(xz, wind), dot(xz, crosswind));
    let swell = noise_slope(p * vec2<f32>(0.094, 0.053) + t * vec2<f32>(-0.13, 0.027));
    let q = p + 0.85 * swell;
    let oblique = vec2<f32>(0.81*q.x + 0.586*q.y, -0.586*q.x + 0.81*q.y);
    let chop = noise_slope(oblique * vec2<f32>(0.47, 0.23) - t * vec2<f32>(0.37, 0.091));
    var slope = swell * vec2<f32>(0.035,0.022) * (1.0 - smoothstep(2.0, 10.0, footprint))
        + vec2<f32>(0.81*chop.x - 0.586*chop.y, 0.586*chop.x + 0.81*chop.y)
        * (0.052 * (1.0 - smoothstep(0.50, 2.6, footprint)));
    if footprint < 0.95 {
        let ripple = noise_slope(p * vec2<f32>(1.82, 0.81) + 0.51*chop + t*vec2<f32>(-0.65,0.29));
        slope += ripple * (0.056 * (1.0 - smoothstep(0.14, 0.95, footprint)));
    }
    slope = wind * slope.x + crosswind * slope.y;
    return slope;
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
    if water_params.sky_horizon.w > 0.5 {
        out.color = main_pass_post_lighting_processing(pbr_input, apply_pbr_lighting(pbr_input));
        return out;
    }

    let time = water_params.sun_dir_time.w;
    let sun_dir = normalize(water_params.sun_dir_time.xyz);
    let daylight = clamp(water_params.sky_zenith.w, 0.0, 1.0);
    let cloud_cov = clamp(water_params.sun_color_cloud.w, 0.0, 1.0);
    let to_eye = view.world_position - world_pos;
    let V = normalize(to_eye);
    let geom_n = normalize(in.world_normal);
    let slope = wave_slope(world_pos.xz, time, footprint);
    var wave = vec3<f32>(slope.x, 0.0, slope.y);
    // Fade the atlas and bottom transmission before the square LOD cutout.
    @if(VERTEX_UVS_A)
    let edge = max(8.0, water_params.surface.x - 8.0);
    @if(VERTEX_UVS_A)
    let detail = 1.0 - smoothstep(edge * 0.35, edge, length(to_eye));
    @if(VERTEX_UVS_A)
    wave += (pbr_input.N - geom_n) * select(0.0, 0.25 * detail, is_front);
    let N = normalize(geom_n + wave * smoothstep(0.4, 0.9, geom_n.y));
    let ndotv = clamp(dot(N, V), 0.0, 1.0);
    let fresnel = 0.065 + 0.87 * pow(1.0 - ndotv, 3.35);

    // The shallow shelf remains visible from above even past the exact mesh.
    let depth = in.color.a * 15.0;
    let shelf = mix(vec3<f32>(0.065, 0.44, 0.42), vec3<f32>(0.019, 0.16, 0.22),
        smoothstep(0.0, 5.0, depth));
    let body = mix(shelf, vec3<f32>(0.010, 0.038, 0.090), smoothstep(3.0, 12.0, depth));
    var opacity = 1.0;
    // Local shadows and lamps recede before the shadow-casting chunk
    // boundary. The distant ocean does not need a second PBR specular lobe.
    var lit = body * mix(0.055, 0.90, daylight);
    @if(VERTEX_UVS_A) {
        let albedo = mix(body, pbr_input.material.base_color.rgb, 0.16 * detail);
        opacity -= detail * mix(0.62, 0.10, smoothstep(1.0, 12.0, depth)) * (1.0 - fresnel);
        pbr_input.material.base_color = vec4<f32>(albedo, 1.0);
        pbr_input.N = select(-N, N, is_front);
        lit = mix(lit, apply_pbr_lighting(pbr_input).rgb, detail);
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
        water_params.sun_color_cloud.rgb * daylight, 0.72);
    let sky = mix(sky_grad, cloud_light, mask);

    // Broaden the sun path as fine slopes become subpixel.
    let alignment = clamp(dot(R, sun_dir), 0.0, 1.0);
    let filtered = smoothstep(0.2, 2.5, footprint);
    let glint = pow(alignment, mix(340.0, 110.0, filtered)) * mix(3.8, 1.35, filtered)
        + 0.34 * pow(alignment, 22.0);
    let reflection = sky + water_params.sun_color_cloud.rgb * glint * daylight * (1.0 - 0.72 * mask);
    let rgb = mix(lit, reflection * 0.78, fresnel);
    out.color = main_pass_post_lighting_processing(pbr_input, vec4<f32>(rgb, opacity));
    return out;
}
