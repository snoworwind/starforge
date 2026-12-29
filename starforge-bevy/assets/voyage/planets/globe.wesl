// One direct solar source, evaluated in body-fixed equatorial radii.
// Longitudes run east from +X towards -Z. North is +Y.
import bevy_pbr::render::{mesh_view_bindings::view,forward_io::{VertexOutput,FragmentOutput},};
import package::voyage::eclipse::disc_light;
struct Parameters {
    center_radius: vec4<f32>,
    inverse_spin: vec4<f32>,
    sun: vec4<f32>,
    air: vec4<f32>,
    shape: vec4<f32>,
    approach: vec4<f32>,
    occultor: vec4f,
    solar_disc: vec4f,
};
@group(constants::MATERIAL_BIND_GROUP) @binding(0) var albedo: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var surface_filter: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var fields: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var field_filter: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(4) var<uniform> body: Parameters;
@group(constants::MATERIAL_BIND_GROUP) @binding(5) var detail: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(6) var detail_filter: sampler;

fn local(v: vec3<f32>) -> vec3<f32> {
    let q=body.inverse_spin;
    return v+2.0*cross(q.xyz,cross(q.xyz,v)+q.w*v);
}
fn geographic(n:vec3<f32>) -> vec2<f32> {
    // Latitude remains resolved when the polar component rounds to ±1.
    let rho = length(n.xz);
    let lon = atan2(n.z,select(n.x,1.0,rho==0.0));
    return vec2f(0.5-lon*0.159154943,0.5-atan2(n.y,rho)*0.318309886);
}
fn exposure() -> f32 {
    // Meter each resolved disc independently while retaining real eclipses.
    return pow(max(body.sun.w,0.0),0.075)*smoothstep(0.0,0.00032,body.sun.w);
}
fn ring_coverage(r:f32,lod:f32,mu:f32) -> f32 {
    let t=(r-1.11)/(2.33-1.11);
    let light=textureSampleLevel(detail,detail_filter,vec2f(t,0.5),lod);
    let near=mix(light.r,light.g,saturate((mu-0.11)/0.14));
    let mid=mix(near,light.b,saturate((mu-0.25)*4.0));
    let transmitted=mix(mid,light.a,saturate((mu-0.5)*2.0));
    let edges=smoothstep(0.0,0.018,t)*(1.0-smoothstep(0.997,1.0,t));
    return (1.0-transmitted)*edges;
}
fn ring_light(p:vec3<f32>,to_eye:vec3<f32>,lod:f32) -> vec4<f32> {
    let l=body.sun.xyz;
    // Nonlinear transmission can pick out even a subpixel gap on the
    // unlit face, so widen just that filter footprint by half a mip.
    let sunward=smoothstep(-0.012,0.012,to_eye.y*l.y);
    let level=lod+0.5*(1.0-sunward);
    let belt=textureSampleLevel(fields,field_filter,vec2f((length(p)-1.11)/1.22,0.5),level);
    // Intersect the ray toward the Sun with the oblate planet.
    let axis=vec3<f32>(1.0,1.0/body.shape.y,1.0);
    let s=normalize(l*axis);
    let distance_to_axis=max(0.0,-dot(p,s));
    let nearest=p+s*distance_to_axis;
    // The Sun subtends ~0.001 rad at Saturn. Broaden the projected
    // penumbra by the footprint of the pixel on the ring plane.
    let width=min(0.08,0.00049*distance_to_axis+0.75*fwidth(length(nearest)));
    let visibility=smoothstep(1.0-width,1.0+width,length(nearest));
    let incidence=max(0.015,abs(l.y));
    let view_mu=max(abs(to_eye.y),0.11);
    let phase=dot(to_eye,l);
    let forward=pow(max(-phase,0.0),6.0);
    let tau=-log(max(0.001,1.0-belt.a));
    let coverage=ring_coverage(length(p),level,view_mu);
    // Opposite the Sun, the dense B ring self-shadows while its
    // translucent neighbours and gaps reveal forward-scattered ice.
    let reflection=(0.85+0.45*phase)*incidence/(incidence+view_mu);
    let transmission=exp(-1.19*tau/(incidence+view_mu))*(0.60+1.21*forward);
    let scatter=mix(transmission,reflection,sunward)*smoothstep(0.0,0.08,abs(l.y));
    let planetshine=(0.034+0.044*max(dot(p,l),0.0))/dot(p,p);
    let color=belt.rgb*exposure()*(planetshine*vec3f(1.0,0.89,0.74)+visibility*scatter);
    return vec4<f32>(color,coverage);
}

