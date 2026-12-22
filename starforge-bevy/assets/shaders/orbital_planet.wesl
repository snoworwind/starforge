// Analytic surface, cloud decks and thin scattering limb in planet radii.
import bevy_pbr::render::{mesh_view_bindings::view,forward_io::{VertexOutput,FragmentOutput},};
@group(constants::MATERIAL_BIND_GROUP) @binding(0) var terrain: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var ground_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var noise_lut: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var cloud_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(4) var<uniform> sphere: vec4<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(5) var<uniform> rotation: vec4<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(6) var<uniform> sun_time: vec4<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(7) var<uniform> params: vec4<f32>;

fn surface_at(uv:vec2<f32>,lod:f32)->vec4<f32>{
    let size=vec2<f32>(textureDimensions(terrain));
    let grid=vec2<f32>(fract(uv.x),clamp(uv.y,0.0,1.0));
    return textureSampleLevel(terrain,ground_sampler,(grid*(size-1.0)+0.5)/size,lod);
}
fn rotate(v:vec3<f32>)->vec3<f32>{
    return v + 2.0*cross(rotation.xyz,cross(rotation.xyz,v)+rotation.w*v);
}
fn coords(n:vec3<f32>)->vec2<f32>{
    return vec2<f32>(0.5-atan2(n.z,n.x)*0.15915494,0.5-asin(clamp(n.y,-1.0,1.0))*0.31830989);
}
@group(constants::MATERIAL_BIND_GROUP) @binding(8) var detail_map: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(9) var<uniform> tile: vec4<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(10) var<uniform> east: vec4<f32>;

@group(constants::MATERIAL_BIND_GROUP) @binding(11) var approach_map: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(12) var<uniform> close_tile: vec4<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(13) var<uniform> close_east: vec4<f32>;

