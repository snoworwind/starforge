// Pressure cabin fittings only. Keep the standard prepass, normal maps,
// direct sun, point and spot lights, SSAO, fog and camera exposure.
import bevy_pbr::render::{
    forward_io::{VertexOutput, FragmentOutput},
    mesh_functions::get_local_from_world,
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
};

@group(constants::MATERIAL_BIND_GROUP) @binding(101) var<uniform> strip: vec4f;

// Project a reflection into the ceiling. A rough finish widens the footprint
// and reduces peak radiance; filter subpixel bars before they can shimmer.
fn roof(pos: vec3f, r: vec3f, rough: f32) -> vec2f {
    let span = max(6.605-pos.y,0.0)/max(r.y,0.08);
    let hit = pos.xz + r.xz*span;
    let x = abs(abs(hit.x)-2.873);
    let z = (-hit.y-15.681)/0.842;
    let spread = min(1.6,0.65*span*rough*rough);
    let blur = 0.054+spread+min(fwidth(z)*0.45,0.4);
    let dz = abs(z-clamp(round(z),0.0,3.0))*0.842;
    let line = 1.0-smoothstep(0.0,blur*1.5,dz);
    let bars = mix(line,0.58*(1.0-smoothstep(1.5,2.4,abs(z-1.5))),smoothstep(0.3,0.66,blur));
    let reflection = bars*(0.054/blur)*(1.0-smoothstep(1.35,1.49+spread,x))*smoothstep(0.08,0.28,r.y);
    // Short-range spill around the recessed lenses reaches the underside
    // of the liner, which the upward-facing reflection cannot illuminate.
    let u = (-pos.z-15.681)/0.842;
    let offset = abs(u-clamp(round(u),0.0,3.0))*0.842;
    let spill = (1.0-smoothstep(0.04,0.39,offset))*
        (1.0-smoothstep(1.48,1.79,abs(abs(pos.x)-2.873)))*
        smoothstep(6.27,6.62,pos.y);
    return vec2f(reflection,spill);
}

// Penumbra under the three fixed seat pans and the forward console.
// The coordinate system matches voyage_ships.py even in a bank.
fn deck_contact(at: vec2f) -> f32 {
    let q = vec2f(abs(at.x),at.y);
    let pilot = q-vec2f(0.0,-18.55);
    let nav = q-vec2f(2.418,-17.71);
    let d2 = min(dot(pilot,pilot),dot(nav,nav));
    let front = mix(-19.84,-18.81,smoothstep(1.0,1.52,q.x));
    let console = smoothstep(front-0.06,front+0.49,q.y);
    let wall = 1.0-smoothstep(-15.64,-15.02,q.y);
    let rear = mix(1.0,wall,smoothstep(1.20,1.46,q.x));
    return (0.19+0.81*smoothstep(0.052,0.68,d2))*(0.45+0.55*console*rear);
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) front: bool) -> FragmentOutput {
    var pbr = pbr_input_from_standard_material(in,front);
    let local = get_local_from_world(in.instance_index);
    let p = (local*in.world_position).xyz;
    let n = (local*vec4f(pbr.N,0.0)).xyz;
    let r = (local*vec4f(reflect(-pbr.V,pbr.N),0.0)).xyz;
    let bridge = smoothstep(3.5,4.6,p.y)*smoothstep(14.6,16.4,-p.z);
    let port = smoothstep(3.0,6.8,-p.x)*(1.0-smoothstep(0.7,2.3,abs(p.z-3.42)))*(1.0-bridge);
    let sky = bridge*clamp(0.48-0.40*n.z+0.19*n.y+0.14*abs(n.x),0.0,1.0)
            + port*clamp(0.34-0.54*n.x,0.0,1.0);
    // Lower-hemisphere radiance represents soil outside the pressure hull.
    // Only admit diffuse daylight and a narrow band of grazing sky, leaving
    // direct light through the real openings to the cascaded sun shadows.
    let ao = pbr.diffuse_occlusion;
    let spec_ao = pbr.specular_occlusion;
    let horizon = (1.0-smoothstep(0.08,0.46,abs(r.y)))*smoothstep(-0.12,0.06,r.y);
    let window = bridge*smoothstep(-0.15,0.4,-r.z+abs(r.x)*0.35)+port*max(-r.x,0.0);
    pbr.diffuse_occlusion *= (0.033+0.36*sky)*vec3f(1.0,0.80,0.94);
    pbr.specular_occlusion *= 0.019+0.37*horizon*window;
    let rough = clamp(pbr.material.perceptual_roughness,0.21,0.98);
    pbr.material.perceptual_roughness = rough;
    let light = roof(p,r,rough)*bridge;
    let facing = saturate(dot(pbr.N,pbr.V));
    let f0 = mix(vec3f(0.16)*pbr.material.reflectance*pbr.material.reflectance,
                 pbr.material.base_color.rgb,pbr.material.metallic);
    let rim = 1.0-facing;
    let sheen = rim*rim*rim*rim*rim;
    let fresnel = mix(f0,vec3f(1.0),sheen);
    // Baked vertex accessibility and the live AO buffer also temper local
    // highlights. Lighting here is in exposed units, like the real strips.
    let textile = 1.0-step(0.5,strip.w);
    let bounce = 0.078+0.061*n.y+0.021*abs(n.x)+0.32*light.y;
    let diffuse = pbr.material.base_color.rgb*ao;
    // A broad, low-intensity reflection of the opposing bulkhead
    // separates dark carbon panels even below the illuminated console.
    let glint = light.x*2.1+light.y*0.22
        +(0.16+0.21*step(3.5,strip.w)+0.15*max(0.0,r.y))*(1.0-rough*0.85);
    let local_light = strip.rgb*(diffuse*(bounce+textile*rim*rim*0.38)
                        + spec_ao*fresnel*glint);
    var color = apply_pbr_lighting(pbr);
    let floor = bridge*(1.0-smoothstep(0.025,0.087,abs(p.y-4.70)));
    let contact = mix(1.0,deck_contact(p.xz),floor);
    color = vec4f((color.rgb+local_light)*contact,color.a);
    var out: FragmentOutput;
    out.color = main_pass_post_lighting_processing(pbr,color);
    return out;
}
