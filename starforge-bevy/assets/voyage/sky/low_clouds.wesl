// Low weather in planet-fixed metre coordinates. A short bounded integration
// of the visible part of a spherical shell, front-to-back in linear light.
import bevy_pbr::render::{
    mesh_view_bindings::view,
    forward_io::{VertexOutput, FragmentOutput},
    view_transformations::position_ndc_to_world,
};
@if(DEPTH_PREPASS)
import bevy_pbr::render::mesh_view_bindings::depth_prepass_texture;
import package::voyage::sky::fronts::{
    circulation, project_front, weather_gain, solar_footprint,
    deck_blur, deck_cover, deck_scatter, deck_lobe,
};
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
    optics: vec4f,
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
fn ray_chord(b: f32, origin_height: f32, altitude: f32, impact: f32) -> vec2f {
    let r = w.shell.x + altitude;
    let gap = (altitude-origin_height)*(r+w.shell.x+origin_height);
    // Looking back from orbit, b² and -gap are nearly equal at the
    // limb. The perpendicular distance retains the transverse bits.
    let d = select(b*b+gap,(r-impact)*(r+impact),impact>=0.0);
    if d < 0.0 { return vec2f(1e9, -1e9); }
    let root = sqrt(d);
    // Recover the near root from the product. Direct subtraction
    // loses metres when looking down through a nearby cloud boundary.
    let large = abs(b)+root;
    if large == 0.0 { return vec2f(0.0); }
    let small = gap/large;
    return select(vec2f(-large,small),vec2f(-small,large),b<0.0);
}

fn chord(b: f32, origin_height: f32, altitude: f32) -> vec2f {
    return ray_chord(b,origin_height,altitude,-1.0);
}

// Stop at the first opaque surface. A grazing ray can emerge from the clear
// band and intercept a second bank on the far side of the limb.
fn segments(b: f32, origin_height: f32, limit: f32, outer: vec2f, impact: f32) -> vec4f {
    let start = max(0.0, outer.x);
    var end = min(limit, outer.y);
    if b < 0.0 {
        let ground = ray_chord(b,origin_height,0.0,impact);
        end = min(end, max(0.0,ground.x));
    }
    if start >= end { return vec4f(0.0); }
    let hole = ray_chord(b,origin_height,w.shell.z,impact);
    if hole.x >= hole.y || hole.y <= start || hole.x >= end {
        return vec4f(start,end,0.0,0.0);
    }
    if hole.y >= end {
        return vec4f(start,max(start,hole.x),0.0,0.0);
    }
    return vec4f(start,max(start,hole.x),hole.y,end);
}

// Match the wrapped 1024² bank atlas at its texel centres. Gather
// returns lower left, lower right, upper right, then upper left.
fn bank_pair(uv: vec2f) -> vec2f {
    let texel = uv*1024.0-0.5;
    let corner = (floor(texel)+1.0)/1024.0;
    let f = fract(texel);
    let r = textureGather(0,banks,weather_sampler,corner);
    let g = textureGather(1,banks,weather_sampler,corner);
    let a = mix(r.wx,r.zy,f.x);
    let b = mix(g.wx,g.zy,f.x);
    return mix(vec2f(a.x,b.x),vec2f(a.y,b.y),f.y);
}

// Most local samples cover less than a single texel. Quantising a
// bilinear synoptic sample to 8 bits moves the warped lookup by
// 51 metres per quantisation step. Interpolate at full precision
// and taper into the mip chain.
fn local_pair(uv: vec2f, lod: f32) -> vec2f {
    if lod >= 1.0 {
        return textureSampleLevel(banks,weather_sampler,uv,lod).rg;
    }
    let base = bank_pair(uv);
    if lod <= 0.0 { return base; }
    // Ease both endpoints. A one-ulp change in the synoptic UV warp can
    // otherwise flip the downstream field between adjacent 8-bit taps.
    let coarse = textureSampleLevel(banks,weather_sampler,uv,1.0).rg;
    return mix(base,coarse,smoothstep(0.0,1.0,lod));
}

// Keep the original hardware filtering path for the other atmospheres.
// Moving these lookups behind local_pair can alter rounding of the warp.
fn base_humidity(uv: vec2f, lod: f32) -> vec2f {
    let synoptic = textureSampleLevel(banks,weather_sampler,uv*0.193+w.circulation.xy+0.52,max(0.0,lod-2.37)).rg;
    if lod>=5.8 { return synoptic; }
    let warped = uv + 0.061*(synoptic.yx-0.5);
    let field = textureSampleLevel(banks,weather_sampler,warped+w.wind.xy,lod).rg;
    return mix(field,synoptic,0.36+0.64*smoothstep(2.0,5.8,lod));
}

