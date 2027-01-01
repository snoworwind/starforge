// The local sky owns the entire atmospheric column from orbit to sea level.
// No translucent shell crossing, ray marching or extra pass.
import bevy_pbr::render::{
    mesh_view_bindings::view,
    forward_io::{VertexOutput, FragmentOutput},
};

import package::voyage::sky::scattering::{chapman,twilight_arc,solar_scatter};
import package::voyage::eclipse::disc_light;

struct SkyUniform {
    sun: vec4f,
    horizon: vec4f,
    zenith: vec4f,
    weather: vec4f,
    layers: vec4f,
    optical: vec4f,
    inverse: vec4f,
    planets: array<vec4f,9>,
    sidereal: vec4f,
    occultor: vec4f,
    solar_disc: vec4f,
    star: vec4f,
}
@group(constants::MATERIAL_BIND_GROUP) @binding(0) var stars: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var celestial_filter: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var banks: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var weather_filter: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(4) var<uniform> sky: SkyUniform;

fn rotate(q: vec4f, p: vec3f) -> vec3f {
    return p + 2.0 * cross(q.xyz, cross(q.xyz,p)+q.w*p);
}

// The 4K deep-star survey already includes the unresolved stellar
// background. Keep real positions across the sidereal seam and when
// magnifying the field. The unlit hemisphere and eclipses retain a
// dark-adapted response. Full sunlight suppresses faint objects first.
fn star_response(field: vec3f, footprint: f32) -> vec3f {
    let sun_radius = sky.sun.w / 0.00465047;
    let incident = sun_radius * sun_radius * sky.zenith.w * sky.optical.w;
    let adaptation = incident / (0.15 + incident);
    let energy = dot(field, vec3f(0.2126,0.7152,0.0722));
    let highlights = smoothstep(0.035, 0.65, energy);
    let daylight = mix(0.025,0.40,highlights);
    // Fade the faintest catalogue pixels smoothly into the sky
    // floor. Preserve colour ratios on both sides of the threshold.
    let shoulder = mix(0.72,1.0,highlights);
    let gain = mix(shoulder,daylight,adaptation);
    let recover = 1.0-smoothstep(0.00008,0.00045,footprint);
    return field * mix(gain,min(1.0,gain*1.8),recover);
}