// Integrate an 8-step exponential-density chord outside the solid limb with
// wavelength-dependent solar path extinction for realistic sunset terminators.
fn limb(hit:vec3<f32>,eye:vec3<f32>) -> vec3<f32> {
    let ray=normalize(hit-eye);
    let closest=hit-dot(hit,ray)*ray;
    let r2=dot(closest,closest);
    if r2<0.99995 {return vec3<f32>(0.0);}
    let shell=1.0+body.air.a;
    let span=sqrt(max(0.0,shell*shell-r2));
    let sun=body.sun.xyz;
    let cos_theta=clamp(dot(ray,sun),-1.0,1.0);
    let phase=0.64+0.38*cos_theta*cos_theta;
    let mie=0.022/pow(max(0.065,1.57-1.49*cos_theta),1.5);
    // Martian dust scatters blue light close to the setting Sun. Away
    // from the solar direction the suspended dust stays orange.
    let sunset_hue=select(select(vec3f(1.05,0.28,0.065),body.air.rgb,body.shape.x>=7.0),
        mix(body.air.rgb,vec3f(0.23,0.52,1.16),smoothstep(0.65,1.0,cos_theta)),body.shape.x==4.0);
    var sum=vec3<f32>(0.0);
    for(var i=0;i<8;i++){
        let p=closest+ray*span*((f32(i)+0.5)/4.0-1.0);
        let height=max(0.0,length(p)-1.0);
        let h_norm=height/body.air.a;
        let density=exp(-5.4*h_norm);
        let mu=dot(p,sun);
        let horizon_lift=sqrt(height*2.0);
        let day=smoothstep(-0.032,0.105,mu+horizon_lift);
        let sunset=exp(-abs(mu+0.02)*11.5);
        let sun_opt=exp(-max(0.0,0.22-mu)*2.8*vec3<f32>(0.22,0.52,1.0));
        let hue=mix(body.air.rgb*sun_opt,sunset_hue,0.74*sunset);
        let aerosol=exp(-9.5*h_norm)*mie;
        sum+=density*(phase*hue+vec3<f32>(1.0,0.86,0.72)*aerosol)*day;
    }
    return sum*(span*0.202/sqrt(body.air.a))*exposure();
}

// Band-limiting weight so procedural octaves fade smoothly before Nyquist.
fn detail_fade(freq:f32, pixel_rad:f32) -> f32 {
    return 1.0 - smoothstep(0.16, 0.52, freq * pixel_rad);
}

// Four corners of one XY plane. Match terrain::hash including the
// signed-cell wrap so low-orbit ridges remain locked to the mesh below.
fn plane_hash(cell: vec3u) -> vec4f {
    let x = vec4u(cell.x)+vec4u(0,1,0,1);
    let y = vec4u(cell.y)+vec4u(0,0,1,1);
    var v = (x*0x32bd3663u) ^ (y*0x70eeca35u) ^ vec4u(cell.z*0x9e3779b9u);
    v = (v ^ (v>>vec4u(16u))) * 0x7feb352du;
    v = (v ^ (v>>vec4u(15u))) * 0x846ca68bu;
    return vec4f(v ^ (v>>vec4u(16u))) * (2.0/4294967295.0) - 1.0;
}

// XYZ is the analytic gradient, W the scalar. No neighbouring pixel
// differences at the limb, over the date line or through a camera cut.
fn rock_noise(p:vec3f) -> vec4f {
    let cell = vec3u(vec3i(floor(p)));
    let f = fract(p);
    let t = f*f*(3.0-2.0*f);
    let lo = plane_hash(cell);
    let hi = plane_hash(cell+vec3u(0,0,1));
    let layer = mix(lo,hi,t.z);
    let xy = mix(layer.xz,layer.yw,t.x);
    let dz = hi-lo;
    let side = mix(dz.xz,dz.yw,t.x);
    let grad = vec3f(mix(layer.y-layer.x,layer.w-layer.z,t.y),xy.y-xy.x,mix(side.x,side.y,t.y));
    return vec4f(grad*6.0*f*(1.0-f),mix(xy.x,xy.y,t.y));
}

fn ridge(p:vec3f, width:f32) -> vec4f {
    let r=rock_noise(p/width);
    // Round the crest over a small fraction of a cell. The derivative
    // of abs() would flip from +1 to -1 within a single pixel.
    return vec4f(-clamp(r.w*6.0,-1.0,1.0)*r.xyz,(0.46-abs(r.w))*width);
}

// B and A hold the low and high bytes of the biased signed height.
// Interpolate in float to avoid 256 m terraces on filtering hardware
// with 8-bit UNORM precision. The guard column wraps longitude 180.
fn earth_dem_sample(uv:vec2f,size:vec2f) -> vec3f {
    let coord=uv*size+0.5;
    let cell=clamp(vec2i(floor(coord)),vec2i(0,0),vec2i(size));
    let f=fract(coord);
    let h00=dot(textureLoad(fields,cell,0).ba,vec2f(255.0,65280.0))-32768.0;
    let h10=dot(textureLoad(fields,cell+vec2i(1,0),0).ba,vec2f(255.0,65280.0))-32768.0;
    let h01=dot(textureLoad(fields,cell+vec2i(0,1),0).ba,vec2f(255.0,65280.0))-32768.0;
    let h11=dot(textureLoad(fields,cell+vec2i(1,1),0).ba,vec2f(255.0,65280.0))-32768.0;
    let north=mix(h00,h10,f.x);
    let south=mix(h01,h11,f.x);
    let h=mix(north,south,f.y);
    let dh_x=mix(h10-h00,h11-h01,f.y);
    let dh_y=mix(h01-h00,h11-h10,f.x);
    return vec3f(h,dh_x,dh_y);
}

