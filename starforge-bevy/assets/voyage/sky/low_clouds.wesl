// Low weather in planet-fixed metre coordinates. A short bounded integration
// of the visible part of a spherical shell, front-to-back in linear light.
import bevy_pbr::render::{
    mesh_view_bindings::view,
    forward_io::{VertexOutput, FragmentOutput},
    view_transformations::position_ndc_to_world,
};
@if(DEPTH_PREPASS)
import bevy_pbr::render::mesh_view_bindings::depth_prepass_texture;

struct Weather {
    shell: vec4f,
    shape: vec4f,
    sun: vec4f,
    direct: vec4f,
    ambient: vec4f,
    horizon: vec4f,
    rotation: vec4f,
    wind: vec4f,
    jump: vec4f,
    to_hull: vec4f,
    sampling: vec4f,
}
@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> w: Weather;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var banks: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var weather_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var billows: texture_3d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(4) var turbulence: sampler;

fn body_fixed(p: vec3f) -> vec3f {
    return p + 2.0 * cross(w.rotation.xyz, cross(w.rotation.xyz, p) + w.rotation.w * p);
}

// Solve in factored form so grazing views near a deck don't subtract two
// squared planetary radii. x > y is a miss.
fn chord(b: f32, radius: f32, altitude: f32) -> vec2f {
    let r = w.shell.x + altitude;
    let d = b*b + (r-radius)*(r+radius);
    if d < 0.0 { return vec2f(1e9, -1e9); }
    let root = sqrt(d);
    return vec2f(-b-root, -b+root);
}

// Stop at the first opaque surface. A grazing ray can emerge from the clear
// band and intercept a second bank on the far side of the limb.
fn segments(b: f32, radius: f32, limit: f32) -> vec4f {
    let outer = chord(b, radius, w.shell.w);
    let start = max(0.0, outer.x);
    var end = min(limit, outer.y);
    if b < 0.0 {
        let ground = chord(b, radius, 0.0);
        end = min(end, max(0.0,ground.x));
    }
    if start >= end { return vec4f(0.0); }
    let hole = chord(b, radius, w.shell.z);
    if hole.x >= hole.y || hole.y <= start || hole.x >= end {
        return vec4f(start,end,0.0,0.0);
    }
    return vec4f(start,max(start,hole.x),min(end,hole.y),end);
}

// Moisture controls where columns grow, never the final opacity. Anchor
// fronts at every altitude, including while the eye crosses the cloud base.
fn humidity(uv: vec2f) -> vec2f {
    let synoptic = textureSampleLevel(banks,weather_sampler,uv*0.193+w.wind.xy+0.52,0.0).rg;
    let warped = uv + 0.061*(synoptic.yx-0.5);
    let field = textureSampleLevel(banks,weather_sampler,warped+w.wind.xy,0.0).rg;
    return mix(field,synoptic,0.36 + 0.18*smoothstep(0.55,1.0,w.sampling.z));
}

