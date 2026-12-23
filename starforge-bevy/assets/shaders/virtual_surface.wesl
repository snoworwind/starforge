// Virtual 16m albedo texels for restored terrain. All virtual addresses are
// tile-local, so eviction, mesh relocation and world changes are atomic.
import bevy_pbr::render::{
    mesh_bindings::mesh,
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
    forward_io::{VertexOutput, FragmentOutput},
};
@group(2) @binding(11) var<storage,read> words:array<u32>;

// BEGIN VIRTUAL LOOKUP
fn channel(slot:u32,i:u32)->u32{
    let pair=unpack2x16float(words[slot*6u+4u+(i>>1u)]);
    return u32(pair[i&1u]);
}
fn pigment(code:u32)->vec3f{
    let c=vec3f(f32(code&15u),f32((code>>4u)&15u),f32(code>>8u))/vec3f(15.,15.,7.);
    return c*c;
}
fn resolve(header:u32,uv:vec2f,span:f32,base:vec3f)->vec3f{
    let width=channel(header,2u);
    let cell=min(vec2u(uv),vec2u(4u*width-1u));
    let coarse=cell/(width/4u);
    let parent=channel(header-64u+coarse.y*4u+coarse.x/4u,coarse.x&3u);
    let tint=mix(base,pigment(parent),0.22);
    let offset=channel(header,1u);
    if offset<=64u || span>=1.5 {return tint;}
    let table=header-offset;
    let page=(cell.y/4u)*width+cell.x/4u;
    let physical=channel(table+page/4u,page&3u);
    if physical==0u {return tint;}
    let value=channel(table+physical+cell.y%4u,cell.x%4u);
    if value==0u {return tint;}
    return mix(tint,pigment(value),0.53*(1.-smoothstep(0.45,1.5,span)));
}
// END VIRTUAL LOOKUP

@fragment
fn fragment(in:VertexOutput,@builtin(front_facing) front:bool)->FragmentOutput {
    var surface=in;
    let extent=fwidth(in.uv);
    let span=max(extent.x,extent.y);
    let entry=mesh[in.instance_index];
    if (entry.tag>>24u)==0x48u && (entry.tag&511u)!=0u && all(in.uv>=vec2f(0.)) && span<5. {
        let header=entry.first_vertex_index+((entry.tag>>9u)&32767u)-1u;
        let rgb=resolve(header,in.uv,span,in.color.rgb);
        let fade=smoothstep(0.30,0.80,in.world_normal.y)*(1.-smoothstep(1.5,5.,span));
        surface.color=vec4f(mix(in.color.rgb,rgb,fade),in.color.a);
    }
    let pbr=pbr_input_from_standard_material(surface,front);
    var out:FragmentOutput;
    out.color=main_pass_post_lighting_processing(pbr,apply_pbr_lighting(pbr));
    return out;
}