fn regional(uv:vec2f, n:vec3f, source:vec3f, water:vec3f, ocean:f32, h:f32, footprint:f32) -> vec4f {
    // Trust the higher-resolution Blue Marble bathymetry until the
    // procedural shoreline resolves. Avoid tracing land under the sea.
    let coastal=1.0-smoothstep(65.0,400.0,footprint);
    // The landing survey saturates offshore at -96 m. Stop the shallow
    // tint just before that floor so open water skips all terrain noise.
    if ocean>0.99 && (coastal<=0.0 || h<=-95.0) { return vec4f(water,1.0); }
    // Integrally repeating, fixed to the crust. Suppress subpixel bands
    // in oblique views rather than adding high-frequency sparkle at the limb.
    let fine=detail_fade(1.0/870.0,footprint);
    let region=uv*vec2f(126.0,63.0)+n.xz*vec2f(9.2,5.3);
    let folds=textureSampleLevel(detail,detail_filter,region,0.0).rgb-vec3f(0.5);
    var grain=0.0;
    if fine>0.0 {
        let veins=textureSampleLevel(detail,detail_filter,region*6.0+folds.rg*0.13,0.0);
        grain=(veins.g+veins.b-1.0)*fine;
    }
    let rock=folds.g*0.62+folds.x*0.39+grain*0.39;
    let p=n*6371000.0;
    let mountain=clamp(abs(h)/2100.0,0.1,1.5);
    let hills=smoothstep(0.0,520.0,h)*min(1.6,0.42+max(h,0.0)/2100.0);
    let fine_ridge=detail_fade(1.0/216.0,footprint);
    let hills_weight=detail_fade(1.0/4200.0,footprint);
    var ridges=vec4f(0.0);
    if hills_weight>0.0 { ridges=ridge(p,4200.0)*(0.29*hills_weight); }
    if fine>0.0 { ridges+=ridge(p,870.0)*(0.24*fine); }
    if fine_ridge>0.0 { ridges+=ridge(p,216.0)*(0.16*fine_ridge); }
    let plateau=rock_noise(p/5870.0)*detail_fade(1.0/5870.0,footprint);
    let relief=h+min(1.0,abs(h)/80.0)*(mountain*ridges.w+238.0*hills*plateau.w)
        +rock*max(0.0,90.0-abs(h)*0.36);
    let shore=1.0-smoothstep(-18.0,16.0,relief);
    let local_sea=mix(ocean,shore,coastal);
    let woods=mix(vec3f(0.026,0.060,0.016),vec3f(0.120,0.133,0.048),
        smoothstep(-0.39,0.50,rock));
    let snow=smoothstep(3340.0,4490.0,relief+2200.0*pow(abs(n.y),4.0));
    let crust=mix(woods,vec3f(0.139,0.116,0.101),smoothstep(850.0,2150.0,relief));
    let soil=mix(crust,vec3f(0.78,0.82,0.88),snow);
    let original_land=source*(1.0+0.50*rock);
    let gradient=ridges.xyz*mountain+plateau.xyz*(hills*238.0/5870.0);
    let tangent=gradient-n*dot(n,gradient);
    let hillshade=dot(normalize(n-1.7*tangent),body.sun.xyz)-dot(n,body.sun.xyz);
    let relief_light=clamp(1.0+1.6*hillshade+grain*0.32,0.37,1.6);
    let land=mix(soil,original_land,(1.0-ocean)*0.52)*(1.0+rock*0.51)*relief_light;
    let shallow=coastal*(1.0-smoothstep(4.0,95.0,-min(h,relief)));
    let offshore=mix(water,vec3f(0.025,0.143,0.164),shallow);
    return vec4f(mix(land,offshore,local_sea),local_sea);
}

// The Moon has no local weather pass. Recover the same periodic 64³
// turbulence as low_clouds.wesl from the eight by eight slices in banks.a.
// Each 128 px tile has a one-texel wrap border. Repeat also wraps slice 63.
fn weather_slice(uv: vec2f, z: f32) -> f32 {
    let origin = vec2f(fract(z/8.0),floor(z/8.0)/8.0);
    return textureSampleLevel(detail,detail_filter,origin+uv,0.0).a;
}

fn weather_noise(p: vec3f) -> f32 {
    let uv = (fract(p.xy)*64.0+1.0)/1024.0;
    let z = p.z*64.0-0.5;
    let first = floor(z);
    return mix(weather_slice(uv,first),weather_slice(uv,first+1.0),fract(z))-0.5;
}

// At lunar distances only the synoptic band of humidity() resolves.
// Retain the same rotating frame, wind, jet shear and latitude belts.
fn earth_moisture(n: vec3f, lod: f32) -> f32 {
    let globe = n*(6371000.0/215000.0);
    let drift = vec3f(1.,0.,-1.)*fract(body.approach.w/420000.0);
    let basin = weather_noise(globe.zxy/24.6+drift);
    let jet = vec3f(n.z,0.0,-n.x);
    let wave = n + jet*(0.28*basin);
    let field = wave*vec3f(0.97,1.57,0.97)+vec3f(-0.18,0.36,0.26)*basin;
    let tilted = mat3x3f(vec3f(2.,1.,-2.), vec3f(-2.,2.,-1.), vec3f(1.,2.,2.))*field/3.0;
    let front = weather_noise(tilted+drift);
    let latitude = abs(n.y+0.12*basin);
    let tropics = 1.0-smoothstep(0.03,0.19,latitude);
    let desert = 1.0-smoothstep(0.015,0.19,abs(latitude-0.43));
    let storm_track = 1.0-smoothstep(0.03,0.27,abs(latitude-0.76));
    let ridge = 1.0-smoothstep(0.01,0.21,abs(front-0.09));
    let bias = 0.31*basin + 0.31*front + 0.15*ridge - 0.068
        + 0.041*tropics - 0.052*desert + 0.021*storm_track;

    let q = (globe + vec3f(1.28,0.31,-1.07)*basin
        + vec3f(3.3,-2.8,0.96)*front + jet*(4.5*basin))*0.193;
    let wind = vec2f(body.approach.y-1.0,fract(body.approach.w/112000.0))+0.52;
    let weight = smoothstep(vec3f(0.21),vec3f(0.92),abs(n));
    let syn = (weight.x*textureSampleLevel(detail,detail_filter,q.zy+wind,lod-2.37).rg
        + weight.y*textureSampleLevel(detail,detail_filter,q.xz+wind,lod-2.37).rg
        + weight.z*textureSampleLevel(detail,detail_filter,q.xy+wind,lod-2.37).rg)
        / (weight.x+weight.y+weight.z);
    let high = 1.0-0.63*smoothstep(2.8,7.8,lod);
    return 0.48-0.545+high*(syn.x-0.48+0.052*(syn.y-0.5))+bias;
}