// Blend overlapping projections of the weather map in Cartesian coordinates.
// No meridian seam, polar singularity or dependence on the camera's heading.
fn density(p: vec3f, height: f32, blur: f32) -> f32 {
    if height <= 0.0 || height >= 1.0 { return 0.0; }
    // Project the weather field onto the reference surface. The coarse
    // moisture column stays vertical even over steep terrain.
    let globe = p * (w.shell.x / ((w.shell.x + mix(w.shell.z,w.shell.w,height)) * w.shape.z));
    // Bend the synoptic field in 3D before projection. Adjacent
    // weather systems no longer reproduce a square tile at orbital scale.
    let basin = textureSampleLevel(billows,turbulence,globe.zxy/24.6+vec3f(w.wind.xy,0.0),0.0).r-0.5;
    let q = globe + vec3f(1.28,0.31,-1.07)*basin;
    // Soft, normalized tri-planar weights. Nobody switches between
    // cylindrical and polar domains as the camera crosses a latitude.
    let axis=abs(p)/w.shell.x;
    let weight=smoothstep(vec3f(0.21),vec3f(0.92),axis);
    var field=vec2f(0.0);
    if weight.x>0.0 {field+=weight.x*humidity(q.zy);}
    if weight.y>0.0 {field+=weight.y*humidity(q.xz);}
    if weight.z>0.0 {field+=weight.z*humidity(q.xy);}
    field/=max(0.001,weight.x+weight.y+weight.z);
    let wet = field.x + 0.052*(field.y-0.5) - w.shape.x + 0.36*basin;
    // Keep the bottom coherent. Humid columns grow into taller towers.
    let build = wet - height*height * 0.66 + 0.009;
    if build < -0.51 { return 0.0; }
    let flow = vec3f(w.wind.zw,0.0);
    let swell = textureSampleLevel(billows,turbulence,p.zxy/(w.shape.w*7.3)+flow,0.0).r;
    // Shear the tops relative to the base. Coherent medium billows survive
    // the orbital view, with finer erosion confined to the outer shoulders.
    let uvw = p / w.shape.w + flow + vec3f(0.16,-0.11,0.13)*(swell-0.5)
              + vec3f(0.075,0.0,-0.043)*height;
    let mass = textureSampleLevel(billows,turbulence,uvw,0.0).r;
    var rough = 0.0;
    if blur < 1.0 && build < 0.55 {
        let fine = textureSampleLevel(billows,turbulence,uvw.yzx*5.0,0.0).r;
        rough = (fine-0.5) * (1.0-blur) * 0.24 * (1.0-smoothstep(0.23,0.55,build));
    }
    let resolved = 1.0 - smoothstep(0.41,1.0,w.sampling.z);
    let shape = build + (0.07+0.39*resolved)*(mass-0.5) + rough + 0.30*(swell-0.5);
    let floor_fade = smoothstep(0.003,0.088,height);
    let ceiling = 1.0 - smoothstep(0.68,1.0,height);
    return smoothstep(0.017 - blur*0.019,0.142 + blur*0.060,shape) * floor_fade * ceiling;
}

fn level(p: vec3f) -> f32 {
    return (length(p)-(w.shell.x+w.shell.z))/(w.shell.w-w.shell.z);
}

// Attenuate only the distant, opaque terrain under illuminated cloud banks.
fn ground_shadow(hit: vec3f, sun: vec3f, depth: f32) -> f32 {
    let radius = length(hit);
    let b = dot(hit,sun);
    if radius >= w.shell.x+w.shell.w || depth < 95.0 || b <= radius * 0.02 { return 0.0; }
    // On high ridges the receiver itself can sit above the cloud base.
    let entry = max(0.0,chord(b,radius,w.shell.z).y);
    let exit = chord(b,radius,w.shell.w).y;
    let middle = hit + sun*mix(entry,exit,0.285);
    let core = density(middle,level(middle),0.85);
    if core < 0.002 { return 0.0; }
    let p = hit + sun*mix(entry,exit,0.18);
    let q = hit + sun*mix(entry,exit,0.39);
    let low = density(p,level(p),1.0);
    let high = density(q,level(q),1.0);
    let shadow = 1.0 - exp(-0.18*(low+high+2.0*core)*w.shape.y*(exit-entry));
    let transmission=exp(-depth*w.sampling.y*0.000010);
    return 0.46 * shadow * transmission * smoothstep(95.0,550.0,depth) * smoothstep(0.02,0.31,b/radius);
}

