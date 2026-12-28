// Geology at several spatial frequencies. Hardware derivatives select the
// band-limited mip for each octave, even at a grazing angle in low flight.
import bevy_pbr::render::{
    mesh_view_bindings::view,
    mesh_types::MESH_FLAGS_SHADOW_RECEIVER_BIT,
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing, calculate_tbn_mikktspace},
    forward_io::{VertexOutput, FragmentOutput},
};
@if(VISIBILITY_RANGE_DITHER)
import bevy_pbr::render::pbr_functions::visibility_range_dither;

@group(constants::MATERIAL_BIND_GROUP) @binding(101) var rock: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(102) var grain_sampler: sampler;

@group(constants::MATERIAL_BIND_GROUP) @binding(103) var scans: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(104) var relief: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(105) var<uniform> earth: u32;

fn strata(uv: vec2f) -> vec4f {
    // This is a linear UNORM map. A degenerate anisotropic footprint
    // on a magnified chart can yield non-finite channels on software
    // Vulkan. Do not propagate one bad lookup into every finer UV, the
    // normal and the albedo. Recover only that texel from the same tile.
    let grain = textureSample(rock, grain_sampler, uv);
    if any(bitcast<vec4u>(grain) > vec4u(0x3f800000u)) {
        let size = vec2i(textureDimensions(rock, 0));
        let pixel = clamp(vec2i(fract(uv) * vec2f(size)), vec2i(0), size - vec2i(1));
        return textureLoad(rock, pixel, 0) - vec4f(0.5);
    }
    return grain - vec4f(0.5);
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) front: bool) -> FragmentOutput {
    // The Bevy depth and shadow prepasses use this same screen-space mask.
    // A mismatched colour pass leaves black pixels at a level change.
    @if(VISIBILITY_RANGE_DITHER)
    visibility_range_dither(in.position, in.visibility_range_dither);
    var pbr = pbr_input_from_standard_material(in, front);
    // Outside the shadow cascades even at the corners of the widest
    // view, a subpixel contact ray only self-intersects the distant hills.
    if distance(in.world_position.xyz,view.world_position)>1400.0 {
        pbr.flags &= ~MESH_FLAGS_SHADOW_RECEIVER_BIT;
    }
    @if(VERTEX_UVS_A && VERTEX_UVS_B && VERTEX_TANGENTS) {
        // 2304 m chart phase / 6 m per UV. Each rotation below maps a
        // whole wrap to an integral number of tiles, including on cliffs.
        let region_uv = select(in.uv_b,in.uv/384.0,earth!=0u);
        let region = strata(region_uv);
        let fault = strata(vec2f(region_uv.y*6.0-region_uv.x*2.0,
                                 region_uv.x*6.0+region_uv.y*2.0) + region.ba*0.056);
        // Integer rotations and divisors retain phase at the patch wrap.
        let outcrop = strata(in.uv/64.0 + 0.086*fault.ba);
        let scree = strata(vec2f(-in.uv.y,in.uv.x)/8.0 + 0.046*outcrop.ba);
        let silt = strata(in.uv*0.5 + 0.027*scree.ba);
        let veins = region.b*0.43 + fault.b*0.49 + outcrop.b*0.38 + scree.b*0.32 + silt.b*0.24;
        let pits = fault.a*0.14 + outcrop.a*0.31 + scree.a*0.43 + silt.a*0.26;
        let slope = 1.0 - abs(in.world_normal.y);
        let scatter = clamp(veins*0.81 + pits*0.63,-0.53,0.51);
        let pigment = vec3f(1.0 + scatter) + vec3f(0.18,0.02,-0.12)*veins;
        pbr.material.base_color = vec4f(pbr.material.base_color.rgb * pigment,pbr.material.base_color.a);
        let tbn = calculate_tbn_mikktspace(in.world_normal, in.world_tangent);
        var roughness = 0.84-0.17*veins-0.11*slope;
        // On airless/arid rocky worlds (Mercury, Venus, Moon, Mars), expose
        // stratified dark bedrock on steep crater walls and brighten fine dust
        // settled on flat basin floors.
        if earth == 0u {
            let steep = smoothstep(0.16, 0.56, slope + 0.14 * outcrop.b);
            let bed_phase = in.world_position.y * 0.38 + region.b * 14.0 + fault.a * 3.5 + scree.a * 1.4;
            let bed_band = sin(bed_phase) * (1.0 - smoothstep(0.4, 2.4, fwidth(bed_phase)));
            let dust_pool = (1.0 - steep) * smoothstep(-0.12, 0.42, silt.a + 0.5 * scree.b);
            let bedrock_tint = mix(vec3f(1.0), vec3f(0.76, 0.74, 0.72) * (1.0 + 0.14 * bed_band), steep);
            let dust_tint = mix(vec3f(1.0), vec3f(1.12, 1.09, 1.04), dust_pool * 0.45);
            pbr.material.base_color = vec4f(pbr.material.base_color.rgb * bedrock_tint * dust_tint, pbr.material.base_color.a);
            roughness = mix(roughness + 0.08 * dust_pool, roughness - 0.14, steep);
        }
        @if(VERTEX_COLORS) {
            if earth!=0u {
                let h = in.uv_b.x;
                let grade = length(normalize(in.world_normal).xz);
                let metres = 6.0 * max(length(dpdx(in.uv)),length(dpdy(in.uv)));
                let aerial = smoothstep(0.32,7.5,metres);
                let underfoot = 1.0-smoothstep(0.055,0.45,metres);
                let broken = 0.46*outcrop.b+0.27*scree.b+0.19*silt.a;
                let aridity = clamp(in.color.a+0.23*broken,0.0,1.0);
                let shade = smoothstep(0.06,0.88,in.uv_b.y+0.37*broken);
                let ice = smoothstep(0.0,0.80,-in.uv_b.y+min(0.0,veins*0.41));
                let rock_limit = 0.38+0.13*shade-0.11*aridity-0.07*ice;
                let wall = smoothstep(rock_limit,rock_limit+0.25,grade+0.41*broken);
                let fan = smoothstep(rock_limit-0.18,rock_limit+0.03,grade-0.22*pits)*(1.0-wall);
                let beach = 1.0-smoothstep(2.1,7.6,h+2.1*outcrop.b+0.53*silt.a);
                let damp = 1.0-smoothstep(0.21,1.79,h+0.35*silt.b);
                let desert = smoothstep(0.65,0.92,aridity)*(1.0-ice);
                // Precompute derivatives in uniform control flow so inactive
                // biome layers can skip anisotropic array fetches safely.
                let soil_uv = vec2f(in.uv.y,-in.uv.x)*2.0+0.056*scree.ba;
                let bed_uv = in.uv*0.75+outcrop.ba*0.064;
                let field_uv = in.uv/32.0 + 0.083*fault.rg;
                let cross_uv = vec2f(region_uv.y*7.0-region_uv.x*4.0,
                                    -region_uv.x*7.0-region_uv.y*4.0) + 0.10*region.ba;
                let d_uv_x = dpdx(in.uv);
                let d_uv_y = dpdy(in.uv);
                let d_soil_x = dpdx(soil_uv);
                let d_soil_y = dpdy(soil_uv);
                let d_bed_x = dpdx(bed_uv);
                let d_bed_y = dpdy(bed_uv);
                let d_field_x = dpdx(field_uv);
                let d_field_y = dpdy(field_uv);
                let d_cross_x = dpdx(cross_uv);
                let d_cross_y = dpdy(cross_uv);

                let parcel = smoothstep(-0.32,0.32,fault.b+0.5*outcrop.a+0.4*region.b);
                let snow = ice*(1.0-wall*0.93);
                let gravel = clamp(wall+0.39*fan,0.0,1.0);
                let strand = beach*(1.0-wall);
                let need_meadow = (1.0 - gravel) * (1.0 - snow) * (1.0 - desert) * (1.0 - strand);

                var pasture = vec3f(0.0);
                var turf_n = vec2f(0.0);
                if need_meadow > 0.001 && shade < 0.999 {
                    pasture = textureSampleGrad(scans,grain_sampler,soil_uv,0,d_soil_x,d_soil_y).rgb*vec3f(5.81,7.72,17.7);
                    turf_n = textureSampleGrad(relief,grain_sampler,soil_uv,0,d_soil_x,d_soil_y).rg-0.5;
                }
                var mulch = vec3f(0.0);
                var leaf_n = vec2f(0.0);
                if need_meadow > 0.001 && shade > 0.001 {
                    mulch = textureSampleGrad(scans,grain_sampler,in.uv,1,d_uv_x,d_uv_y).rgb*vec3f(5.5,6.5,10.8);
                    leaf_n = textureSampleGrad(relief,grain_sampler,in.uv,1,d_uv_x,d_uv_y).rg-0.5;
                }
                var stone = vec3f(0.0);
                var rock_n = vec2f(0.0);
                if gravel > 0.001 {
                    stone = textureSampleGrad(scans,grain_sampler,bed_uv,2,d_bed_x,d_bed_y).rgb*vec3f(4.11,6.47,10.3);
                    rock_n = textureSampleGrad(relief,grain_sampler,bed_uv,2,d_bed_x,d_bed_y).rg-0.5;
                }
                var frost = vec3f(0.0);
                var ice_n = vec2f(0.0);
                if snow > 0.001 {
                    frost = textureSampleGrad(scans,grain_sampler,in.uv,3,d_uv_x,d_uv_y).rgb*2.52;
                    ice_n = textureSampleGrad(relief,grain_sampler,in.uv,3,d_uv_x,d_uv_y).rg-0.5;
                }
                var heath = vec3f(0.0);
                var hill_n = vec2f(0.0);
                var moor = vec3f(0.0);
                var heath_n = vec2f(0.0);
                if parcel < 0.999 {
                    if need_meadow > 0.001 {
                        heath = textureSampleGrad(scans,grain_sampler,field_uv,4,d_field_x,d_field_y).rgb;
                    }
                    hill_n = textureSampleGrad(relief,grain_sampler,field_uv,4,d_field_x,d_field_y).rg-0.5;
                }
                if parcel > 0.001 {
                    if need_meadow > 0.001 {
                        moor = textureSampleGrad(scans,grain_sampler,cross_uv,4,d_cross_x,d_cross_y).rgb;
                    }
                    heath_n = textureSampleGrad(relief,grain_sampler,cross_uv,4,d_cross_x,d_cross_y).rg-0.5;
                }

                let fields = mix(heath,moor,parcel)*vec3f(5.47,7.68,28.0);
                let grass = mix(pasture,mulch,shade)*mix(vec3f(1.0),fields,0.25+0.71*aerial);
                // Carry the canopy field out past the last crown. Understory
                // receives dimmer skylight and accumulates dry forest litter.
                let canopy = shade*(1.0-wall)*(1.0-ice)*(1.0-desert);
                let canopy_light = mix(vec3f(1.0), vec3f(0.45,0.54,0.51),canopy*(0.47+0.53*aerial));
                let tint = in.color.rgb*vec3f(0.24,0.18,0.115);
                let straw = smoothstep(0.37,0.82,aridity+0.33*broken)*(1.0-shade);
                let meadow = grass*tint*canopy_light*mix(vec3f(1.0),vec3f(1.21,1.04,0.86),straw);
                let sand = pbr.material.base_color.rgb;
                let rust = smoothstep(-0.28,0.35,region.b+0.65*fault.a);
                let dust = mix(vec3f(0.38,0.242,0.116),vec3f(0.225,0.088,0.036),rust);
                let dunes = dust*mix(vec3f(1.0),sand/max(in.color.rgb,vec3f(0.02))*2.9,0.65);
                let soil = mix(mix(meadow,dunes,desert),frost*vec3f(0.74,0.80,0.88),snow);
                // Tilted sediment bands follow the actual slope. Fade their
                // contrast before a single pixel spans successive beds.
                let layer = 0.47*h+16.0*region.b+2.9*fault.a+1.2*scree.a;
                let band = sin(layer)*(1.0-smoothstep(0.35,2.2,fwidth(layer)));
                let mineral = mix(vec3f(0.114,0.105,0.102),vec3f(0.21,0.162,0.124),rust);
                let moss = (1.0 - aridity) * (1.0 - ice) * smoothstep(0.15, 0.72, -in.world_normal.z) * smoothstep(0.2, 0.65, shade + 0.35) * 0.24;
                let cliff = mix(stone*(0.88+0.19*band)*mineral, vec3f(0.06, 0.11, 0.04), moss);
                let deposit = mix(soil,cliff,gravel)*pigment;
                let dry = mix(deposit,sand,strand);
                // Aridity is stored in the vertex alpha. Keep the surface
                // fully opaque even in the wettest parts of a rainforest.
                pbr.material.base_color=vec4f(dry*(1.0-damp*0.23),1.0);
                let bent = vec2f(-4.0*heath_n.x-7.0*heath_n.y,7.0*heath_n.x-4.0*heath_n.y)/8.062;
                let turf = mix(vec2f(-turf_n.y,turf_n.x),leaf_n,shade);
                let detail = mix(mix(turf,ice_n,snow),rock_n,gravel);
                let relief_xy = detail*(1.48+underfoot*0.56)+mix(hill_n,bent,parcel)*0.84;
                let normal = normalize(tbn*vec3f(relief_xy,1.0));
                pbr.N = normalize(mix(normal,pbr.N,max(strand,desert*(1.0-gravel))));
                let cavity = smoothstep(-0.04,0.28,-pits-0.1*broken);
                pbr.diffuse_occlusion *= (1.0-canopy*0.29)*(1.0-0.25*underfoot*cavity);
                roughness += 0.065*canopy+0.046*straw-0.069*gravel-0.11*snow;
            }
        }
        let ridge = 0.24*outcrop.rg + 0.34*vec2f(scree.g,-scree.r) + 0.28*silt.rg;
        pbr.N = normalize(pbr.N + tbn * vec3f(ridge*(0.88 + 0.62*slope),0.0));
        pbr.material.perceptual_roughness = clamp(roughness,0.50,0.98);
        if earth!=0u {
            let wet = 1.0-smoothstep(0.21,1.79,in.uv_b.x+0.35*silt.b);
            pbr.material.perceptual_roughness=mix(pbr.material.perceptual_roughness,0.26,wet);
        }
        pbr.diffuse_occlusion *= clamp(0.96+pits,0.54,1.0);
    }
    var out: FragmentOutput;
    out.color = main_pass_post_lighting_processing(pbr, apply_pbr_lighting(pbr));
    return out;
}