// Integrate one unresolved column in linear light. Follow the sight line
// out to 7,227 m, 38% of the way down the deck, including at the limb.
fn earth_weather(norm: vec3f, v: vec3f, pixel_rad: f32, cos_eye: f32, dx:vec2f, dy:vec2f) -> vec4f {
    let n = normalize(norm+v*(sqrt(cos_eye*cos_eye+0.00227)-cos_eye));
    // Convert the geographic Jacobian to projected area on the unit
    // sphere, bounded by the Cartesian footprint at either pole.
    let area = abs(dx.x*dy.y-dx.y*dy.x)*(19.73921*length(norm.xz)*cos_eye);
    let pixels = clamp(sqrt(area),pixel_rad*max(0.15,cos_eye),pixel_rad);
    let lod = max(5.8,log2(pixels*(6371000.0/215000.0*1024.0)));
    // Suppress shimmer on small discs. The unresolved limit preserves
    // mean coverage and coverage-weighted brightness of the same field.
    let blur = smoothstep(0.015,0.113,sqrt(pixel_rad*pixels));
    var coverage = 0.344;
    if blur<1.0 {
        let wet = earth_moisture(n,lod);
        coverage = mix(smoothstep(-0.115,0.179,wet),coverage,blur);
    }
    let optical = min(12.39,2.921/max(0.001,dot(n,v)));
    let opacity = coverage*(1.0-exp(-optical));
    let mu = dot(n,body.sun.xyz);
    let cosine = clamp(-dot(v,body.sun.xyz),-1.0,1.0);
    let phase = 0.74+0.15*cosine*cosine+1.63*pow(max(cosine,0.0),12.0);
    let daylight = smoothstep(-0.049,0.063,mu+0.02926);
    let dusk = vec3f(1.3,0.49,0.185);
    let ambient = vec3f(0.215,0.295,0.425);
    let direct = mix(dusk,vec3f(1.15,1.09,0.99),smoothstep(-0.013,0.29,mu));
    let beam = direct*(daylight*(0.34+0.66*smoothstep(-0.02,0.27,mu)));
    let skylight = ambient*(0.013+0.987*daylight);
    let twilight = exp(-abs(mu+0.01)*11.0)*smoothstep(0.76,1.0,cosine);
    let tint = mix(ambient*vec3f(0.80,1.26,1.72),dusk,twilight);
    let haze = tint*(0.005+daylight*(0.39+0.58*max(mu,0.0)));
    let lit = skylight*0.68+beam*phase*(0.36+0.46*mix(coverage,0.64,blur));
    return vec4f(mix(lit,haze,0.12169),opacity);
}

