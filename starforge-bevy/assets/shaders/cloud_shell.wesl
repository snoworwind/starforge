// Depth-aware volumetric clouds constrained to a true spherical shell.
import bevy_pbr::render::{
    mesh_view_bindings::view,
    forward_io::{VertexOutput, FragmentOutput},
    view_transformations::position_ndc_to_world,
};
@if(DEPTH_PREPASS)
import bevy_pbr::render::mesh_view_bindings::depth_prepass_texture;

struct CloudShellUniform {
    center_radius: vec4<f32>,
    shell: vec4<f32>,
    sun: vec4<f32>,
    sun_color: vec4<f32>,
    ambient: vec4<f32>,
    quality: vec4<f32>,
    wind: vec4<f32>,
    // x = E01 debug view (0 = shipping path), y = debug scale, zw reserved.
    debug: vec4<f32>,
};

@group(constants::MATERIAL_BIND_GROUP) @binding(0)
var<uniform> params: CloudShellUniform;
@group(constants::MATERIAL_BIND_GROUP) @binding(1)
var density_texture: texture_3d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2)
var density_sampler: sampler;

const INV_FOUR_PI: f32 = 0.07957747155;
const MAX_STEPS: u32 = 64u;

fn ray_sphere(origin: vec3<f32>, direction: vec3<f32>, radius: f32) -> vec2<f32> {
    let local_origin = origin - params.center_radius.xyz;
    let b = dot(local_origin, direction);
    let c = dot(local_origin, local_origin) - radius * radius;
    let discriminant = b * b - c;
    if discriminant < 0.0 {
        return vec2<f32>(1e20, -1e20);
    }
    let root = sqrt(discriminant);
    return vec2<f32>(-b - root, -b + root);
}

// Split at the clear inner band. An oblique view from above or inside can
// see the far bank over the limb. Never march through the solid planet.
fn shell_intervals(origin: vec3<f32>, direction: vec3<f32>, limit: f32) -> vec4<f32> {
    let outer = ray_sphere(origin, direction, params.shell.y);
    let start = max(outer.x, 0.0);
    var end = min(outer.y, limit);
    if end <= start {
        return vec4<f32>(0.0);
    }
    if dot(origin - params.center_radius.xyz, direction) < 0.0 {
        let ground = ray_sphere(origin, direction, params.center_radius.w);
        if ground.y > 0.0 {
            end = min(end, max(ground.x, 0.0));
        }
    }
    if end <= start {
        return vec4<f32>(0.0);
    }
    let inner = ray_sphere(origin, direction, params.shell.x);
    if inner.y <= start || inner.x >= end || inner.y <= inner.x {
        return vec4<f32>(start, end, 0.0, 0.0);
    }
    if inner.x <= start {
        return vec4<f32>(min(inner.y, end), end, 0.0, 0.0);
    }
    return vec4<f32>(start, inner.x, min(inner.y, end), end);
}

fn density_at(world_position: vec3<f32>) -> f32 {
    let local = world_position - params.center_radius.xyz;
    return density_at_radius(local, length(local));
}

fn density_at_radius(local: vec3f, radius: f32) -> f32 {
    if radius <= params.shell.x || radius >= params.shell.y {
        return 0.0;
    }
    let normal = local / radius;
    // Azimuthal-equidistant coordinates around the local tangent point avoid
    // the longitude singularity directly above the visual planet center.
    // asin(r)/r in the visible tangent patch. This is finite at the zenith,
    // where acos(normal.y) lost precision, and avoids a trig call per lookup.
    let r2 = dot(normal.xz, normal.xz);
    let arc_scale = 1.0 + r2 * (0.16666667 + r2 * (0.075 + r2 * 0.04464286));
    let surface = normal.xz * arc_scale * params.center_radius.w
        + params.center_radius.xz;
    let height = (radius - params.shell.x) / (params.shell.y - params.shell.x);
    let uvw = vec3<f32>(
        surface.x / params.shell.z + params.wind.x,
        height,
        surface.y / params.shell.z + params.wind.y
    );
    // The 3D texture has a single mip. No implicit derivatives inside the
    // nonuniform, early-terminating raymarch.
    let raw = textureSampleLevel(density_texture, density_sampler, uvw, 0.0).r;
    // Coverage shifts the erosion threshold without introducing a hard boundary.
    let threshold = mix(0.62, 0.18, clamp(params.quality.x, 0.0, 1.0));
    return smoothstep(threshold, min(0.98, threshold + 0.22), raw) * params.quality.y;
}

fn henyey_greenstein(cos_theta: f32, g: f32) -> f32 {
    let g2 = g * g;
    let denominator = max(0.001, 1.0 + g2 - 2.0 * g * cos_theta);
    return INV_FOUR_PI * (1.0 - g2) / (denominator * sqrt(denominator));
}

