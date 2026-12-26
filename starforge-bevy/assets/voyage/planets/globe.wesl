// One direct solar source, evaluated in body-fixed equatorial radii.
// Longitudes run east from +X towards -Z. North is +Y.
import bevy_pbr::render::{mesh_view_bindings::view,forward_io::{VertexOutput,FragmentOutput},};
struct Parameters {
    center_radius: vec4<f32>,
    inverse_spin: vec4<f32>,
    sun: vec4<f32>,
    air: vec4<f32>,
    shape: vec4<f32>,
    approach: vec4<f32>,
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
    return vec2<f32>(0.5-atan2(n.z,n.x)*0.159154943,0.5-asin(clamp(n.y,-1.0,1.0))*0.318309886);
}
fn exposure() -> f32 {
    // Meter each resolved disc independently while retaining real eclipses.
    return pow(max(body.sun.w,0.0),0.075)*smoothstep(0.0,0.00032,body.sun.w);
}
fn ring_density(r:f32,lod:f32) -> vec4<f32> {
    let t=(r-1.11)/(2.33-1.11);
    let texel=textureSampleLevel(fields,field_filter,vec2<f32>(t,0.5),lod);
    let edges=smoothstep(0.0,0.018,t)*(1.0-smoothstep(0.997,1.0,t));
    return vec4<f32>(texel.rgb,texel.a*edges);
}
fn ring_light(p:vec3<f32>,to_eye:vec3<f32>,lod:f32) -> vec4<f32> {
    let l=body.sun.xyz;
    let belt=ring_density(length(p),lod);
    // Intersect the ray toward the Sun with the oblate planet.
    let axis=vec3<f32>(1.0,1.0/body.shape.y,1.0);
    let s=normalize(l*axis);
    let nearest=p+s*max(0.0,-dot(p,s));
    let visibility=smoothstep(0.979,1.019,length(nearest));
    let side=select(0.41,1.0,to_eye.y*l.y>=0.0);
    let forward=pow(max(dot(-to_eye,l),0.0),6.0);
    let reflectance=side*(0.33+0.82*abs(l.y))+forward*0.16;
    let tau=-log(max(0.001,1.0-belt.a));
    let coverage=1.0-exp(-0.71*tau/max(abs(to_eye.y),0.23));
    let inner=mix(vec3<f32>(0.72,0.69,0.70),vec3<f32>(1.05,1.0,0.95),belt.a);
    let color=belt.rgb*inner*exposure()*(0.016+visibility*reflectance);
    return vec4<f32>(color,coverage);
}

// Integrate a short exponential-density chord just outside the solid limb.
// The opaque disc is shaded separately, without an extra full-screen blend.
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
    let mie=0.02/pow(max(0.07,1.57-1.49*cos_theta),1.5);
    var sum=vec3<f32>(0.0);
    for(var i=0;i<6;i++){
        let p=closest+ray*span*((f32(i)+0.5)/3.0-1.0);
        let height=max(0.0,length(p)-1.0);
        let density=exp(-5.2*height/body.air.a);
        let mu=dot(p,sun);
        let day=smoothstep(-0.025,0.11,mu+sqrt(height*2.0));
        let sunset=exp(-abs(mu)*13.0);
        let hue=mix(body.air.rgb,vec3<f32>(0.97,0.25,0.061),0.68*sunset);
        sum+=density*(phase*hue+vec3<f32>(mie))*day;
    }
    return sum*(span*0.26/sqrt(body.air.a))*exposure();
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
    return vec4f(-sign(r.w)*r.xyz,(0.46-abs(r.w))*width);
}