fn earth(
    n:vec3<f32>,
    v:vec3<f32>,
    uv:vec2<f32>,
    dx:vec2<f32>,
    dy:vec2<f32>,
    pixel_rad:f32,
) -> vec3<f32> {
    let l=body.sun.xyz;
    let mu=dot(n,l);
    let cos_eye=max(dot(n,v),0.0);
    let day=smoothstep(-0.055,0.075,mu);
    let info=textureSampleGrad(fields,field_filter,uv,dx,dy);
    // Reconstruct a waterline from the supersampled coastline coverage.
    // At orbit retain the averaged mask. Up close narrow the filter to
    // the projected pixel, without turning small islands into hard steps.
    let texels=vec2f(textureDimensions(fields));
    let footprint=max(length(dx*texels),length(dy*texels));
    let edge=clamp(0.68*footprint,0.035,0.5);
    let coast=1.0-smoothstep(0.23,0.82,footprint);
    let coverage=mix(info.r,smoothstep(0.5-edge,0.5+edge,info.r),coast);
    var sea=1.0-coverage;
    // Open ocean uses broad bathymetric colour. Filter the compressed
    // source before magnification, independently of the coastline mask.
    let ocean_filter=smoothstep(0.42,0.98,1.0-info.r);
    let width=max(1.0,2.35*ocean_filter/max(0.0001,footprint));
    let ground=textureSampleGrad(albedo,surface_filter,uv,dx*width,dy*width).rgb;
    let night=1.0-smoothstep(-0.24,-0.02,mu);
    let approach=body.approach.x*smoothstep(0.038,0.42,cos_eye);

    // Keep distant open water free of DEM reads.
    var dem=vec3f(0.0);
    var land_n=n;
    var micro_val=0.0;
    let land_frac=1.0-sea;
    // BA fits a 2:1 grid between the duplicated polar rows. Unlike the
    // coverage channels it also has a wrapping column at either end.
    let dem_size=vec2f(2.0,1.0)*(texels.y-2.0);
    // Packed height bytes have no usable mip chain. Fade their lighting
    // gradients as the projected footprint crosses multiple cells, but
    // retain the physical heights used for shoreline and snow placement.
    let slope_weight=1.0-smoothstep(0.55,1.85,footprint);
    let needs_region=approach>0.0 && (sea<=0.99 || pixel_rad*6371000.0<400.0);
    if needs_region || (land_frac>0.01 && day>0.001 && slope_weight>0.0) {
        dem=earth_dem_sample(uv,dem_size);
    }
    let h=dem.x;
    if land_frac>0.01 && day>0.001 {
        let east=normalize(vec3<f32>(n.z,0.0,-n.x)+vec3<f32>(0.0,0.000001,0.0));
        let north=cross(n,east);
        let cos_lat=max(0.12,sqrt(max(0.0,1.0-n.y*n.y)));
        let dem_scale=dem_size.x/(6.283185307*6371000.0);
        let dem_slope=(east*(dem.y/cos_lat)*dem_scale + north*(-dem.z)*dem_scale)*land_frac*slope_weight;

        var micro_grad=vec3f(0.0);
        let w1=detail_fade(240.0,pixel_rad);
        let w2=detail_fade(850.0,pixel_rad);
        let w3=detail_fade(2600.0,pixel_rad);
        if w1>0.01 {
            // A continuous derivative prevents faceted, alternating
            // black/white cells on sunlit desert plains at dawn.
            let r1=rock_noise(n*240.0);
            micro_grad+=r1.xyz*w1*0.10;
            micro_val+=r1.w*w1*0.08;
        }
        if w2>0.01 {
            let n2=rock_noise(n*850.0);
            micro_grad+=n2.xyz*w2*0.14;
            micro_val+=n2.w*w2*0.10;
        }
        if w3>0.01 {
            let n3=rock_noise(n*2600.0);
            micro_grad+=n3.xyz*w3*0.09;
            micro_val+=n3.w*w3*0.08;
        }
        let micro_tan=(micro_grad-n*dot(n,micro_grad))*land_frac;
        let relief_boost=0.08+0.54*slope_weight*smoothstep(420.0,2800.0,h)
            +0.28*smoothstep(0.007,0.045,length(dem_slope));
        let normal_delta=dem_slope*2.2+micro_tan*relief_boost;
        land_n=normalize(n-normal_delta*(1.0-approach*0.75));
    }

    // Restrict wave noise and both specular lobes to the visible glint.
    // Even the wider lobe is below 0.00001 outside this cone.
    var glint=0.0;
    if sea>0.01 && day>0.001 && dot(reflect(-l,n),v)>0.62 {
        var sea_n=n;
        let wave_w=detail_fade(950.0,pixel_rad);
        if wave_w>0.01 {
            let wn=rock_noise(n*950.0+vec3f(body.shape.z*0.015,0.0,0.0)).xyz;
            sea_n=normalize(n+(wn-n*dot(n,wn))*(0.018*wave_w));
        }
        let flash=clamp(dot(reflect(-l,sea_n),v),0.0,1.0);
        let fresnel=0.021+0.979*pow(max(0.0,1.0-cos_eye),5.0);
        glint=(pow(flash,225.0)*17.0+pow(flash,35.0)*1.85)*fresnel;
    }
    let sun_cos=max(0.0,dot(mix(land_n,n,sea),l));
    let sharpened_ground=ground*(1.0+clamp(micro_val,-0.22,0.24)*land_frac*(1.0-body.approach.x*0.7));
    // The colour photo contains a coarser, bilinearly blended beach.
    // Separate the two pigments before composing the reconstructed edge.
    let coastal_band=coast*(1.0-abs(2.0*info.r-1.0));
    let dry=mix(sharpened_ground*1.24,vec3f(0.215,0.161,0.08),coastal_band*0.72);
    let blue=min(ground*vec3f(0.53,0.84,0.54),vec3f(0.019,0.077,0.124))+vec3f(0.002,0.014,0.035);
    let shelf=mix(vec3f(0.002,0.013,0.04),vec3f(0.009,0.074,0.123),smoothstep(0.009,0.072,ground.g));
    let water=mix(mix(blue,shelf,approach*0.80),vec3f(0.015,0.095,0.118),coastal_band);
    var clear=mix(dry,water,sea);
    if approach>0.0 {
        let region=regional(uv,n,dry,water,sea,h,pixel_rad*6371000.0);
        clear=mix(clear,region.rgb,approach);
        sea=mix(sea,region.a,approach);
    }
    let diffuse=clear*(0.066+sun_cos*1.37)+vec3<f32>(1.0,0.92,0.78)*glint*sea*(1.0-0.86*approach);
    let solar_path=1.0/(max(0.0,mu)+0.048)-0.95;
    let view_path=1.0/(cos_eye+0.065)-0.93;
    let rayleigh=vec3<f32>(0.032,0.078,0.174);
    let transmission=exp(-rayleigh*(solar_path+view_path));
    let haze=vec3<f32>(1.0)-exp(-rayleigh*view_path);
    let twilight=exp(-13.0*abs(mu));
    let scattering=mix(body.air.rgb,vec3<f32>(1.28,0.39,0.08),twilight*0.88);
    // Long solar paths redden the lower air column while the highest
    // layers still see daylight on the dark side of the terminator.
    let twilight_sky=mix(vec3f(0.045,0.104,0.29),vec3f(1.0,0.275,0.063),smoothstep(-0.12,0.025,mu));
    let slant_sun=smoothstep(0.04,1.0,-dot(v,l));
    let dusk=twilight_sky*(twilight*smoothstep(-0.2,-0.025,mu)
        *(0.012+0.084*(1.0-cos_eye))*(0.36+0.64*slant_sun));
    // Oxygen airglow and the polar auroral oval.
    let slant=1.0/sqrt(cos_eye*cos_eye+0.028);
    let airglow=vec3<f32>(0.00038,0.00157,0.00133)*night*slant;
    var aurora=vec3<f32>(0.0);
    if night>0.001 {
        let mag_pole=normalize(vec3<f32>(0.15,0.97,0.18));
        let mag_lat=abs(dot(n,mag_pole));
        if mag_lat>0.78 && mag_lat<0.996 {
            // Advect folds along magnetic parallels, without a longitude
            // seam. Red oxygen emission peaks above the green curtain.
            let poleward=cross(mag_pole,n);
            let phase=body.shape.z*0.023;
            let drift=poleward*sin(phase)+cross(mag_pole,poleward)*(cos(phase)-1.0);
            let warped=n+drift;
            let folds=rock_noise(warped*17.0).w;
            let arc=(mag_lat-0.929+0.026*folds);
            let width_a=max(0.008,pixel_rad*0.54);
            let green=exp(-arc*arc/(width_a*width_a))*(0.008/width_a);
            let red=exp(-pow(abs(arc-0.012)/0.024,2.0));
            let filaments=rock_noise(warped*145.0).w*detail_fade(145.0,pixel_rad);
            let pulse=clamp(0.67+folds*0.57+filaments*0.48,0.0,1.4);
            aurora=(vec3f(0.05,1.0,0.45)*green+vec3f(0.27,0.039,0.095)*red)
                *(pulse*night*min(slant,3.4)*0.009);
        }
    }
    let ground_light=airglow+aurora+clear*0.002+(diffuse*transmission*day+dusk
        +haze*scattering*(0.21+0.72*max(0.0,mu))*smoothstep(-0.16,0.064,mu))*exposure();
    // A local observer already sees the full volumetric pass.
    if body.approach.y<=0.0 { return ground_light; }
    let cloud=earth_weather(n,v,pixel_rad,cos_eye,dx,dy);
    return mix(ground_light,cloud.rgb,cloud.a);
}