fn catalogue(ray: vec3f, footprint: f32) -> vec3f {
    let p = rotate(sky.sidereal, ray);
    // Right ascension increases leftward. RA 0 is at the map centre.
    // atan2 retains declination precision when f32 rounds p.y to +/-1.
    // Canonicalize both sides of the RA seam before integer texel loads.
    let radial = length(p.xz);
    let meridian = select(p.x, 1.0, radial == 0.0);
    let uv = vec2f(fract(0.5 + atan2(p.z,meridian)*0.159154943),
                   0.5-atan2(p.y,radial)*0.318309886);
    var starlight = textureSampleLevel(stars,celestial_filter,uv,0.0).rgb;
    // An angular pixel spans progressively more catalogue columns as
    // declination rises. Integrate along that axis before tone shaping.
    // Longitude is periodic; the sampler wraps both taps across RA zero.
    let span = min(0.25,footprint*0.159154943/max(radial,0.000001));
    let coverage = span*f32(textureDimensions(stars).x);
    if coverage > 1.0 {
        let shift = vec2f(span/3.0,0.0);
        let left = textureSampleLevel(stars,celestial_filter,uv-shift,0.0).rgb;
        let right = textureSampleLevel(stars,celestial_filter,uv+shift,0.0).rgb;
        starlight = mix(starlight,(left+starlight+right)/3.0,smoothstep(1.0,2.4,coverage));
    }
    // A footprint straddling a pole spans every right ascension. Blend
    // to a common cap rather than letting a single column spin in view.
    let cap = max(footprint, 1.57079633 / f32(textureDimensions(stars).y));
    let directional = smoothstep(0.0, 2.0*cap, radial);
    if radial < 2.0*cap {
        var polar = vec3f(0.0);
        for (var k=0; k<4; k+=1) {
            let sample_uv = vec2f((f32(k)+0.5)*0.25, uv.y);
            polar += textureSampleLevel(stars,celestial_filter,sample_uv,0.0).rgb;
        }
        starlight = mix(0.25*polar, starlight, directional);
    }
    // Keep the unresolved Milky Way continuous. At telescope magnification
    // resolve bright catalogue texels as points at their original sky
    // coordinates instead of magnifying the JPEG interpolation kernel.
    var field = starlight * (0.137 + 2.14 * starlight);
    if footprint < 0.00045 {
        let dims = vec2f(textureDimensions(stars));
        let texel = clamp(uv * dims, vec2f(0.0), dims - 0.0005);
        let source = textureLoad(stars, vec2i(texel), 0).rgb;
        let offset = (fract(texel) - 0.5) * vec2f(max(0.15, length(p.xz)), 1.0);
        let delta = offset * (3.14159265 / dims.y) / max(footprint, 0.000001);
        var pin = 0.0;
        let brightness = dot(source, vec3f(0.25,0.60,0.15));
        // The core of the Milky Way can occupy contiguous white texels.
        // Only an isolated peak is a star. Tap the four neighbours only
        // inside a potentially visible point at high magnification.
        if brightness > 0.04 && dot(delta, delta) < 5.0 {
            let center = floor(texel) + 0.5;
            let side = textureSampleLevel(stars,celestial_filter,(center+vec2f(1.0,0.0))/dims,0.0).rgb
                     + textureSampleLevel(stars,celestial_filter,(center-vec2f(1.0,0.0))/dims,0.0).rgb
                     + textureSampleLevel(stars,celestial_filter,(center+vec2f(0.0,1.0))/dims,0.0).rgb
                     + textureSampleLevel(stars,celestial_filter,(center-vec2f(0.0,1.0))/dims,0.0).rgb;
            let contrast = brightness - dot(side,vec3f(0.0625,0.15,0.0375));
            pin = exp(-1.45 * dot(delta, delta)) * smoothstep(0.07, 0.4, contrast);
        }
        let haze = field / (1.0 + field * 48.0);
        let resolved = haze + source * source * (2.32 * pin * directional);
        field = mix(resolved, field, smoothstep(0.00013, 0.00045, footprint));
    }
    // Weak zodiacal light from interplanetary dust. Project the ecliptic
    // pole into the equatorial star frame (J2000 obliquity 23.439°).
    let latitude = abs(dot(p,vec3f(0.0,0.917482,0.397777)));
    let elongation = length(ray-sky.sun.xyz);
    let flux = min(1.8,sky.sun.w/0.00465047);
    let cone = exp(-latitude*9.4-elongation*2.9)*flux*flux;
    let dust = vec3f(0.008,0.007,0.005)*cone*sky.optical.w*sky.zenith.w;
    return star_response(field,footprint) + dust + vec3f(0.00011,0.00017,0.00029);
}

// The observer on a chase boom can sit tens of metres above or
// beside the simulation origin. Keep the small offset separate from
// the planetary radius when computing the observer's elevation.
fn eye_height() -> f32 {
    let d = view.world_position;
    let h = sky.weather.y+d.y;
    return h+dot(d.xz,d.xz)/(2.0*(sky.weather.x+h));
}

// Venusian cloud tops and thin Martian high ice. Use the body-fixed
// longitude away from the poles. A tangent chart carries the last
// few degrees so the local wind does not rotate around a texture pole.
fn veil(uv: vec2f, lod: f32) -> f32 {
    let drift = fract(sky.weather.zw);
    let base = uv*vec2f(1.0,2.0)+drift.yx;
    let sheets = textureSampleLevel(banks,weather_filter,base,lod).b;
    // Shear latitude only, so crossing either wrapping wind period
    // advances each detail coordinate by a whole number of repeats.
    let detail = vec2f(3.0*base.x+1.12*uv.y,3.0*base.y)+drift;
    let knots = textureSampleLevel(banks,weather_filter,detail,lod+1.59).b;
    return 0.74*sheets+0.26*knots;
}

