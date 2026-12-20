// Curved distant-LOD water reflection shader: combines planet curvature vertex
// displacement with Fresnel sky + volumetric clouds + silver sun glint path +
// shallow turquoise-to-deep-navy coastal reef shading.
#import bevy_pbr::{
    mesh_bindings::mesh,
    mesh_functions,
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{alpha_discard, apply_pbr_lighting, main_pass_post_lighting_processing},
    mesh_view_bindings::view,
    forward_io::{Vertex, VertexOutput, FragmentOutput},
    view_transformations::position_world_to_clip,
}

struct PlanetCurveUniform {
    center_radius: vec4<f32>,
    profile: vec4<f32>,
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
};

@group(#{MATERIAL_BIND_GROUP}) @binding(100)
var<uniform> curve: PlanetCurveUniform;

@group(#{MATERIAL_BIND_GROUP}) @binding(101)
var<uniform> water_params: WaterReflectionUniform;

fn curve_position(flat: vec3<f32>) -> vec3<f32> {
    let d = flat.xz - curve.center_radius.xz;
    let distance = length(d);
    let direction = d / max(distance, 0.0001);
    let angle = min(distance / curve.center_radius.w, 1.45);
    let radial = vec3<f32>(direction.x * sin(angle), cos(angle), direction.y * sin(angle));
    let height = flat.y - curve.profile.x;
    let sphere = curve.center_radius.xyz + radial * (curve.center_radius.w + height);
    let blend = smoothstep(curve.profile.y, curve.profile.z, distance);
    return mix(flat, sphere, blend);
}

@vertex
fn vertex(vertex_in: Vertex) -> VertexOutput {
    var out: VertexOutput;
    let world_from_local = mesh_functions::get_world_from_local(vertex_in.instance_index);
    let flat = mesh_functions::mesh_position_local_to_world(
        world_from_local,
        vec4<f32>(vertex_in.position, 1.0)
    ).xyz;
    let curved = curve_position(flat);

#ifdef VERTEX_NORMALS
    let tangent_x = curve_position(flat + vec3<f32>(1.0, 0.0, 0.0)) - curved;
    let tangent_z = curve_position(flat + vec3<f32>(0.0, 0.0, 1.0)) - curved;
    out.world_normal = normalize(cross(tangent_z, tangent_x));
#endif
#ifdef VERTEX_POSITIONS
    out.world_position = vec4<f32>(curved, 1.0);
    out.position = position_world_to_clip(curved);
#endif
#ifdef VERTEX_UVS_A
    out.uv = vertex_in.uv;
#endif
#ifdef VERTEX_COLORS
    out.color = vertex_in.color;
#endif
    return out;
}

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

fn ocean_ripple_normal(xz: vec2<f32>, t: f32, dist: f32) -> vec3<f32> {
    // Attenuate high-frequency ripples gently with distance to prevent shimmering aliasing.
    let fade = 1.0 / (1.0 + dist * 0.0018);
    let p1 = xz * 0.14 + vec2<f32>(t * 0.18, t * 0.11);
    let p2 = xz * 0.37 - vec2<f32>(t * 0.13, -t * 0.21);
    let dx = (cos(p1.x * 2.0 + p1.y * 1.4) * 0.022 + sin(p2.x * 2.8 - p2.y * 2.1) * 0.014) * fade;
    let dz = (sin(p1.y * 2.2 - p1.x * 1.2) * 0.022 + cos(p2.y * 2.6 + p2.x * 1.9) * 0.014) * fade;
    return normalize(vec3<f32>(dx, 1.0, dz));
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    var pbr_input = pbr_input_from_standard_material(in, is_front);
    pbr_input.material.base_color = alpha_discard(pbr_input.material, pbr_input.material.base_color);

    var out: FragmentOutput;
    let base_lit = apply_pbr_lighting(pbr_input);

    if water_params.sky_horizon.w > 0.5 {
        out.color = main_pass_post_lighting_processing(pbr_input, base_lit);
        return out;
    }

    let time = water_params.sun_dir_time.w;
    let sun_dir = normalize(water_params.sun_dir_time.xyz);
    let daylight = clamp(water_params.sky_zenith.w, 0.0, 1.0);
    let cloud_cov = clamp(water_params.sun_color_cloud.w, 0.0, 1.0);

    let world_pos = in.world_position.xyz;
    let to_eye = view.world_position - world_pos;
    let dist = length(to_eye);
    let V = to_eye / max(dist, 0.001);
    let geom_n = normalize(in.world_normal);
    let ripple = ocean_ripple_normal(world_pos.xz, time, dist);
    let N = normalize(mix(geom_n, ripple, 0.85));

    let ndotv = clamp(dot(N, V), 0.0, 1.0);
    // Rich aerial Fresnel: reveals turquoise reefs at steep angles, mirrors sky/sun at grazing angles.
    let fresnel = clamp(0.06 + 0.90 * pow(1.0 - ndotv, 3.6), 0.0, 0.95);

    let R = reflect(-V, N);
    let ry = max(R.y, 0.0);

    let sky_grad = mix(
        water_params.sky_horizon.rgb,
        water_params.sky_zenith.rgb,
        pow(ry, 0.52)
    );

    // Reflected cumulus clouds across the distant ocean
    let cloud_uv = R.xz / (ry + 0.16) * 0.48 + vec2<f32>(time * 0.0045, time * 0.0022);
    let c_raw = cloud_fbm(cloud_uv);
    let c_thresh = mix(0.62, 0.34, cloud_cov);
    let c_mask = smoothstep(c_thresh, c_thresh + 0.22, c_raw) * smoothstep(0.02, 0.22, ry);
    let c_lit = mix(
        water_params.sky_horizon.rgb * 0.62 + vec3<f32>(0.08, 0.10, 0.15),
        vec3<f32>(0.98, 0.98, 1.0) * (0.35 + 0.65 * daylight),
        smoothstep(c_thresh, c_thresh + 0.28, c_raw)
    );
    var refl_rgb = mix(sky_grad, c_lit, c_mask * 0.85);

    // Broad glittering silver sun path + crisp specular sparkle (matching aerial ocean reference)
    let rdots = max(dot(R, sun_dir), 0.0);
    let sun_spec = (pow(rdots, 240.0) * 3.5 + pow(rdots, 22.0) * 0.42 + pow(rdots, 6.0) * 0.08) * daylight;
    refl_rgb += water_params.sun_color_cloud.rgb * sun_spec;

    let water_body = base_lit.rgb * mix(0.88, 1.08, ndotv);
    let final_rgb = mix(water_body, refl_rgb * 0.88, fresnel);

    out.color = main_pass_post_lighting_processing(
        pbr_input,
        vec4<f32>(final_rgb, 1.0)
    );
    return out;
}
