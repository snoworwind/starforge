// One direct solar source, evaluated in body-fixed equatorial radii.
// Longitudes run east from +X towards -Z. North is +Y.
import bevy_pbr::render::{mesh_view_bindings::view,forward_io::{VertexOutput,FragmentOutput},};
import package::voyage::sky::fronts::{circulation, project_front, weather_gain, deck_distance, deck_blur, deck_cover, solar_footprint, deck_lobe, deck_scatter};
import package::voyage::sky::scattering::chapman;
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

// The limb above a remote Earth and the grazing rays across its surface
// converge to the same daylight as the local sky. Column is the optical
// mass relative to a vertical path at sea level. Height is in metres.
fn earth_scatter(column:f32, mu:f32, cosine:f32, height:f32, limb_weight:f32) -> vec3f {
    let lift=sqrt(2.0*(height+6048.0)/6371000.0);
    let dusk=smoothstep(-0.206,0.085,mu+0.56*lift);
    let day=dusk*dusk;
    let twilight=exp(-abs(mu+0.32*lift)*11.0);
    let warm=twilight*(0.11+0.89*smoothstep(0.42,1.0,cosine))*exp(-height/40320.0);
    let sunset=vec3f(1.0,0.258,0.054);
    let limb_color=mix(vec3f(0.17,0.38,0.79),sunset,warm)
        *(0.39+0.58*max(0.0,mu)+0.65*warm);
    let transmission=exp(-vec3f(0.07,0.13,0.28)*column);
    let scatter=(vec3f(1.0)-transmission)*vec3f(14.79155,8.20314,4.09466);
    let phase=0.73+0.27*cosine*cosine;
    let belt=(height-23700.0)/15300.0;
    let ozone=exp(-vec3f(0.51,0.62,0.052)*(exp(-belt*belt)*min(1.0,column)));
    let molecular=vec3f(0.034,0.183,0.521)*(1.55*scatter/(1.0+0.55*scatter))*phase*ozone;
    let clear=exp(-0.153*column*column/(column+1.5));
    let tangent=mix(limb_color,molecular,clear);
    let gap=sqrt(max(0.0,2.0-2.0*cosine));
    let halo=0.34*exp(-4.6*gap)*min(1.0,column)
        + 0.76*exp(-height/2856.0-10.8*gap)+0.64*exp(-height/6804.0-39.0*gap);
    let aerosol=mix(vec3f(1.,0.92,0.78),sunset,twilight)*halo;
    // The surface atlas already contains a clear-sky vertical column.
    // Restore only the oblique path and an illuminated haze floor.
    let haze=vec3f(1.)-exp(-vec3f(0.057,0.118,0.244)*max(0.,column-0.85));
    let blue=vec3f(0.092,0.242,0.575);
    let amber=mix(blue,vec3f(1.03,0.38,0.089),twilight*(0.46+0.42*warm));
    let diffuse=haze*amber*(0.24+0.43*max(0.,mu)+0.32*warm);
    return (mix(diffuse,tangent,limb_weight)+aerosol)*day;
}

fn earth_limb(closest:vec3f, distance2:f32, cosine:f32) -> vec3f {
    let radial=sqrt(distance2);
    let height=max(0.,(radial-1.)*6371000.);
    let e=(8400.0/6371000.0)/radial;
    let column=2.*exp(-height/8400.)*(1.+0.375*e)*inverseSqrt(0.63661977*e);
    let mu=dot(closest,body.sun.xyz)/radial;
    let daylight=earth_scatter(column,mu,cosine,height,1.);
    let eclipse=disc_light(closest,body.occultor,body.solar_disc);
    // Soft chord widths of the same oxygen layers seen in the local
    // celestial sky. Fade out within the geometry of the outer shell.
    let half=vec2f(6400.,7100.);
    let delta=vec2f(87000.,96500.)-height;
    let upper=delta+half;
    let lower=delta-half;
    let blur=half*0.68;
    let a=sqrt(max(vec2f(0.),upper+sqrt(upper*upper+blur*blur)));
    let b=sqrt(max(vec2f(0.),lower+sqrt(lower*lower+blur*blur)));
    let chord=max(vec2f(0.),a-b)*inverseSqrt(half*4.);
    let night=(1.-smoothstep(-0.24,-0.02,mu))*(1.-smoothstep(108000.,132000.,height));
    let glow=vec3f(0.0041,0.0017,0.00053)*chord.x+vec3f(0.00078,0.0087,0.0038)*chord.y;
    let attenuation=exp(-vec3f(0.035,0.065,0.14)*column);
    return daylight*(exposure()*(0.05+0.95*eclipse))+glow*attenuation*night;
}

// Near the limb approach the colour of the same sightline in
// celestial::atmosphere. A Martian dusk has a narrow blue aureole
// near the Sun, while the suspended dust away from it stays ochre.
fn mars_scatter(column:f32, mu:f32, cosine:f32, height:f32, tangent:f32) -> vec3f {
    let lift=sqrt((height+7776.)*(2./3389500.));
    let dusk=smoothstep(-0.206,0.085,mu+0.56*lift);
    let day=dusk*dusk;
    let twilight=exp(-abs(mu+0.32*lift)*11.);
    let gap=sqrt(max(0.,2.-2.*cosine));
    let sunset=vec3f(0.23,0.52,1.);
    let extinction=vec3f(0.13,0.19,0.27);
    let scatter=1.-exp(-extinction*max(0.,column));
    let warm=twilight*(0.11+0.89*smoothstep(0.42,1.,cosine))*exp(-height/51840.);
    let tint=mix(vec3f(0.81,0.47,0.21),sunset,warm);
    let horizon=tint*(0.39+0.58*max(0.,mu)+0.65*warm)*day;
    let angular=0.73+0.27*cosine*cosine;
    let scaled=scatter/(1.-exp(-extinction));
    let thin=vec3f(0.247,0.124,0.068)*(1.55*scaled/(1.+0.55*scaled))*(angular*day);
    let night=vec3f(0.0008,0.0017,0.0045)*(1.-day)*min(column,1.);
    let long_path=1.-exp(-0.153*column*column/(column+1.5));
    let limb=mix(thin+night,horizon,long_path);
    let halo=0.34*exp(-4.6*gap)*min(1.,column)+0.76*exp(-height/3672.-10.8*gap)
             +0.64*exp(-height/8748.-39.*gap);
    let beam=mix(vec3f(1.,0.92,0.78),sunset,twilight);
    // Lateral paths pick up more scattered light than a vertical ray.
    // The latter already contributes to the photographic surface map.
    let tau=max(0.,column-0.74);
    let haze=(1.-exp(-extinction*tau))*tint*(day*(0.21+0.39*max(0.,mu)+0.2*warm));
    return mix(haze,limb,tangent)+beam*(halo*day*smoothstep(0.,0.84,column));
}

