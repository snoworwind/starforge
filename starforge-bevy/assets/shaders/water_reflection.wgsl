// Calm mirror-like water reflection extension (Fresnel sky + volumetric clouds
// + shoreline silhouette + sun specular + subtle animated lake ripples).
#import bevy_pbr::{
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{alpha_discard, apply_pbr_lighting, main_pass_post_lighting_processing},
    mesh_view_bindings::view,
    forward_io::{VertexOutput, FragmentOutput},
}

struct WaterReflectionUniform {
    // xyz = normalized sun direction, w = elapsed time in seconds
    sun_dir_time: vec4<f32>,
    // rgb = linear zenith sky color, w = daylight factor (0..1)
    sky_zenith: vec4<f32>,
    // rgb = linear horizon sky color, w = lava_mode (>0.5 disables water reflection)
    sky_horizon: vec4<f32>,
    // rgb = linear sun color, w = cloud coverage (0..1)
    sun_color_cloud: vec4<f32>,
};

@group(#{MATERIAL_BIND_GROUP}) @binding(100)
var<uniform> water_params: WaterReflectionUniform;

fn hash21(p: vec2<f32>) -> f32 {
    let q = fract(p * vec2<f32>(123.34, 456.21));
    let r = q + dot(q, q + 45.32);
    return fract(r.x * r.y);
}

fn value_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash21(i);
    let b = hash21(i + vec2<f32>(1.0, 0.0));
    let c = hash21(i + vec2<f32>(0.0, 1.0));
    let d = hash21(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

fn cloud_fbm(p: vec2<f32>) -> f32 {
    var v = 0.0;
    var a = 0.55;
    var q = p;
    for (var i = 0; i < 4; i += 1) {
        v += a * value_noise(q);
        q = q * 2.07 + vec2<f32>(17.3, 9.1);
        a *= 0.48;
    }
    return v;
}

fn water_ripple_normal(xz: vec2<f32>, t: f32) -> vec3<f32> {
    let p1 = xz * 0.42 + vec2<f32>(t * 0.22, t * 0.14);
    let p2 = xz * 0.95 - vec2<f32>(t * 0.17, -t * 0.26);
    let p3 = xz * 2.10 + vec2<f32>(-t * 0.31, t * 0.19);
    let dx = cos(p1.x * 2.1 + p1.y * 1.3) * 0.018
        + sin(p2.x * 3.2 - p2.y * 2.4) * 0.011
        + (value_noise(p3 + vec2<f32>(0.1, 0.0)) - value_noise(p3 - vec2<f32>(0.1, 0.0))) * 0.025;
    let dz = sin(p1.y * 2.3 - p1.x * 1.1) * 0.018
        + cos(p2.y * 2.9 + p2.x * 2.1) * 0.011
        + (value_noise(p3 + vec2<f32>(0.0, 0.1)) - value_noise(p3 - vec2<f32>(0.0, 0.1))) * 0.025;
    return normalize(vec3<f32>(dx, 1.0, dz));
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    var pbr_input = pbr_input_from_standard_material(in, is_front);
    pbr_input.material.base_color = alpha_discard(pbr_input.material, pbr_input.material.base_color);

    var out: FragmentOutput;
    let base_lit = apply_pbr_lighting(pbr_input);

    // Molten volcanic lava keeps its emissive standard PBR look.
    if water_params.sky_horizon.w > 0.5 {
        out.color = main_pass_post_lighting_processing(pbr_input, base_lit);
        return out;
    }

    let time = water_params.sun_dir_time.w;
    let sun_dir = normalize(water_params.sun_dir_time.xyz);
    let daylight = clamp(water_params.sky_zenith.w, 0.0, 1.0);
    let cloud_cov = clamp(water_params.sun_color_cloud.w, 0.0, 1.0);

    let world_pos = in.world_position.xyz;
    let V = normalize(view.world_position - world_pos);
    let geom_n = normalize(in.world_normal);
    // Apply calm lake ripples mainly on upward-facing water surfaces.
    let ripple = water_ripple_normal(world_pos.xz, time);
    let N = normalize(mix(geom_n, ripple, smoothstep(0.5, 0.95, geom_n.y)));

    let ndotv = clamp(dot(N, V), 0.0, 1.0);
    // Physical water Fresnel (F0 = 0.04, strong mirror reflection at grazing angles)
    let fresnel = clamp(0.05 + 0.93 * pow(1.0 - ndotv, 4.0), 0.0, 0.96);

    let R = reflect(-V, N);
    let ry = max(R.y, 0.0);

    // 1. Sky dome reflection gradient (zenith -> horizon)
    let sky_grad = mix(
        water_params.sky_horizon.rgb,
        water_params.sky_zenith.rgb,
        pow(ry, 0.55)
    );

    // 2. Reflected volumetric cumulus clouds across the sky dome
    let cloud_uv = R.xz / (ry + 0.16) * 0.48 + vec2<f32>(time * 0.0045, time * 0.0022);
    let c_raw = cloud_fbm(cloud_uv);
    let c_thresh = mix(0.62, 0.34, cloud_cov);
    let c_mask = smoothstep(c_thresh, c_thresh + 0.22, c_raw) * smoothstep(0.02, 0.22, ry);
    let c_lit = mix(
        water_params.sky_horizon.rgb * 0.62 + vec3<f32>(0.08, 0.10, 0.15),
        vec3<f32>(0.98, 0.98, 1.0) * (0.35 + 0.65 * daylight),
        smoothstep(c_thresh, c_thresh + 0.28, c_raw)
    );
    var refl_rgb = mix(sky_grad, c_lit, c_mask * 0.88);

    // 3. Subtle distant shoreline / treeline silhouette band right near the water horizon
    let shore_noise = value_noise(vec2<f32>(atan2(R.z, R.x) * 9.0, 1.5));
    let shore_h = 0.025 + shore_noise * 0.045;
    let shore_mask = 1.0 - smoothstep(shore_h * 0.6, shore_h, ry);
    let shore_col = mix(vec3<f32>(0.02, 0.04, 0.03), vec3<f32>(0.09, 0.16, 0.11), daylight);
    refl_rgb = mix(refl_rgb, shore_col, shore_mask * 0.55);

    // 4. Crisp sun specular glints on ripples
    let rdots = max(dot(R, sun_dir), 0.0);
    let sun_spec = (pow(rdots, 280.0) * 3.8 + pow(rdots, 28.0) * 0.24) * daylight;
    refl_rgb += water_params.sun_color_cloud.rgb * sun_spec;

    // Convert reflection radiance to Bevy's exposed HDR scene units.
    // Sky colors are already calibrated for display-ish linear [0..1]; scale
    // gently to match the exposed terrain brightness.
    let exposed_refl = refl_rgb * 0.85;

    // Deepen water body slightly when viewed straight down for richer lake depth.
    let water_body = base_lit.rgb * mix(0.72, 0.92, ndotv);
    let final_rgb = mix(water_body, exposed_refl, fresnel);
    let final_alpha = clamp(mix(base_lit.a, 0.97, fresnel * 0.85), 0.55, 0.98);

    out.color = main_pass_post_lighting_processing(
        pbr_input,
        vec4<f32>(final_rgb, final_alpha)
    );
    return out;
}
