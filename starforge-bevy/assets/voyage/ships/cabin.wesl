// Pressure cabin fittings and optical laminate. Keep the standard prepass, normal maps,
// direct sun, point and spot lights, SSAO, fog and camera exposure.
import bevy_pbr::render::{
    forward_io::{VertexOutput, FragmentOutput},
    mesh_functions::get_local_from_world,
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
};

// White and red lamp circuits, independent LCD gain, finish selector.
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var<uniform> cabin: vec4f;

// Project the pixel and the rough reflection lobe onto the emitter plane.
// Derivatives are taken before any branches so off-panel pixels can skip
// the individual light tests. Grazing rays cover a larger area.
fn footprint(span: f32, angle: f32, along: vec2f, rough: f32, pixel: vec2f) -> vec2f {
    let blur = max(0.65*rough*rough, pixel.y);
    // The projection of a circular lobe stretches along the ray, not
    // across it. Use the two axis extents of the projected ellipse.
    let slope = along/max(angle,0.2);
    return max(vec2f(0.002),(span*blur+pixel.x)*sqrt(vec2f(1.0)+slope*slope));
}

// Exact overlap with four parallel intervals. Unlike nearest-lamp
// selection this keeps the sum of reflected energy as the lobes merge.
fn bands(d: vec4f, half_size: vec4f, radius: f32) -> vec4f {
    return saturate(min(2.0*half_size,half_size+vec4f(radius)-abs(d))/(2.0*radius));
}

// Linear vertex colours of the LED lenses in all four models.
const COOL = vec3f(105.,177.,244.)/255.;
const WARM = vec3f(226.,166.,103.)/255.;

// The emitting planes are the undersides of the lenses. Their centres
// sit 13 mm higher on the bridge and 11 mm higher in the transfer hall.
fn roof(pos: vec3f, r: vec3f, rough: f32, pixel: vec2f, bridge: f32, hall: f32) -> vec4f {
    if bridge+hall<=0.0 { return vec4f(0.0); }
    let height = select(-0.321,6.592,bridge>0.0)-pos.y;
    let span = max(height,0.0)/max(r.y,0.08);
    let hit = pos.xz+r.xz*span;
    let radius = footprint(span,r.y,r.xz,rough,pixel);
    let visible = smoothstep(0.0,0.025,height)*smoothstep(0.08,0.28,r.y);
    if bridge>0.0 {
        let centres = 15.681+vec4f(0.,1.,2.,3.)*0.842;
        let rows = bands(vec4f(-hit.y)-centres,vec4f(0.044),radius.y);
        let sides = stripe(hit.x-2.873,1.4335,radius.x)+stripe(hit.x+2.873,1.4335,radius.x);
        let reflection = dot(rows,vec4f(1.0))*sides*visible;
        let u = (-pos.z-15.681)/0.842;
        let offset = abs(u-clamp(round(u),0.0,3.0))*0.842;
        let spill = (1.0-smoothstep(0.04,0.39,offset))*
            (1.0-smoothstep(1.48,1.79,abs(abs(pos.x)-2.873)))*
            smoothstep(6.27,6.62,pos.y);
        return bridge*vec4f(COOL*reflection,spill);
    }
    // Four cool lenses and two warm lenses towards the pressure door.
    let x = hit.x-2.13;
    let cool = bands(vec4f(x)-1.229*vec4f(0.,1.,2.,3.),vec4f(0.3665),radius.x);
    let warm = stripe(x-4.0*1.229,0.3665,radius.x)+stripe(x-5.0*1.229,0.3665,radius.x);
    let tint = dot(cool,vec4f(1.0))*COOL+warm*WARM;
    return vec4f(hall*visible*stripe(hit.y+12.0,0.0905,radius.y)*tint,0.0);
}

