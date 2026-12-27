// Sol forward pass. Atmosphere is evaluated only while descending onto a
// body with a sky. In vacuum the dome costs one catalogue fetch per pixel.
import bevy_pbr::render::{
    mesh_view_bindings::view,
    forward_io::{VertexOutput, FragmentOutput},
};

struct SkyUniform {
    sun: vec4f,
    horizon: vec4f,
    zenith: vec4f,
    weather: vec4f,
    layers: vec4f,
    limb: vec4f,
    inverse: vec4f,
    planets: array<vec4f,9>,
    sidereal: vec4f,
}
@group(constants::MATERIAL_BIND_GROUP) @binding(0) var stars: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var celestial_filter: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var banks: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var weather_filter: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(4) var<uniform> sky: SkyUniform;

fn rotate(q: vec4f, p: vec3f) -> vec3f {
    return p + 2.0 * cross(q.xyz, cross(q.xyz,p)+q.w*p);
}

fn star_hash(cell: vec3i) -> vec4f {
    let p = vec3u(cell);
    var h = (p.x * 0x27d4eb2du) ^ (p.y * 0x165667b1u) ^ (p.z * 0x9e3779b9u);
    h = (h ^ (h >> 15u)) * 0x85ebca6bu;
    h = (h ^ (h >> 13u)) * 0xc2b2ae35u;
    let a = h ^ (h >> 16u);
    let b = (a * 0x45d9f3bu) ^ (a >> 16u);
    let c = (b * 0x2c1b3c6du) ^ (b >> 15u);
    let d = (c * 0x297a2d39u) ^ (c >> 15u);
    return vec4f(
        f32(a & 0xffffu) / 65535.0,
        f32(b & 0xffffu) / 65535.0,
        f32(c & 0xffffu) / 65535.0,
        f32(d & 0xffffu) / 65535.0,
    );
}

// Crisp procedural point stars anchored in sidereal space so deep space
// stays sharp at any FOV without JPEG ringing around faint stars.
fn sharp_stars(p: vec3f, footprint: f32) -> vec3f {
    var acc = vec3f(0.0);
    let pixel = max(footprint, 0.00045);
    for (var layer = 0u; layer < 2u; layer += 1u) {
        let scale = select(175.0, 340.0, layer == 1u);
        let q = p * scale;
        let cell = vec3i(floor(q));
        let rnd = star_hash(cell + vec3i(i32(layer) * 97, -i32(layer) * 53, i32(layer) * 31));
        let threshold = select(0.955, 0.925, layer == 1u);
        if rnd.w > threshold {
            let center = normalize(vec3f(cell) + 0.18 + 0.64 * rnd.xyz);
            let dist = length(p - center) / pixel;
            let mag = pow((rnd.w - threshold) / (1.0 - threshold), 3.2);
            let core = exp(-dist * dist * 1.45);
            let temp = rnd.x;
            let tint = mix(
                mix(vec3f(0.68, 0.80, 1.0), vec3f(1.0, 0.98, 0.94), smoothstep(0.0, 0.55, temp)),
                vec3f(1.0, 0.74, 0.52),
                smoothstep(0.55, 1.0, temp),
            );
            let gain = select(1.45, 0.52, layer == 1u);
            acc += tint * (core * mag * gain);
        }
    }
    return acc;
}