// Continuous seeded 3D value noise. Both z slices share one filtered fetch.
fn field(p:vec3<f32>)->f32{
    let cell=floor(p);
    let t=fract(p);
    let q=t*t*(3.0-2.0*t);
    let st=cell.xy+vec2<f32>(37.0,17.0)*cell.z+q.xy;
    let pair=textureSampleLevel(noise_lut,cloud_sampler,(st+0.5)/256.0,0.0).rg;
    return mix(pair.x,pair.y,q.z)-0.5;
}
fn relief(p:vec3<f32>)->f32{
    return field(p)+0.52*field(p.zxy*2.11)+0.27*field(p.yzx*4.32)+0.14*field(p*8.73);
}
fn regional(n:vec3<f32>,footprint:f32)->vec4<f32>{
    let uv=coords(n);
    let resolution=f32(textureDimensions(terrain).x);
    let base=surface_at(uv,log2(max(1.0,footprint*resolution*0.16)));
    let z=dot(n,tile.xyz);
    if tile.w<=0.0 || z<0.79 {return base;}
    let q=vec2<f32>(dot(east.xyz,n),dot(cross(tile.xyz,east.xyz),n))/(tile.w*z);
    let weight=east.w*(1.0-smoothstep(0.72,0.99,max(abs(q.x),abs(q.y))));
    if weight<=0.0 {return base;}
    let size=f32(textureDimensions(detail_map).x);
    let lod=log2(max(1.0,footprint*size/(2.0*tile.w*z*z)));
    let fine=textureSampleLevel(detail_map,ground_sampler,0.5+q*(0.5-0.5/size),lod);
    return mix(base,fine,weight);
}
fn surface(n:vec3<f32>,footprint:f32)->vec4<f32>{
    let base=regional(n,footprint);
    let z=dot(n,close_tile.xyz);
    if close_tile.w<=0.0 || z<0.99 {return base;}
    let q=vec2<f32>(dot(close_east.xyz,n),dot(cross(close_tile.xyz,close_east.xyz),n))/(close_tile.w*z);
    let weight=close_east.w*(1.0-smoothstep(0.68,0.99,max(abs(q.x),abs(q.y))));
    if weight<=0.0 {return base;}
    let size=f32(textureDimensions(approach_map).x);
    let lod=log2(max(1.0,footprint*size/(2.0*close_tile.w*z*z)));
    let fine=textureSampleLevel(approach_map,ground_sampler,0.5+q*(0.5-0.5/size),lod);
    return mix(base,fine,weight);
}
// Zonal winds and a low frequency curl bend the smaller weather systems.
fn weather(n:vec3<f32>,time:f32)->f32{
    let angle=time*(0.0013-0.0011*n.y*n.y)+0.12*sin(n.y*11.0);
    let c=cos(angle);
    let s=sin(angle);
    let p=vec3<f32>(c*n.x-s*n.z,n.y,s*n.x+c*n.z)*10.0;
    let curl=vec3<f32>(field(p),field(p.zxy+5.2),field(p.yzx-8.7));
    let q=p+curl*0.38;
    return 0.63*field(q*1.43)+0.36*field(q*4.32)+0.24*field(q*11.7)
        +0.15*field(q*29.4)+0.09*field(q*70.2)+0.055*field(q*162.0);
}
@fragment
fn fragment(in:VertexOutput)->FragmentOutput {
    var out:FragmentOutput;
    let d=rotate(normalize(in.world_position.xyz-view.world_position));
    let origin=rotate((view.world_position-sphere.xyz)/sphere.w);
    let closest=origin-dot(origin,d)*d;
    let impact=dot(closest,closest);
    let n=normalize(closest-d*sqrt(max(0.0,1.0-impact)));
    let footprint=max(0.00001,max(length(dpdx(n)),length(dpdy(n))));
    let edge=max(0.00004,0.6*fwidth(impact));
    let l=normalize(sun_time.xyz);
    let mu=dot(n,l);
    let day=smoothstep(-0.11,0.16,mu);
    let view_cos=clamp(dot(n,-d),0.0,1.0);
    let warm=vec3<f32>(1.0,0.32,0.075);
    let sunset=exp(-abs(mu)*11.0);
    let ground=surface(n,footprint);
    let u=normalize(cross(select(vec3<f32>(0.,1.,0.),vec3<f32>(1.,0.,0.),abs(n.y)>0.98),n));
    let v=cross(n,u);
    let stride=clamp(footprint,0.00155,0.014);
    let slope=vec2<f32>(surface(normalize(n+u*stride),footprint).a,
        surface(normalize(n+v*stride),footprint).a)-ground.aa;
    let fine=1.0-smoothstep(0.0007,0.004,footprint);
    let grit=relief(n*155.0)*fine;
    let rock=field(n*1620.0)*fine;
    // Microtexture affects albedo only. Keep the shoreline tied to voxel heights.
    let h=ground.a-0.5;
    let coast=clamp(footprint*3.5,0.003,0.065);
    let ocean=(1.0-params.w)*(1.0-smoothstep(-coast,coast,h));
    let normal=normalize(n-(u*slope.x+v*slope.y)*min(1.55,0.0032/stride));
    let diffuse=max(0.0,dot(normal,l));
    let stone=vec3<f32>(0.19,0.155,0.103);
    var land=mix(ground.rgb,stone,0.32*smoothstep(0.16,0.45,h));
    land*=clamp(0.92+0.52*grit+0.35*rock,0.53,1.38);
    let water=mix(vec3<f32>(0.002,0.014,0.049),vec3<f32>(0.008,0.132,0.159),exp(min(0.0,h)*29.0));
    let glint=pow(max(0.0,dot(reflect(d,n),l)),138.0);
    let fresnel=0.021+0.979*pow(1.0-view_cos,5.0);
    var color=land*(0.018+day*(0.12+1.56*diffuse));
    color=mix(color,day*(water*(0.35+max(mu,0.0))+glint*(0.32+fresnel*3.2)),ocean*(1.0-params.z));
    if params.z>0.5 {
        let fault=abs(relief(n*37.0)+grit*0.24);
        let fissure=(1.0-smoothstep(0.012,0.054,fault))*(1.0-smoothstep(0.04,0.32,h));
        let melt=max(1.0-smoothstep(-0.06,0.018,h),fissure);
        color=color*vec3<f32>(0.39,0.27,0.25)+vec3<f32>(1.52,0.16,0.008)*melt*melt;
    }
    if params.y>0.5 {
        let base=normalize(closest-d*sqrt(max(0.0,1.0201-impact)));
        let top=normalize(closest-d*sqrt(max(0.0,1.0262-impact)));
        let low=weather(base,sun_time.w);
        let high=weather(top,sun_time.w);
        let bias=params.y-1.0;
        let density=smoothstep(0.028,0.285,low*0.56+high*0.44+bias);
        let shadow_dir=normalize(n+l*(0.011/max(mu,0.15)));
        let shadow=smoothstep(0.025,0.27,weather(shadow_dir,sun_time.w)+bias);
        color*=1.0-0.56*shadow*day;
        let light_dir=normalize(top+l*0.003);
        let billow=clamp((high-weather(light_dir,sun_time.w))*2.6,-0.4,0.42);
        let white=mix(mix(vec3<f32>(0.94,0.97,1.0),vec3<f32>(0.29,0.19,0.16),params.z),warm,sunset*0.88);
        let lighting=white*(0.007+day*(0.23+max(0.0,mu)*(1.12+billow)))+vec3<f32>(0.016,0.036,0.081)*day;
        let cirrus=smoothstep(0.12,0.38,field(top*49.0+top.yzx*5.0)+grit*0.2);
        color=mix(color,lighting,clamp(density+cirrus*0.13,0.0,1.0));
    }
    // Approximate optical depth in an exponential atmosphere along grazing rays.
    let path=inverseSqrt(view_cos*view_cos+0.004);
    let air=mix(vec3<f32>(0.105,0.36,0.98),warm,params.z*0.84+sunset*0.83*(1.0-params.z));
    let forward=pow(max(0.0,dot(d,l)),16.0);
    let haze=air*(0.006+day*(0.38+0.32*max(0.0,mu)+0.21*forward)+sunset*0.48);
    let transmission=exp(-vec3<f32>(0.035,0.065,0.119)*path);
    color=color*transmission+haze*(1.0-transmission);
    let altitude=max(0.0,sqrt(impact)-1.0);
    let halo=(1.0-exp(-1.55*exp(-altitude*180.0)))*(1.0-smoothstep(0.020,0.03,altitude));
    let disk=1.0-smoothstep(1.0-edge,1.0+edge,impact);
    out.color=vec4<f32>(mix(haze,color,disk),params.x*mix(halo,1.0,disk));
    return out;
}
