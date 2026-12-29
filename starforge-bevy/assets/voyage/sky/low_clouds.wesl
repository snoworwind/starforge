// Low weather in planet-fixed metre coordinates. A short bounded integration
// of the visible part of a spherical shell, front-to-back in linear light.
import bevy_pbr::render::{
    mesh_view_bindings::view,
    forward_io::{VertexOutput, FragmentOutput},
    view_transformations::position_ndc_to_world,
};
@if(DEPTH_PREPASS)
import bevy_pbr::render::mesh_view_bindings::depth_prepass_texture;
import package::voyage::eclipse::disc_light;

struct Weather {
    shell: vec4f,
    shape: vec4f,
    sun: vec4f,
    direct: vec4f,
    dusk: vec4f,
    ambient: vec4f,
    horizon: vec4f,
    rotation: vec4f,
    wind: vec4f,
    circulation: vec4f,
    jump: vec4f,
    to_hull: vec4f,
    sampling: vec4f,
    occultor: vec4f,
    solar_disc: vec4f,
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
fn chord(b: f32, origin_height: f32, altitude: f32) -> vec2f {
    let r = w.shell.x + altitude;
    let gap = (altitude-origin_height)*(r+w.shell.x+origin_height);
    let d = b*b + gap;
    if d < 0.0 { return vec2f(1e9, -1e9); }
    let root = sqrt(d);
    // Recover the near root from the product. Direct subtraction
    // loses metres when looking down through a nearby cloud boundary.
    let large = abs(b)+root;
    if large == 0.0 { return vec2f(0.0); }
    let small = gap/large;
    return select(vec2f(-large,small),vec2f(-small,large),b<0.0);
}

// Stop at the first opaque surface. A grazing ray can emerge from the clear
// band and intercept a second bank on the far side of the limb.
fn segments(b: f32, origin_height: f32, limit: f32) -> vec4f {
    let outer = chord(b, origin_height, w.shell.w);
    let start = max(0.0, outer.x);
    var end = min(limit, outer.y);
    if b < 0.0 {
        let ground = chord(b, origin_height, 0.0);
        end = min(end, max(0.0,ground.x));
    }
    if start >= end { return vec4f(0.0); }
    let hole = chord(b, origin_height, w.shell.z);
    if hole.x >= hole.y || hole.y <= start || hole.x >= end {
        return vec4f(start,end,0.0,0.0);
    }
    if hole.y >= end {
        return vec4f(start,max(start,hole.x),0.0,0.0);
    }
    return vec4f(start,max(start,hole.x),hole.y,end);
}

// Moisture controls where columns grow, never the final opacity. Anchor
// fronts at every altitude, including while the eye crosses the cloud base.
fn humidity(uv: vec2f, lod: f32) -> vec2f {
    let synoptic = textureSampleLevel(banks,weather_sampler,uv*0.193+w.circulation.xy+0.52,max(0.0,lod-2.37)).rg;
    if lod>=5.8 { return synoptic; }
    let warped = uv + 0.061*(synoptic.yx-0.5);
    let field = textureSampleLevel(banks,weather_sampler,warped+w.wind.xy,lod).rg;
    return mix(field,synoptic,0.36+0.64*smoothstep(2.0,5.8,lod));
}

// Blend overlapping projections of the weather map in Cartesian coordinates.
// No meridian seam, polar singularity or dependence on the camera's heading.
fn moisture(p: vec3f, lod: f32) -> f32 {
    // Project the weather field onto the reference surface. The coarse
    // moisture column stays vertical even over steep terrain.
    let n = normalize(p);
    let globe = n * (w.shell.x / w.shape.z);
    let drift = vec3f(w.circulation.z,0.0,-w.circulation.z);
    let basin = textureSampleLevel(billows,turbulence,globe.zxy/24.6+drift,0.0).r-0.5;
    var q = globe + vec3f(1.28,0.31,-1.07)*basin;
    var moisture_bias = 0.36*basin;
    if w.circulation.w>0.0 {
        // Large-scale humidity is advected much more slowly than local
        // cumulus. Bend fronts along lines of latitude without unwrapping
        // longitude at the date line or selecting a special polar map.
        let jet = vec3f(n.z,0.0,-n.x);
        let wave = n + jet*(0.28*basin);
        let field = wave*vec3f(0.97,1.57,0.97)+vec3f(-0.18,0.36,0.26)*basin;
        // Tilt the turbulent lattice independently of the zonal shear.
        // These orthogonal axes avoid alignments with parallels.
        let tilted = mat3x3f(vec3f(2.,1.,-2.), vec3f(-2.,2.,-1.), vec3f(1.,2.,2.))*field/3.0;
        let front = textureSampleLevel(billows,turbulence,tilted+drift,0.0).r-0.5;
        let latitude = abs(n.y+0.12*basin);
        let tropics = 1.0-smoothstep(0.03,0.19,latitude);
        let desert = 1.0-smoothstep(0.015,0.19,abs(latitude-0.43));
        let storm_track = 1.0-smoothstep(0.03,0.27,abs(latitude-0.76));
        let ridge = 1.0-smoothstep(0.01,0.21,abs(front-0.09));
        moisture_bias = 0.31*basin + 0.31*front + 0.15*ridge - 0.068
            + 0.041*tropics - 0.052*desert + 0.021*storm_track;
        q += vec3f(3.3,-2.8,0.96)*front + jet*(4.5*basin);
    }
    // Soft, normalized tri-planar weights. Nobody switches between
    // cylindrical and polar domains as the camera crosses a latitude.
    let axis=abs(n);
    let weight=smoothstep(vec3f(0.21),vec3f(0.92),axis);
    var field=vec2f(0.0);
    if weight.x>0.0 {field+=weight.x*humidity(q.zy,lod);}
    if weight.y>0.0 {field+=weight.y*humidity(q.xz,lod);}
    if weight.z>0.0 {field+=weight.z*humidity(q.xy,lod);}
    field/=max(0.001,weight.x+weight.y+weight.z);
    let high = 1.0-0.63*smoothstep(2.8,7.8,lod)*w.circulation.w;
    return 0.48-w.shape.x+high*(field.x-0.48+0.052*(field.y-0.5))+moisture_bias;
}

// Reuse the underlying moisture column over a short distance. Turbulent
// erosion and vertical profile are still sampled separately at each point.
fn density(p: vec3f, height: f32, wet: f32, blur: f32, resolved: f32) -> f32 {
    if height <= 0.0 || height >= 1.0 { return 0.0; }
    // Keep the bottom coherent. Humid columns grow into taller towers.
    let build = wet - height*height * 0.66 + 0.009;
    // Only soften the fine erosion octave on distant, poorly resolved
    // edges. Keep the medium billows and the density transfer unchanged.
    let fine_blur = max(blur,smoothstep(0.51,0.96,w.sampling.w)*smoothstep(0.02,0.24,blur));
    // Restore some of the coverage lost to filtering. The omitted
    // variance is proportional to the difference of squared amplitudes.
    let soft = 0.067*(1.0-resolved) + 0.045*(fine_blur-blur)*(2.0-fine_blur-blur);
    let lower = 0.017 - blur*0.019 - soft;

    // Each centred R8Unorm sample adds at most half its amplitude.
    // Skip remaining reads only when even that sum falls below the
    // smoothstep threshold, leaving a small margin for rounding.
    let cutoff = lower - 0.000005;
    let mass_bound = 0.23*resolved;
    let rough_bound = 0.12*(1.0-fine_blur);
    if build + 0.15 + mass_bound + rough_bound < cutoff { return 0.0; }

    let flow = vec3f(w.wind.zw,0.0);
    let swell = textureSampleLevel(billows,turbulence,p.zxy/(w.shape.w*7.3)+vec3f(w.wind.xy,0.0),0.0).r;
    let swell_shape = 0.30*(swell-0.5);
    if build + swell_shape + mass_bound + rough_bound < cutoff { return 0.0; }

    // Shear the tops relative to the base. Coherent medium billows survive
    // the orbital view, with finer erosion confined to the outer shoulders.
    let uvw = p / w.shape.w + flow + vec3f(0.16,-0.11,0.13)*(swell-0.5)
              + vec3f(0.075,0.0,-0.043)*height;
    var mass = 0.5;
    if resolved>0.0 {
        mass = textureSampleLevel(billows,turbulence,uvw,0.0).r;
    }
    let mass_shape = 0.46*resolved*(mass-0.5);
    if build + swell_shape + mass_shape + rough_bound < cutoff { return 0.0; }

    var rough = 0.0;
    if fine_blur < 1.0 && build < 0.55 {
        let fine = textureSampleLevel(billows,turbulence,uvw.yzx*5.0,0.0).r;
        rough = (fine-0.5) * (1.0-fine_blur) * 0.24 * (1.0-smoothstep(0.23,0.55,build));
    }
    let shape = build + mass_shape + rough + swell_shape;
    let floor_fade = smoothstep(0.003,0.088,height);
    let ceiling = 1.0 - smoothstep(0.68,1.0,height);
    return smoothstep(lower,0.142 + blur*0.060+soft,shape) * floor_fade * ceiling;
}

fn level(p: vec3f) -> f32 {
    return (length(p)-(w.shell.x+w.shell.z))/(w.shell.w-w.shell.z);
}

// Attenuate only the distant, opaque terrain under illuminated cloud banks.
fn ground_shadow(hit: vec3f, sun: vec3f, depth: f32, lod: f32) -> f32 {
    let radius = length(hit);
    let b = dot(hit,sun);
    if radius >= w.shell.x+w.shell.w || depth < 95.0 || b <= radius * 0.02 { return 0.0; }
    // On high ridges the receiver itself can sit above the cloud base.
    let entry = max(0.0,chord(b,radius-w.shell.x,w.shell.z).y);
    let exit = chord(b,radius-w.shell.x,w.shell.w).y;
    let middle = hit + sun*mix(entry,exit,0.285);
    let resolved = 1.0-smoothstep(0.8,4.0,lod);
    let core = density(middle,level(middle),moisture(middle,lod),1.0,resolved);
    if core < 0.002 { return 0.0; }
    let p = hit + sun*mix(entry,exit,0.18);
    let q = hit + sun*mix(entry,exit,0.39);
    let low = density(p,level(p),moisture(p,lod),1.0,resolved);
    let high = density(q,level(q),moisture(q,lod),1.0,resolved);
    let shadow = 1.0 - exp(-0.18*(low+high+2.0*core)*w.shape.y*(exit-entry));
    let transmission=exp(-depth*w.sampling.y*0.000010);
    return 0.46 * shadow * transmission * smoothstep(0.002,0.105,core)
        * smoothstep(95.0,550.0,depth) * smoothstep(0.02,0.31,b/radius);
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
    // Preserve sub-metre height, including the horizon curvature across
    // a lateral camera offset, without subtracting planetary radii.
    let altitude = w.shell.y + view.world_position.y
        + dot(local.xz,local.xz)/max(1.0,radius+local.y);
    // Reconstruct a common ray for the entire viewport independent of
    // the proxy triangles, using the same coordinates as depth clipping.
    let uv = (in.position.xy - view.viewport.xy) / view.viewport.zw;
    let ndc = vec2f(uv.x*2.0-1.0,1.0-uv.y*2.0);
    let ray = normalize(position_ndc_to_world(vec3f(ndc,0.001))-view.world_position);
    let pixel_angle = max(length(dpdx(ray)),length(dpdy(ray)));
    var tunnel=vec4f(0.0);
    if w.jump.x>0.0 {
        tunnel = vec4f(corridor(ray),1.0)*w.jump.x;
    }
    // Dry worlds share this pass only during the jump. A camera-relative proxy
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
    let b = dot(local,ray);
    // Globes don't write to the prepass. Their analytic surface still
    // receives cloud shadows as the streamed terrain fades in below us.
    var ground = select(1e9,chord(b,altitude,0.0).x,b < 0.0);
    @if(DEPTH_PREPASS) {
        let depth = textureLoad(depth_prepass_texture, vec2i(in.position.xy), 0);
        if depth > 0.0 {
            let point = position_ndc_to_world(vec3f(ndc,depth));
            // Distant bodies are compressed uniformly at 20 Mm. Convert
            // depth back to physical metres but never move foreground ships.
            let scale = max(1.0,(w.shell.x+w.shell.y)/20000000.0);
            let hit_distance = distance(point,view.world_position);
            limit = min(limit,hit_distance * select(1.0,scale,hit_distance>1000000.0));
            ground = limit;
        }
    }
    var shade = 0.0;
    let ground_pixel = ground*pixel_angle;
    if ground>95.0 && ground<limit+1.0 && ground_pixel<3900.0 {
        let lod = log2(max(1.0,ground_pixel*w.sampling.z));
        let hit = eye+dir*ground;
        shade = ground_shadow(hit,sun,ground,lod)
            * (1.0-smoothstep(850.0,3900.0,ground_pixel))
            * disc_light(hit*w.sun.w,w.occultor,w.solar_disc);
    }
    let intervals = segments(b,altitude,limit);
    let thickness = w.shell.w-w.shell.z;
    // Anchor the sample grid to the eye near the deck. A ray skimming
    // the base can see two disjoint banks. Removing the gap from its
    // length would rephase the entire far bank as the nearer one appears.

    let vertical = max(0.0,max(w.shell.z-altitude,altitude-w.shell.w));
    let outer = smoothstep(0.0,0.28*thickness,altitude-w.shell.w);
    let anchor = mix(vertical,intervals.x,outer);
    let span = min(max(intervals.y,intervals.w)-anchor,w.ambient.w*1.12);
    if span<1.0 || (intervals.x>=intervals.y && intervals.z>=intervals.w) {
        out.color=tunnel+vec4f(0.,0.,0.,shade*w.horizon.w)*(1.0-tunnel.a);
        return out;
    }

    // Fixed shells of exponentially increasing distance keep nearby
    // samples in place as the terrain behind them moves.
    let samples = u32(w.direct.w);
    let factor = 1.128;
    var step_size = w.sampling.x;
    var start = 0.0;
    let cosine = clamp(dot(ray,w.sun.xyz),-1.0,1.0);
    let forward = pow(max(cosine,0.0),12.0);
    let phase = 0.74 + 0.15*cosine*cosine + 1.63*forward;
    // Use the actual projected pixel footprint, including zoom and
    // oblique viewing distance. Never sample 210 m weather at 20 km/pixel.
    let middle = anchor + min(span*0.38,0.2*w.ambient.w);
    let pixel = max(1.0,middle*pixel_angle);
    let lod = log2(max(1.0,pixel*w.sampling.z));
    let resolved = 1.0-smoothstep(0.8,4.0,lod);
    let erosion = smoothstep(0.0,2.2,lod);

    // Light follows the planet-fixed column throughout the flight. A
    // five-kilometre cloud can see the Sun after it sets at sea level.
    let column = normalize(eye + dir*middle);
    let mu = dot(column,sun);
    let lift = sqrt(2.0*(w.shell.z+0.32*thickness)/w.shell.x);
    let cloud_point = column*(1.0+(w.shell.z+0.32*thickness)*w.sun.w);
    let daylight = smoothstep(-0.049,0.063,mu+0.76*lift)
        * disc_light(cloud_point,w.occultor,w.solar_disc);
    let direct = mix(w.dusk.rgb,w.direct.rgb,smoothstep(-0.013,0.29,mu));
    let exposure = direct * (daylight*(0.34+0.66*smoothstep(-0.02,0.27,mu)));
    let skylight = w.ambient.rgb*(0.013+0.987*daylight);
    let upper = smoothstep(0.5,3.8,(w.shell.y-w.shell.w)*w.dusk.w);
    let twilight = exp(-abs(mu+0.01)*11.0)*smoothstep(0.76,1.0,cosine);
    let tint = mix(w.ambient.rgb*vec3f(0.80,1.26,1.72),w.dusk.rgb,twilight);
    let haze = mix(w.horizon.rgb,tint*(0.005+daylight*(0.39+0.58*max(mu,0.0))),upper);
    let air = w.sampling.y * (1.9 / w.ambient.w);
    // When an entire cloud column is subpixel, integrate the projected
    // fractional coverage instead of marching through unresolved billows.
    let distant = outer*smoothstep(0.19,0.85,pixel/w.shape.w);
    var far_light = vec4f(0.0);
    var column_wet = 0.0;
    // The projected width of the sunward offset can fall below one pixel.
    // Reuse that column smoothly, keeping separate densities at both heights.
    // Under sustained load reuse the large-scale humidity at the view
    // sample for the light ray. Both shadow densities still use their own
    // height and turbulence. Skip the extra projection only after blending.
    let share_light = max(smoothstep(0.11,0.25,pixel/thickness),
                          smoothstep(0.04,0.48,w.sampling.w));
    let projected = dot(dir,column);
    let lateral = sqrt(max(0.0,1.0-projected*projected))/pixel;
    let reuse = smoothstep(0.0,0.18,distant);
    if distant>0.0 {
        let wet = moisture(eye+dir*middle,lod);
        column_wet = wet;
        let coverage = smoothstep(-0.115,0.179,wet);
        let optical = w.shape.y*min(0.33*span,1.4*thickness);
        let opacity = coverage*(1.0-exp(-optical));
        let lit = skylight*0.68 + exposure*phase*(0.36+0.46*coverage);
        let colour = mix(lit,haze,1.0-exp(-middle*air));
        far_light = vec4f(colour*opacity,opacity);
        if distant>=1.0 {
            out.color = tunnel+far_light*w.horizon.w*(1.0-tunnel.a);
            return out;
        }
    }

    // Screen-fixed sub-step stratification. No frame noise when hovering.
    let xi=fract(52.982*fract(dot(in.position.xy,vec2f(0.06711056,0.00583715))))-0.5;
    var transmittance = 1.0;
    var light = vec3f(0.0);
    for (var i = 0u; i<44u; i+=1u) {
        if i>=samples || start>=span || transmittance<0.022 { break; }
        // Density must not perturb later sample locations. Changing a
        // single empty cell otherwise causes distant banks to shimmer.
        let width = min(step_size, span - start);
        let path = start + width * (0.5 + 0.052*xi);
        start += width;
        step_size *= factor;
        let d = anchor+path;
        if d<intervals.x || (d>intervals.y && d<intervals.z) { continue; }
        let p = eye + dir*d;
        let h = level(p);
        if h<=0.0 || h>=1.0 { continue; }
        let blur = max(
            max(erosion,smoothstep(420.0,3100.0,width)),
            1.0 - smoothstep(0.04, 0.16, transmittance),
        );
        // A single filtered sample suffices for unresolved lateral motion
        // within a pixel. Preserve long oblique paths through distinct banks.
        var wet = column_wet;
        let travel = abs(d-middle)*lateral;
        let share_view = reuse*(1.0-smoothstep(0.42,1.1,travel));
        if share_view<1.0 {
            wet = mix(moisture(p,lod),column_wet,share_view);
        }
        var amount = density(p,h,wet,blur,resolved);
        if amount < 0.0001 { continue; }
        // Integrate wide samples across an active cloud bank rather than
        // wasting two extra 3D fetches on empty clear sky.
        if width > 400.0 {
            let dx = 0.31*width*dir;
            let lo = density(p-dx,level(p-dx),wet,blur,resolved);
            let hi = density(p+dx,level(p+dx),wet,blur,resolved);
            let blend = smoothstep(0.0001,0.065,amount)*smoothstep(400.0,1300.0,width);
            amount = mix(amount,(lo+hi)*0.5,0.64*blend);
        }
        // Fade undersampled grazing rays into atmospheric scattering
        // before the hard limit of the ray budget.
        amount *= 1.0-smoothstep(w.ambient.w*0.62,w.ambient.w*1.12,path);
        if amount < 0.0001 { continue; }

        // Two taps along the light ray estimate direct illumination. Retain
        // the long, softly scattered component in optical shadow.
        let ahead = p + sun*(0.063*thickness);
        let further = p + sun*(0.21*thickness);
        var beam = 0.0;
        if daylight>0.0001 {
            var far_wet = wet;
            if share_light<1.0 {
                far_wet = mix(moisture(further,lod),wet,share_light);
            }
            let shoulder = density(ahead,level(ahead),mix(wet,far_wet,0.3),1.0,resolved);
            let bank = density(further,level(further),far_wet,1.0,resolved);
            beam = exp(-w.shape.y*thickness*(0.18*shoulder+0.24*bank));
        }
        let edge = (1.0-amount) * (1.0-amount);
        let top = smoothstep(0.04,0.52,h);
        let fill = skylight * (0.19+0.71*top);
        let multiple = 0.26*(sqrt(beam)-beam) + 0.09*top;
        let silver = edge*beam*(0.09+1.74*forward);
        let powder = 0.51 + 0.69*(1.0-exp(-4.8*amount));
        let shadow_fill = 0.12+0.88*top;
        let scatter = fill + exposure*((beam*phase*powder + multiple)*shadow_fill + silver);
        let lit = mix(scatter,haze,1.0-exp(-d*air));
        let extinction = exp(-w.shape.y*amount*min(width,0.24*thickness));
        light += lit * (transmittance*(1.0-extinction));
        transmittance *= extinction;
    }
    let near_light = vec4f(light,1.0-transmittance*(1.0-shade));
    out.color = tunnel+mix(near_light,far_light,distant)*w.horizon.w*(1.0-tunnel.a);
    return out;
}