// Moisture controls where columns grow, never the final opacity. Anchor
// fronts at every altitude, including while the eye crosses the cloud base.
fn humidity(uv: vec2f, lod: f32) -> vec2f {
    if w.circulation.w<=0.0 { return base_humidity(uv,lod); }
    let synoptic = local_pair(uv*0.193+w.circulation.xy+0.52,lod-2.37);
    if lod>=5.8 { return synoptic; }
    let warped = uv + 0.061*(synoptic.yx-0.5);
    let field = local_pair(warped+w.wind.xy,lod);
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
        let flow = circulation(n,basin);
        let front = textureSampleLevel(billows,turbulence,flow.sample_at+drift,0.0).r-0.5;
        let column = project_front(globe,flow,basin,front);
        q = column.xyz;
        moisture_bias = column.w;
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
    let high = select(1.0,weather_gain(lod),w.circulation.w>0.0);
    return 0.48-w.shape.x+high*(field.x-0.48+0.052*(field.y-0.5))+moisture_bias;
}

fn swells(p: vec3f) -> vec2f {
    // Bend successive copies of the 104 km cell in different directions
    // so straight rows cannot follow a globe axis. The displacement
    // gradient is bounded by 0.22*(2.19+1.4) < 1, avoiding folds.
    // Add periodic wind only after this fixed spatial deformation.
    var q = p.zxy/(w.shape.w*7.3);
    if w.circulation.w>0.0 {
        q += 0.22*sin(2.19*q.yzx+1.4*q.zxy);
    }
    let uvw = q+vec3f(w.wind.xy,0.0);
    return textureSampleLevel(billows,turbulence,uvw,0.0).rg;
}

// Each short segment shares the broad weather column and its 100 km
// swell. Resolve billows, erosion and height independently at each point.
fn density(p: vec3f, height: f32, wet: f32, swell: vec2f, blur: f32, resolved: f32) -> f32 {
    if height <= 0.0 || height >= 1.0 { return 0.0; }
    // Keep the bottom coherent. Humid columns grow into taller towers.
    // Broader banks below, distinct convective heads above. The
    // large-scale swell sets a coherent top instead of pixel-sized tufts.
    let lift = w.circulation.w*(0.32*(swell.g-0.5)+0.19*smoothstep(0.015,0.19,wet));
    let build = wet-height*height*(0.66-lift)+0.009;
    // Only soften the fine erosion octave on distant, poorly resolved
    // edges. Keep the medium billows and the density transfer unchanged.
    let fine_blur = max(blur,smoothstep(0.51,0.96,w.sampling.w)*smoothstep(0.02,0.24,blur));
    // Restore some of the coverage lost to filtering. The omitted
    // variance is proportional to the difference of squared amplitudes.
    let soft = 0.067*(1.0-resolved) + 0.045*(fine_blur-blur)*(2.0-fine_blur-blur);
    let lower = 0.017 - blur*0.019 - soft;

    // Bound positive contributions before issuing texture reads. R is
    // the smooth turbulent field, G the cellular core of a cloud lobe.
    let earth = w.circulation.w;
    let head = earth*smoothstep(0.09,0.43,height);
    let cutoff = lower - 0.000005;
    let mass_bound = (0.23+0.16*earth)*resolved;
    let rough_bound = (0.12+0.035*earth)*(1.0-fine_blur);
    if build + 0.15 + 0.048*head + mass_bound + rough_bound < cutoff { return 0.0; }

    let flow = vec3f(w.wind.zw,0.0);
    // Humid columns condense earlier and retain their crowns. Dry banks
    // stop growing as their edges mix with the surrounding air.
    let convection = smoothstep(-0.075,0.205,wet+0.28*(swell.r-0.5));
    let swell_shape = 0.30*(swell.r-0.5) + mix(-0.081,0.048,convection)*head;
    if build + swell_shape + mass_bound + rough_bound < cutoff { return 0.0; }
    let base = mix(0.003,0.095,earth*(1.0-convection)) + earth*0.045*(0.5-swell.g);
    let floor_fade = smoothstep(max(0.0,base),base+0.085,height);
    if floor_fade<=0.0 { return 0.0; }

    // The upper lobes lean with zonal wind. Cartesian coordinates keep
    // the tangent continuous across both poles and the date line.
    // Let the larger cell that lifts the cloud base also displace
    // the billows, breaking up repeats of the smaller 14.3 km tile.
    let jet = vec3f(p.z,0.0,-p.x)*w.sun.w;
    let uvw = p / w.shape.w + flow + vec3f(0.16,-0.11,0.13)*(swell.r-0.5)
              + vec3f(0.075,0.0,-0.043)*height + jet*(0.15*head*height)
              + earth*vec3f(-0.59,0.53,0.47)*(swell.g-0.5);
    var mass_shape = 0.0;
    if resolved>0.0 {
        let mass = textureSampleLevel(billows,turbulence,uvw,0.0).rg - 0.5;
        // Group the small billows into contiguous rising cells. A second,
        // slower field deforms the sides of towers as the wind shears them.
        var tower = 0.0;
        if earth>0.0 {
            let core_uv = uvw.zxy*0.47+0.16*mass.rgg+vec3f(0.0,0.0,0.21)*height;
            let core = textureSampleLevel(billows,turbulence,core_uv,0.0).rg-0.5;
            let wall = 0.64*core.r+0.36*core.g;
            tower = 0.28*wall-0.045*(1.0-convection);
        }
        mass_shape = resolved*((0.46-0.16*earth)*mass.r+earth*(0.20*mass.g+tower));
    }
    if build + swell_shape + mass_shape + rough_bound < cutoff { return 0.0; }

    var rough = 0.0;
    if fine_blur < 1.0 && build < 0.55 {
        let fine = textureSampleLevel(billows,turbulence,uvw.yzx*5.0,0.0).rg - 0.5;
        let scallops = (0.24-0.09*earth)*fine.r + 0.16*earth*fine.g;
        rough = scallops * (1.0-fine_blur) * (1.0-smoothstep(0.23,0.55,build));
    }
    let shape = build + mass_shape + rough + swell_shape;
    let ceiling = 1.0 - smoothstep(0.74,1.0,height);
    return smoothstep(lower,0.142 + blur*0.060+soft,shape) * floor_fade * ceiling;
}