fn high_cirrus(air: vec3f, ray: vec3f, footprint: f32) -> vec3f {
    let h = eye_height();
    let top = sky.layers.y;
    let origin = view.world_position+vec3f(0.0,sky.weather.x+sky.weather.y,0.0);
    let b = dot(origin,ray);
    if h >= top || b <= 0.0 { return air; }
    let eye = sky.weather.x + h;
    let shell = sky.weather.x + top;
    let delta = (top-h)*(shell+eye);
    let length_to_tangent = sqrt(b*b+delta);
    let t = delta/(length_to_tangent+b);
    let p = rotate(sky.inverse,origin+ray*t)/shell;
    let pole = smoothstep(0.78,0.945,abs(p.y));
    let venus = sky.layers.w==1.0;
    // Both the lattice and the transformed detail repeat by exactly
    // integral amounts at longitude zero. The mips integrate unresolved
    // cloud cells into a thin veil, including at grazing angles.
    let turns = round(6.28318531*shell/select(322000.0,780000.0,venus));
    let cycles = turns*0.159154943;
    let texels = f32(textureDimensions(banks).x);
    let span = t*footprint*cycles*texels*2.0/length_to_tangent;
    let lod = log2(max(1.0,span));
    var thread = 0.0;
    if pole < 1.0 {
        let uv = vec2f(atan2(p.z,p.x),atan2(p.y,length(p.xz)))*cycles;
        thread = veil(uv,lod);
    }
    if pole > 0.0 {
        thread = mix(thread,veil(p.xz*cycles,lod),pole);
    }
    let cover = smoothstep(0.17,0.83,thread);
    let layer = 1.0-smoothstep(0.72*top,top,h);
    let grazing = smoothstep(0.0,0.092,b/eye);
    let thickness = select(0.09+0.91*cover,1.72+0.63*cover,venus);
    let tau = sky.layers.z*layer*thickness/max(0.43,length_to_tangent/shell);
    let weight = grazing*(1.0-exp(-tau));
    let mu = sky.sun.y;
    let day = smoothstep(-0.20,0.11,mu);
    let visibility = day*day*(0.05+0.95*sky.optical.w);
    let warm = exp(-abs(mu)*7.6);
    let forward = max(0.0,dot(ray,sky.sun.xyz));
    let ice = mix(vec3f(0.91,0.82,0.75),vec3f(0.44,0.55,0.89),warm*forward);
    let sulphur = mix(vec3f(0.87,0.535,0.23),vec3f(0.69,0.23,0.056),warm);
    let source = select(ice,sulphur,venus)*visibility*(0.82+0.35*forward*forward);
    let diffuse = mix(sky.horizon.rgb,source,0.78)*(1.07-0.19*cover);
    return mix(air,diffuse,weight);
}

// The image of an unresolved disc is a point spread function. The
// quadratic B-spline weights sum to one for every subpixel position.
fn small_sun(delta: vec3f, dx: vec3f, dy: vec3f, radius: f32) -> f32 {
    let xx = dot(dx,dx);
    let yy = dot(dy,dy);
    let xy = dot(dx,dy);
    let inv = 1.0/max(1.0e-28,xx*yy-xy*xy);
    let offset = abs(vec2f(dot(delta,yy*dx-xy*dy),dot(delta,xx*dy-xy*dx))*inv);
    let tail = max(vec2f(0.0),vec2f(1.5)-offset);
    let psf = select(0.5*tail*tail,vec2f(0.75)-offset*offset,offset<vec2f(0.5));
    return (3.14159265*radius*radius)*sqrt(inv)*psf.x*psf.y;
}