fn catalogue(ray: vec3f, footprint: f32) -> vec3f {
    let p = rotate(sky.sidereal, ray);
    // Right ascension increases leftward. RA 0 is at the map centre.
    let uv = vec2f(0.5 + atan2(p.z,p.x)*0.159154943, 0.5-asin(clamp(p.y,-1.0,1.0))*0.318309886);
    let starlight = textureSampleLevel(stars,celestial_filter,uv,0.0).rgb;
    // Keep the unresolved Milky Way dim and put bright stars above white.
    return starlight * (0.137 + 2.14 * starlight)
        + sharp_stars(p, footprint)
        + vec3f(0.00017,0.00031,0.00063);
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
    let day = sky.zenith.w;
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

fn sunlight(ray: vec3f, gap: f32, footprint: f32, density: f32) -> vec3f {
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
    let twilight = (1.0-smoothstep(0.0,0.264,sky.sun.y))*density;
    let sunset = select(vec3f(1.0,0.372,0.089),vec3f(0.49,0.72,1.0),sky.layers.w==2.0);
    let tint = mix(vec3f(1.0,0.946,0.825),sunset,twilight);
    let strength = 21.0*disk + 3.2*glint + halo*halo*4.2;
    return tint * strength * (1.0-0.45*density);
}

// Optical depth of the grazing ray through the atmosphere below the pilot.
// Surface density at the eye alone would leave the sky black at 90 km.
// Factor 1-cos(theta) to preserve metre precision near the horizon.
fn lower_limb(ray: vec3f, gap: f32, density: f32, background: vec3f) -> vec3f {
    if sky.limb.a<=0.0 || ray.y>=0.18 { return background; }
    let down=max(0.0,-ray.y);
    let radial=sqrt(max(0.0,1.0-down*down));
    let altitude=sky.weather.y;
    let height=max(0.0,altitude-(sky.weather.x+altitude)*down*down/(1.0+radial));
    let falloff=exp(-height/(sky.layers.x*1.76));
    let path=1.0-smoothstep(-0.105,0.145,ray.y);
    let column=falloff*path*sky.limb.a*(1.0-smoothstep(0.075,0.56,density));
    if column<0.00001 { return background; }
    // Evaluate illumination at the horizon itself to let sunlit air remain
    // visible from the night side of the terminator.
    let tangent=normalize(vec3f(0.0,1.0,0.0)+ray*min(down,0.99));
    let mu=dot(tangent,sky.sun.xyz);
    let day=smoothstep(-0.12,0.13,mu+sqrt(2.0*height/sky.weather.x));
    let twilight=exp(-abs(mu)*11.0);
    let sunset=select(vec3f(1.0,0.285,0.093),vec3f(0.29,0.52,0.98),sky.layers.w==2.0);
    let hue=mix(sky.limb.rgb,sunset,twilight*0.83);
    let glow=0.53+0.26*falloff+0.61*exp(-5.0*gap);
    let haze=mix(hue,sky.horizon.rgb,0.35*falloff*sky.zenith.w);
    let light=haze*(glow*day+0.008);
    return background*(1.0-0.94*column)+light*column;
}

@fragment
fn fragment(in: VertexOutput) -> FragmentOutput {
    let ray = normalize(in.world_position.xyz-view.world_position);
    // Chord length stays stable across the subpixel solar disc at Neptune.
    let gap = length(ray-sky.sun.xyz);
    let footprint = max(length(dpdx(ray)),length(dpdy(ray)));
    let density = sky.horizon.a;
    var colour = vec3f(0.0);
    let day = sky.zenith.w;
    // Atmospheric path length is much larger near the horizon than at
    // the zenith. Fade low stars first and preserve dark-adapted night skies.
    let air_mass = density / sqrt(0.0038 + pow(max(ray.y,0.0),2.0));
    let visible_stars = exp(-air_mass*(0.13 + 29.0*day));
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
        colour += sunlight(ray,gap,footprint,density)*(1.0-smoothstep(0.35,0.54,gap));
    }
    colour = lower_limb(ray,gap,density,colour);
    if density > 0.00001 {
        let mu = max(ray.y,0.0);
        let cosine = clamp(dot(ray,sky.sun.xyz),-1.0,1.0);
        // Match the spectral column used for direct sunlight. A second,
        // shallower layer of aerosols gives the bright forward-scattering
        // aureole and disappears before the blue stratospheric arc.
        let tau = vec3f(0.07,0.13,0.28);
        let scattering = (vec3f(1.0)-exp(-tau*air_mass))/(vec3f(1.0)-exp(-tau));
        let phase = 0.78 + 0.22*cosine*cosine;
        let zenith = sky.zenith.rgb*phase*min(scattering,vec3f(1.48));
        let haze = 1.0-exp(-0.38*air_mass);
        let scatter = mix(zenith,sky.horizon.rgb*haze,exp(-3.9*mu));
        let aerosol = exp(-max(sky.weather.y,0.0)/(sky.layers.x*0.34));
        let forward = (0.56*density*exp(-gap*4.6)+0.8*aerosol*exp(-gap*10.8))*day;
        colour += scatter + mix(sky.horizon.rgb,vec3f(1.0,0.92,0.78),0.4)*forward;
        colour = high_cirrus(colour,ray);
    }
    var out: FragmentOutput;
    out.color=vec4f(colour,1.0);
    return out;
}