fn level(p: vec3f) -> f32 {
    return (length(p)-(w.shell.x+w.shell.z))*w.optics.y;
}

// At orbital resolution the same projected cover is used in globe.wesl.
// Keep both evaluations out of the high-frequency noise band. In
// particular do not scroll a sharp 210 m shadow across a 20 km pixel.
fn orbital_shadow(n: vec3f, sun: vec3f, toward_eye: vec3f, width: f32) -> f32 {
    let path = solar_footprint(n,sun,toward_eye,width);
    if path.contrast <= 0.0 { return 0.0; }
    if path.blur >= 1.0 { return 0.344*path.contrast; }
    let lower = deck_cover(moisture(path.lower,path.lod),path.blur);
    var cover = lower;
    if path.upper_weight>0.0 {
        let upper = deck_cover(moisture(path.upper,path.lod),path.blur);
        cover = mix(lower,upper,path.upper_weight);
    }
    return cover*path.contrast;
}

// Integrate sunlight from the actual elevation of the receiver. The
// shallow banks near the base need closer sampling than the crown.
// Three pairs of Gauss nodes cover [0,.17], [.17,.39], [.39,.68];
// the last interval uses one point biased away from the fading top.
fn solar_depth(hit: vec3f, sun: vec3f, entry: f32, exit: f32, pixel: f32) -> f32 {
    let span = exit-entry;
    let tau = w.shape.y*span;
    let merged = smoothstep(0.10,0.78,w.sampling.w);
    // Humidity is a vertical column. Interpolate it from the paired
    // centre only if projected horizontal separation is small. Vertical
    // turbulence still varies independently within the pair.
    let along = length(cross(hit*w.sun.w,sun))*span;
    var wet = 0.0;
    var optical = 0.0;
    for (var i=0u; i<7u; i+=1u) {
        // Collapse each pair continuously to its midpoint under load.
        // At full pressure take just one reading per stratum.
        if merged>=1.0 && (i&1u)==1u { continue; }
        let interval = array<vec2f,4>(
            vec2f(0.085,0.17),vec2f(0.28,0.22),vec2f(0.535,0.29),vec2f(0.804,0.32)
        )[i/2u];
        let node = select(-0.288675,0.288675,(i&1u)==1u);
        let offset = select(node*(1.0-merged)*interval.y,0.0,i==6u);
        let weight = select(0.5,1.0,merged>=1.0 || i==6u);
        let d = entry+span*(interval.x+offset);
        let p = hit+sun*d;
        // The solar disc has a projected RMS width equivalent to a
        // box sqrt(3) times its angular radius. Combine the variances
        // of that penumbra and of the receiver's pixel footprint.
        let disc = 0.00805*d;
        let width = sqrt(pixel*pixel+disc*disc);
        let lod = log2(max(1.0,width*w.sampling.z));
        let detail = 1.0-smoothstep(0.8,4.0,lod);
        let threshold = max(1.0,width/1320.0);
        let pair = smoothstep(2200.0,4700.0,along*interval.y*0.57735/threshold);
        let evaluate = (i&1u)==0u || pair>0.0;
        if evaluate {
            let centre = entry+span*interval.x;
            let pos = hit+sun*mix(centre,d,pair);
            wet = moisture(pos,lod);
        }
        let amount = density(p,level(p),wet,swells(p),1.0,detail);
        optical += amount*(weight*interval.y*tau);
        if optical>=6.0 { return 6.0; }
    }
    return optical;
}