fn sunlight(ray: vec3f, gap: f32, footprint: f32, dx: vec3f, dy: vec3f) -> vec3f {
    let radius = sky.sun.w;
    let width = max(0.000001,footprint*0.62);
    var radiance = vec3f(0.0);
    if gap < radius+3.0*footprint {
        let wide = smoothstep(0.89,1.68,radius/footprint);
        if wide < 1.0 {
            radiance = vec3f(small_sun(ray-sky.sun.xyz,dx,dy,radius))*(1.0-wide);
        }
        if wide > 0.0 {
            // A cubic edge is the mean of discs with radius variance
            // width²/5. Two Gauss points integrate coverage exactly and
            // give the limb colour a stable subpixel transition.
            let coverage = radius*radius/(radius*radius+0.2*width*width);
            let h = clamp(0.5+0.5*(radius-gap)/width,0.0,1.0);
            let t = h*vec2f(0.211324865,0.788675135);
            let weight = (3.0*h)*t*(1.0-t);
            let r = (radius+width)-2.0*width*t;
            let radial = gap/r;
            let limb = sqrt(max(vec2f(0.0),1.0-radial*radial));
            // Limb darkening is stronger in blue. The integral of mu
            // over the disc averages to 2/3 in every colour channel.
            let darkening = dot(weight,limb-2.0/3.0)*smoothstep(1.5,5.0,radius/width);
            let disk = vec3f(weight.x+weight.y)+vec3f(0.73,0.865,1.025)*darkening;
            radiance += disk*(wide*coverage);
        }
    }
    let halo = radius/(gap+radius);

    // Convolve the six aperture spikes with a pixel footprint. Integrate
    // the core rather than selecting a subpixel shaft on alternating frames.
    var glint = 0.0;
    if gap < 0.128 {
        let v = (view.view_from_world * vec4f(ray-sky.sun.xyz,0.0)).xy;
        let d = min(abs(v.y),abs(0.8660254*abs(v.x)-0.5*abs(v.y)));
        let core = 0.115*radius+0.009*gap;
        let kernel = core*core+footprint*footprint/12.0;
        let spike = core*inverseSqrt(kernel)*exp(-0.5*d*d/kernel);
        glint = spike*(1.0-smoothstep(0.021,0.128,gap))*halo*sqrt(halo);
    }
    // The occulting body covers the photosphere by depth. Only the
    // camera veil uses the visible fraction of the solar disc.
    let glare = sky.zenith.w*sky.optical.w*(1.92*glint+4.2*halo*halo);
    return sky.star.rgb*vec3f(1.0,0.9793,0.8958)*(21.0*radiance+glare);
}

struct Air {
    scatter: vec3f,
    transmission: vec3f,
}

// Soft shell chords for two overlapping nightglow layers. Full chords
// are visible on inward rays above the layer, half-chords from below.
// Smooth the transition through horizontal as the eye crosses a layer.
fn nightglow(r: f32, h: f32, elevation: f32, radial: f32, footprint: f32) -> vec3f {
    let center = vec2f(87000.0,96500.0);
    let half = vec2f(6400.0,7100.0);
    let impact = select(h-r*elevation*elevation/(1.0+radial),
        r*radial-sky.weather.x,abs(elevation)>0.72);
    let delta = center-impact;
    let blur = max(half*0.51,vec2f(0.52*footprint*r*abs(elevation)));
    let upper = delta+half;
    let lower = delta-half;
    let a = sqrt(max(vec2f(0.0),upper+sqrt(upper*upper+blur*blur)));
    let b = sqrt(max(vec2f(0.0),lower+sqrt(lower*lower+blur*blur)));
    let chord = (a-b)*inverseSqrt(half*4.0);
    let fade = smoothstep(center-half,center+half,vec2f(h));
    let part = 0.5*(1.0-fade*clamp(elevation*inverseSqrt(2.0*half/r),vec2f(-1.0),vec2f(1.0)));
    let glow = max(vec2f(0.0),part*chord);
    return glow.x*vec3f(0.0041,0.0017,0.00053)+glow.y*vec3f(0.00078,0.0087,0.0038);
}