fn light_transmittance(world_position: vec3<f32>) -> f32 {
    let thickness = params.shell.y - params.shell.x;
    let exit_distance = ray_sphere(world_position, params.sun.xyz, params.shell.y).y;
    // Cap grazing paths at two deck thicknesses; near a bright cloud top
    // distribute the same budget over only the remaining sunlit layer.
    let light_steps = clamp(1u + u32(params.quality.z) / 12u, 2u, 4u);
    let step_length = clamp(exit_distance, 0.0, 2.0 * thickness) / f32(light_steps);
    var optical_depth = 0.0;
    for (var i = 0u; i < light_steps; i += 1u) {
        let sample_position = world_position + params.sun.xyz * (f32(i) + 0.5) * step_length;
        optical_depth += density_at(sample_position) * params.ambient.w * step_length;
    }
    return exp(-optical_depth);
}

// Project two slices of the moving cloud field onto opaque depth. This
// premultiplied approximation cannot isolate the direct PBR contribution,
// so cap attenuation and fade it off nearby objects and distant haze.
fn ground_shadow(point: vec3<f32>, radius: f32, distance_to_eye: f32) -> vec4<f32> {
    let reach = smoothstep(5.0, 28.0, distance_to_eye)
        * (1.0 - smoothstep(480.0, 1350.0, distance_to_eye));
    let energy = smoothstep(0.04, 0.28, params.sun.y) * smoothstep(0.0, 42000.0, params.sun.w);
    if radius >= params.shell.x || params.quality.z < 16.0 || energy * reach <= 0.0 {
        return vec4<f32>(0.0);
    }
    let entry = ray_sphere(point, params.sun.xyz, params.shell.x).y;
    let exit = ray_sphere(point, params.sun.xyz, params.shell.y).y;
    let low = density_at(point + params.sun.xyz * mix(entry, exit, 0.22));
    let high = density_at(point + params.sun.xyz * mix(entry, exit, 0.52));
    let optical_depth = (low + high) * 0.5 * params.ambient.w * (exit - entry);
    let shade = 0.24 * energy * reach * (1.0 - exp(-optical_depth));
    return vec4<f32>(0.0, 0.0, 0.0, shade);
}