fn surface(
    n:vec3<f32>,
    normal:vec3<f32>,
    v:vec3<f32>,
    coords:vec2<f32>,
    dx:vec2<f32>,
    dy:vec2<f32>,
    pixel_rad:f32,
) -> vec3<f32> {
    let index=i32(body.shape.x);
    let l=body.sun.xyz;
    let mu=dot(normal,l);
    let cos_eye=max(dot(normal,v),0.0);
    var uv=coords;
    if index>=5 || index==1 {
        // Small latitude-dependent shears preserve the measured storm belts.
        let shear=sin(n.y*29.0)*sin(body.shape.z*0.006);
        uv.x+=0.0017*shear;
    }
    if index==2 {return earth(n,v,uv,dx,dy,pixel_rad);}
    let day=smoothstep(-0.041,0.037,mu);
    // Advect the entire cloud profile with the large-scale flow before
    // sampling the atlas. Work in body space to avoid longitude seams.
    var eddy=vec4f(0.0);
    var flow=vec3f(0.0);
    var spot=0.0;
    if (index>=5 || index==1) && day>0.001 {
        let drift=sin(body.shape.z*0.0018+n.y*14.0)*0.014;
        flow=vec3f(n.x-drift*n.z,n.y*2.7,n.z+drift*n.x);
        let resolved=detail_fade(27.0,pixel_rad);
        if resolved>0.01 {
            eddy=rock_noise(flow*10.0)*resolved;
            if index>=6 {
                uv.y+=0.003*eddy.w*(1.0-abs(n.y));
            }
        }
        // Wind only the resolved filaments. Keep the two storm centres
        // and their measured pigments on the sampled atlas.
        if index==5 || index==8 {
            let red=index==5;
            let center=select(vec2f(0.419,0.602),vec2f(0.361111,0.622222),red);
            let p=(uv-center)*select(vec2f(24.0,27.0),vec2f(39.0,24.0),red);
            let r=length(p);
            spot=1.0-smoothstep(0.50,1.25,r);
            if r<1.5 {
                // Smooth differential rotation through 2 atan(t). The
                // broad pressure field breaks the symmetry of the wake.
                let t=1.08*(1.0-smoothstep(0.0,1.30,r+0.18*eddy.w));
                let offset=(vec2f(p.y,-p.x)-t*p)*(2.0*t/(1.0+t*t));
                flow+=select(vec3f(0.120*offset.x,-0.300*offset.y,-0.216*offset.x),
                    vec3f(0.115*offset.x,-0.35*offset.y,-0.096*offset.x),red);
            }
        }
    }
    let atlas=textureSampleGrad(albedo,surface_filter,uv,dx,dy);
    let base=atlas.rgb;
    var diffuse=max(0.0,mu);
    var soil=base;
    let direct=exposure();
    var sunlight=direct;
    if (index==0 || index==3 || index==4) && day>0.001 {
        let relief_map=textureSampleGrad(fields,field_filter,uv,dx,dy);
        let slope=(relief_map.rg*255.0-128.0)/240.0;
        let east=normalize(vec3<f32>(n.z,0.0,-n.x)+vec3<f32>(0.0,0.000001,0.0));
        let north=cross(n,east);

        // Multi-octave band-limited procedural crater rims, ridges & regolith micro-grain
        // evaluated only on the sunlit hemisphere for peak GPU efficiency.
        var proc_grad=vec3f(0.0);
        var proc_val=0.0;
        let w1=detail_fade(220.0,pixel_rad);
        let w2=detail_fade(790.0,pixel_rad);
        let w3=detail_fade(2400.0,pixel_rad);
        if w1>0.01 {
            let r1=rock_noise(n*220.0);
            proc_grad+=r1.xyz*w1*0.09;
            proc_val+=r1.w*w1*0.09;
        }
        if w2>0.01 {
            let n2=rock_noise(n*790.0);
            proc_grad+=n2.xyz*w2*0.19;
            proc_val+=n2.w*w2*0.10;
        }
        if w3>0.01 {
            let n3=rock_noise(n*2400.0);
            proc_grad+=n3.xyz*w3*0.13;
            proc_val+=n3.w*w3*0.08;
        }
        let proc_tan=proc_grad-normal*dot(normal,proc_grad);
        // Preserve the measured crater floors at low sun angles. Let the
        // micro-relief concentrate on broken slopes, not on level plains.
        let broken=0.035+0.15*smoothstep(0.012,0.096,length(slope));
        let bump=normalize(normal-1.95*(east*slope.x+north*slope.y)-proc_tan*broken);
        // Compare the solar elevation with the horizon stored in BA.
        // Ease back to unoccluded lighting for north-south illumination.
        let azimuth=dot(l,east);
        let rise=select(relief_map.a,relief_map.b,azimuth>=0.0)*0.5;
        let shadow=1.0-abs(azimuth)*(1.0-smoothstep(-0.013,0.019,mu-rise*abs(azimuth)));
        let relief=max(0.0,dot(bump,l))*day*shadow;
        // Lommel-Seeliger scattering for particulate, airless regolith.
        let regolith=relief/(relief+cos_eye+0.022);
        diffuse=mix(relief,regolith,select(0.66,0.24,index==4));
        soil*=1.0+clamp(proc_val,-0.20,0.22);
        if index==4 {
            soil*=vec3<f32>(1.19,0.88,0.81);
            let polar=smoothstep(0.92,0.97,abs(n.y));
            soil=mix(soil,vec3<f32>(0.86,0.84,0.82),polar*0.28);
        } else if index==0 {
            soil*=vec3<f32>(1.09,1.03,0.94);
        }
    } else if index==4 {
        soil*=vec3<f32>(1.19,0.88,0.81);
    } else if index==0 {
        soil*=vec3<f32>(1.09,1.03,0.94);
    }
    if index==6 && day>0.001 && abs(l.y)>0.0001 {
        let p=n*vec3<f32>(1.0,body.shape.y,1.0);
        let t=-p.y/l.y;
        if t>0.0 {
            let crossing=length(p+l*t);
            if crossing>1.10 && crossing<2.34 {
                // Project the pixel onto the ring plane along the sun ray.
                // The shadow footprint stretches at equinox, independent
                // of the globe's longitude seam or albedo resolution.
                let width=max(0.00048,(pixel_rad+0.00095*t)/max(abs(l.y),0.015));
                let coverage=ring_coverage(crossing,log2(width*3357.0),abs(l.y));
                sunlight*=1.0-0.90*coverage;
            }
        }
    }
    if index==1 {
        // Sulfuric acid clouds lose blue light along long slant paths.
        soil=base*vec3<f32>(0.78,0.70,0.57);
    }
    if index==5 {
        // Preserve the atlas' bright ammonia zones while giving the deeper
        // belts a warmer, darker response. The measured vortex is centred
        // at the same -22°, -50° landmark used by the navigation chart.
        let luma=dot(base,vec3<f32>(0.27,0.64,0.09));
        let belts=1.0-smoothstep(0.20,0.79,luma);
        // The blue-grey cyclones at the poles sit outside the warm belts.
        let polar=smoothstep(0.82,0.97,abs(n.y));
        let deep=mix(vec3f(0.78,0.46,0.35),vec3f(0.57,0.64,0.77),polar);
        soil=mix(vec3f(luma),base,1.24)*mix(vec3f(0.84,0.82,0.83),deep,belts);
        soil*=mix(vec3<f32>(1.0),vec3<f32>(1.18,0.49,0.37),spot);
    }
    // Band widths follow the projected north-south stretch. Use the
    // gradient of the large eddies to fold fine filaments along the flow.
    if (index>=5 || index==1) && day>0.001 {
        let span=pixel_rad*(1.0+0.50*spot);
        let wc1=detail_fade(119.0,span);
        let wc2=detail_fade(475.0,span);
        var cloud=eddy*0.18;
        if wc1>0.01 {
            var curl=vec3f(-eddy.y,eddy.x*n.z-eddy.z*n.x,eddy.y)*0.017;
            if index>=5 {
                curl=cross(n,eddy.xyz)*0.017;
                curl.y+=eddy.w*0.025;
            }
            let wisp=rock_noise((flow+curl)*44.0);
            cloud+=wisp*wc1*select(0.53,0.68,index>=5);
            if wc2>0.01 {
                var fine=flow+curl+wisp.xyz*0.004;
                if index>=5 {
                    // Anchor the smallest wisps to the body so winding
                    // cannot stretch them into concentric hairlines.
                    fine=n*vec3f(1.0,2.7,1.0)+curl*0.45+cross(n,wisp.xyz)*0.002;
                    // Rotate about (1,1,1) by half a turn to keep the grid
                    // off the equator. Its own inverse restores the slope.
                    fine=dot(fine,vec3f(2.0/3.0))-fine;
                }
                var grain=rock_noise(fine*176.0);
                if index>=5 {
                    grain=vec4f(dot(grain.xyz,vec3f(2.0/3.0))-grain.xyz,grain.w);
                }
                cloud+=grain*wc2*select(0.38,0.66,index>=5);
            }
        }
        let zone=atlas.a-0.5;
        if index==6 {
            // Darker high-latitude haze. The northern jet is hexagonal
            // around 78° N, with a round cyclone inside the wave.
            let pole=smoothstep(0.57,0.99,abs(n.y));
            soil*=mix(vec3f(0.91,0.81,0.71),vec3f(0.39,0.51,0.66),pole);
            soil*=1.0+vec3f(0.64,0.84,0.96)*zone;
            if n.y>0.94 {
                let q=abs(n.xz);
                let hex=max(q.x,dot(q,vec2f(0.5,0.8660254)));
                let radius=mix(length(q),hex,0.76)+0.013*cloud.w+0.009*eddy.w;
                let feather=0.016+pixel_rad;
                let eye=1.0-smoothstep(0.006,0.051+pixel_rad,length(q));
                let jet=1.0-smoothstep(0.19-feather,0.19+feather,radius);
                let edge=1.0-smoothstep(0.0,feather,abs(radius-0.21));
                let wall=0.56*eye*(1.0-eye);
                soil*=mix(vec3f(1.0),vec3f(0.52,0.73,0.81),jet)*(1.0+0.23*edge-0.66*eye+wall);
            }
        } else if index==7 {
            // Bright summer haze cap above the methane bands.
            let cap=smoothstep(0.61,0.78,n.y+0.012*eddy.w);
            soil*=mix(vec3f(0.64,1.05,1.14),vec3f(1.23,1.42,1.44),cap);
            soil*=1.0+zone*0.40+vec3f(0.49,0.26,0.14)*cap*(1.0-cap);
        } else if index==8 {
            soil*=vec3f(0.59,0.84,1.0)*(1.0+zone*0.66);
            // Keep the methane wisps over the measured bright clouds,
            // leaving the dark vortex mostly clear.
            let high=0.15+0.85*smoothstep(0.13,0.30,base.r);
            let patches=high*smoothstep(0.34,1.1,cloud.w+0.23*eddy.w+0.68*zone);
            soil+=vec3f(0.13,0.15,0.16)*patches;
        }
        let strength=select(0.45,1.0,index==5 || index==6 || index==8)+0.42*spot;
        let contrast=select(vec3f(0.20),vec3f(0.27,0.32,0.40),index==5);
        soil*=1.0+contrast*strength*cloud.w;
        let cloud_tan=cloud.xyz-normal*dot(normal,cloud.xyz);
        let cloud_n=normalize(normal-cloud_tan*(0.027*strength));
        diffuse=max(0.0,dot(cloud_n,l))*day;
        if index>=5 {
            // Limb darkening in the thick cloud decks.
            diffuse*=0.51+0.49*cos_eye;
        }
    }
    let shade=diffuse*1.35+day*select(0.012,0.056,index>=5 || index==1);
    let twilight=exp(-12.0*abs(mu))*select(0.0,1.0,index==4);
    let forward=smoothstep(0.65,1.0,dot(-v,l));
    let air_hue=mix(body.air.rgb,vec3<f32>(0.23,0.52,1.16),twilight*forward);
    let air=air_hue*pow(max(0.0,1.0-cos_eye),3.2)*smoothstep(-0.081,0.17,mu);
    let rim=select(0.24,0.48,index==4);
    var indirect=vec3f(0.0);
    if index==6 {
        // Ring-shine reaches the winter hemisphere only by transmission.
        // The annulus fills most of the sky at low to middle latitudes.
        let latitude=abs(n.y);
        let belt=latitude*(1.0-latitude)*(1.0-latitude);
        let side=0.33+0.67*smoothstep(-0.018,0.018,n.y*l.y);
        indirect=base*vec3f(1.0,0.91,0.82)*belt*side*abs(l.y)*0.55*direct;
    }
    let ambient=select(soil,base,index>=5)*0.0022;
    return max(indirect+ambient+(soil*shade+air*rim)*sunlight,vec3<f32>(0.0));
}