// Inward rays see both halves of the atmospheric chord, minus the air
// behind the camera. The same path sets extinction and sky radiance.
fn atmosphere(ray: vec3f, gap: f32, footprint: f32) -> Air {
    let scale = sky.layers.x;
    let vacuum = Air(vec3f(0.0),vec3f(1.0));
    if scale <= 0.0 { return vacuum; }
    let radius = sky.weather.x;
    let altitude = max(0.0,eye_height());
    let r = radius + altitude;
    let up = normalize(vec3f(view.world_position.x/r,1.0,view.world_position.z/r));
    let normal = cross(up,ray);
    let radial = length(normal);
    let y = dot(up,ray);
    let down = max(-y,0.0);
    // Factored sagitta retains precision at the surface. Use the impact
    // parameter at interplanetary distances to avoid cancellation there.
    let height = max(0.0, select(altitude-r*down*down/(1.0+radial),
        r*radial-radius, down>0.72));
    if height > scale*18.0 { return vacuum; }

    let x = min(abs(y),1.0);
    let path = chapman(x,scale/r);
    let local_density = exp(-altitude/scale);
    let outward = local_density*path;
    var column = outward;
    let cosine = clamp(dot(ray,sky.sun.xyz),-1.0,1.0);
    let solar_height = dot(up,sky.sun.xyz);
    var mu = solar_height;
    if down > 0.0 {
        let e = scale/(radius+height);
        let half_path = exp(-height/scale)*(1.0+0.375*e)*inverseSqrt(0.63661977*e);
        column = max(outward,2.0*half_path-outward);
        let tangent = cross(ray,normal)/max(radial,0.000001);
        mu = dot(tangent,sky.sun.xyz);
    }
    // At twilight the sunward half of the column stays illuminated
    // longer. Approximate its density centroid in the tangent plane.
    let along = cosine-y*solar_height;
    let shift = 0.68*path*scale/r;
    let near_eye = 1.0-smoothstep(0.0,2.1*scale,altitude-height);
    mu += along*near_eye*shift;
    let transmission = exp(-sky.optical.rgb*column);

    // Local eclipse at the tangent point, distinct from the apparent
    // solar disc occulted along the observer's own line of sight.
    var illumination = sky.optical.w;
    let orbital = smoothstep(0.6,3.8,altitude/scale);
    if orbital>0.0 {
        var local = 1.0;
        if sky.occultor.w>0.0 {
            let point = (up+ray*down)*(r/radius);
            local = disc_light(rotate(sky.inverse,point),sky.occultor,sky.solar_disc);
        }
        illumination = mix(illumination,local,orbital);
    }
    let eclipse = 0.05 + 0.95*illumination;
    let martian = sky.layers.w==2.0;
    let earth = sky.layers.w==0.0;
    let lift = sqrt(2.0*(height + 0.72*scale)/radius);
    let dusk = smoothstep(-0.206,0.085,mu+0.56*lift);
    let day = dusk*dusk;
    let twilight = exp(-abs(mu+0.32*lift)*11.0);
    let sunward = smoothstep(0.42,1.0,cosine);
    let sunset = select(vec3f(1.0,0.258,0.054),vec3f(0.23,0.52,1.0),martian);
    let tint = select(vec3f(0.81,0.47,0.21),vec3f(0.17,0.38,0.79),earth);
    let warm = twilight*(0.11+0.89*sunward)*exp(-height/(4.8*scale));
    let limb = mix(tint,sunset,warm)*(0.39+0.58*max(0.0,mu)+0.65*warm);
    let haze = mix(sky.horizon.rgb,limb*day*eclipse,orbital);
    let scatter = (vec3f(1.0)-transmission)/(vec3f(1.0)-exp(-sky.optical.rgb));
    let phase = 0.73 + 0.27*cosine*cosine;
    var molecular = sky.zenith.rgb*(1.55*scatter/(1.0+0.55*scatter))*(phase*day*eclipse);
    // Ozone absorbs the middle of the visible spectrum. A tangent
    // path through the lower stratosphere therefore looks bluer than
    // the same pressure level seen at normal incidence.
    if earth && orbital>0.0 {
        let offset = (height-23700.0)/15300.0;
        let belt = orbital*exp(-offset*offset)*min(1.0,column);
        molecular *= exp(-vec3f(0.51,0.62,0.052)*belt);
    }
    let night = vec3f(0.0008,0.0017,0.0045)*(1.0-day)*min(column,1.0);
    let long_path = 1.0-exp(-0.153*column*column/(column+1.5));
    var colour = mix(molecular+night,haze,long_path);

    if earth && altitude<3.8*scale {
        let elevation = y + sqrt(altitude*(r+radius))/r;
        let density = local_density*(1.0-orbital);
        colour = twilight_arc(colour,elevation,solar_height,cosine,density,day*eclipse);
        colour = solar_scatter(colour,elevation,solar_height,cosine,density,day*eclipse);
    }

    // Aerosol forward scattering falls off more rapidly with height
    // than the molecular sky. The Martian opposition colour is reversed.
    let lobe = exp(-4.6*gap)*min(1.0,column);
    let aerosol = exp(-height/(scale*0.34)-10.8*gap);
    let beam = mix(vec3f(1.0,0.92,0.78),sunset,twilight);
    let core = exp(-height/(scale*0.81)-39.0*gap);
    let gain = select(1.0,0.17,sky.layers.w==1.0);
    colour += beam*(0.34*lobe+0.76*aerosol+0.64*core)*day*eclipse*gain;
    if earth && day<1.0 {
        // The filtered emission has a longer tail than the molecular
        // column. Ease that tail out before the vacuum fast path.
        let glow = (1.0-day)*(1.0-smoothstep(13.0*scale,18.0*scale,height));
        colour += nightglow(r,altitude,y,radial,footprint)*glow*sqrt(transmission);
    }
    return Air(colour,transmission);
}