// Reconstruct the same bilinear DEM that the local mesh uses. B and A
// hold the low and high bytes of the biased signed height. The border on
// the worker-prepared subimage makes filtering continuous at longitude 180.
fn regional(uv:vec2f, n:vec3f, source:vec3f, ocean:f32, lod:f32) -> vec4f {
    // Some drivers round linearly filtered UNORM output back to 8 bits.
    // Do the four-tap interpolation in float to avoid 256 m terraces.
    let coord=uv*vec2f(1440.0,720.0)+0.5;
    let cell=vec2i(floor(coord));
    let f=fract(coord);
    let north=mix(textureLoad(fields,cell,0).ba,
                  textureLoad(fields,cell+vec2i(1,0),0).ba,f.x);
    let south=mix(textureLoad(fields,cell+vec2i(0,1),0).ba,
                  textureLoad(fields,cell+vec2i(1,1),0).ba,f.x);
    let packed=mix(north,south,f.y);
    let h=dot(packed,vec2f(255.0,65280.0))-32768.0;
    // Integrally repeating, fixed to the crust. Suppress subpixel bands
    // in oblique views rather than adding high-frequency sparkle at the limb.
    let fine=1.0-smoothstep(-4.9,-2.1,lod);
    let region=uv*vec2f(126.0,63.0);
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
    let fine_ridge=1.0-smoothstep(-6.8,-4.2,lod);
    var ridges=ridge(p,4200.0)*0.29;
    if fine>0.0 { ridges+=ridge(p,870.0)*(0.24*fine); }
    if fine_ridge>0.0 { ridges+=ridge(p,216.0)*(0.16*fine_ridge); }
    let plateau=rock_noise(p/5870.0);
    let relief=h+min(1.0,abs(h)/80.0)*(mountain*ridges.w+238.0*hills*plateau.w)
        +rock*max(0.0,90.0-abs(h)*0.36);
    let local_sea=1.0-smoothstep(-18.0,16.0,relief);
    let woods=mix(vec3f(0.026,0.060,0.016),vec3f(0.120,0.133,0.048),
        smoothstep(-0.39,0.50,rock));
    let snow=smoothstep(3340.0,4490.0,relief+2200.0*pow(abs(n.y),4.0));
    let crust=mix(woods,vec3f(0.139,0.116,0.101),smoothstep(850.0,2150.0,relief));
    let soil=mix(crust,vec3f(0.78,0.82,0.88),snow);
    let original_land=source*(1.0+0.34*rock);
    let gradient=ridges.xyz*mountain+plateau.xyz*(hills*238.0/5870.0);
    let tangent=gradient-n*dot(n,gradient);
    let hillshade=dot(normalize(n-1.7*tangent),body.sun.xyz)-dot(n,body.sun.xyz);
    let relief_light=clamp(1.0+1.6*hillshade+grain*0.32,0.37,1.6);
    let land=mix(soil,original_land,(1.0-ocean)*0.45)*(1.0+rock*0.34)*relief_light;
    let offshore=mix(vec3f(0.006,0.037,0.076),vec3f(0.019,0.116,0.141),
                     1.0-smoothstep(2.0,128.0,-relief));
    return vec4f(mix(land,offshore,local_sea),local_sea);
}

// Opaque Earth only. The troposphere integrates both clouds and shadows.
fn earth(n:vec3<f32>,v:vec3<f32>,uv:vec2<f32>,ground:vec3<f32>,lod:f32) -> vec3<f32> {
    let l=body.sun.xyz;
    let mu=dot(n,l);
    let cos_eye=max(dot(n,v),0.0);
    let day=smoothstep(-0.055,0.075,mu);
    let info=textureSampleLevel(fields,field_filter,uv,lod);
    var sea=1.0-info.r;
    let sun_cos=max(0.0,mu);
    let flash=clamp(dot(reflect(-l,n),v),0.0,1.0);
    let fresnel=0.021+0.979*pow(1.0-cos_eye,5.0);
    let glint=(pow(flash,365.0)*24.0+pow(flash,38.0)*1.3)*fresnel;
    var clear=mix(ground*1.39,ground*0.77+vec3<f32>(0.001,0.013,0.041),sea);
    let approach=body.approach.x*smoothstep(0.038,0.42,cos_eye);
    if approach>0.0 {
        let coast=regional(uv,n,clear,sea,lod);
        clear=mix(clear,coast.rgb,approach);
        sea=mix(sea,coast.a,approach);
    }
    let diffuse=clear*(0.066+sun_cos*1.37)+vec3<f32>(1.0,0.92,0.78)*glint*sea*(1.0-0.86*approach);
    let solar_path=1.0/(sun_cos+0.068)-0.92;
    let view_path=1.0/(cos_eye+0.065)-0.93;
    let rayleigh=vec3<f32>(0.028,0.066,0.145);
    let transmission=exp(-rayleigh*(solar_path+view_path));
    let haze=vec3<f32>(1.0)-exp(-rayleigh*view_path);
    let twilight=exp(-13.0*abs(mu));
    let scattering=mix(body.air.rgb,vec3<f32>(1.28,0.39,0.08),twilight*0.88);
    // Oxygen airglow is enhanced along the longer tangent path through
    // the upper atmosphere. It is emitted above the weather layer.
    let slant=1.0/sqrt(cos_eye*cos_eye+0.028);
    let night=1.0-smoothstep(-0.35,-0.06,mu);
    let airglow=vec3<f32>(0.00038,0.00157,0.00133)*night*slant;
    return airglow+clear*0.002+(diffuse*transmission*day
        +haze*scattering*(0.21+0.72*sun_cos)*smoothstep(-0.16,0.064,mu))*exposure();
}