fn earth_shadow(hit: vec3f, sun: vec3f, toward_eye: vec3f, depth: f32,
                pixel: f32, local_shade: f32) -> f32 {
    let radius = length(hit);
    let b = dot(hit,sun);
    let mu = b/radius;
    if radius>=w.shell.x+w.shell.w || mu<=0.01 { return 0.0; }
    let n = hit/radius;
    let view_mu = max(0.0,dot(n,toward_eye));
    // A grazing footprint stretches along the line of sight. Filter
    // by area, with bounded anisotropy at the silhouette.
    let width = pixel*inverseSqrt(max(0.08,view_mu));
    let distant = smoothstep(1200.0,5800.0,width);
    var shadow = 0.0;
    if distant<1.0 {
        let h = radius-w.shell.x;
        let entry = max(0.0,chord(b,h,w.shell.z).y);
        let exit = chord(b,h,w.shell.w).y;
        let optical = solar_depth(hit,sun,entry,exit,width);
        shadow = 0.43*(1.0-exp(-optical))*smoothstep(0.01,0.225,mu);
    }
    if distant>0.0 {
        let far = orbital_shadow(n,sun,toward_eye,width*w.sun.w);
        shadow = mix(shadow,far,distant);
    }
    let residual = max(0.0,shadow-local_shade)/(1.0-local_shade);
    let transmission = exp(-depth*w.sampling.y*0.000010);
    return residual*transmission*smoothstep(95.0,550.0,depth);
}