@fragment
fn fragment(in: VertexOutput) -> FragmentOutput {
    let ray = normalize(in.world_position.xyz-view.world_position);
    // Chord length stays stable across the subpixel solar disc at Neptune.
    let gap = length(ray-sky.sun.xyz);
    let dx = dpdx(ray);
    let dy = dpdy(ray);
    let footprint = max(length(dx),length(dy));
    let air = atmosphere(ray,gap,footprint);
    // Physical extinction and loss of contrast against a bright sky
    // are different. Keep dark-adapted stars overhead at night.
    let luminance = dot(air.scatter,vec3f(0.213,0.715,0.072));
    let visible_stars = exp(-65.0*luminance);
    var colour = vec3f(0.0);
    if visible_stars>0.0001 {
        colour = catalogue(ray, footprint);
        let width2=max(1e-10,footprint*footprint);
        for(var i=0u;i<9u;i+=1u){
            let planet=sky.planets[i];
            let d=ray-planet.xyz;
            let r2=dot(d,d)/width2;
            if r2<7.0 {colour+=vec3f(1.,0.956,0.884)*planet.w*exp(-1.54*r2);}
        }
        colour*=visible_stars;
    }
    if gap < 0.54 {
        colour += sunlight(ray,gap,footprint,dx,dy)*(1.0-smoothstep(0.35,0.54,gap));
    }
    colour = colour*air.transmission+air.scatter;
    if sky.layers.y>0.0 {
        colour = high_cirrus(colour,ray,footprint);
    }
    var out: FragmentOutput;
    out.color=vec4f(colour,1.0);
    return out;
}