// The opaque depth buffer also contains the outer terrain rings. Feather
// the same premultiplied horizon light across them and the clear sky, even
// when the viewing ray terminates before entering the cloud volume.
fn horizon_veil(eye: vec3<f32>, ray: vec3<f32>, limit: f32) -> vec4<f32> {
    let air = 1.0 - smoothstep(params.shell.x, params.shell.y, length(eye - params.center_radius.xyz));
    let veil = air * (1.0 - smoothstep(-0.13, 0.22, ray.y)) * 0.50
        * smoothstep(2300.0, 4300.0, limit);
    let forward = pow(max(dot(params.sun.xyz, ray), 0.0), 18.0);
    let color = params.ambient.rgb * params.sun_color.w * view.exposure * 0.82
        + params.sun_color.rgb * params.sun.w * view.exposure * (0.022 + 0.078 * forward);
    return vec4<f32>(color * veil, veil);
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    var out: FragmentOutput;
    let debug_mode = u32(params.debug.x);
    // With sampled depth, always use the exit face. The entry face can slip
    // behind the near clip plane as we cross an inscribed proxy facet.
    @if(DEPTH_PREPASS)
    let kept_face = !is_front;
    @else
    let kept_face = select(is_front, !is_front, length(view.world_position - params.center_radius.xyz) < params.shell.y + 16.0);
    // E01 mode 8: visualize the face filter itself (green = kept, red = culled)
    // before any early return, so the culling rule can be verified on screen.
    if (debug_mode == 8u) {
        out.color = select(
            vec4<f32>(0.9, 0.15, 0.1, 1.0),
            vec4<f32>(0.15, 0.9, 0.25, 1.0),
            kept_face,
        );
        return out;
    }
    if !kept_face {
        out.color = vec4<f32>(0.0);
        return out;
    }

    let uv = (in.position.xy - view.viewport.xy) / view.viewport.zw;
    let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let far_world = position_ndc_to_world(vec3<f32>(ndc, 0.000001));
    let ray_origin = view.world_position;
    let ray_direction = normalize(far_world - ray_origin);
    var scene_depth = 0.0;
    var scene_limit = 1e20;
    var shadow = vec4<f32>(0.0);
    @if(DEPTH_PREPASS) {
        scene_depth = textureLoad(depth_prepass_texture, vec2<i32>(in.position.xy), 0);
        if scene_depth > 0.0 {
            let scene_world = position_ndc_to_world(vec3<f32>(ndc, scene_depth));
            scene_limit = distance(scene_world, ray_origin);
            // Most ground pixels terminate well below cloud base. Reject before
            // sphere intersections and the noise hash, retaining diagnostic views.
            if debug_mode == 0u {
                let receiver_radius = length(scene_world - params.center_radius.xyz);
                shadow = ground_shadow(scene_world, receiver_radius, scene_limit);
                // The inner sphere is convex. If both endpoints are below
                // cloud base, no part of the finite segment can reach the deck.
                // Keep a small margin for depth reconstruction at the boundary.
                let inner = params.shell.x - 1.0;
                if receiver_radius < inner && length(ray_origin - params.center_radius.xyz) < inner {
                    out.color = shadow;
                    if scene_limit > 2300.0 {
                        out.color = horizon_veil(ray_origin, ray_direction, scene_limit);
                    }
                    return out;
                }
            }
        }
    }
    let interval = shell_intervals(ray_origin, ray_direction, scene_limit);
    let near_length = interval.y - interval.x;
    let far_length = interval.w - interval.z;
    if debug_mode == 2u || debug_mode == 6u {
        let range = 1.0 / 4000.0;
        if debug_mode == 2u {
            out.color = vec4<f32>(interval.x * range, interval.y * range, far_length * range, 1.0);
        } else {
            let before = shell_intervals(ray_origin, ray_direction, 1e20);
            out.color = vec4<f32>(select(0.0, 0.6, scene_depth > 0.0), before.y * range, interval.y * range, 1.0);
        }
        return out;
    }
    if near_length <= 0.0 {
        out.color = shadow;
        if debug_mode == 0u && scene_depth > 0.0 && scene_limit > 2300.0 {
            out.color = horizon_veil(ray_origin, ray_direction, scene_limit);
        }
        return out;
    }
    if debug_mode == 7u {
        let light_trans = light_transmittance(ray_origin + ray_direction * interval.x);
        out.color = vec4<f32>(vec3<f32>(light_trans), 1.0);
        return out;
    }

    let steps = u32(clamp(params.quality.z, 4.0, f32(MAX_STEPS)));
    // Both banks share one budget. Skip the empty gap exactly rather than
    // spending samples in clear air or doubling the cost of grazing rays.
    let step_length = (near_length + far_length) / f32(steps);
    // PCG3D hash absorbed from Horizon (`horizon-client-render/src/hdr.wesl`) to eliminate banding
    var h = vec3<u32>(u32(in.position.x), u32(in.position.y), u32(params.quality.z));
    h = h * 1664525u + vec3<u32>(1013904223u);
    h.x += h.y * h.z; h.y += h.z * h.x; h.z += h.x * h.y;
    h ^= h >> vec3<u32>(16u);
    h.x += h.y * h.z; h.y += h.z * h.x; h.z += h.x * h.y;
    let jitter = f32(h.x & 0x00ffffffu) * (1.0 / 16777216.0);
    var path = (0.2 + 0.6 * jitter) * step_length;
    var transmittance = 1.0;
    var radiance = vec3<f32>(0.0);
    var max_density = 0.0;
    var used_steps = 0u;
    // Both vectors point *away* from the viewer/sample. Forward scattering
    // peaks when looking towards the sun, not at the anti-solar point.
    let mu = clamp(dot(params.sun.xyz, ray_direction), -1.0, 1.0);
    let phase = mix(henyey_greenstein(mu, -0.18), henyey_greenstein(mu, params.quality.w), 0.82);
    let direct_light = params.sun_color.rgb * params.sun.w * phase * view.exposure * 1.35;
    let diffuse_light = params.ambient.rgb * params.sun_color.w * view.exposure;
    // Multi-scattering isotropic bounce brightens sunlit cumulus domes and edges.
    let bounce_light = params.sun_color.rgb * (params.sun.w * view.exposure * INV_FOUR_PI * 0.72);
    // Thin cloud edges concentrate forward scattering. Evaluate the angular
    // terms once per ray and use the existing shadow march for penetration.
    let forward = pow(max(mu, 0.0), 18.0);
    let silver = bounce_light * (0.28 + 2.4 * forward);
    let shade = debug_mode == 0u || debug_mode == 4u;
    let shell_span = max(params.shell.y - params.shell.x, 1.0);

    for (var i = 0u; i < MAX_STEPS; i += 1u) {
        if i >= steps || transmittance < 0.01 {
            break;
        }
        let distance_along_ray = select(interval.x + path, interval.z + (path - near_length), path >= near_length);
        let sample_position = ray_origin + ray_direction * distance_along_ray;
        let local = sample_position - params.center_radius.xyz;
        let radius = length(local);
        let density = density_at_radius(local, radius);
        if density > 0.0 {
            let ext = density * params.ambient.w * step_length;
            let sample_transmittance = exp(-ext);
            let sample_alpha = 1.0 - sample_transmittance;
            if shade {
                var light_trans = 1.0;
                if params.sun.w > 0.0 {
                    light_trans = light_transmittance(sample_position);
                }
                // Height gradient inside the cloud deck: cool slate-blue bellies,
                // bright sunlit silver-white cumulus tops.
                let h_norm = clamp(
                    (radius - params.shell.x) / shell_span,
                    0.0,
                    1.0
                );
                let height_ao = mix(0.32, 1.26, smoothstep(0.11, 0.39, h_norm));
                // Beer-powder term carves sculpted puffy volume along cumulus billows.
                // Use the deck thickness for local scattering. Using
                // the march interval changes brightness with quality and angle.
                let local_depth = density * params.ambient.w * shell_span;
                let powder = mix(0.76, 1.18, 1.0 - exp(-local_depth));
                let lit_energy = light_trans * powder;
                // Secondary scattering penetrates farther into shaded billows.
                let bounce = sqrt(light_trans);
                let indirect = bounce_light * (0.28 * sqrt(bounce) + 0.72 * bounce - 0.58 * light_trans) * height_ao;
                let belly_tint = vec3<f32>(0.32, 0.36, 0.51);
                let crown_tint = vec3<f32>(1.16, 1.06, 0.98);
                let ambient = diffuse_light * mix(belly_tint, crown_tint, clamp(light_trans * height_ao, 0.0, 1.0));
                let edge = 1.0 - clamp(density / max(params.quality.y, 0.001), 0.0, 1.0);
                let rim = edge * edge * light_trans;
                // The second scatter has a broader lobe and penetrates farther
                // than direct sunlight. It vanishes in transparent air.
                let multiple = bounce_light * (bounce - light_trans) * (0.5 + forward);
                let incoming = direct_light * lit_energy * height_ao + ambient + indirect
                    + silver * rim + multiple;
                radiance += transmittance * incoming * sample_alpha;
            }
            transmittance *= sample_transmittance;
            max_density = max(max_density, density);
        }
        used_steps = i + 1u;
        path += step_length;
    }

    // Subtle high-altitude wispy cirrus streaks above the cumulus deck (shipping path only)
    if debug_mode == 0u && transmittance > 0.06 && ray_direction.y > 0.05 {
        let cirrus_uv = ray_direction.xz / (ray_direction.y + 0.14) * vec2<f32>(0.062, 0.29)
            + params.wind.xy;
        // Stretch a slice of the periodic volume into high wisps.
        let streak = textureSampleLevel(density_texture, density_sampler,
            vec3<f32>(cirrus_uv.x, 0.38, cirrus_uv.y), 0.0).r;
        let cirrus = smoothstep(0.18, 0.85, streak) * min(1.0, params.quality.y * 12.0)
            * smoothstep(0.05, 0.28, ray_direction.y)
            * (0.14 + 0.16 * clamp(params.quality.x, 0.0, 1.0));
        let cirrus_col = (params.sun_color.rgb * params.sun.w * INV_FOUR_PI * 0.55 + params.ambient.rgb * params.sun_color.w * 0.9) * view.exposure;
        radiance += transmittance * cirrus_col * cirrus;
        transmittance *= (1.0 - cirrus);
    }

    // Gentle horizon aerial fade so distant clouds melt naturally into the sky
    if debug_mode == 0u {
        let air = 1.0 - smoothstep(params.shell.x, params.shell.y, length(ray_origin - params.center_radius.xyz));
        let horizon_fade = 1.0 - 0.58 * air * smoothstep(1650.0, 4750.0, interval.x);
        let alpha = (1.0 - transmittance) * horizon_fade;
        radiance *= horizon_fade;
        transmittance = 1.0 - alpha;
        let veil = horizon_veil(ray_origin, ray_direction, scene_limit);
        radiance = radiance * (1.0 - veil.a) + veil.rgb;
        transmittance *= 1.0 - veil.a;
    }

    // E01 diagnostic views. All of them write opaque colors so a capture can
    // be compared directly against mode 0 without background bleed.
    if (debug_mode == 1u) {
        out.color = vec4<f32>(vec3<f32>(max_density), 1.0);
    } else if (debug_mode == 3u) {
        out.color = vec4<f32>(vec3<f32>(transmittance), 1.0);
    } else if (debug_mode == 4u) {
        out.color = vec4<f32>(radiance / (vec3<f32>(1.0) + radiance), 1.0);
    } else if (debug_mode == 5u) {
        out.color = vec4<f32>(
            f32(used_steps) / max(f32(steps), 1.0),
            transmittance,
            0.0,
            1.0,
        );
    } else {
        out.color = vec4<f32>(radiance, 1.0 - transmittance * (1.0 - shadow.a));
    }
    return out;
}