// Polar flow around the hull axis, with sector-coherent rays. The same
// tangent space survives the reference-frame switch and cockpit free look.
fn corridor(ray: vec3f) -> vec3f {
    let q = w.to_hull;
    let r = ray+2.0*cross(q.xyz,cross(q.xyz,ray)+q.w*ray);
    let radius = max(0.0001,length(r.xy));
    let angle = atan2(r.y,r.x+1e-7)*0.159154943;
    let u = log(radius) - w.jump.y*6.5;
    let fan = vec3f(cos(angle*6.2831853),sin(angle*6.2831853),u*0.32);
    let mist = textureSampleLevel(billows,turbulence,fan*0.52,0.0).r;
    let veil = textureSampleLevel(billows,turbulence,fan*vec3f(1.5,1.5,0.41),0.0).r;
    let eddy = textureSampleLevel(billows,turbulence,fan*vec3f(2.7,2.7,0.78)+vec3f(0.0,0.0,-w.jump.y*1.4),0.0).r;
    let bend = radius*(1.0+0.26*(mist-0.5)+0.09*(eddy-0.5));
    var lines = 0.0;
    var outer_streaks = 0.0;
    for(var k=0u;k<4u;k+=1u) {
        let f=f32(k);
        let lane=angle*(89.0+f*47.0)+0.35*f;
        let seed=fract(sin(modf(floor(lane)/(89.0+f*47.0)).fract*6.2831853+f)*4357.37);
        let z=fract(u*(0.67+f*0.17)+seed*9.0);
        let width=abs(fract(lane)-0.5)*min(1.0,4.0*radius);
        let streak=exp(-1600.0*width*width)*smoothstep(0.60,1.0,seed)*smoothstep(0.48,0.95,z)*(1.0-smoothstep(0.95,1.0,z));
        if k < 3u {
            lines+=streak;
        } else {
            outer_streaks+=streak;
        }
    }
    let iris=exp(-8.5*bend);
    let ring=exp(-58.0*abs(bend-0.14-veil*0.075));
    let outer_ring=exp(-28.0*abs(bend-0.31-eddy*0.08));
    let glow=vec3f(0.018,0.085,0.195)*(mist+0.25)*(0.36+1.85*veil)
        +vec3f(0.09,0.04,0.22)*(eddy*outer_ring*0.85);
    return glow+vec3f(0.16,0.63,0.96)*(0.45*ring+1.65*iris+0.24*outer_ring)
        +vec3f(0.75,0.92,1.0)*(5.2*iris*iris+lines*2.8*smoothstep(0.10,0.4,radius))
        +vec3f(1.0,0.82,0.58)*(outer_streaks*1.9*smoothstep(0.22,0.62,radius));
}

