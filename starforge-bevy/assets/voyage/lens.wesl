// Two skies connected at a spherical throat. The proxy is the inside of
// a larger sphere. Directions and impact parameters are evaluated per ray.
import bevy_pbr::render::{
    mesh_view_bindings::view,
    forward_io::{VertexOutput, FragmentOutput},
};
@if(DEPTH_PREPASS && !MULTISAMPLED)
import bevy_pbr::render::{
    mesh_view_bindings::depth_prepass_texture,
    view_transformations::depth_ndc_to_view_z,
};
@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> lens: vec4f;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var stars: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var star_filter: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var opaque: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(4) var scene_filter: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(5) var<uniform> sphere: vec4f;
@group(constants::MATERIAL_BIND_GROUP) @binding(6) var<uniform> frame: vec4f;

fn rotate(q: vec4f, v: vec3f) -> vec3f {
    return v + 2.0 * cross(q.xyz, cross(q.xyz,v) + v*q.w);
}

// Sample the distant sky in its own inertial frame. Resolving the galactic
// centre through the throat gives dust lanes and parallax even at rest.
fn sky(d: vec3f) -> vec3f {
    let p = rotate(frame,d);
    let a = 0.73 + 0.10 * lens.y;
    let r = vec3f(cos(a)*p.x - sin(a)*p.y, sin(a)*p.x + cos(a)*p.y, p.z);
    // Keep the catalogue's pole convention even for oblique exit rays.
    // atan2 also handles the slightly non-unit direction of the caustic.
    let radial = length(r.xz);
    let meridian = select(-r.z, 1.0, radial == 0.0);
    let u = fract(0.731 + atan2(-r.x,meridian)*0.159154943);
    let v = 0.5 - atan2(r.y,max(radial,1e-12))*0.318309886;
    let row = clamp(v + 0.137 * sin(3.14159265 * v), 0.0, 1.0);
    var light = textureSampleLevel(stars,star_filter,vec2f(u,row),0.0).rgb;
    // Exit angles already include the screen-space impact footprint.
    // Blend the last polar texel without differentiating that width again.
    let polar_distance = min(row,1.0-row)*f32(textureDimensions(stars).y);
    if polar_distance < 1.0 {
        var polar = vec3f(0.0);
        for (var k=0; k<4; k+=1) {
            let uv = vec2f((f32(k)+0.5)*0.25,row);
            polar += textureSampleLevel(stars,star_filter,uv,0.0).rgb;
        }
        light = mix(polar*0.25,light,smoothstep(0.0,1.0,polar_distance));
    }
    let s = light * lens.w;
    let tint = mix(vec3f(0.78,0.94,1.19),vec3f(1.12,0.99,0.86),lens.y);
    let dust = s * (0.87 + 3.8*s) * tint;
    return dust + vec3f(0.0008,0.0016,0.0036);
}

fn scene(ray: vec3f) -> vec3f {
    let clip = view.clip_from_world * vec4f(ray,0.);
    let uv = clip.xy/max(0.0001,clip.w)*vec2f(0.5,-0.5) + 0.5;
    let margin = min(uv, 1.0-uv);
    let valid = smoothstep(0.0,0.048,min(margin.x,margin.y)) * step(0.01,clip.w) * lens.z;
    var sample_uv = uv;
    var background = valid;
    @if(DEPTH_PREPASS && !MULTISAMPLED) {
        // Only the distant scene can be lensed. If a sightline lands on
        // the player's stern, follow the projected ray to clear its silhouette
        // rather than reflecting a second ship around the critical curve.
        let size = vec2f(textureDimensions(depth_prepass_texture));
        let limit = max(154.,length(sphere.xyz-view.world_position)-sphere.w);
        if valid > 0. {
            for (var i=0u; i<5u; i+=1u) {
                // Cover the complete bilinear colour footprint, using the
                // nearest of the four surfaces in reverse Z.
                let coord = vec2i(clamp(sample_uv*size-0.5, vec2f(0.), size-2.));
                let depth = max(
                    max(textureLoad(depth_prepass_texture,coord,0),
                        textureLoad(depth_prepass_texture,coord+vec2i(1,0),0)),
                    max(textureLoad(depth_prepass_texture,coord+vec2i(0,1),0),
                        textureLoad(depth_prepass_texture,coord+vec2i(1,1),0)));
                let depth_m = -depth_ndc_to_view_z(max(depth,0.00000001));
                if depth_m > limit { break; }
                sample_uv.y += 0.028 + 0.025*f32(i);
                if sample_uv.y >= 1. || i == 4u {
                    background = 0.;
                    break;
                }
            }
        }
    }
    let pixel = textureSampleLevel(opaque,scene_filter,sample_uv,0.0).rgb;
    return mix(sky(ray)*0.42, pixel, background);
}