fn surface(n:vec3<f32>,normal:vec3<f32>,v:vec3<f32>,coords:vec2<f32>,lod:f32,aux_lod:f32) -> vec3<f32> {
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
    let base=textureSampleLevel(albedo,surface_filter,uv,lod).rgb;
    if index==2 {return earth(n,v,uv,base,aux_lod);}
    var diffuse=max(0.0,mu);
    var soil=base;
    var sunlight=exposure();
    let day=smoothstep(-0.041,0.037,mu);
    if index==0 || index==3 || index==4 {
        let slope=(textureSampleLevel(fields,field_filter,uv,aux_lod).rg*255.0-128.0)/240.0;
        let east=normalize(vec3<f32>(n.z,0.0,-n.x)+vec3<f32>(0.0,0.000001,0.0));
        let north=cross(n,east);
        let bump=normalize(normal-1.9*(east*slope.x+north*slope.y));
        let relief=max(0.0,dot(bump,l))*day;
        // Lommel-Seeliger scattering for particulate, airless regolith.
        let regolith=relief/(relief+cos_eye+0.022);
        diffuse=mix(relief,regolith,select(0.66,0.24,index==4));
        if index==4 {
            soil*=vec3<f32>(1.19,0.88,0.81);
        } else if index==0 {
            soil*=vec3<f32>(1.09,1.03,0.94);
        }
    }
    if index==6 && abs(l.y)>0.0001 {
        let p=n*vec3<f32>(1.0,body.shape.y,1.0);
        let t=-p.y/l.y;
        if t>0.0 {
            let crossing=length(p+l*t);
            let opacity=ring_density(crossing,max(lod,0.0)).a;
            sunlight*=1.0-opacity*0.89;
        }
    }
    if index==1 {
        // Sulfuric acid clouds lose blue light along long slant paths.
        soil=base*vec3<f32>(0.78,0.70,0.57);
    }
    if index==5 {
        soil=mix(vec3<f32>(dot(base,vec3<f32>(0.27,0.64,0.09))),base,1.48);
        // Retain the observed vortex texture and emphasize its red-brown
        // chromophores against the more neutral ammonia-ice cloud bands.
        let p=(uv-vec2<f32>(0.361111,0.622222))*vec2<f32>(39.0,24.0);
        let spot=1.0-smoothstep(0.50,1.25,length(p));
        soil*=mix(vec3<f32>(1.0),vec3<f32>(1.19,0.57,0.46),spot);
    }
    if index==8 {soil*=vec3<f32>(0.63,0.87,1.13);}
    let shade=diffuse*1.35+day*select(0.012,0.056,index>=5 || index==1);
    let air=body.air.rgb*pow(1.0-cos_eye,3.2)*smoothstep(-0.081,0.17,mu);
    let rim=select(0.24,0.48,index==4);
    return max(soil*0.0022+(soil*shade+air*rim)*sunlight,vec3<f32>(0.0));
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
    // computing a footprint. Both source images repeat on the U axis only.
    var dx=dpdx(uv);
    var dy=dpdy(uv);
    dx.x-=round(dx.x);
    dy.x-=round(dy.x);
    let rho=max(0.0000001,max(length(dx*vec2<f32>(1.0,0.5)),length(dy*vec2<f32>(1.0,0.5))));
    let lod=log2(rho*f32(textureDimensions(albedo).x));
    let aux=log2(rho*f32(textureDimensions(fields).x));
    let ring_lod=log2(max(1.0,fwidth(length(in.uv))*3357.0));
    if body.shape.w>1.5 {
        let p=vec3<f32>(in.uv.x,0.0,in.uv.y);
        out.color=ring_light(p,normalize(eye-p),ring_lod);
    } else if body.shape.w>0.5 {
        let scatter=limb(n*(1.0+body.air.a),eye/scale);
        // AlphaMode::Add uses premultiplied blending. Zero alpha retains the disc behind the atmosphere.
        out.color=vec4<f32>(scatter*(1.0-body.approach.z),0.0);
    } else {
        let view_dir=normalize(eye-n*scale);
        out.color=vec4<f32>(surface(n,normal,view_dir,uv,lod,aux),1.0);
    }
    return out;
}