// Attenuate only the distant, opaque terrain under illuminated cloud banks.
fn ground_shadow(hit: vec3f, sun: vec3f, depth: f32, lod: f32, local_shade: f32) -> f32 {
    let radius = length(hit);
    let b = dot(hit,sun);
    if radius >= w.shell.x+w.shell.w || depth < 95.0 || b <= radius * 0.02 { return 0.0; }
    // On high ridges the receiver itself can sit above the cloud base.
    let entry = max(0.0,chord(b,radius-w.shell.x,w.shell.z).y);
    let exit = chord(b,radius-w.shell.x,w.shell.w).y;
    let middle = hit + sun*mix(entry,exit,0.285);
    let resolved = 1.0-smoothstep(0.8,4.0,lod);
    let wet = moisture(middle,lod);
    let core = density(middle,level(middle),wet,swells(middle),1.0,resolved);
    // A transparent gap at the centre does not exclude a cloud on either
    // side. Integrate all three layers. Skip the wings only through a
    // nearly opaque core (the maximum remaining transmission is 0.25%).
    let tau = w.shape.y*(exit-entry);
    var optical = 0.19*core*tau;
    if optical<6.0 {
        let p = hit + sun*mix(entry,exit,0.123);
        let q = hit + sun*mix(entry,exit,0.49);
        let low = density(p,level(p),moisture(p,lod),swells(p),1.0,resolved);
        let high = density(q,level(q),moisture(q,lod),swells(q),1.0,resolved);
        optical += (0.13*low+0.16*high)*tau;
    }
    let shadow = 0.43 * (1.0-exp(-min(6.0,optical))) * smoothstep(0.02,0.31,b/radius);
    let residual = max(0.0,shadow-local_shade)/(1.0-local_shade);
    let transmission=exp(-depth*w.sampling.y*0.000010);
    return residual * transmission * smoothstep(95.0,550.0,depth);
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

// Return premultiplied linear radiance, independent of the terrain
// shadow and the jump overlay. All ray distances here are in metres.
fn march(eye: vec3f, dir: vec3f, sun: vec3f, altitude: f32, b: f32,
         pixel_angle: f32, limit: f32, impact: f32) -> vec4f {
    let radius = w.shell.x+altitude;
    let roots = ray_chord(b,altitude,w.shell.w,impact);
    let intervals = segments(b,altitude,limit,roots,impact);
    let thickness = w.shell.w-w.shell.z;
    // Anchor the sample grid to the eye near the deck. A ray skimming
    // the base can see two disjoint banks. Removing the gap from its
    // length would rephase the entire far bank as the nearer one appears.
    let vertical = max(0.0,max(w.shell.z-altitude,altitude-w.shell.w));
    let outer = smoothstep(0.0,0.28*thickness,altitude-w.shell.w);
    let first = select(intervals.z,intervals.x,intervals.x<intervals.y);
    // Bias the grid toward the first bank on low upward views, where an
    // empty initial path would otherwise consume most of the fine steps.
    // Fade to zero at tangency to keep the distant bank in phase.
    let rising = smoothstep(0.0,0.04,b/radius);
    let anchor = mix(vertical,first,max(0.36*rising,outer));
    let span = min(max(intervals.y,intervals.w)-anchor,w.ambient.w*1.12);
    if span<=0.0 || (intervals.x>=intervals.y && intervals.z>=intervals.w) {
        return vec4f(0.0);
    }

    // Fixed shells of exponentially increasing distance keep nearby
    // samples in place as the terrain behind them moves.
    let samples = u32(w.direct.w);
    let factor = 1.128;
    var step_size = w.sampling.x;
    var start = 0.0;
    let cosine = clamp(dot(dir,sun),-1.0,1.0);
    let forward = deck_lobe(cosine,0.59);
    let edge_phase = deck_lobe(cosine,0.79)*0.048;
    let phase = 0.68 + 0.19*forward + 0.13*deck_lobe(cosine,-0.28);
    // Use the actual projected pixel footprint, including zoom and
    // oblique viewing distance. Never sample 210 m weather at 20 km/pixel.
    // Estimate the column before clipping it to the receiver. A ship
    // flying behind a cloud must not change its mip level or sunlight.
    let start_ref = mix(anchor,first,max(rising,outer));
    let slant_depth = thickness/max(0.1,abs(b+start_ref)*w.sun.w);
    let middle = start_ref + min(0.38*min(roots.y-start_ref,slant_depth),0.2*w.ambient.w);
    let pixel = max(1.0,middle*pixel_angle);
    // Oblique pixels intersect a larger horizontal area than their
    // width at the ray midpoint. Filter humidity and small erosion
    // independently, retaining the broad, planet-fixed storm fronts.
    let aspect = inverseSqrt(clamp(abs(b+middle)*w.sun.w,0.16,1.0));
    let footprint = pixel*mix(1.0,aspect,w.circulation.w);
    let lod = log2(max(1.0,footprint*w.sampling.z));
    let resolved = 1.0-smoothstep(0.8,4.0,lod);
    let erosion = max(smoothstep(0.0,2.2,lod),
        w.circulation.w*smoothstep(18.0,125.0,footprint));

    // Light follows the planet-fixed column throughout the flight. A
    // five-kilometre cloud can see the Sun after it sets at sea level.
    let column = normalize(eye + dir*middle);
    let mu = dot(column,sun);
    let lift = w.optics.w;
    let cloud_point = column*(1.0+(w.shell.z+0.32*thickness)*w.sun.w);
    let daylight = smoothstep(-0.049,0.063,mu+0.76*lift)
        * disc_light(cloud_point,w.occultor,w.solar_disc);
    let direct = mix(w.dusk.rgb,w.direct.rgb,smoothstep(-0.013,0.29,mu));
    let exposure = direct * (0.34+0.66*smoothstep(-0.02,0.27,mu));
    let skylight = w.ambient.rgb*(0.013+0.987*daylight);
    let upper = smoothstep(0.5,3.8,(w.shell.y-w.shell.w)*w.dusk.w);
    let twilight = exp(-abs(mu+0.01)*11.0)*smoothstep(0.76,1.0,cosine);
    let tint = mix(w.ambient.rgb*vec3f(0.80,1.26,1.72),w.dusk.rgb,twilight);
    let haze = mix(w.horizon.rgb,tint*(0.005+daylight*(0.39+0.58*max(mu,0.0))),upper);
    let air = w.sampling.y * ((1.9-0.53*w.circulation.w) / w.ambient.w);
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
    let slant = 1.0+0.66*(1.0-smoothstep(-0.04,0.62,mu));
    let projected = dot(dir,column);
    let lateral = sqrt(max(0.0,1.0-projected*projected))/pixel;
    let reuse = smoothstep(0.0,0.18,distant);
    if distant>0.0 {
        let wet = moisture(eye+dir*middle,lod);
        column_wet = wet;
        // Converge to the integrated cover of the same field as the
        // distant globe. Below that resolution a single centre sample
        // can make an entire bank appear and disappear in one pixel.
        let unresolved = w.circulation.w*deck_blur(pixel*w.sun.w);
        let coverage = deck_cover(wet,unresolved);
        let runs = max(vec2f(0.0),min(intervals.yw,vec2f(anchor+span))-intervals.xz);
        let optical = w.shape.y*min(0.33*(runs.x+runs.y),1.4*thickness);
        let opacity = coverage*(1.0-exp(-optical));
        var lit = skylight*0.68 + exposure*daylight*phase*(0.36+0.46*coverage);
        if w.circulation.w>0.0 {
            // A neighbouring sunward column screens the side of a
            // tower. Compare at the same mip and let the relief vanish
            // together with the synoptic field at interplanetary range.
            let lateral_sun = sun-column*mu;
            let offset = clamp(pixel*1.45,5900.0,23000.0);
            let sunward = moisture(eye+dir*middle+lateral_sun*offset,lod);
            let flank = deck_cover(sunward,unresolved);
            let relief = clamp(1.0+0.79*(coverage-flank),0.54,1.28);
            let lee = moisture(eye+dir*middle-lateral_sun*offset,lod);
            let rim_light = deck_cover(lee,unresolved)-flank;
            let shade = mix(1.0,clamp(relief+0.65*rim_light,0.41,1.43),1.0-unresolved);
            lit = deck_scatter(coverage,unresolved,mu,phase,skylight,exposure*daylight*shade);
        }
        let colour = mix(lit,haze,1.0-exp(-middle*air));
        far_light = vec4f(colour*opacity,opacity);
        if distant>=1.0 {
            return far_light;
        }
    }

    // A long third light step reaches behind a nearby break in the
    // cloud. Retire it under load without moving the view samples.
    let long_ray = w.circulation.w*(1.0-smoothstep(0.38,0.93,w.sampling.w))
        *(1.0-smoothstep(1.25,4.0,lod));
    var transmittance = 1.0;
    var light = vec3f(0.0);
    for (var i = 0u; i<44u; i+=1u) {
        if i>=samples || start>=span || transmittance<0.022 { break; }
        // Density must not perturb later sample locations. Changing a
        // single empty cell otherwise causes distant banks to shimmer.
        // Integrate only the part inside the shell and in front of the
        // receiver. Never round a partly occluded cell up to a full step.
        let begin = max(intervals.xz,vec2f(anchor+start));
        start = min(start+step_size,span);
        step_size *= factor;
        let lengths = max(vec2f(0.0),min(intervals.yw,vec2f(anchor+start))-begin);
        let width = lengths.x+lengths.y;
        if width<=0.0 { continue; }
        // Near a lower tangent one step may straddle a clear gap.
        // Preserve each piece's own midpoint and optical weight.
        let split = min(lengths.x,lengths.y)>0.0;
        let centres = begin+lengths*0.5;
        let fraction = lengths.y/width;
        let d = mix(centres.x,centres.y,fraction);
        let path = d-anchor;
        let p = eye + dir*d;
        // (d-near)*(d-far) = r(d)^2 - r_top^2. This avoids subtracting
        // two planetary radii to recover a sub-metre cloud height.
        let r = length(p);
        let h = 1.0 + (d-roots.x)*(d-roots.y)*w.optics.y/(r+w.shell.x+w.shell.w);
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
        let swell = swells(p);
        let detail = resolved * (1.0-0.55*smoothstep(2900.0,7600.0,width));
        // Two-node Gauss quadrature for long steps. Open the pair
        // continuously from the midpoint, with no screen-space jitter.
        // Evaluate light at the density centroid, including where only
        // one shoulder of a thin cloud crosses the cell.
        var amount = 0.0;
        var shift_d = 0.0;
        var height = h;
        if width>320.0 || split {
            let shift = 0.288675*width*smoothstep(320.0,900.0,width);
            let delta = select(vec2f(-shift,shift),centres-d,split);
            let slope = (d+b)/r;
            let levels = h + delta*w.optics.y*(slope+delta*(0.5*(1.0-slope*slope)/r));
            let weight = select(0.5,fraction,split);
            let lo = (1.0-weight)*density(p+dir*delta.x,levels.x,wet,swell,blur,detail);
            let hi = weight*density(p+dir*delta.y,levels.y,wet,swell,blur,detail);
            amount = lo+hi;
            let centre = hi/max(0.0001,amount);
            shift_d = mix(delta.x,delta.y,centre);
            height = mix(levels.x,levels.y,centre);
        } else {
            amount = density(p,h,wet,swell,blur,detail);
        }
        // Fade undersampled grazing rays into atmospheric scattering
        // before the hard limit of the ray budget.
        amount *= 1.0-smoothstep(w.ambient.w*0.62,w.ambient.w*1.12,path);
        if amount < 0.0001 { continue; }

        let scattering = p+dir*shift_d;
        // At twilight the lower deck enters the planet's shadow first.
        // Resolve both the true tangent horizon and the eclipse at the
        // scattering point. The diffuse sky persists below the solar rim.
        var sky_day = daylight;
        var solar = daylight;
        if abs(mu)<0.24 || w.occultor.w>0.0 {
            let z = w.shell.z + height*thickness;
            let dip = sqrt(max(0.0,z*(2.0*w.shell.x+z)))/(w.shell.x+z);
            let incidence = dot(scattering,sun)/(w.shell.x+z);
            let open = disc_light(scattering*w.sun.w,w.occultor,w.solar_disc);
            sky_day = open*smoothstep(-0.049,0.063,incidence+0.76*dip);
            solar = open*smoothstep(-0.008,0.047,incidence+dip);
        }
        var overhead = 0.0;
        var beam = 0.0;
        if solar>0.0001 {
            let ahead = scattering + sun*(0.046*thickness);
            let further = scattering + sun*(0.195*slant*thickness);
            var far_wet = wet;
            if share_light<1.0 {
                far_wet = mix(moisture(further,lod),wet,share_light);
            }
            let shoulder = density(ahead,level(ahead),mix(wet,far_wet,0.24/slant),swell,1.0,detail);
            let bank = density(further,level(further),far_wet,swells(further),1.0,detail);
            // Include density at the scattering point so a distant void
            // behind a thick wall cannot produce a fully lit rim.
            var optical = 0.027*amount+slant*(0.106*shoulder+0.204*bank);
            if long_ray>0.0 && optical<0.46 {
                let far_point = scattering+sun*(0.43*slant*thickness);
                let height_far = level(far_point);
                if height_far<1.0 {
                    let mass = density(far_point,height_far,far_wet,swells(far_point),1.0,detail);
                    optical += 0.205*slant*mass*long_ray*(1.0-smoothstep(0.29,0.46,optical));
                }
            }
            // A nearby roof suppresses skylight even when a low sun
            // slips through a lateral gap. Use a separate radial ray.
            if w.circulation.w>0.0 && detail>0.0 && height<0.88 {
                let roof = scattering+normalize(scattering)*(0.12*thickness);
                overhead = density(roof,level(roof),wet,swells(roof),1.0,detail)
                    *detail*(1.0-smoothstep(0.74,0.88,height));
            }
            beam = exp(-w.optics.z*optical*(1.0+0.32*w.circulation.w));
        }
        let edge = (1.0-amount)*(1.0-amount);
        let top = smoothstep(0.055,0.52,height);
        let bounced = sqrt(beam);
        let diffuse = w.ambient.rgb*(0.013+0.987*sky_day);
        let fill = diffuse * (0.22+0.58*top+0.12*bounced*solar)
            *mix(1.0,0.71+0.42*top,w.circulation.w*detail);
        let multiple = 0.20*(bounced-beam)+0.12*sqrt(bounced);
        let silver = edge*beam*(0.035+0.16*forward);
        let powder = 0.51+0.65*(1.0-exp(-4.8*amount));
        let crown_gain = 1.0+w.circulation.w*detail*0.53*top;
        let shadow_fill = (0.17+0.83*top)*(1.0-0.35*overhead);
        // Blue skylight reaches exposed crowns. The diffuse component
        // penetrates deeper than the direct beam and warms the underside
        // at sunrise. Keep the narrow forward peak on translucent edges.
        let resolved_earth = w.circulation.w*detail;
        let occluded = amount*(1.0-bounced);
        let sky_tint = mix(vec3f(1.0),vec3f(0.59,0.76,1.04),resolved_earth*occluded)
            *mix(vec3f(1.0),vec3f(0.51,0.63,0.81),overhead);
        let rim = edge*beam*edge_phase;
        let bounce = 0.27*occluded*sqrt(bounced)*(1.0-0.53*top);
        let scatter = fill*sky_tint + exposure*solar*((beam*phase*powder*crown_gain+multiple)*shadow_fill
            +silver+resolved_earth*(rim+bounce));
        let lit = mix(scatter,haze,1.0-exp(-(d+shift_d)*air));
        let extinction = exp(-w.shape.y*(1.0+0.38*resolved_earth)*amount*min(width,0.24*thickness));
        // Approach the running mean before early termination. A small
        // change of opacity must not pop a bright cell into the tail.
        var source = lit;
        if transmittance<0.065 {
            let visible = smoothstep(0.022,0.065,transmittance);
            source = mix(light/(1.0-transmittance),lit,visible);
        }
        light += source * (transmittance*(1.0-extinction));
        transmittance *= extinction;
    }
    // Taper the unresolved tail into its integrated mean colour. An
    // early-out inside an opaque cloud must not leave a pinhole Sun.
    let tail = transmittance*(1.0-smoothstep(0.022,0.065,transmittance));
    light += light * (tail/max(0.001,1.0-transmittance));
    let near_light = vec4f(light,1.0-(transmittance-tail));
    return mix(near_light,far_light,distant);
}

// Clip the boundary layer below the cloud base so it can be composed
// in front of the deck without a second pass.
fn boundary_layer(eye: vec3f, dir: vec3f, sun: vec3f, altitude: f32,
                  b: f32, limit: f32) -> vec4f {
    let mu = w.sun.y;
    let day = smoothstep(-0.085,0.065,mu);
    if altitude>=w.shell.z || limit<=32.0 || day<=0.0 { return vec4f(0.0); }
    let reach = min(min(limit,12000.0),chord(b,altitude,w.shell.z).y);
    if reach<=32.0 { return vec4f(0.0); }
    let low_sun = 1.0-smoothstep(0.04,0.52,mu);
    let cosine = clamp(dot(dir,sun),-1.0,1.0);
    let phase = 0.12+0.067*deck_lobe(cosine,0.71);
    let open = disc_light(eye*w.sun.w,w.occultor,w.solar_disc);
    let beam = mix(w.dusk.rgb,w.direct.rgb,smoothstep(0.0,0.34,mu))
        * (phase*open*smoothstep(0.0,0.105,mu));
    let fill = w.ambient.rgb*(0.42+0.38*open);
    // One synoptic column shared across the short view path. Resolve
    // individual shafts by moving the sunward sample through the billows.
    let middle = eye+dir*(0.5*reach);
    let layer = w.shell.z+0.18*(w.shell.w-w.shell.z);
    let target_height = length(middle)-w.shell.x;
    // As the disc sets, return to local humidity. A ray towards a
    // Sun below the horizon would otherwise sample beyond the planet.
    let solar_path = chord(dot(middle,sun),target_height,layer).y;
    let centre = middle+sun*(solar_path*smoothstep(0.0,0.043,mu));
    let wet = moisture(centre,2.0);
    let swell = swells(centre);
    let humidity = smoothstep(-0.24,0.16,wet);
    let quality = 1.0-smoothstep(0.25,0.86,w.sampling.w);
    let amount = day*(1.0-smoothstep(1250.0,w.shell.z,altitude))
        *smoothstep(32.0,155.0,reach)*(0.26+humidity);
    let drift = vec3f(w.wind.zw,0.0);
    var result = vec4f(0.0);
    for (var i=0u; i<5u; i+=1u) {
        let t = f32(i)*0.2;
        let width = reach*(0.4*t+0.04);
        let d = reach*t*t+0.5*width;
        let p = eye+dir*d;
        let h = max(0.0,altitude+d*(b+0.5*d)*w.sun.w);
        let eddy = textureSampleLevel(billows,turbulence,p/3900.0+drift,0.0).r;
        let pool = exp(-h/185.0)*smoothstep(0.25,0.74,eddy);
        let extinction = 0.000014*exp(-h/840.0)+0.000108*pool*low_sun;
        let tau = extinction*width*amount;
        var visibility = 1.0-0.78*humidity;
        if quality>0.0 && mu>0.0 {
            let q = p+sun*chord(dot(p,sun),h,layer).y;
            let mass = density(q,0.18,wet,swell,1.0,1.0);
            visibility = mix(visibility,exp(-3.6*mass),quality);
        }
        let source = fill+beam*visibility;
        result += vec4f(source,1.0)*((1.0-result.a)*(1.0-exp(-tau)));
    }
    return result;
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
    // Keep the twilight shadow receiver and the far end of a grazing
    // cloud chord inside the march during a shallow Earth entry.
    if w.circulation.w>0.0 {
        let tangent=sqrt(max(0.,altitude*(2.*w.shell.x+altitude)));
        limit=max(limit,tangent+1.12*w.ambient.w);
    }
    let b = dot(local,ray);
    // Globes don't write to the prepass. Their analytic surface still
    // receives cloud shadows as the streamed terrain fades in below us.
    let impact = select(-1.0,length(cross(local,ray)),b < -0.72*radius);
    var ground = select(1e9,ray_chord(b,altitude,0.0,impact).x,b < 0.0);
    var terrain = false;
    @if(DEPTH_PREPASS) {
        let depth = textureLoad(depth_prepass_texture, vec2i(in.position.xy), 0);
        if depth > 0.0 {
            let point = position_ndc_to_world(vec3f(ndc,depth));
            // Distant bodies are compressed uniformly at 20 Mm. Convert
            // depth back to physical metres but never move foreground ships.
            let scale = max(1.0,(w.shell.x+w.shell.y)/20000000.0);
            let hit_distance = distance(point,view.world_position);
            let metres = hit_distance * select(1.0,scale,hit_distance>1000000.0);
            if metres<limit {
                limit = metres;
                ground = metres;
                terrain = true;
            }
        }
    }
    // Form derivatives before divergent branches. Camera-relative
    // coordinates preserve the slope even on a mountain at Earth radius.
    let surface = ray*min(ground,limit);
    let dx = dpdx(surface);
    let dy = dpdy(surface);
    // Apply terrain shadow only through the remaining clear fraction.
    // Fully opaque banks do not require any ground projections.
    let bank = march(eye,dir,sun,altitude,b,pixel_angle,limit,impact);
    var shade = 0.0;
    let ground_pixel = ground*pixel_angle;
    if bank.a<1.0 && ground>95.0 && ground<=limit && ground<1e9
        && (w.circulation.w>0.0 || ground_pixel<3900.0) {
        let lod = log2(max(1.0,ground_pixel*w.sampling.z));
        let hit = eye+dir*ground;
        var lit = 1.0;
        if terrain {
            // Ignore depth discontinuities and degenerate quads at edges.
            let n = cross(dy,dx);
            let magnitude = length(n);
            if max(length(dx),length(dy))<12.0*ground_pixel && magnitude>1e-8 {
                lit = smoothstep(0.0,0.23,dot(n,w.sun.xyz)/magnitude);
            }
        }
        if lit>0.0 {
            let applied = select(0.0,w.optics.x,terrain);
            if w.circulation.w>0.0 {
                shade = earth_shadow(hit,sun,-dir,ground,ground_pixel,applied);
            } else {
                shade = ground_shadow(hit,sun,ground,lod,applied)
                    * (1.0-smoothstep(850.0,3900.0,ground_pixel));
            }
            shade *= lit*disc_light(hit*w.sun.w,w.occultor,w.solar_disc);
        }
    }
    var colour = vec4f(bank.rgb,bank.a+(1.0-bank.a)*shade);
    if w.circulation.w>0.0 && altitude<w.shell.z {
        let mist = boundary_layer(eye,dir,sun,altitude,b,min(ground,limit));
        colour = mist+colour*(1.0-mist.a);
    }
    out.color = tunnel+colour*w.horizon.w*(1.0-tunnel.a);
    return out;
}