// The transfer shaft has two long light strips. Its upper landing
// has a separate warm lens. Fade at the jambs to avoid a reflection
// through the bulkhead on the adjacent deck.
fn landing(p: vec3f, r: vec3f, rough: f32, pixel: vec2f) -> vec3f {
    let shaft = 1.0-smoothstep(1.38,1.56,abs(p.z+12.0));
    let door = (1.0-smoothstep(0.81,1.7,abs(p.z+14.199)))*smoothstep(4.5,4.9,p.y);
    let side = 1.0-smoothstep(1.30,1.60,abs(p.x));
    if side*(shaft+door)<=0.0 || r.y<=0.08 { return vec3f(0.0); }
    let height = max(vec2f(0.0),vec2f(6.661,6.6265)-vec2f(p.y));
    let distance = height/r.y;
    let a = p.xz+r.xz*distance.x;
    let b = p.xz+r.xz*distance.y;
    let ra = footprint(distance.x,r.y,r.xz,rough,pixel);
    let rb = footprint(distance.y,r.y,r.xz,rough,pixel);
    let strips = (stripe(a.x-0.765,0.083,ra.x)+stripe(a.x+0.765,0.083,ra.x))*
        stripe(a.y+12.0,1.144,ra.y)*smoothstep(0.,0.025,height.x);
    let exit = stripe(b.x,0.7565,rb.x)*stripe(b.y+14.199,0.1015,rb.y)*
        smoothstep(0.,0.025,height.y);
    return side*smoothstep(0.08,0.28,r.y)*(shaft*COOL*strips+door*WARM*exit);
}

// The horizontal instruments can also be seen in the inclined glass.
// Their emitting sides face up, so a ray from below the console is dark.
fn console_top(p: vec3f, r: vec3f, rough: f32, pixel: vec2f) -> f32 {
    let h = max(vec2f(0.0),vec2f(p.y)-vec2f(4.83,4.7975));
    let t = h/max(0.08,-r.y);
    let a = p.xz+r.xz*t.x;
    let b = p.xz+r.xz*t.y;
    let ra = footprint(t.x,-r.y,r.xz,rough,pixel);
    let rb = footprint(t.y,-r.y,r.xz,rough,pixel);
    let table = stripe(a.x,0.3815,ra.x)*stripe(a.y+19.58,0.2215,ra.y)*smoothstep(0.,0.006,h.x);
    let side = (stripe(b.x-0.767,0.166,rb.x)+stripe(b.x+0.767,0.166,rb.x))*
        stripe(b.y+19.647,0.0955,rb.y)*smoothstep(0.,0.006,h.y);
    return (table+side)*smoothstep(0.08,0.25,-r.y);
}