@fragment
fn fragment(in: VertexOutput) -> FragmentOutput {
    let ray = normalize(in.world_position.xyz - view.world_position);
    let delta = (sphere.xyz - view.world_position) / sphere.w;
    let distance_r = length(delta);
    // At the exact throat centre every outward ray is radial.
    let axis = select(delta / max(1e-8,distance_r), ray, distance_r < 1e-8);
    let c = dot(axis,ray);
    let side = ray - axis*c;
    let sa = length(side);
    let tangent = side / max(sa, 0.000001);
    let b = distance_r * sa;
    let aa = clamp(fwidth(b),0.0005,0.042);
    let angle = atan2(sa,c);
    // Weak field away from the mouth. Near the critical impact parameter,
    // logarithmic deflection sends the same light through successive arcs.
    let edge = max(abs(1.0-b),0.00003);
    let taper = 1.0-smoothstep(1.03,2.01,b);
    let bend = taper * (0.222/max(b*b,1.) + 0.126*log(1. + 0.14/edge));
    let phi = angle - bend;
    let outer = axis*cos(phi) + tangent*sin(phi);
    let near_sky = scene(outer);
    // Rays penetrating the throat reach a separate celestial hemisphere.
    // Average adjacent exit angles near the critical orbit to reduce sparkle.
    let impact = min(b,0.99997);
    let winding = 0.88*asin(impact) - 0.26*log(1.0-impact*impact);
    let arc = winding + angle*0.64;
    let spread = min(0.13,aa*(0.35+0.065/edge));
    let transmitted = sky(axis*cos(arc) + tangent*sin(arc))*0.5
        + sky(axis*cos(arc-spread) + tangent*sin(arc-spread))*0.25
        + sky(axis*cos(arc+spread) + tangent*sin(arc+spread))*0.25;
    let horizon = smoothstep(1.-aa,1.+aa,b);
    let reflection = scene(axis*cos(angle-2.0*acos(impact)) - tangent*sin(angle-2.0*acos(impact)));
    let grazing = pow(impact,5.);
    let foreign = transmitted*(1.08 + 0.5*grazing) + reflection*(0.035+0.26*grazing);
    // A narrow asymmetric caustic and a second, softer image of the
    // distant galaxy. No luminous disc, UV spiral or camera-facing quad.
    let crest = sky(tangent*0.94-axis*0.341);
    let focus = smoothstep(0.014,0.42,dot(crest,vec3f(0.28,0.61,0.11)));
    let silver = mix(vec3f(0.34,0.59,0.92),vec3f(1.22,0.905,0.632),0.25+0.53*lens.y);
    let line = exp(-edge/max(0.0032,aa*0.66));
    let halo = exp(-edge*23.);
    let fringe = silver*(0.08+0.74*focus)*(line*1.8+halo*0.29);
    let rim = crest*(halo*0.62 + line*0.95);
    var color = mix(foreign, near_sky,horizon) + fringe + rim;
    // Fade the ambiguous axis at the throat in radiance space.
    if distance_r < 0.18 {
        color = mix(sky(ray),color,smoothstep(0.0,0.18,distance_r));
    }
    var out: FragmentOutput;
    let visible = select(smoothstep(0.,0.035,c),1.,distance_r<=1.);
    out.color = vec4f(color,visible*(1.0-smoothstep(1.84,2.01,b)));
    return out;
}