@fragment
fn fragment(in: VertexOutput) -> FragmentOutput {
    var out: FragmentOutput;
    out.color = vec4f(0.0);
    let offset = vec3f(0.0,w.shell.x+w.shell.y,0.0);
    let local = offset + view.world_position;
    let eye = body_fixed(local);
    let radius = length(local);
    // Reconstruct a common ray for the entire viewport independent of
    // the proxy triangles, using the same coordinates as depth clipping.
    let uv = (in.position.xy - view.viewport.xy) / view.viewport.zw;
    let ndc = vec2f(uv.x*2.0-1.0,1.0-uv.y*2.0);
    let ray = normalize(position_ndc_to_world(vec3f(ndc,0.001))-view.world_position);
    var tunnel=vec4f(0.0);
    if w.jump.x>0.0 {
        tunnel = vec4f(corridor(ray),1.0)*w.jump.x;
    }
    // Dry worlds share this pass only during the jump. A 480 m proxy
    // keeps cockpit, crew and chase ship in front even without a prepass.
    if w.horizon.w<=0.0 || w.jump.x>=1.0 {
        out.color=tunnel;
        return out;
    }
    let dir = body_fixed(ray);
    let sun = body_fixed(w.sun.xyz);
    // An oblique view from a few hundred kilometres away can reach the
    // horizon well beyond the low-altitude march distance.
    var limit = max(520000.0, w.shell.y * 15.0);
    var shade = 0.0;
    @if(DEPTH_PREPASS) {
        let depth = textureLoad(depth_prepass_texture, vec2i(in.position.xy), 0);
        if depth > 0.0 {
            let point = position_ndc_to_world(vec3f(ndc,depth));
            // Distant bodies are compressed uniformly at 20 Mm. Convert
            // depth back to physical metres but never move foreground ships.
            let scale = max(1.0,(w.shell.x+w.shell.y)/20000000.0);
            let hit_distance = distance(point,view.world_position);
            limit = min(limit,hit_distance * select(1.0,scale,hit_distance>1000000.0));
            if hit_distance > 95.0 {
                shade = ground_shadow(eye+dir*limit,sun,limit);
            }
        }
    }
    let intervals = segments(dot(local,ray),radius,limit);
    let near_span = intervals.y - intervals.x;
    let span = min(near_span + intervals.w - intervals.z, w.ambient.w*1.12);
    if span < 1.0 {
        out.color=tunnel+vec4f(0.,0.,0.,shade*w.horizon.w)*(1.0-tunnel.a);
        return out;
    }

    let thickness = w.shell.w-w.shell.z;
    // Fixed shells of exponentially increasing distance from the first
    // bank keep nearby samples in place as the terrain behind them moves.
    let samples = u32(w.direct.w);
    let factor = 1.128;
    var step_size = w.sampling.x;
    var start = 0.0;
    let cosine = clamp(dot(ray,w.sun.xyz),-1.0,1.0);
    let forward = pow(max(cosine,0.0),12.0);
    let phase = 0.74 + 0.15*cosine*cosine + 1.63*forward;
    // Illumination follows the sampled column. At orbit the far side
    // of the frame may be in shadow while the ship is in broad daylight.
    let column = normalize(eye + dir*intervals.x);
    let mu = dot(column,sun);
    let daylight = smoothstep(-0.063,0.08,mu);
    let horizon_tint = mix(vec3f(1.0,0.48,0.21),vec3f(1.0),smoothstep(0.0,0.29,mu));
    let orbital = smoothstep(24000.0,130000.0,w.shell.y);
    let exposure = mix(w.direct.rgb*w.sun.w,horizon_tint*daylight,orbital);
    let skylight = mix(w.ambient.rgb,vec3f(0.215,0.295,0.425)*(0.006+daylight),orbital);
    // Screen-fixed sub-step stratification. No frame noise when hovering.
    let xi=fract(52.982*fract(dot(in.position.xy,vec2f(0.06711056,0.00583715))))-0.5;
    var transmittance = 1.0;
    var light = vec3f(0.0);
    var empty_run = 0u;
    for (var i = 0u; i<44u; i+=1u) {
        if i>=samples || start>=span || transmittance<0.022 { break; }
        let stride_boost = select(1.0, 1.38, empty_run >= 3u);
        let width = min(step_size * stride_boost, span - start);
        let path = start + width * (0.5 + 0.052*xi);
        start += width;
        step_size *= factor;
        let d = select(intervals.x+path,intervals.z+path-near_span,path>=near_span);
        let p = eye + dir*d;
        let h = level(p);
        let blur = max(
            max(smoothstep(0.25,0.62,w.sampling.z),smoothstep(420.0,3100.0,width)),
            1.0 - smoothstep(0.04, 0.16, transmittance),
        );
        var amount = density(p,h,blur);
        if amount < 0.0001 {
            empty_run += 1u;
            continue;
        }
        empty_run = 0u;
        // Integrate wide samples across an active cloud bank rather than
        // wasting two extra 3D fetches on empty clear sky.
        if width > 400.0 {
            let dx = 0.31*width*dir;
            let lo = density(p-dx,level(p-dx),blur);
            let hi = density(p+dx,level(p+dx),blur);
            amount = mix(amount,(lo+hi)*0.5,0.64*smoothstep(400.0,1300.0,width));
        }
        // Fade undersampled grazing rays into atmospheric scattering
        // before the hard limit of the ray budget.
        amount *= 1.0-smoothstep(w.ambient.w*0.62,w.ambient.w*1.12,path);
        if amount < 0.0001 { continue; }

        // Two taps along the light ray estimate direct illumination. Retain
        // the long, softly scattered component in optical shadow.
        let ahead = p + sun*(0.063*thickness);
        let further = p + sun*(0.21*thickness);
        let shoulder = density(ahead,level(ahead),1.0);
        let bank = density(further,level(further),1.0);
        let beam = exp(-w.shape.y*thickness*(0.18*shoulder+0.24*bank));
        let edge = (1.0-amount) * (1.0-amount);
        let top = smoothstep(0.04,0.52,h);
        let fill = skylight * (0.19+0.71*top);
        let multiple = 0.26*(sqrt(beam)-beam) + 0.09*top;
        let silver = edge*beam*(0.09+1.74*forward);
        let powder = 0.51 + 0.69*(1.0-exp(-4.8*amount));
        let shadow_fill = 0.12+0.88*top;
        let scatter = fill + exposure*((beam*phase*powder + multiple)*shadow_fill + silver);
        let air = 1.0-exp(-d*w.sampling.y*w.sampling.w);
        let haze = mix(w.horizon.rgb,vec3f(0.31,0.47,0.70)*daylight,orbital);
        let lit = mix(scatter,haze,air*0.62);
        let extinction = exp(-w.shape.y*amount*min(width,0.24*thickness));
        light += lit * (transmittance*(1.0-extinction));
        transmittance *= extinction;
    }
    out.color = tunnel+vec4f(light,1.0-transmittance*(1.0-shade))*w.horizon.w*(1.0-tunnel.a);
    return out;
}