// console.rs draws 13 LCDs, including a 3 mm bleed over each bezel.
// Restrict reflections to the fittings in front of each station.
fn displays(p: vec3f, r: vec3f, rough: f32, pixel: vec2f) -> f32 {
    if cabin.z<=0.0 || abs(p.y-5.0)>1.0 { return 0.0; }
    if abs(p.x)>=1.55 {
        let front = p.z+18.8395;
        let fade = smoothstep(1.55,1.84,abs(p.x))*(1.0-smoothstep(3.5,4.1,abs(p.x)))*
            (1.0-smoothstep(0.46,0.93,abs(p.y-5.094)))*(1.0-smoothstep(0.8,1.65,front));
        if fade<=0.0 || front<=0.0 || r.z>=-0.08 { return 0.0; }
        let travel = front/(-r.z);
        let radius = footprint(travel,-r.z,r.xy,rough,pixel);
        let hit = p.xy+r.xy*travel;
        let x = hit.x*sign(p.x);
        let panes = bands(vec4f(x)-vec4f(2.112,2.684,3.256,0.0),
            vec4f(0.258,0.258,0.258,0.0),radius.x);
        return cabin.z*fade*dot(panes,vec4f(1.0))*stripe(hit.y-5.094,0.128,radius.y)*
            smoothstep(0.0,0.006,front)*smoothstep(0.08,0.25,-r.z);
    }
    let fade = (1.0-smoothstep(1.1,1.55,abs(p.x)))*
        (1.0-smoothstep(0.55,1.20,abs(p.z+19.65)))*
        (1.0-smoothstep(0.4,0.9,abs(p.y-4.98)));
    if fade<=0.0 { return 0.0; }
    let toward = vec2f(0.341,0.94);
    let delta = p.yz-(vec2f(4.918,-19.954)+toward*0.0575);
    let front = dot(delta,toward);
    let angle = -dot(r.yz,toward);
    let flight = max(0.0,front)/max(0.08,angle);
    let v = vec2f(-0.94,0.341);
    let radius = footprint(flight,angle,vec2f(r.x,dot(r.yz,v)),rough,pixel);
    let across = vec4f(p.x+r.x*flight)-vec4f(-0.801,-0.291,0.291,0.801);
    let panes = bands(across,vec4f(0.1845,0.257,0.257,0.1845),radius.x);
    let down = dot(delta+r.yz*flight,v);
    let upright = dot(panes,vec4f(1.0))*stripe(down,0.129,radius.y)*
        smoothstep(0.0,0.006,front)*smoothstep(0.08,0.25,angle);
    return cabin.z*fade*saturate(upright+console_top(p,r,rough,pixel));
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

// Integrate the painted stripe across the projected pixel. Unlike a
// softened threshold this also attenuates the centre of a subpixel line.
fn stripe(distance_to_axis: f32, half_width: f32, radius: f32) -> f32 {
    let lo = max(-half_width, distance_to_axis-radius);
    let hi = min(half_width, distance_to_axis+radius);
    return saturate((hi-lo)/(2.0*radius));
}

// Ray projected onto the luminous underside of a warm cabin fitting.
fn hab_lens(p: vec3f, r: vec3f, pixel: vec2f, centre: vec3f, half_size: vec2f) -> f32 {
    let h = max(0.0,centre.y-p.y);
    let distance = h/max(r.y,0.08);
    let delta = p.xz+distance*r.xz-centre.xz;
    let rad = footprint(distance,r.y,r.xz,0.155,pixel);
    return smoothstep(0.,0.025,h)*smoothstep(0.08,0.24,r.y)*
        stripe(delta.x,half_size.x,rad.x)*stripe(delta.y,half_size.y,rad.y);
}

// Only the low-reflection side sees lamps inside the pressure shell.
// Limit the virtual sources to the same room as the actual aperture.
fn cabin_image(p: vec3f, r: vec3f, pixel: vec2f, bridge: f32) -> vec3f {
    let lights = vec3f(2.58,2.71,2.93)*cabin.x+vec3f(2.82,0.084,0.026)*cabin.y;
    if bridge>0.0 {
        let strips = roof(p,r,0.155,pixel,1.0,0.0).rgb;
        let instruments = console_top(p,r,0.155,pixel);
        return lights*strips+vec3f(0.14,0.37,0.51)*cabin.z*instruments;
    }
    let dinner = hab_lens(p,r,pixel,vec3f(-4.22,-0.4465,5.391),vec2f(0.796,0.0815));
    let a = hab_lens(p,r,pixel,vec3f(-4.475,0.09,1.595),vec2f(0.605,0.1215));
    let b = hab_lens(p,r,pixel,vec3f(-4.475,0.09,2.005),vec2f(0.605,0.1215));
    return lights*WARM*saturate(dinner+a+b);
}

// Normal-incidence opacity includes the tint, ceramic mask and coating.
// The longer path inside the laminate follows Snell's law (n=1.52).
// Schlick's grazing increment consumes only the remaining transmission.
fn laminate(alpha: f32, facing: f32) -> vec2f {
    let t = 1.0-facing;
    let grazing = t*t*t*t*t;
    let path = inverseSqrt(1.0-(1.0-facing*facing)/(1.52*1.52));
    let transmitted = pow(max(0.,1.0-alpha),path)*(1.0-grazing);
    return vec2f(1.0-transmitted, mix(0.012,1.0,grazing));
}

fn optical_roughness(roughness: f32, variance: f32) -> f32 {
    let a = roughness*roughness;
    return sqrt(sqrt(a*a+variance));
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) front: bool) -> FragmentOutput {
    var pbr = pbr_input_from_standard_material(in,front);
    // Transparent panes do not write the normal prepass. With SSAO
    // enabled the default material can read the wall *behind* the pane,
    // or decoded black over space, turning a head-on window into a
    // grazing mirror. Use the pane normal for both optical interfaces.
    if cabin.w < 0.0 {
        pbr.N = normalize(pbr.world_normal);
        pbr.clearcoat_N = pbr.N;
    }
    let local = get_local_from_world(in.instance_index);
    let p = (local*in.world_position).xyz;
    let n = (local*vec4f(pbr.N,0.0)).xyz;
    let r = (local*vec4f(reflect(-pbr.V,pbr.N),0.0)).xyz;
    let strip = vec4f(vec3f(0.94,0.97,1.0)*cabin.x+vec3f(0.59,0.042,0.012)*cabin.y,cabin.w);
    let pixel = 0.5*vec2f(length(fwidth(p)),min(1.0,length(fwidth(r))));
    let bridge = smoothstep(3.5,4.6,p.y)*smoothstep(14.6,16.4,-p.z);
    // A negative finish selector is uniform for the entire transparent
    // batch. Do not run the floor-paint or opaque contact model on glass.
    if cabin.w<0.0 {
        let facing = saturate(dot(pbr.N,pbr.V));
        let base = pbr.material.base_color;
        // Select from the unfiltered vertex stream. Changing tint or
        // sampling the opaque rim must not swap the two emitting sides.
        @if(VERTEX_COLORS)
        let inner = in.color.a<0.5;
        @else
        let inner = false;
        let film = laminate(base.a,facing);
        let delta = fwidth(n);
        let variance = min(0.0016,0.12*dot(delta,delta));
        pbr.material.perceptual_roughness = optical_roughness(select(0.16,0.24,inner),variance);
        @if(STANDARD_MATERIAL_CLEARCOAT) {
            pbr.material.clearcoat_perceptual_roughness = optical_roughness(0.092,variance);
            pbr.material.clearcoat *= select(1.0,0.16,inner);
        }
        // The external planetary probe is on the wrong side of the glass
        // for an eye in the cabin. Keep the transmitted world unobscured.
        pbr.material.base_color = vec4f(base.rgb*select(1.0,0.18,inner),film.x);
        pbr.material.reflectance *= select(1.0,0.46,inner);
        pbr.specular_occlusion *= select(1.0,0.0,inner);
        pbr.diffuse_occlusion *= select(1.0,0.02,inner);
        var color = apply_pbr_lighting(pbr);
        if inner {
            // Straight-alpha output. Apply the Fresnel coefficient once,
            // independently of the dye opacity, then let blending attenuate.
            let reflection = cabin_image(p,r,pixel,bridge);
            color = vec4f(color.rgb+reflection*min(1.0,film.y/max(film.x,0.001)),film.x);
        }
        var out: FragmentOutput;
        out.color = main_pass_post_lighting_processing(pbr,color);
        return out;
    }
    let port = smoothstep(3.0,6.8,-p.x)*(1.0-smoothstep(0.7,2.3,abs(p.z-3.86)))*(1.0-bridge);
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
    // Metre-scale floor paint follows the starboard pressure corridor.
    // Filter the chevrons in screen space and expose the original tread
    // at worn edges. Limit polishing to the two boot tracks.
    let lane = abs(p.z+12.0);
    let hall = smoothstep(1.4,1.75,p.x)*(1.0-smoothstep(8.63,8.98,p.x))
        *(1.0-smoothstep(1.05,1.32,lane))*(1.0-smoothstep(-0.32,-0.15,p.y));
    // The six inserts are carbon at -2.6525 m. Keep paint and wear
    // off the copper edges, raised steel cleats and surrounding deck.
    let route = hall*(1.0-smoothstep(0.001,0.0025,abs(p.y+2.6525)))*
        smoothstep(0.68,0.91,n.y)*step(3.5,strip.w)*(1.0-smoothstep(0.71,0.718,lane));
    // One outboard chevron per 1.229 m tile, past the three transverse
    // cleats and clear of the joint with the next removable panel.
    let u = (p.x-2.13+lane*0.87-0.40)/1.229+0.5;
    let aa = max(0.001,fwidth(u)*0.55);
    let edge = max(0.001,fwidth(lane)*0.5);
    let arrows = stripe(abs(fract(u)-0.5),0.030,aa)
        *(1.0-smoothstep(0.18,0.23,lane))*(1.0-smoothstep(0.09,0.32,aa));
    let rail = stripe(abs(lane-0.63),0.025,edge)
        *(1.0-smoothstep(0.04,0.12,edge));
    // Longitudinal boot scuffs run through the chevrons. Resolve the
    // fine scratches only close up and retain their mean wear at range.
    let tracks = 1.0-smoothstep(0.03,0.26,abs(lane-0.19));
    let drag = dot(p.xz,vec2f(1.7,74.0));
    let sweep = 0.753*drag+1.37*p.x;
    let grain = 1.0-smoothstep(0.14,0.49,max(fwidth(drag),fwidth(sweep)));
    var abrasion = 0.5;
    if route*tracks*grain>0.0 {
        abrasion += grain*0.25*(sin(6.2831853*drag)+sin(6.2831853*sweep));
    }
    let polish = route*tracks*(0.68+0.64*abrasion);
    let paint = route*max(arrows,rail)*smoothstep(0.38,0.69,pbr.material.perceptual_roughness)
        *(1.0-0.38*tracks*abrasion);
    let pigment = pbr.material.base_color;
    pbr.material.base_color = vec4f(mix(pigment.rgb,vec3f(0.89,0.39,0.043),paint*0.86),pigment.a);
    pbr.material.perceptual_roughness -= polish*0.09 + paint*0.07;
    pbr.material.metallic *= 1.0-paint;
    let rough = clamp(pbr.material.perceptual_roughness,0.21,0.98);
    pbr.material.perceptual_roughness = rough;
    let light = roof(p,r,rough,pixel,bridge,hall);
    let lcd = displays(p,r,rough,pixel);
    let facing = saturate(dot(pbr.N,pbr.V));
    let f0 = mix(vec3f(0.16)*pbr.material.reflectance*pbr.material.reflectance,
                 pbr.material.base_color.rgb,pbr.material.metallic);
    let rim = 1.0-facing;
    let sheen = rim*rim*rim*rim*rim;
    let fresnel = mix(f0,vec3f(1.0),sheen);
    // Baked vertex accessibility and the live AO buffer also temper local
    // highlights. Lighting here is in exposed units, like the real strips.
    let textile = 1.0-step(0.5,strip.w);
    let bounce = 0.078+0.061*n.y+0.021*abs(n.x)+0.32*light.w;
    let diffuse = pbr.material.base_color.rgb*ao*(1.0-pbr.material.metallic);
    // A broad, low-intensity reflection of the opposing bulkhead
    // separates dark carbon panels even below the illuminated console.
    let bulkhead = (0.16+0.21*step(3.5,strip.w)+0.15*max(0.0,r.y))*(1.0-rough*0.85);
    // Match the HDR multipliers used by lighting::animate. Keep the
    // light reflected by the diffuse liner on its own lower-intensity mix.
    let lens = vec3f(2.58,2.71,2.93)*cabin.x+vec3f(2.82,0.084,0.026)*cabin.y;
    let glint = lens*(light.rgb+landing(p,r,rough,pixel))+strip.rgb*(light.w*0.22+bulkhead)+
        vec3f(0.14,0.37,0.51)*lcd;
    // Project reflected rays onto the luminous floor guides and the
    // vertical pressure frames. Blur their footprints with roughness.
    let gate = smoothstep(-10.6,-9.9,p.z)*(1.0-smoothstep(5.91,6.59,p.z))
        *(1.0-smoothstep(1.2,1.55,abs(p.x)))*(1.0-smoothstep(-0.8,-0.4,p.y));
    let range_floor = max(0.0,p.y-4.718)/max(0.045,-r.y);
    let foot_hit = p.xz+r.xz*range_floor;
    let foot_width = footprint(range_floor,-r.y,r.xz,rough,pixel);
    let guides = stripe(abs(foot_hit.x)-0.703,0.0145,foot_width.x)
        *(1.0-smoothstep(1.6,1.84,abs(foot_hit.y+16.88)))
        *smoothstep(0.05,0.24,-r.y)*bridge;
    let wall_range = max(0.0,1.216-p.x*sign(r.x))/max(0.05,abs(r.x));
    let wall_hit = p.yz+r.yz*wall_range;
    let wall_width = footprint(wall_range,abs(r.x),r.yz,rough,pixel);
    let rows_a = bands(vec4f(wall_hit.y)-vec4f(-9.9,-7.64,-5.38,-0.54),vec4f(0.028),wall_width.y);
    let rows_b = bands(vec4f(wall_hit.y)-vec4f(1.61,3.76,5.91,25.),vec4f(0.028),wall_width.y);
    let guide_wall = dot(rows_a+rows_b,vec4f(1.0))*stripe(wall_hit.x+1.65,0.66,wall_width.x)
        *smoothstep(0.08,0.37,abs(r.x))*gate;
    let guide_light = vec3f(0.19,0.74,1.0)*cabin.x*(diffuse*(0.13*gate+0.055*bridge)
        +spec_ao*fresnel*(guides+guide_wall)*2.8);
    let local_light = guide_light+strip.rgb*diffuse*(bounce+textile*rim*rim*0.38)+spec_ao*fresnel*glint;
    var color = apply_pbr_lighting(pbr);
    let floor = bridge*(1.0-smoothstep(0.025,0.087,abs(p.y-4.70)));
    let contact = mix(1.0,deck_contact(p.xz),floor);
    color = vec4f((color.rgb+local_light)*contact,color.a);
    var out: FragmentOutput;
    out.color = main_pass_post_lighting_processing(pbr,color);
    return out;
}
