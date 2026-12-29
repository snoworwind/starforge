// The local sky owns the entire atmospheric column from orbit to sea level.
// No translucent shell crossing, ray marching or extra pass.
import bevy_pbr::render::{
    mesh_view_bindings::view,
    forward_io::{VertexOutput, FragmentOutput},
};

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

// Curved shell intersection. Factor r_outer²-r_eye² to retain precision
// near a deck. Anchor the resulting point in the body frame so the clouds
// drift over the surface rather than following the pilot's camera.
fn cloud_uv(ray: vec3f, height: f32, repeat_width: f32) -> vec2f {
    let eye = sky.weather.x + sky.weather.y;
    let shell = sky.weather.x + height;
    let delta = max((height-sky.weather.y)*(shell+eye),0.0);
    let b = eye*max(ray.y,0.0);
    let t = delta/max(1.0,sqrt(b*b+delta)+b);
    let p = rotate(sky.inverse,vec3f(0.0,eye,0.0)+ray*t);
    // An integral number of repeats makes the longitude seam continuous.
    let repeats = round(6.283185307*shell / repeat_width);
    return vec2f(atan2(p.z,p.x),asin(clamp(p.y / shell,-1.0,1.0)))*(repeats*0.159154943);
}

fn high_cirrus(air: vec3f, ray: vec3f) -> vec3f {
    let h = sky.weather.y;
    if h>=sky.layers.y || ray.y<0.001 { return air; }
    let day = smoothstep(-0.18,0.19,sky.sun.y)*sky.optical.w;
    let drift = sky.weather.zw;
    let opacity = sky.layers.z;
    let grazing = smoothstep(0.0,0.109,ray.y);
    let tint = mix(sky.horizon.rgb,vec3f(1.0,0.949,0.896),0.6*day);
    let uv = cloud_uv(ray,sky.layers.y,189000.0) * vec2f(1.0,4.0) + drift.yx;
    let thread = textureSampleLevel(banks,weather_filter,uv,0.0).b;
    let cirrus = smoothstep(0.36,0.77,thread) * (1.0-smoothstep(0.8*sky.layers.y,sky.layers.y,h));
    let colour = mix(air,tint*0.97,cirrus*min(0.25*opacity,0.47)*grazing);
    return colour;
}

fn sunlight(ray: vec3f, gap: f32, footprint: f32) -> vec3f {
    let radius = sky.sun.w;
    let width = max(0.000001,footprint*0.56);
    let apparent = max(radius,width);
    let coverage = min(1.0,radius/width);
    let disk = (1.0-smoothstep(apparent-width,apparent+width,gap))*coverage*coverage;
    let halo = radius/(gap + radius);
    // Scope the six-blade diffraction term to the immediate solar aureole.
    var glint = 0.0;
    if gap < 0.194 {
        let v = (view.view_from_world * vec4f(ray-sky.sun.xyz,0.0)).xy;
        let d = min(abs(v.y),abs(0.8660254*abs(v.x)-0.5*abs(v.y)));
        let spike = exp(-d/max(0.00037,0.186*radius+0.014*gap));
        glint = spike * (1.0-smoothstep(0.029,0.194,gap))*halo;
    }
    // The opaque companion occults the disc. Its penumbra also dims
    // glare outside the silhouette, where the depth test cannot help.
    // Resolve solar limb darkening only when the disc spans several pixels.
    let radial = min(1.0,gap/apparent);
    let limb = sqrt(max(0.0,1.0-radial*radial));
    let photosphere = mix(1.0,0.5+0.75*limb,smoothstep(1.5,5.0,radius/width));
    let strength = 21.0*disk*photosphere + sky.zenith.w*sky.optical.w*(2.2*glint + halo*halo*4.2);
    return vec3f(1.0,0.946,0.825) * strength;
}

struct Air {
    scatter: vec3f,
    transmission: vec3f,
}