@fragment
fn fragment(in:VertexOutput) -> FragmentOutput {
    var out:FragmentOutput;
    let eye=local(view.world_position-body.center_radius.xyz)/body.center_radius.w;
    let normal=normalize(local(in.world_normal));
    let scale=vec3<f32>(1.0,body.shape.y,1.0);
    var n=normalize(normal*scale);
    if body.shape.w<0.5 && body.approach.x>0.95 && body.approach.w>1.000001 {
        let v=normalize(eye-n);
        let mu=max(0.0,dot(n,v));
        let r=body.approach.w;
        n=normalize(n+v*(sqrt(mu*mu+(r-1.0)*(r+1.0))-mu));
    }
    let uv=geographic(n);
    // Fold screen-space longitude differences across the date line before
    // computing gradients and footprints. Both source images repeat on U.
    var dx=dpdx(uv);
    var dy=dpdy(uv);
    dx.x-=round(dx.x);
    dy.x-=round(dy.x);
    let pixel_rad=max(0.0000001,max(length(dpdx(n)),length(dpdy(n))));
    let ring_lod=log2(max(1.0,fwidth(length(in.uv))*3357.0));
    if body.shape.w>1.5 {
        let p=vec3<f32>(in.uv.x,0.0,in.uv.y);
        out.color=ring_light(p,normalize(eye-p),ring_lod);
    } else if body.shape.w>0.5 {
        let scatter=limb(n*(1.0+body.air.a),eye/scale);
        // AlphaMode::Add uses premultiplied blending. Zero alpha retains the disc behind the atmosphere.
        out.color=vec4<f32>(scatter,0.0);
    } else {
        // Complement the exact 4x4 Bevy visibility-range thresholds used
        // by the terrain. Deep valleys at the limb must expose the sky
        // progressively, even where the terrain cannot cover this sphere.
        if body.approach.z>0.0 {
            let rows=vec4u(0x0a020800u,0x060e040cu,0x09010b03u,0x050d070fu);
            let xy=vec2u(in.position.xy)%4u;
            let threshold=(rows[xy.y]>>(8u*xy.x))&255u;
            if threshold+u32(body.approach.z)>=16u { discard; }
        }
        let view_dir=normalize(eye-n*scale);
        let illumination=disc_light(n,body.occultor,body.solar_disc);
        let light=mix(1.0,0.025+0.975*illumination,smoothstep(-0.07,0.1,dot(n,body.sun.xyz)));
        out.color=vec4<f32>(surface(n,normal,view_dir,uv,dx,dy,pixel_rad)*light,1.0);
    }
    return out;
}
