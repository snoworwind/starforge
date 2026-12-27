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
        let hue=mix(body.air.rgb*sun_opt,vec3<f32>(1.05,0.28,0.065),0.74*sunset);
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
    return vec4f(-sign(r.w)*r.xyz,(0.46-abs(r.w))*width);
}

fn earth_dem_sample(uv:vec2f) -> vec3f {
    let coord=uv*vec2f(1440.0,720.0)+0.5;
    let cell=clamp(vec2i(floor(coord)),vec2i(0,0),vec2i(1440,720));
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

// Reconstruct the same bilinear DEM that the local mesh uses. B and A
// hold the low and high bytes of the biased signed height. The border on
// the worker-prepared subimage makes filtering continuous at longitude 180.
fn regional(uv:vec2f, n:vec3f, source:vec3f, ocean:f32, lod:f32) -> vec4f {
    // Some drivers round linearly filtered UNORM output back to 8 bits.
    // Do the four-tap interpolation in float to avoid 256 m terraces.
    let h=earth_dem_sample(uv).x;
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
fn earth(
    n:vec3<f32>,
    v:vec3<f32>,
    uv:vec2<f32>,
    dx:vec2<f32>,
    dy:vec2<f32>,
    ground:vec3<f32>,
    lod:f32,
    pixel_rad:f32,
) -> vec3<f32> {
    let l=body.sun.xyz;
    let mu=dot(n,l);
    let cos_eye=max(dot(n,v),0.0);
    let day=smoothstep(-0.055,0.075,mu);
    let info=textureSampleGrad(fields,field_filter,uv,dx,dy);
    var sea=1.0-info.r;
    let night=1.0-smoothstep(-0.24,-0.02,mu);

    // Only fetch DEM and evaluate continental micro-relief on actual land
    // pixels (or when needed for night-side lowland city clusters).
    var h=0.0;
    var land_n=n;
    var micro_val=0.0;
    let land_frac=1.0-sea;
    if land_frac>0.01 && (day>0.001 || night>0.001) {
        let dem=earth_dem_sample(uv);
        h=dem.x;
        if day>0.001 {
            let east=normalize(vec3<f32>(n.z,0.0,-n.x)+vec3<f32>(0.0,0.000001,0.0));
            let north=cross(n,east);
            let cos_lat=max(0.12,sqrt(max(0.0,1.0-n.y*n.y)));
            let dem_scale=1.0/27800.0;
            let dem_slope=(east*(dem.y/cos_lat)*dem_scale + north*(-dem.z)*dem_scale)*land_frac;

            var micro_grad=vec3f(0.0);
            let w1=detail_fade(240.0,pixel_rad);
            let w2=detail_fade(820.0,pixel_rad);
            let w3=detail_fade(2600.0,pixel_rad);
            if w1>0.01 {
                let r1=ridge(n,1.0/240.0);
                micro_grad+=r1.xyz*w1*0.17;
                micro_val+=r1.w*240.0*w1*0.11;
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
            let relief_boost=clamp(0.45+max(h,0.0)/1600.0,0.45,1.85);
            land_n=normalize(n - (dem_slope*5.2 + micro_tan*relief_boost)*(1.0-body.approach.x*0.75));
        }
    }

    // Perturb ocean specular normal gently with band-limited wave sparkle.
    var sea_n=n;
    if day>0.001 && sea>0.05 {
        let wave_w=detail_fade(900.0,pixel_rad);
        if wave_w>0.01 {
            let wn=rock_noise(n*950.0+vec3f(body.shape.z*0.015,0.0,0.0)).xyz;
            sea_n=normalize(n+(wn-n*dot(n,wn))*(0.018*wave_w));
        }
    }
    let sun_cos=max(0.0,dot(mix(land_n,n,sea),l));
    let flash=clamp(dot(reflect(-l,sea_n),v),0.0,1.0);
    let fresnel=0.021+0.979*pow(1.0-cos_eye,5.0);
    let glint=(pow(flash,365.0)*24.0+pow(flash,38.0)*1.35)*fresnel;
    let sharpened_ground=ground*(1.0+clamp(micro_val,-0.22,0.24)*land_frac*(1.0-body.approach.x*0.7));
    var clear=mix(sharpened_ground*1.39,ground*0.77+vec3<f32>(0.001,0.013,0.041),sea);
    let approach=body.approach.x*smoothstep(0.038,0.42,cos_eye);
    if approach>0.0 {
        let coast=regional(uv,n,clear,sea,lod);
        clear=mix(clear,coast.rgb,approach);
        sea=mix(sea,coast.a,approach);
    }
    let diffuse=clear*(0.066+sun_cos*1.37)+vec3<f32>(1.0,0.92,0.78)*glint*sea*(1.0-0.86*approach);
    let solar_path=1.0/(max(0.0,mu)+0.068)-0.92;
    let view_path=1.0/(cos_eye+0.065)-0.93;
    let rayleigh=vec3<f32>(0.028,0.066,0.145);
    let transmission=exp(-rayleigh*(solar_path+view_path));
    let haze=vec3<f32>(1.0)-exp(-rayleigh*view_path);
    let twilight=exp(-13.0*abs(mu));
    let scattering=mix(body.air.rgb,vec3<f32>(1.28,0.39,0.08),twilight*0.88);
    // Oxygen airglow, subtle night-side city lights, and polar aurora oval.
    let slant=1.0/sqrt(cos_eye*cos_eye+0.028);
    let airglow=vec3<f32>(0.00038,0.00157,0.00133)*night*slant;
    var night_lights=vec3<f32>(0.0);
    if night>0.001 {
        let land_mask=smoothstep(0.25,0.85,1.0-sea)*(1.0-smoothstep(0.62,0.82,abs(n.y)))
            *smoothstep(-20.0,60.0,h)*(1.0-smoothstep(900.0,2100.0,h));
        if land_mask>0.01 {
            let metro=rock_noise(n*42.0).w;
            let town=rock_noise(n*190.0).w;
            let grid=rock_noise(n*640.0).w;
            let cluster=smoothstep(0.26,0.68,metro+0.35*town)*smoothstep(0.18,0.64,town+0.42*grid);
            night_lights+=vec3<f32>(1.0,0.68,0.31)*(cluster*land_mask*0.026*night*(1.0-0.65*approach));
        }
        let mag_pole=normalize(vec3<f32>(0.15,0.97,0.18));
        let mag_lat=abs(dot(n,mag_pole));
        let oval=exp(-pow((mag_lat-0.915)/0.026,2.0));
        if oval>0.01 {
            let lon_a=atan2(n.z,n.x);
            let curtain=0.5+0.5*sin(lon_a*14.0+body.shape.z*0.22+rock_noise(n*12.0).w*5.0);
            let shimmer=smoothstep(0.32,0.95,curtain)*oval*night*min(slant,2.8);
            let aur_col=mix(vec3<f32>(0.06,0.78,0.34),vec3<f32>(0.34,0.16,0.72),smoothstep(0.91,0.95,mag_lat));
            night_lights+=aur_col*(shimmer*0.0042);
        }
    }
    return airglow+night_lights+clear*0.002+(diffuse*transmission*day
        +haze*scattering*(0.21+0.72*max(0.0,mu))*smoothstep(-0.16,0.064,mu))*exposure();
}

fn surface(
    n:vec3<f32>,
    normal:vec3<f32>,
    v:vec3<f32>,
    coords:vec2<f32>,
    dx:vec2<f32>,
    dy:vec2<f32>,
    lod:f32,
    aux_lod:f32,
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
    let base=textureSampleGrad(albedo,surface_filter,uv,dx,dy).rgb;
    if index==2 {return earth(n,v,uv,dx,dy,base,aux_lod,pixel_rad);}
    var diffuse=max(0.0,mu);
    var soil=base;
    var sunlight=exposure();
    let day=smoothstep(-0.041,0.037,mu);
    if (index==0 || index==3 || index==4) && day>0.001 {
        let slope=(textureSampleGrad(fields,field_filter,uv,dx,dy).rg*255.0-128.0)/240.0;
        let east=normalize(vec3<f32>(n.z,0.0,-n.x)+vec3<f32>(0.0,0.000001,0.0));
        let north=cross(n,east);

        // Multi-octave band-limited procedural crater rims, ridges & regolith micro-grain
        // evaluated only on the sunlit hemisphere for peak GPU efficiency.
        var proc_grad=vec3f(0.0);
        var proc_val=0.0;
        let w1=detail_fade(220.0,pixel_rad);
        let w2=detail_fade(760.0,pixel_rad);
        let w3=detail_fade(2400.0,pixel_rad);
        if w1>0.01 {
            let r1=ridge(n,1.0/220.0);
            proc_grad+=r1.xyz*w1*0.23;
            proc_val+=r1.w*220.0*w1*0.13;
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
        let bump=normalize(normal-1.95*(east*slope.x+north*slope.y)-proc_tan*1.35);
        let relief=max(0.0,dot(bump,l))*day;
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
        let p=(uv-vec2<f32>(0.361111,0.622222))*vec2<f32>(39.0,24.0);
        let spot=1.0-smoothstep(0.50,1.25,length(p));
        soil*=mix(vec3<f32>(1.0),vec3<f32>(1.19,0.57,0.46),spot);
    }
    if index==8 {soil*=vec3<f32>(0.63,0.87,1.13);}
    // Band-limited zonal cloud-deck filament & turbulence detail on sunlit hemisphere.
    if (index>=5 || index==1) && day>0.001 {
        let drift=body.shape.z*0.0018;
        let flow=vec3f(n.x+drift*sin(n.y*14.0), n.y*4.8, n.z);
        let wc1=detail_fade(110.0,pixel_rad);
        let wc2=detail_fade(380.0,pixel_rad);
        var band_val=0.0;
        var band_grad=vec3f(0.0);
        if wc1>0.01 {
            let warp=rock_noise(flow*32.0).xyz*0.025;
            let c1=rock_noise((flow+warp)*110.0);
            band_val+=c1.w*wc1*0.12;
            band_grad+=c1.xyz*wc1*0.06;
        }
        if wc2>0.01 {
            let c2=rock_noise(flow*420.0);
            band_val+=c2.w*wc2*0.09;
            band_grad+=c2.xyz*wc2*0.04;
        }
        let strength=select(0.55,1.0,index==5 || index==6);
        soil*=1.0+clamp(band_val*strength,-0.16,0.18);
        let cloud_tan=(band_grad-normal*dot(normal,band_grad))*strength;
        let cloud_n=normalize(normal-cloud_tan*0.65);
        diffuse=max(0.0,dot(cloud_n,l));
    }
    let shade=diffuse*1.35+day*select(0.012,0.056,index>=5 || index==1);
    let twilight=exp(-12.0*abs(mu))*select(0.0,1.0,index==4);
    let air_hue=mix(body.air.rgb,vec3<f32>(1.1,0.44,0.16),twilight*0.65);
    let air=air_hue*pow(1.0-cos_eye,3.2)*smoothstep(-0.081,0.17,mu);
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
    // computing gradients and footprints. Both source images repeat on U.
    var dx=dpdx(uv);
    var dy=dpdy(uv);
    dx.x-=round(dx.x);
    dy.x-=round(dy.x);
    let pixel_rad=max(0.0000001,max(length(dpdx(n)),length(dpdy(n))));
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
        out.color=vec4<f32>(surface(n,normal,view_dir,uv,dx,dy,lod,aux,pixel_rad),1.0);
    }
    return out;
}