// Inverse Chapman approximation shared with sky.rs. An inward ray sees
// both halves of a grazing chord, minus the air behind the camera.
fn atmosphere(ray: vec3f, gap: f32) -> Air {
    let scale = sky.layers.x;
    let vacuum = Air(vec3f(0.0),vec3f(1.0));
    if scale <= 0.0 { return vacuum; }
    let radius = sky.weather.x;
    let altitude = max(0.0,sky.weather.y);
    let r = radius + altitude;
    let down = max(-ray.y,0.0);
    let radial = length(ray.xz);
    // Factored sagitta retains precision at the surface. Use the impact
    // parameter at interplanetary distances to avoid cancellation there.
    let height = max(0.0, select(altitude-r*down*down/(1.0+radial),
        r*radial-radius, down>0.72));
    if height > scale*18.0 { return vacuum; }

    let x = min(abs(ray.y),1.0);
    let curve = 0.63661977*scale;
    let outward = sky.horizon.a / (0.64*x + sqrt(0.1296*x*x + (1.0-x*x)*curve/r));
    var column = outward;
    var mu = sky.sun.y;
    if down > 0.0 {
        let half_path = exp(-height/scale)*sqrt((radius+height)/curve);
        column = max(outward,2.0*half_path-outward);
        // Exact normal at the tangent point. The Sun can still reach it
        // long after setting at the sub-observer point.
        let tangent = vec3f(ray.x*down,radial*radial,ray.z*down)/max(radial,0.000001);
        mu = dot(tangent,sky.sun.xyz);
    }
    let transmission = exp(-sky.optical.rgb*column);
    let cosine = clamp(dot(ray,sky.sun.xyz),-1.0,1.0);
    let phase = 0.78 + 0.22*cosine*cosine;
    // Sunlight incident at the scattering point can be quite different
    // from the fraction of the disc visible to the camera in space.
    var illumination = sky.optical.w;
    if altitude>scale*0.6 {
        var local = 1.0;
        if sky.occultor.w>0.0 {
            let point = (vec3f(0.0,1.0,0.0)+ray*down)*(r/radius);
            local = disc_light(rotate(sky.inverse,point),sky.occultor,sky.solar_disc);
        }
        illumination = mix(illumination,local,smoothstep(0.6,3.8,altitude/scale));
    }
    let eclipse = 0.05 + 0.95*illumination;
    let martian = sky.layers.w==2.0;
    let earth = sky.layers.w==0.0;

    // Upper air is illuminated after the ground below has gone dark.
    // Account for the depression of its horizon using the planet's radius.
    let lift = sqrt(2.0*(height + 0.65*scale)/radius);
    let day = smoothstep(-0.13,0.15,mu+lift);
    let twilight = exp(-abs(mu+0.32*lift)*11.0);
    let sunward = smoothstep(0.76,1.0,cosine);
    let sunset = select(vec3f(1.0,0.258,0.054),vec3f(0.23,0.52,1.0),martian);
    let tint = select(vec3f(0.81,0.47,0.21),vec3f(0.17,0.38,0.79),earth);
    let orbital = smoothstep(0.6,3.8,altitude/scale);
    let long_path = 1.0-exp(-0.142*max(0.0,column-1.0));
    let warm = twilight*(0.11+0.89*sunward)*exp(-height/(4.8*scale));
    let limb = mix(tint,sunset,warm)*(0.39+0.58*max(0.0,mu)+0.65*warm);
    // Preserve the terrain fog colour at the local horizon. The same
    // path becomes a thin, blue arc when viewed from the stratosphere.
    let haze = mix(sky.horizon.rgb,limb*day*eclipse,orbital);
    let scatter = (vec3f(1.0)-transmission)/(vec3f(1.0)-exp(-sky.optical.rgb));
    let molecular = sky.zenith.rgb * (1.55*scatter/(1.0+0.55*scatter)) * (phase*day*eclipse);
    let night = vec3f(0.0008,0.0017,0.0045)*(1.0-day)*min(column,1.0);
    var colour = mix(molecular+night,haze,long_path);

    // Forward aerosol lobe falls off faster with tangent altitude than
    // Rayleigh scattering. Upper-atmosphere sunsets retain a blue cap.
    let lobe = exp(-4.6*gap)*min(1.0,column);
    let aerosol = exp(-height/(scale*0.34)-10.8*gap);
    let beam = mix(vec3f(1.0,0.92,0.78),sunset,twilight);
    colour += beam*(0.34*lobe+0.76*aerosol)*day*eclipse;
    if earth && down>0.0 {
        // Weak oxygen airglow, concentrated near a 90 km tangent and
        // only visible on the unlit limb.
        let band = (height-90000.0)/12500.0;
        let glow = exp(-band*band)*smoothstep(0.0,0.07,down);
        colour += vec3f(0.0012,0.0074,0.0049)*glow*(1.0-day);
    }
    return Air(colour,transmission);
}

@fragment
fn fragment(in: VertexOutput) -> FragmentOutput {
    let ray = normalize(in.world_position.xyz-view.world_position);
    // Chord length stays stable across the subpixel solar disc at Neptune.
    let gap = length(ray-sky.sun.xyz);
    let footprint = max(length(dpdx(ray)),length(dpdy(ray)));
    let air = atmosphere(ray,gap);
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
        colour += sunlight(ray,gap,footprint)*(1.0-smoothstep(0.35,0.54,gap));
    }
    colour = colour*air.transmission+air.scatter;
    if sky.layers.y>0.0 {
        colour = high_cirrus(colour,ray);
    }
    var out: FragmentOutput;
    out.color=vec4f(colour,1.0);
    return out;
}