fn mars_limb(closest:vec3f,r2:f32,cosine:f32,span:f32) -> vec3f {
    let r=sqrt(r2);
    let e=(10800./3389500.)/r;
    let height=max(0.,(r-1.)*3389500.);
    let column=2.*chapman(0.,e)*exp(-height/10800.);
    let mu=dot(closest,body.sun.xyz)/r;
    return mars_scatter(column,mu,cosine,height,1.)*smoothstep(0.,0.076,span);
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
    if body.shape.x==2.0 {
        return earth_limb(closest,r2,cos_theta);
    }
    if body.shape.x==4.0 {return mars_limb(closest,r2,cos_theta,span);}
    let phase=0.64+0.38*cos_theta*cos_theta;
    let mie=0.022/pow(max(0.065,1.57-1.49*cos_theta),1.5);
    let sunset_hue=select(vec3f(1.05,0.28,0.065),body.air.rgb,body.shape.x>=7.0);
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

// The same compact tetrahedral field as terrain::geology::detail.
// Differentiate the weight as well as the dot product. The analytical
// gradient is per lattice unit and vanishes at the edge of each kernel.
fn survey_relief(p:vec3f) -> vec4f {
    let q=p+dot(p,vec3f(1./3.));
    let i=vec3u(vec3i(floor(q)));
    let f=fract(q);
    let d=f-dot(f,vec3f(1./6.));
    let order=vec3u(select(0u,1u,d.x>=d.y),select(0u,1u,d.y>=d.z),select(0u,1u,d.z>d.x));
    let a=order*(vec3u(1)-order.zxy);
    let b=vec3u(1)-order.zxy*(vec3u(1)-order);
    let x=vec4u(i.x)+vec4u(0,a.x,b.x,1);
    let y=vec4u(i.y)+vec4u(0,a.y,b.y,1);
    let z=vec4u(i.z)+vec4u(0,a.z,b.z,1);
    var seed=(x*0x32bd3663u) ^ (y*0x70eeca35u) ^ (z*0x9e3779b9u);
    seed=(seed^(seed>>vec4u(16u)))*0x7feb352du;
    seed=(seed^(seed>>vec4u(15u)))*0x846ca68bu;
    seed=seed^(seed>>vec4u(16u));
    let gx=vec4f(seed&vec4u(1023u))*(2./1023.)-1.;
    let gy=vec4f((seed>>vec4u(10u))&vec4u(1023u))*(2./1023.)-1.;
    let gz=vec4f((seed>>vec4u(20u))&vec4u(1023u))*(2./1023.)-1.;
    let du=d-vec3f(a)+1./6.;
    let dv=d-vec3f(b)+1./3.;
    let dx=vec4f(d.x,du.x,dv.x,d.x-0.5);
    let dy=vec4f(d.y,du.y,dv.y,d.y-0.5);
    let dz=vec4f(d.z,du.z,dv.z,d.z-0.5);
    let w=max(vec4f(0.),0.5-dx*dx-dy*dy-dz*dz);
    let s=gx*dx+gy*dy+gz*dz;
    let kernel=w*w*w*29.;
    let slope=174.*w*w*s;
    return vec4f(dot(gx,kernel)-dot(dx,slope),dot(gy,kernel)-dot(dy,slope),
        dot(gz,kernel)-dot(dz,slope),dot(s,kernel));
}

fn survey_ridge(p:vec3f, spacing:f32) -> vec4f {
    let v=survey_relief(p/spacing);
    return vec4f(-clamp(7.*v.w,-1.,1.)*v.xyz,(0.28-abs(v.w))*spacing);
}

fn survey_turn(p:vec3f) -> vec3f {
    return vec3f(dot(p,vec3f(2./3.)))-p.yzx;
}


// Use the same four elevations for the height. For illumination, blend
// centred slopes across the cell: a bilinear height's exact derivative
// has a visible discontinuity at every DEM grid line.
fn dem_height(ij:vec2i,size:vec2i) -> f32 {
    let x=select(select(ij.x,ij.x-size.x,ij.x>size.x+1),ij.x+size.x,ij.x<0);
    let y=clamp(ij.y,0,size.y+1);
    return dot(textureLoad(fields,vec2i(x,y),0).ba,vec2f(255.0,65280.0))-32768.0;
}
fn earth_dem_sample(uv:vec2f,size:vec2f,slopes:bool) -> vec3f {
    let coord=uv*size+0.5;
    let ij=clamp(vec2i(floor(coord)),vec2i(0),vec2i(size));
    let f=fract(coord);
    let dims=vec2i(size);
    let a=dem_height(ij,dims);
    let b=dem_height(ij+vec2i(1,0),dims);
    let c=dem_height(ij+vec2i(0,1),dims);
    let d=dem_height(ij+vec2i(1,1),dims);
    let h=mix(mix(a,b,f.x),mix(c,d,f.x),f.y);
    if !slopes {return vec3f(h,0.,0.);}
    let west=mix(dem_height(ij+vec2i(-1,0),dims),dem_height(ij+vec2i(-1,1),dims),f.y);
    let east=mix(dem_height(ij+vec2i(2,0),dims),dem_height(ij+vec2i(2,1),dims),f.y);
    let north=mix(dem_height(ij+vec2i(0,-1),dims),dem_height(ij+vec2i(1,-1),dims),f.x);
    let south=mix(dem_height(ij+vec2i(0,2),dims),dem_height(ij+vec2i(1,2),dims),f.x);
    let dx=mix(mix(b,d,f.y)-west,east-mix(a,c,f.y),f.x);
    let dy=mix(mix(c,d,f.x)-north,south-mix(a,b,f.x),f.y);
    return vec3f(h,0.5*dx,0.5*dy);
}

// Four bilinear samples towards the Sun across the orbital relief grid.
// Compare slopes in the tangent plane, with the drop due to curvature.
// Geographic projection at each step keeps the trace continuous at 180°.
fn ridge_visibility(n: vec3f, sun: vec3f, mu: f32, h: f32, size: vec2f,
                    metres: f32) -> f32 {
    let weight = smoothstep(0.0,0.025,mu)*(1.0-smoothstep(0.11,0.29,mu));
    if weight<=0.0 { return 1.0; }
    let tangent = normalize(sun-n*mu);
    let slope = mu*inverseSqrt(1.0-mu*mu);
    var horizon = -1.0;
    var d = 12500.0;
    for (var i=0u; i<4u; i+=1u) {
        let uv = geographic(n+tangent*(d/6371000.0));
        let ridge = earth_dem_sample(uv,size,false).x;
        let rise = ridge-max(h,0.0)-d*d/12742000.0;
        // Account for the solar disc and the filtered height footprint.
        let blur = 0.009+0.038*min(1.0,metres/d);
        horizon = max(horizon,(rise/d-slope)/blur);
        d *= 1.87;
    }
    return 1.0-0.83*weight*smoothstep(-1.0,1.0,horizon);
}

// Use the same base snowline as the landing survey. Lower it along
// the short maritime spines which are narrower than a DEM cell.
fn snow_line(uv:vec2f,n:vec3f) -> f32 {
    let lat=90.-uv.y*180.;
    let lon=uv.x*360.-180.;
    let alps=(1.-smoothstep(0.52,2.35,abs(lat-46.4-0.13*(lon-9.))))
             *(1.-smoothstep(3.2,6.,abs(lon-9.5)));
    let kiwi=(1.-smoothstep(0.42,1.58,abs(lat+43.84-0.68*(lon-170.))))
             *(1.-smoothstep(1.65,3.7,abs(lon-170.)));
    return 4440.-4580.*n.y*n.y*n.y*n.y-885.*alps-2070.*kiwi;
}

// Crust-fixed, metre-scaled triplanar break-up. An integral U repeat
// alone still pinches all detail to a point at the pole. The chosen
// projection stays well conditioned and mips by a physical footprint.
fn strata_detail(p:vec3f,n:vec3f,metres:f32) -> vec3f {
    let weight=smoothstep(vec3f(0.26),vec3f(0.94),abs(n));
    let coord=p/201000.;
    let lod=log2(max(1.,metres*(1024./201000.)));
    var grain=vec3f(0.);
    if weight.x>0. { grain+=textureSampleLevel(detail,detail_filter,coord.zy,lod).rgb*weight.x; }
    if weight.y>0. { grain+=textureSampleLevel(detail,detail_filter,coord.xz,lod).rgb*weight.y; }
    if weight.z>0. { grain+=textureSampleLevel(detail,detail_filter,coord.xy,lod).rgb*weight.z; }
    return grain/(weight.x+weight.y+weight.z)-vec3f(0.48,0.509,0.477);
}

fn regional(uv:vec2f,n:vec3f,source:vec3f,water:vec3f,ocean:f32,h:f32,
            footprint:f32,ice:f32,grade:f32) -> vec4f {
    let coastal=1.0-smoothstep(65.0,400.0,footprint);
    if ocean>0.99 && (coastal<=0.0 || h<=-95.0) {return vec4f(water,1.);}
    // Fields in body coordinates have a finite frequency at the pole
    // and never reset when the longitude crosses 180 degrees.
    let p=n*6371000.0;
    let fine=detail_fade(1.0/870.0,footprint);
    let hills_weight=detail_fade(1.0/4600.0,footprint);
    let q=survey_turn(p);
    let field=survey_relief(p/1620.);
    let grain=field.w*detail_fade(1./1620.,footprint);
    let basin=rock_noise(q/2970.);
    let divide=p+vec3f(0.68,-0.81,0.51)*(731.*basin.w+156.*grain);
    let branch=survey_relief(survey_turn(divide)/3520.);
    let trunk=survey_relief(divide/13800.);
    let valley=smoothstep(0.,0.33,abs(trunk.w+0.17*branch.w));
    let wall=mix(0.58,smoothstep(0.,0.38,abs(branch.w)),detail_fade(1./2850.,footprint));
    let fold=rock_noise(q/6190.);
    let veins=strata_detail(divide,n,footprint);
    let pigment=dot(veins,vec3f(0.66,0.56,0.71));
    let rock=0.23*trunk.w+0.26*fold.w+0.31*grain+0.91*pigment;
    let mountain=(0.1+0.62*smoothstep(0.018,0.154,grade)
        +0.79*smoothstep(1000.,3700.,h+1110.*n.y*n.y*n.y*n.y))*smoothstep(0.,590.,h);
    var ridges=vec4f(0.);
    if hills_weight>0.0 {
        let spine=survey_ridge(survey_turn(divide),7320.);
        // Transform the gradient back with the transpose of survey_turn.
        let grad=vec3f(dot(spine.xyz,vec3f(2./3.)))-spine.zxy;
        ridges=vec4f(grad,spine.w)*(0.072*hills_weight);
    }
    if fine>0.0 { ridges+=survey_ridge(divide,1170.)*(0.067*fine); }
    let relief=h+mountain*(valley*ridges.w+244.*fold.w+(valley-0.60)*305.)
        +rock*max(0.,75.-abs(h)*0.36);
    let local_sea=mix(ocean,1.-smoothstep(-18.,16.,relief),coastal);
    let shelter=clamp(1.-0.64*smoothstep(0.03,0.21,grade),0.,1.);
    let snow_edge=(511.*veins.r+153.*veins.b)*detail_fade(1./5800.,footprint);
    let crystal=smoothstep(-630.,350.,relief-snow_line(uv,n)+142.*grain+snow_edge);
    let pack=max(ice,crystal*(0.81+0.19*shelter));
    let debris=clamp((1.-valley)*0.37+0.24*grain+0.42*veins.g,0.,1.)*smoothstep(0.02,0.10,grade);
    let ice_colour=mix(vec3f(0.76,0.83,0.91),vec3f(0.265,0.494,0.61),debris);
    let bare=source*(1.+0.23*rock);
    // Keep the underlying satellite pigmentation. A single lowland
    // green would turn even desert basins into forests on descent.
    let green=smoothstep(-0.034,0.026,source.g-source.r);
    let wet=smoothstep(0.04,0.15,source.g);
    let wood=mix(vec3f(0.022,0.06,0.015),vec3f(0.12,0.155,0.05),
        saturate(0.47+0.55*rock-0.16*wet));
    let arid=mix(vec3f(0.17,0.117,0.071),vec3f(0.455,0.281,0.14),
        smoothstep(0.02,0.25,source.r-source.b));
    let soil=mix(arid,wood,green);
    let crust=mix(soil,vec3f(0.17,0.146,0.126),smoothstep(1260.,3070.,relief)*0.80);
    let loam=mix(bare,crust,0.32+0.62*ocean);
    let gully=(0.62*(1.-valley)+0.38*(1.-wall))*smoothstep(0.006,0.047,grade);
    let mineral=loam*(1.-0.16*gully)
        +vec3f(0.052,0.073,0.026)*gully*green;
    let rolled=vec3f(dot(fold.xyz,vec3f(2./3.)))-fold.zxy;
    let gradient=mountain*(valley*ridges.xyz+rolled*(244./6190.));
    let tangent=gradient-n*dot(n,gradient);
    let hillshade=dot(normalize(n-1.52*tangent),body.sun.xyz)-dot(n,body.sun.xyz);
    let variation=1.+mix(0.40,0.069,pack)*rock+(0.075-0.055*pack)*grain;
    let channel=1.-smoothstep(0.02,0.26,abs(veins.g+0.26*rock+0.19*basin.w));
    let watercourse=channel*gully*(1.-pack)*detail_fade(1./4300.,footprint);
    let relief_light=clamp(1.+(1.16-0.52*pack)*hillshade,0.54,1.42);
    let stream=mix(mineral,vec3f(0.033,0.062,0.047),watercourse*0.37);
    let land=mix(stream,ice_colour,pack)*(variation*relief_light);
    let shallow=coastal*(1.-smoothstep(4.,95.,-min(h,relief)));
    // Pale carbonate sand on warm shelves, darker sediment in cold
    // water. A submerged continuation of the drainage field breaks up
    // the depth contours without moving the land/water boundary.
    let tropical=1.0-smoothstep(0.27,0.61,abs(n.y));
    let bar=smoothstep(-0.31,0.32,fold.w+0.56*basin.w-0.53*channel);
    let lagoon=mix(vec3f(0.011,0.125,0.155),vec3f(0.059,0.293,0.245),bar);
    let shoal=mix(vec3f(0.029,0.117,0.135),lagoon,tropical);
    let offshore=mix(water,shoal,shallow);
    return vec4f(mix(land,offshore,local_sea),local_sea);
}

// Sun glitter from an anisotropic Cox–Munk slope distribution. The
// along-wind and cross-wind variances sum to 0.003 + 0.00512 U. Use
// the dielectric Fresnel mean of s and p rather than a white highlight
// painted on a moving normal.
fn ocean_glint(n:vec3f, v:vec3f, mu:f32, cos_eye:f32, pixel_rad:f32, coast:f32) -> f32 {
    let l=body.sun.xyz;
    let half_sum=v+l;
    if dot(half_sum,half_sum)<1.e-10 {return 0.;}
    let h=normalize(half_sum);
    let m=dot(n,h);
    if m<0.65 {return 0.;}
    let incidence=clamp(dot(v,h),0.,1.);
    let refracted=sqrt(1.779556-1.+incidence*incidence);
    let s=(incidence-refracted)/(incidence+refracted);
    let p=(1.779556*incidence-refracted)/(1.779556*incidence+refracted);
    let fresnel=0.5*(s*s+p*p);

    let latitude=abs(n.y);
    let winds=rock_noise(n*11.).w*detail_fade(11.,pixel_rad);
    let water=rock_noise(n*67.);
    let band=detail_fade(67.,pixel_rad);
    let storm=smoothstep(0.34,0.82,latitude)*(1.-smoothstep(0.84,0.98,latitude));
    // The slow field transports zones of sheltered and open water.
    // The narrow capillary term redistributes glitter inside a zone.
    let gust=detail_fade(462.,pixel_rad);
    let turn=body.shape.z*3.;
    let offset=vec3f(cos(turn),sin(turn),cos(turn+1.08));
    let windbreak=rock_noise(n*462.+offset*0.74).w*gust;
    let speed=clamp(4.33+2.8*storm+2.45*winds+1.69*water.w*band+0.83*windbreak-1.74*coast,1.8,11.);
    let east=vec3f(n.z,0.,-n.x);
    let north=cross(n,east);
    let yaw=0.64*winds+0.28*sin(9.*n.y)+0.21*water.w*band;
    let capillary=0.24*water.w*band+0.35*windbreak;
    let wind=east*cos(yaw)+north*sin(yaw);
    let along=dot(h,wind)/max(0.0001,length(east));
    let tilt=max(0.,1.-m*m);
    let parallel=min(tilt,along*along);
    let blur=0.16667*pixel_rad*pixel_rad;
    let variance=vec2f(0.00316*speed,0.003+0.00192*speed)+blur;
    let mean=(variance.x+variance.y)*0.5;
    let spread=mix(vec2f(mean),variance,smoothstep(0.,0.22,length(east)));
    let falloff=dot(vec2f(parallel,tilt-parallel),1./spread)/(2.*m*m);
    let shape=exp(-falloff)/(6.2831853*sqrt(spread.x*spread.y)*m*m*m*m);
    // Fold the projected area into Smith masking before taking the
    // grazing limit. A broad rough sea cannot diverge at the horizon.
    let light=mu+sqrt(mu*mu+2.*mean*(1.-mu*mu));
    let view_term=cos_eye+sqrt(cos_eye*cos_eye+2.*mean*(1.-cos_eye*cos_eye));
    let mask=mu/(light*view_term);
    return (1.37*3.14159265)*shape*fresnel*mask*max(0.43,1.+capillary);
}

// The Moon has no local weather pass. Recover the same periodic 64³
// turbulence as low_clouds.wesl from the eight by eight slices in banks.a.
// Each 128 px tile has a one-texel wrap border. Repeat also wraps slice 63.
fn weather_slice(uv: vec2f, z: f32, fraction: vec2f) -> f32 {
    let origin = vec2f(fract(z/8.0),floor(z/8.0)/8.0);
    // Match the half-float voxel centres in the local 3D volume.
    let corners = quantizeToF16(textureGather(3,detail,detail_filter,origin+uv));
    let row = mix(corners.wx,corners.zy,fraction.x);
    return mix(row.x,row.y,fraction.y);
}

fn weather_noise(p: vec3f) -> f32 {
    // Interpolate alpha at full precision. A single filtered UNORM step
    // can otherwise move an orbital front by kilometres on some GPUs.
    let xy = fract(p.xy)*64.0-0.5;
    let uv = (floor(xy)+2.0)/1024.0;
    let z = p.z*64.0-0.5;
    let first = floor(z);
    return mix(weather_slice(uv,first,fract(xy)),weather_slice(uv,first+1.0,fract(xy)),fract(z))-0.5;
}

// At lunar distances only the synoptic band of humidity() resolves.
// Retain the same rotating frame, wind, jet shear and latitude belts.
fn earth_moisture(n: vec3f, lod: f32) -> f32 {
    let globe = n*(6371000.0/215000.0);
    let drift = vec3f(1.,0.,-1.)*fract(body.approach.w/420000.0);
    let basin = weather_noise(globe.zxy/24.6+drift);
    let flow = circulation(n,basin);
    let front = weather_noise(flow.sample_at+drift);
    let column = project_front(globe,flow,basin,front);
    let q = column.xyz*0.193;
    let wind = vec2f(body.approach.y-1.0,fract(body.approach.w/112000.0))+0.52;
    let weight = smoothstep(vec3f(0.21),vec3f(0.92),abs(n));
    let syn = (weight.x*textureSampleLevel(detail,detail_filter,q.zy+wind,lod-2.37).rg
        + weight.y*textureSampleLevel(detail,detail_filter,q.xz+wind,lod-2.37).rg
        + weight.z*textureSampleLevel(detail,detail_filter,q.xy+wind,lod-2.37).rg)
        / (weight.x+weight.y+weight.z);
    let high = weather_gain(lod);
    return 0.48-0.545+high*(syn.x-0.48+0.052*(syn.y-0.5))+column.w;
}

// Project the geographic Jacobian onto the sphere, bounded by the
// Cartesian footprint at either pole. Narrow the limb footprint for
// the visible upper layer, but keep the full area for its ground shadow.
fn earth_pixel(norm: vec3f, pixel_rad: f32, cos_eye: f32, dx: vec2f, dy: vec2f) -> f32 {
    let area = abs(dx.x*dy.y-dx.y*dy.x)*(19.73921*length(norm.xz)*cos_eye);
    return clamp(sqrt(area),pixel_rad*max(0.15,cos_eye),pixel_rad);
}

fn distant_shade(n: vec3f, v: vec3f, width: f32) -> f32 {
    let path = solar_footprint(n,body.sun.xyz,v,width);
    if path.contrast <= 0.0 { return 0.0; }
    if path.blur >= 1.0 { return 0.344*path.contrast; }
    let lower = deck_cover(earth_moisture(path.lower,path.lod),path.blur);
    var cover = lower;
    if path.upper_weight>0.0 {
        let upper = deck_cover(earth_moisture(path.upper,path.lod),path.blur);
        cover = mix(lower,upper,path.upper_weight);
    }
    return cover*path.contrast;
}

// Integrate the upper bank along the line of sight. The lower deck's
// projected shadow is applied only to the direct surface irradiance.
fn earth_weather(norm: vec3f, v: vec3f, pixels: f32, cos_eye: f32) -> vec4f {
    let n = normalize(norm+v*deck_distance(cos_eye,7227.0/6371000.0));
    let lod = max(5.8,log2(pixels*(6371000.0/215000.0*1024.0)));
    let blur = deck_blur(pixels);
    var coverage = 0.344;
    if blur<1.0 {
        coverage = deck_cover(earth_moisture(n,lod),blur);
    }
    let optical = min(12.39,2.921/max(0.001,dot(n,v)));
    let opacity = coverage*(1.0-exp(-optical));
    let mu = dot(n,body.sun.xyz);
    let cosine = clamp(-dot(v,body.sun.xyz),-1.0,1.0);
    let phase = 0.68+0.19*deck_lobe(cosine,0.59)+0.13*deck_lobe(cosine,-0.28);
    let daylight = smoothstep(-0.049,0.063,mu+0.02926);
    let dusk = vec3f(1.3,0.49,0.185);
    let ambient = vec3f(0.215,0.295,0.425);
    let direct = mix(dusk,vec3f(1.15,1.09,0.99),smoothstep(-0.013,0.29,mu));
    let beam = direct*(daylight*(0.34+0.66*smoothstep(-0.02,0.27,mu)));
    let skylight = ambient*(0.013+0.987*daylight);
    let twilight = exp(-abs(mu+0.01)*11.0)*smoothstep(0.76,1.0,cosine);
    let tint = mix(ambient*vec3f(0.80,1.26,1.72),dusk,twilight);
    let haze = tint*(0.005+daylight*(0.39+0.58*max(mu,0.0)));
    let lit = deck_scatter(coverage,blur,mu,phase,skylight,beam);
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
    let mu=clamp(dot(n,l),-1.,1.);
    let cos_eye=clamp(dot(n,v),0.,1.);
    let day=smoothstep(-0.055,0.075,mu);
    let info=textureSampleGrad(fields,field_filter,uv,dx,dy);
    let texels=vec2f(textureDimensions(fields));
    let footprint=max(length(dx*texels),length(dy*texels));
    let ground_sample=textureSampleGrad(albedo,surface_filter,uv,dx,dy);
    let ice=ground_sample.a;
    let edge=clamp(0.68*footprint,0.051,0.5);
    let coast=1.-smoothstep(0.23,0.82,footprint);
    // Keep small islands visible. Only sharpen an already resolved
    // shoreline, with a bounded displacement for tidal inlets and bars.
    let beach=coast*(1.-abs(2.*info.r-1.));
    let metres=pixel_rad*6371000.;
    var inlet=0.;
    if beach>0. && metres<4800. {
        let headland=rock_noise(n*645.).w;
        let finger=rock_noise(n*2750.).w*detail_fade(2750.,pixel_rad);
        inlet=beach*(0.119*headland+0.058*finger)*detail_fade(645.,pixel_rad);
    }
    let sharp=smoothstep(0.5-edge,0.5+edge,info.r+inlet);
    let coverage=mix(info.r,sharp,coast);
    var sea=1.-coverage;
    let ocean_filter=smoothstep(0.42,0.98,1.-info.r);
    let width=max(1.,2.35*ocean_filter/max(0.0001,footprint));
    var ground=ground_sample.rgb;
    if width>1. && ice<0.99 {
        ground=mix(textureSampleGrad(albedo,surface_filter,uv,dx*width,dy*width).rgb,
            ground,ice);
    }
    let night=1.-smoothstep(-0.24,-0.02,mu);
    let approach=body.approach.x*smoothstep(0.038,0.42,cos_eye);

    var dem=vec3f(0.);
    var land_n=n;
    var micro_val=0.;
    var grade=0.;
    let dem_size=vec2f(2.,1.)*(texels.y-2.);
    let slope_weight=1.-smoothstep(0.55,1.85,footprint);
    let needs_region=approach>0. && (sea<=0.99 || metres<400.);
    let slopes=coverage>0.001 && day>0.001 && slope_weight>0.;
    if needs_region || slopes {
        dem=earth_dem_sample(uv,dem_size,slopes);
    }
    let h=dem.x;
    if coverage>0.001 && day>0.001 {
        let rho=length(n.xz);
        let east=vec3f(n.z,0.,-n.x)/max(0.00001,rho);
        let north=cross(n,east);
        let dem_scale=dem_size.x/(6.283185307*6371000.);
        let dem_slope=(east*(dem.y/max(0.12,rho))-north*dem.z)*dem_scale*slope_weight;
        grade=length(dem_slope);
        var micro_grad=vec3f(0.);
        let w1=detail_fade(240.,pixel_rad);
        let w2=detail_fade(850.,pixel_rad);
        let w3=detail_fade(2600.,pixel_rad);
        if w1>0. {
            let r1=rock_noise(n*240.);
            micro_grad+=r1.xyz*w1*0.086;
            micro_val+=r1.w*w1*0.078;
        }
        if w2>0. {
            let r2=rock_noise(n*850.);
            micro_grad+=r2.xyz*w2*0.107;
            micro_val+=r2.w*w2*0.096;
        }
        if w3>0. {
            let r3=rock_noise(n*2600.);
            micro_grad+=r3.xyz*w3*0.079;
            micro_val+=r3.w*w3*0.073;
        }
        let tangent=micro_grad-n*dot(n,micro_grad);
        let boost=0.077+0.29*slope_weight*smoothstep(420.,2800.,h)
            +0.24*smoothstep(0.007,0.045,grade);
        let relief=dem_slope*2.18+tangent*(boost*(1.-0.7*approach));
        land_n=normalize(n-relief*(coverage*(1.-0.68*ice)));
    }

    var sun_cos=max(0.,dot(mix(land_n,n,sea),l));
    if slopes && sun_cos>0.0 {
        let visible=ridge_visibility(n,l,mu,h,dem_size,metres);
        sun_cos*=mix(1.0,visible,coverage*slope_weight);
    }
    let sharpened=ground*(1.+clamp(micro_val,-0.18,0.22)*coverage*(1.-approach*0.7));
    // Split mixed atlas pixels before restoring subpixel land cover.
    let dune=mix(vec3f(0.162,0.133,0.068),vec3f(0.067,0.111,0.041),
        smoothstep(0.008,0.048,ground.g-ground.r));
    let dry=mix(sharpened*1.18,dune,beach*0.67*(1.-ice));
    let bottom=smoothstep(0.007,0.073,ground.g);
    let latitude=abs(n.y);
    let shoal=info.g*info.g;
    let cold=smoothstep(0.36,0.82,latitude);
    let deep=vec3f(0.0024,0.012,0.037)+min(ground*vec3f(0.4,0.48,0.29),vec3f(0.006,0.039,0.046));
    let shelf=mix(vec3f(0.013,0.104,0.132),vec3f(0.016,0.071,0.10),cold);
    let water=mix(deep,shelf,min(1.,0.37*bottom+shoal*(0.25+0.45*bottom)+beach*0.34));
    var clear=mix(dry,water,sea);
    if approach>0. {
        let region=regional(uv,n,dry,water,sea,h,metres,ice,grade);
        clear=mix(clear,region.rgb,approach);
        sea=mix(sea,region.a,approach);
    }
    // Retain floating ice wherever the atlas actually shows a bright
    // shelf. The optical mask never changes the landing survey.
    let floating=sea*ice*smoothstep(0.65,0.86,latitude);
    let sheet=vec3f(0.65,0.75,0.815)*(0.88+0.12*ground.g);
    clear=mix(clear,sheet,floating);
    let open_water=sea*(1.-ice);
    var glint=0.;
    if open_water>0.0001 && mu>0. {
        glint=ocean_glint(n,v,mu,cos_eye,pixel_rad,shoal);
    }
    // Glitter traverses the marine aerosol layer twice. Its much
    // smaller scale height extinguishes the mirror image at grazing
    // incidence instead of leaving a bright pixel at the silhouette.
    var glint_light=vec3f(0.);
    if glint>0. {
        let aerosol=1100./6371000.;
        let marine=max(0.,chapman(mu,aerosol)+chapman(cos_eye,aerosol)-2.);
        let beam=exp(-vec3f(0.036,0.042,0.054)*marine);
        glint_light=beam*vec3f(1.,0.948,0.84)*glint*open_water*(1.-0.64*approach);
    }
    let diffuse=clear*(0.066+sun_cos*1.37)+glint_light;
    let curve=8400./6371000.;
    let solar_path=max(0.,chapman(max(0.,mu),curve)-1.);
    // The local backing mesh may be enlarged and pushed down to
    // clear the detailed terrain. Recover the camera's true radius.
    let ref_scale=select(1.,max(1.,body.approach.w),body.approach.y<=0.);
    let eye_r=max(1.,length(view.world_position-body.center_radius.xyz)/(body.center_radius.w*ref_scale));
    let altitude=(eye_r-1.)*6371000.;
    var view_path=chapman(cos_eye,curve);
    if altitude<151200. {
        let eye_mu=min(1.,sqrt((eye_r-1.)*(eye_r+1.)+cos_eye*cos_eye)/eye_r);
        let rest=exp(-altitude/8400.)*chapman(eye_mu,curve/eye_r);
        view_path=max(0.,view_path-rest);
    }
    let transmission=exp(-vec3f(0.07,0.13,0.28)*(solar_path+max(0.,view_path-1.)));
    let cosine=clamp(-dot(v,l),-1.,1.);
    let haze=earth_scatter(view_path,mu,cosine,0.,smoothstep(2.2,26.,view_path))
        *smoothstep(0.,0.8,view_path);
    let twilight=exp(-13.*abs(mu));
    let twilight_sky=mix(vec3f(0.045,0.104,0.29),vec3f(1.0,0.275,0.063),smoothstep(-0.12,0.025,mu));
    let dusk=twilight_sky*(twilight*smoothstep(-0.2,-0.025,mu)
        *(0.011+0.042*(1.-cos_eye))*(0.31+0.69*smoothstep(0.04,1.,cosine)));
    // Treat the curtains as emissive layers above the geosphere.
    // The two oxygen lines follow different apparent tracks during a
    // pass. Below the layer it cannot illuminate the disc underfoot.
    let visible_glow=smoothstep(80600.,103600.,altitude);
    let slant=inverseSqrt(cos_eye*cos_eye+0.028);
    let airglow=vec3f(0.00027,0.00074,0.00068)*(night*slant*visible_glow);
    var aurora=vec3f(0.);
    if night>0.001 && altitude>94000. {
        let pole=normalize(vec3f(0.048,0.987,0.154));
        let lift=vec2f(112000.,194000.)/6371000.;
        let gap=lift*(2.+lift);
        let path=gap/(sqrt(gap+cos_eye*cos_eye)+cos_eye);
        let green_n=(n+v*path.x)/(1.+lift.x);
        let red_n=(n+v*path.y)/(1.+lift.y);
        let magnetic=abs(vec2f(dot(green_n,pole),dot(red_n,pole)));
        if max(magnetic.x,magnetic.y)>0.78 {
            let phase=body.shape.z;
            let tangent=cross(pole,green_n);
            let drift=tangent*(0.16*sin(phase))+cross(pole,tangent)*(0.16*(cos(phase)-1.));
            let warped=green_n+drift;
            let folds=rock_noise(warped*17.).w*detail_fade(17.,pixel_rad);
            let veil=rock_noise(warped*64.+tangent*(2.3*sin(phase*3.))).w*detail_fade(64.,pixel_rad);
            let arc=magnetic-0.929+0.025*folds+0.0071*veil;
            let width_a=sqrt(vec2f(0.008*0.008,0.023*0.023)+0.26*pixel_rad*pixel_rad);
            let across=(arc-vec2f(0.,0.012))/width_a;
            let layers=exp(-across*across)*vec2f(0.008,0.023)/width_a
                *smoothstep(vec2f(94000.,146000.),vec2f(130000.,242000.),vec2f(altitude));
            // Draw a narrow second fold inside the brighter lower veil.
            // Integrate its width over the same projected footprint.
            let w=sqrt(0.0028*0.0028+0.26*pixel_rad*pixel_rad);
            let strand=(arc.x-0.009+0.003*veil)/w;
            let ribbon=exp(-strand*strand)*(0.0028/w)*smoothstep(94000.,130000.,altitude);
            let streak=rock_noise(warped*145.+tangent*sin(phase*8.)).w*detail_fade(145.,pixel_rad);
            let pulse=clamp(0.72+folds*0.43+streak*0.51+veil*0.27,0.,1.4);
            aurora=(vec3f(0.06,1.,0.43)*(layers.x+0.64*ribbon)+vec3f(0.27,0.039,0.095)*layers.y)
                *(pulse*night*min(slant,3.4)*0.009);
        }
    }
    let ground_light=airglow+aurora+clear*0.002+(diffuse*transmission*day+dusk+haze)*exposure();
    // A local observer already sees the full volumetric pass.
    if body.approach.y<=0.0 { return ground_light; }
    let pixels = earth_pixel(n,pixel_rad,cos_eye,dx,dy);
    let cloud = earth_weather(n,v,pixels,cos_eye);
    let shadow = distant_shade(n,v,sqrt(pixel_rad*pixels));
    let shaded = ground_light-diffuse*transmission*day*(exposure()*shadow);
    return mix(shaded,cloud.rgb,cloud.a);
}

// Match the signed, centre-based terrain::geology::texture lattice.
// The shared plane hash is biased to [-1,1], so rotate its unsigned
// half ranges back into the two's-complement order before filtering.
fn regolith_noise(p:vec3f) -> vec4f {
    let q=p+0.5;
    let cell=vec3u(vec3i(floor(q)));
    let a=plane_hash(cell);
    let b=plane_hash(cell+vec3u(0,0,1));
    let lo=a-select(vec4f(-1.),vec4f(1.),a>=vec4f(0.));
    let hi=b-select(vec4f(-1.),vec4f(1.),b>=vec4f(0.));
    let f=fract(q);
    let t=f*f*(3.-2.*f);
    let layer=mix(lo,hi,t.z);
    let xy=mix(layer.xz,layer.yw,t.x);
    let dz=hi-lo;
    let side=mix(dz.xz,dz.yw,t.x);
    let grad=vec3f(mix(layer.y-layer.x,layer.w-layer.z,t.y),xy.y-xy.x,mix(side.x,side.y,t.y));
    return vec4f(grad*6.*f*(1.-f),mix(xy.x,xy.y,t.y));
}

fn undo_turn(v:vec3f) -> vec3f {
    return vec3f(dot(v,vec3f(2./3.)))-v.zxy;
}

fn ease_rate(low:f32, high:f32, x:f32) -> f32 {
    let t=saturate((x-low)/(high-low));
    return 6.*t*(1.-t)/(high-low);
}

// Differentiate the same buried bowl, compact rim and ejecta blanket
// as impact::add. The slab test keeps work out of empty space. Filter
// the rim before its width becomes smaller than the projected pixel.
fn crater(n:vec3f,p:vec3f,span:f32,pixel:f32,moon:bool) -> vec4f {
    let q=p/span;
    let centre=q+vec3f(0.37,-0.16,0.28);
    let nearest=floor(centre+0.5);
    let cell=vec3u(vec3i(nearest));
    var h=(cell.x*0x32bd3663u)^(cell.y*0x70eeca35u)^(cell.z*0x9e3779b9u);
    h=(h^(h>>16u))*0x7feb352du;
    h=(h^(h>>15u))*0x846ca68bu;
    h=h^(h>>16u);
    let jitter=vec3f(vec3u(h,h>>6u,h>>12u)&vec3u(63u))*(0.28/63.)-0.14;
    let d=centre-nearest-jitter;
    let z=dot(d,n);
    let planar=d-z*n;
    let r=0.074+f32((h>>18u)&255u)*(0.136/255.);
    let distance=length(planar);
    let width=pixel/(r*span);
    if abs(z)>=0.18 || distance>=1.46*r || width>=0.58 {return vec4f(0.);}
    let age=f32(h>>26u)/63.;
    let fresh=1.-age*age;
    let fade=(1.-smoothstep(0.108,0.18,abs(z)))*(1.-smoothstep(0.07,0.58,width));
    let strength=fade*(0.28+0.72*fresh);
    let breccia=regolith_noise(q*16.).w;
    let x=distance/r+breccia*(0.051*(1.-smoothstep(0.05,0.34,width)));
    let delta=abs(x-0.993);
    let wall=0.35-0.15*fresh;
    let floor_level=age*age*select(0.91,0.65,moon);
    let profile=smoothstep(0.08,1.018,x);
    let bowl=min(1.-profile,1.-floor_level);
    let blanket=1.-smoothstep(0.02,0.408,abs(x-1.));
    let base=ease_rate(0.08,1.018,x)*smoothstep(floor_level-0.035,floor_level+0.035,profile);
    let rim=ease_rate(0.,wall,delta)*sign(0.993-x)*(1.-smoothstep(0.03,0.29,width));
    let apron=ease_rate(0.02,0.408,abs(x-1.))*sign(1.-x);
    let slope=planar*(strength*(0.301*base+0.054*rim+0.018*(1.+breccia)*apron)/max(distance,1.e-5));
    let stain=strength*(blanket*(0.83+0.51*breccia)-0.25*bowl);
    return vec4f(slope,stain);
}

// XYZ is terrain slope in body coordinates. W is the change in pigment.
// Evaluate only the wavelengths the orbit camera can actually resolve.
fn rocky_detail(index:i32,n:vec3f,p:vec3f,pixel:f32,h:f32,grade:f32) -> vec4f {
    let q=survey_turn(p);
    let moon=index==3;
    let mars=index==4;
    let rugged=smoothstep(0.007,select(0.056,0.103,moon),grade);
    let broad=1.-smoothstep(260.,select(2020.,1420.,moon),pixel);
    let medium=1.-smoothstep(77.,336.,pixel);
    let fine=1.-smoothstep(19.,68.,pixel);
    var d=vec3f(0.);
    var colour=0.;
    if mars {
        let warp=regolith_noise(p/870.);
        let bend=vec3f(580.,-270.,237.);
        let sill=survey_relief((q+bend*warp.w*medium)/9190.);
        let ds=undo_turn(sill.xyz)+warp.xyz*(dot(sill.xyz,bend)*(medium/870.));
        // Project the pixel through the local height gradient before
        // differentiating the terrace. Unfiltered subpixel cliffs draw
        // a grid of dark one-pixel lines over otherwise smooth basins.
        let spread=length(ds)*(pixel/9190.);
        let width=0.1465+spread;
        let rate=ease_rate(-width,width,sill.w+0.0085);
        let wall=smoothstep(-width,width,sill.w+0.0085);
        let cliff=4.*wall*(1.-wall)*(0.1465/width);
        let shield=smoothstep(7100.,16500.,h);
        let ledge=(0.47+0.67*rugged)*(1.-0.48*shield);
        d=ledge*(ds*((222.*rate+118.)/(9190.*(1.+2.*spread)))+warp.xyz*(61.*medium/870.));
        colour=0.042*sill.w+0.027-0.105*cliff+0.084*medium*warp.w;
        if medium>0. {
            let cap=survey_relief((q+vec3f(177.,91.,-73.)*warp.w*medium)/1710.);
            let blur=length(cap.xyz)*(pixel/1710.);
            let cut=42.*ease_rate(-0.22-blur,0.12+blur,cap.w)+16.*ease_rate(0.23-blur,0.44+blur,cap.w);
            d+=undo_turn(cap.xyz)*(medium*cut/1710.);
            colour+=cap.w*0.071*medium;
        }
    } else {
        let hummock=regolith_noise(q/702.);
        let small=undo_turn(hummock.xyz)*medium;
        if moon {
            let basalt=(1.-smoothstep(-2150.,-450.,h))*smoothstep(-0.33,0.56,n.x)*(1.-rugged);
            let mass=regolith_noise((p+vec3f(215.,-310.,103.)*hummock.w*medium)/3170.);
            let scale=0.68+0.73*rugged-0.34*basalt;
            d=(mass.xyz*(189./3170.)+small*(83./702.))*scale;
            colour=0.109*hummock.w*medium+0.052*mass.w;
        } else {
            let fault=survey_relief((p+vec3f(236.,-389.,163.)*hummock.w*medium)/9320.);
            let spread=length(fault.xyz)*(pixel/9320.);
            let front=smoothstep(-0.159-spread,0.126+spread,fault.w);
            let back=1.-smoothstep(0.08-spread,0.65+spread,fault.w);
            let positive=ease_rate(-0.159-spread,0.126+spread,fault.w);
            let negative=ease_rate(0.08-spread,0.65+spread,fault.w);
            let thrust=positive*back-front*negative;
            let scarp=(201.*thrust+123.)/(9320.*(1.+2.*spread));
            d=(fault.xyz*scarp+small*(92./702.))*(0.68+0.61*rugged);
            colour=0.106*front*back+0.14*fault.w+0.074*hummock.w*medium;
        }
        if pixel<1725. {
            let large=crater(n,p,8830.,pixel,moon);
            var bowls=large;
            if pixel<483. {
                let second=crater(survey_turn(n),q,2470.,pixel,moon);
                bowls+=vec4f(undo_turn(second.xyz),second.w);
            }
            d+=bowls.xyz*select(0.62+0.24*rugged,0.79+0.21*rugged,moon);
            colour+=bowls.w*select(0.29,0.58,moon);
        }
    }
    if fine>0. {
        let grain=regolith_noise(p/117.);
        d+=grain.xyz*(0.0692*fine);
        colour+=grain.w*(0.088*fine);
    }
    return vec4f(d,colour)*broad;
}

// The rocky worlds share their quarter-degree height surveys with
// terrain::elevation. Use the extra map's low/high pair only at LOD 0.
fn rocky_height(uv:vec2f) -> f32 {
    // Filter *after* decoding. UNORM8 hardware bilinear quantises
    // the high byte independently and can displace a rim by 250 m.
    let coord=uv*vec2f(1440.,720.)-0.5;
    let cell=vec2i(floor(coord));
    let lo=(cell.x+1440)%1440;
    let hi=(lo+1)%1440;
    let row0=clamp(cell.y,0,719);
    let row1=clamp(cell.y+1,0,719);
    let f=fract(coord);
    let decode=vec2f(255.,65280.);
    let a=dot(textureLoad(detail,vec2i(lo,row0),0).rg,decode)-32768.;
    let b=dot(textureLoad(detail,vec2i(hi,row0),0).rg,decode)-32768.;
    let c=dot(textureLoad(detail,vec2i(lo,row1),0).rg,decode)-32768.;
    let d=dot(textureLoad(detail,vec2i(hi,row1),0).rg,decode)-32768.;
    let h=mix(mix(a,b,f.x),mix(c,d,f.x),f.y);
    let cap=min(uv.y,1.-uv.y)*1440.;
    if cap>=1. { return h; }
    let row=select(0,719,uv.y>0.5);
    let pole=dot(textureLoad(detail,vec2i(0,row),0).rg,decode)-32768.;
    return mix(pole,h,saturate(cap));
}

// The longitude texel collapses at the poles. An isotropic mip there
// would filter across many latitude rows, stretching crater rims into
// spokes. Differentiate heights on a Cartesian tangent chart instead.
// The four locations stay a finite physical distance apart at ±90°.
fn cap_gradient(n:vec3f, radius:f32, pixel:f32) -> vec3f {
    let a=normalize(vec3f(1.,0.,0.)-n.x*n);
    let b=cross(n,a);
    let step=max(6.283185307/1440.,pixel);
    let x1=rocky_height(geographic(n+a*step));
    let x0=rocky_height(geographic(n-a*step));
    let y1=rocky_height(geographic(n+b*step));
    let y0=rocky_height(geographic(n-b*step));
    return (a*(x1-x0)+b*(y1-y0))/(2.*step*radius);
}

// In a resolved pixel follow the actual solar azimuth, including paths
// crossing a pole. A point at angle a on a sphere falls tan(a/2) below
// the observer's tangent. Sample from the near slope to distant rims.
fn rocky_horizon(n:vec3f, sun:vec3f, mu:f32, h:f32, radius:f32, floor_angle:f32) -> f32 {
    let tangent=normalize(sun-n*mu);
    let steps=array<f32,10>(0.48,0.93,1.4,2.,2.8,3.9,5.5,7.9,11.8,17.5);
    // Bound the remaining skyline by a sphere above the highest DEM
    // cell (4173/10428/21124 m). Its apparent slope only decreases
    // along this arc. Once below the current maximum, no later tap can
    // change the result. Keep the lower solar edge only at full weight.
    let top=select(select(4200.,10450.,body.shape.x==3.),21150.,body.shape.x==4.);
    let roof=(top-h)/(radius+top);
    var rise=0.;
    for(var i=0;i<10;i++){
        let k=steps[i]*(6.283185307/1440.);
        let sec=sqrt(1.+k*k);
        if roof*sec<=k*(max(rise,floor_angle)+k/(1.+sec)) {break;}
        let pos=(n+tangent*k)/sec;
        let z=rocky_height(geographic(pos));
        let slope=(z-h)*sec/((radius+z)*k)-k/(1.+sec);
        rise=max(rise,slope);
    }
    return rise;
}

fn rocky_visibility(n:vec3f, l:vec3f, east:vec3f, north:vec3f, h:f32,
                    radius:f32, horizons:vec4f, pixel:f32, disc:f32) -> f32 {
    let mu=clamp(dot(n,l),-1.,1.);
    if mu>=0.63 {return 1.;}
    let edge=disc+0.003+min(0.042,10.4*pixel);
    if mu<=-edge {return 0.;}
    let horizontal=sqrt(1.-mu*mu);
    let dir=vec2f(dot(east,l),dot(north,l))/horizontal;
    let rises=select(horizons.yw,horizons.xz,dir>=vec2f(0.))*0.5;
    let broad=dot(dir*dir,rises);
    let resolve=(1.-smoothstep(0.0027,0.012,pixel))*(1.-smoothstep(0.31,0.62,mu));
    var rise=broad;
    if resolve>0. {
        let floor_angle=select(0.,(mu-edge)/horizontal,resolve>=1.);
        rise=mix(broad,rocky_horizon(n,l,mu,h,radius,floor_angle),resolve);
    }
    return smoothstep(-edge,edge,mu-rise*horizontal);
}

// Mix diffuse and Lommel-Seeliger scattering, using a finite solar
// disc to round off the opposition surge at exact backscatter.
fn rocky_phase(index:i32, cosine:f32, disc:f32) -> f32 {
    let moon=index==3;
    let mars=index==4;
    let shape=select(select(vec4f(0.31,0.056,0.15,0.81),vec4f(0.46,0.042,0.19,0.77),moon),
        vec4f(0.105,0.087,0.08,0.96),mars);
    let half_angle=sqrt((1.-cosine+0.5*disc*disc)/max(1.e-6,1.+cosine));
    let opposition=1.+shape.x/(1.+half_angle/shape.y);
    let b=shape.z;
    let q=1.+b*b-2.*b*cosine;
    return shape.w*opposition*(1.-b*b)*inverseSqrt(q*q*q);
}

fn rocky(n:vec3f, v:vec3f, uv:vec2f, dx:vec2f, dy:vec2f, pixel:f32) -> vec3f {
    let index=i32(body.shape.x);
    let moon=index==3;
    let mars=index==4;
    let l=body.sun.xyz;
    let mu=clamp(dot(n,l),-1.,1.);
    let eye=clamp(dot(n,v),0.,1.);
    let cosine=clamp(dot(v,l),-1.,1.);
    let disc=0.00465047*sqrt(max(0.,body.sun.w));
    let radius=select(select(2439700.,1737400.,moon),3389500.,mars);
    let metres=radius*pixel;
    let base=textureSampleGrad(albedo,surface_filter,uv,dx,dy).rgb;
    var colour=base*select(select(vec3f(1.085,1.028,0.957),vec3f(0.67,0.67,0.68),moon),
        vec3f(1.15,0.88,0.79),mars);
    let polar=length(n.xz);
    let east=vec3f(n.z,0.,-n.x)/max(polar,1.e-6);
    let north=cross(n,east);
    let grades=textureSampleGrad(fields,field_filter,uv,dx,dy);
    let topo=textureSampleGrad(detail,detail_filter,uv,dx,dy);
    let gradient=(grades.rg*255.-128.)/240.;
    let pole=smoothstep(0.,0.055,polar);
    var slope=(east*gradient.x+north*gradient.y)*pole;
    let cap=(1.-smoothstep(0.14,0.295,polar))*(1.-smoothstep(0.006,0.018,pixel));
    if cap>0. {
        slope=mix(slope,cap_gradient(n,radius,pixel),cap);
    }
    var h=0.;
    if pixel<0.012 {
        h=rocky_height(uv);
    }
    let grade=length(slope);
    var micro=vec4f(0.);
    if mu> -0.03 && metres<2020. {
        micro=rocky_detail(index,n,n*radius,metres,h,grade)*smoothstep(-0.03,0.,mu);
    }
    let relief=micro.xyz;
    let pigment=1.+clamp(micro.w,-0.36,0.67);
    let resolved=1.-smoothstep(0.001,0.0046,pixel);
    let rough=smoothstep(0.009,0.095,grade);
    if mars {
        let frost=smoothstep(select(0.994,0.983,n.y>0.),select(0.999,0.996,n.y>0.),abs(n.y));
        let ochre=vec3f(1.,0.52,0.24);
        let ledge=vec3f(1.,0.39,0.28);
        let cliff=max(rough,smoothstep(5200.,15600.,h));
        let local_colour=mix(ochre,ledge,cliff)*max(0.094,colour.r);
        colour=mix(colour,local_colour,resolved*0.48);
        colour=mix(colour,vec3f(0.67,0.774,0.864),frost*0.81);
    } else if moon {
        let low=(1.-smoothstep(-2150.,-450.,h))*smoothstep(-0.33,0.56,n.x);
        let mare=(1.-smoothstep(0.003,0.011,pixel))*(1.-rough)*low*(1.-smoothstep(0.11,0.26,colour.r));
        colour*=mix(vec3f(1.017,1.012,1.008),vec3f(0.88,0.96,1.12),mare);
    } else {
        // The historical polar mosaic already contains strong lighting
        // in a direction independent of today's sun. Ease those colours
        // toward a neutral regolith, letting the DEM carry the shadows.
        let neutral=vec3f(0.100,0.093,0.087);
        colour=mix(neutral,colour,0.15+0.69*smoothstep(0.01,0.29,polar));
        let mature=mix(vec3f(1.06,1.015,0.931),vec3f(0.93,0.97,1.06),rough);
        colour*=mature;
    }
    colour*=pigment;
    let horizons=vec4f(grades.ba,topo.ba)*pole;
    let shadow=rocky_visibility(n,l,east,north,h,radius,horizons,pixel,disc);
    // At several kilometres per pixel, unsmoothed analytic slopes
    // become sparkling facets. Widen the break-up toward the limb.
    var chips=vec3f(0.);
    let lumps=(1.-smoothstep(1400.,6850.,metres))*smoothstep(-0.03,0.,mu);
    if lumps>0. {
        let m=survey_relief(n*(radius/18500.));
        let crags=0.002+0.004*rough;
        let crag_gradient=m.xyz*(crags*lumps);
        let land=select(rough,0.4+0.6*rough,mars);
        colour*=1.+m.w*(0.043+0.066*land)*lumps;
        chips+=crag_gradient;
    }
    // Dust bands follow a body-fixed wind direction and shelter in
    // low plains. Keep pigment independent of the Sun and the eye.
    if mars && lumps>0. {
        let p=n*radius;
        let lee=vec3f(0.49,-0.23,0.841);
        let q=p-0.68*lee*dot(lee,p);
        let mantle=rock_noise(q/13800.);
        let windward=(1.-rough)*(1.-smoothstep(6500.,16000.,h));
        let dust=mantle.w*lumps*windward;
        colour*=1.+vec3f(0.142,0.098,0.074)*dust;
    }
    // Limit the brightest ice and fresh ejecta in albedo space,
    // preserving hue and a smooth first derivative at the shoulder.
    let limit=select(select(0.44,0.405,moon),0.63,mars);
    let peak=max(colour.x,max(colour.y,colour.z));
    let shoulder=0.82*limit;
    if peak>shoulder {
        let tail=peak-shoulder;
        colour*=(shoulder+tail/(1.+tail/(0.18*limit)))/peak;
    }
    let grad=chips+relief*(0.44+0.27*rough);
    let tangent=grad-n*dot(n,grad);
    let bump=normalize(n-slope*1.48-tangent);
    let incidence=max(0.,dot(bump,l));
    let exitance=max(0.,dot(bump,v));
    let ls=2.*incidence/(incidence+exitance+0.022);
    let diffuse=mix(incidence,ls,select(select(0.64,0.78,moon),0.23,mars));
    let brightness=diffuse*shadow*rocky_phase(index,cosine,disc);
    let bounce=smoothstep(-0.01,0.17,mu)*select(0.009,0.102,mars);
    let night=colour*0.002;
    let day=colour*(1.25*brightness+bounce);
    if !mars {return night+day*exposure();}

    let e=10800./3389500.;
    let eye_r=max(1.,length(view.world_position-body.center_radius.xyz)/(body.center_radius.w*max(1.,body.approach.w)));
    let alt=(eye_r-1.)*3389500.;
    var column=chapman(eye,e);
    if alt<152000. {
        let eye_mu=min(1.,sqrt((eye_r-1.)*(eye_r+1.)+eye*eye)/eye_r);
        column=max(0.,column-exp(-alt/10800.)*chapman(eye_mu,e/eye_r));
    }
    let terrain_weight=smoothstep(0.,0.11,eye)*(1.-smoothstep(0.002,0.009,pixel));
    let density=exp(-h*(terrain_weight/10800.));
    let solar_path=chapman(max(0.,mu),e);
    let tau=max(0.,(solar_path+column)*density-2.);
    let direct=exp(-vec3f(0.13,0.19,0.27)*tau);
    let limb_weight=1.-smoothstep(0.,0.11,eye);
    let ray_path=(column+limb_weight*chapman(0.,e))*density;
    let haze=mars_scatter(ray_path,mu,-cosine,0.,smoothstep(3.,27.,ray_path));
    let limb=smoothstep(0.,0.085,eye);
    return night*limb+day*direct*limb*exposure()+haze;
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
    if index>=9 {
        let colour=textureSampleGrad(albedo,surface_filter,coords,dx,dy).rgb;
        let samples=textureSampleGrad(fields,field_filter,coords,dx,dy).rg;
        let gradient=(samples*255.-128.)/240.;
        let east=vec3f(n.z,0.,-n.x)/max(length(n.xz),1.e-6);
        let slope=(east*gradient.x+cross(n,east)*gradient.y)*smoothstep(0.,0.035,length(n.xz));
        let incidence=max(0.,dot(normalize(n-1.65*slope),l));
        let haze=body.air.rgb*pow(1.-clamp(cos_eye,0.,1.),3.2)*0.28;
        let horizon=smoothstep(-0.055,0.047,mu);
        return colour*0.0022+horizon*exposure()*(colour*(1.35*incidence+0.022)+haze);
    }
    var uv=coords;
    if index>=5 || index==1 {
        // Small latitude-dependent shears preserve the measured storm belts.
        let shear=sin(n.y*29.0)*sin(body.shape.z*0.006);
        uv.x+=0.0017*shear;
    }
    if index==2 {return earth(n,v,uv,dx,dy,pixel_rad);}
    if index==0 || index==3 || index==4 {return rocky(n,v,uv,dx,dy,pixel_rad);}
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
    let air=body.air.rgb*pow(max(0.0,1.0-cos_eye),3.2)*smoothstep(-0.081,0.17,mu);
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
    return max(indirect+ambient+(soil*shade+air*0.24)*sunlight,vec3<f32>(0.0));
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
