// The detail chart covers 2304 m between phase changes. One unit is 6 m
// on Earth and 9 m elsewhere. All tile rotations repeat on that boundary.
import bevy_pbr::render::{
    mesh_view_bindings::{view, lights, globals},
    mesh_types::MESH_FLAGS_SHADOW_RECEIVER_BIT,
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing, calculate_tbn_mikktspace},
    forward_io::{VertexOutput, FragmentOutput},
};
@if(VISIBILITY_RANGE_DITHER)
import bevy_pbr::render::pbr_functions::visibility_range_dither;

struct Survey {
    surface: vec4f,
    spin: vec4f,
    waves: vec4f,
};
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var relief: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(102) var grain_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(103) var scans: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(104) var atlas: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(105) var<uniform> survey: Survey;

// The last mip of the linear mineral field has a small positive bias,
// particularly in blue. Fade to zero before an octave is wholly unresolved.
fn strata(uv: vec2f, span: f32) -> vec4f {
    let dx = dpdx(uv);
    let dy = dpdy(uv);
    if span >= 0.24 { return vec4f(0.0); }
    var sample = textureSampleGrad(relief,grain_sampler,uv,0,dx,dy);
    // Recover a non-finite anisotropic lookup from the same UNORM layer.
    if any(bitcast<vec4u>(sample) > vec4u(0x3f800000u)) {
        let size = vec2i(textureDimensions(relief, 0));
        let pixel = clamp(vec2i(fract(uv) * vec2f(size)), vec2i(0), size - vec2i(1));
        sample = textureLoad(relief, pixel, 0, 0);
    }
    return (sample-vec4f(0.502,0.502,0.533,0.50))*(1.0-smoothstep(0.06,0.24,span));
}

// Asymmetric cross section with a gentle back and a steeper lip. Return
// both height and slope. Fade before the short face falls below one pixel.
fn profile(phase: f32) -> vec2f {
    let width = fwidth(phase);
    let t = fract(phase);
    let x = min(t/0.69,(1.0-t)/0.31);
    let slope = x*(1.0-x)*select(1.0,-0.69/0.31,t>0.69);
    return vec2f(x*x*(3.0-2.0*x)-0.5,slope)*(1.0-smoothstep(0.065,0.34,width));
}

// Shallow sub-metre impacts below the last triangulated crater size. The
// jittered blanket ends inside its cell. UV0 wraps after exactly 2048 cells.
fn pit(uv: vec2f, span: f32, weather: f32) -> vec4f {
    let q = uv*8.0;
    let cell = vec2u(vec2i(floor(q))) & vec2u(2047u);
    var bits = (cell.x*0x32bd3663u) ^ (cell.y*0x70eeca35u);
    bits = (bits ^ (bits>>16u))*0x7feb352du;
    bits = (bits ^ (bits>>15u))*0x846ca68bu;
    let jitter = vec2f(vec2u(bits,bits>>8u)&vec2u(255u))*(0.46/255.0);
    let d = fract(q)-0.27-jitter;
    let radius = 0.043+f32((bits>>16u)&255u)*(0.118/255.0);
    let r = length(d)*(1.0+weather*0.27)/radius;
    let age = f32(bits>>24u)/255.0;
    let depth = smoothstep(0.10,1.0,age)*(1.0-smoothstep(0.10,0.65,8.0*span/radius));
    let t = min(1.0,r);
    let rim = max(0.0,1.0-abs(r-1.0)*2.5);
    let slope = -1.62*t*(1.0-t)+0.76*sign(r-1.0)*rim*(1.0-rim);
    let bowl = 1.0-t*t*(3.0-2.0*t);
    return vec4f(d*(slope/max(r*radius,0.0001)),0.30*rim-0.18*bowl,bowl)*depth;
}

// Same inverse spin and pixel-centred longitude convention as globe.wesl.
// Correct the gradients at the date line. Clamp the footprint at both poles
// because the shared mineral sampler repeats along both axes.
fn regional_colour(up: vec3f) -> vec4f {
    let q = survey.spin;
    let n = up+2.0*cross(q.xyz,cross(q.xyz,up)+q.w*up);
    let east = select(n.x,1.0,abs(n.x)+abs(n.z)<0.0000001);
    var uv = vec2f(0.5-atan2(n.z,east)*0.159154943,0.5-asin(clamp(n.y,-1.0,1.0))*0.318309886);
    var dx = dpdx(uv);
    var dy = dpdy(uv);
    dx.x -= round(dx.x);
    dy.x -= round(dy.x);
    let limit = min(0.49,max(0.0005,abs(dx.y)+abs(dy.y)));
    uv.y = clamp(uv.y,limit,1.0-limit);
    return vec4f(textureSampleGrad(atlas,grain_sampler,uv,dx,dy).rgb,abs(n.y));
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) front: bool) -> FragmentOutput {
    // The Bevy depth and shadow prepasses use this same screen-space mask.
    // A mismatched colour pass leaves black pixels at a level change.
    @if(VISIBILITY_RANGE_DITHER)
    visibility_range_dither(in.position, in.visibility_range_dither);
    var pbr = pbr_input_from_standard_material(in, front);
    var above_air = 0.0;
    var sky_fill = vec3f(0.0);
    // The final directional cascade is cut off in view space. Stagger
    // receiver retirement across its last fifth, preserving the corners
    // of the screen and skipping the subpixel contact trace beyond it.
    let depth = -(view.view_from_world*in.world_position).z;
    let far = select(640.0,5100.0,survey.surface.x==2.0);
    if depth > far*0.8 {
        let order = fract(52.982*fract(dot(in.position.xy,vec2f(0.06711056,0.00583715))));
        if smoothstep(far*0.8,far,depth) >= order {
            pbr.flags &= ~MESH_FLAGS_SHADOW_RECEIVER_BIT;
        }
    }
    @if(VERTEX_UVS_A && VERTEX_UVS_B && VERTEX_TANGENTS && VERTEX_COLORS) {
        let body = u32(survey.surface.x);
        let earth = body == 2u;
        let h = select((in.color.a-0.5)*65536.0,in.uv_b.x,earth);
        let xz = in.world_position.xz/(survey.surface.y+h);
        let up = vec3f(xz.x,sqrt(max(0.0,1.0-dot(xz,xz))),xz.y);
        let geometric_normal = normalize(in.world_normal);
        let uphill = up-geometric_normal*dot(up,geometric_normal);
        let grade = length(uphill);
        let tbn = calculate_tbn_mikktspace(in.world_normal, in.world_tangent);

        // Use projected area, with an anisotropy bound, for the octave fades.
        // Each surviving lookup still receives the full warped gradients.
        let d_uv_x = dpdx(in.uv);
        let d_uv_y = dpdy(in.uv);
        let area = abs(d_uv_x.x*d_uv_y.y-d_uv_x.y*d_uv_y.x);
        let major2 = max(dot(d_uv_x,d_uv_x),dot(d_uv_y,d_uv_y));
        let span = sqrt(max(area,0.0625*major2));
        let region_uv = select(in.uv_b,in.uv/384.0,earth);
        // Near the great circle where the regional projection runs
        // edge-on, its texels can streak across kilometres. Suppress the
        // stretched octaves using the two charts' area ratio.
        let d_region_x = dpdx(region_uv);
        let d_region_y = dpdy(region_uv);
        let projected = abs(d_region_x.x*d_region_y.y-d_region_x.y*d_region_y.x);
        let scale = select(9.0/49152.0,1.0/384.0,earth);
        let stretch = projected/max(1.0e-17,area*scale*scale);
        let weight = mix(1.0,smoothstep(0.11,0.52,stretch),smoothstep(0.05,0.33,span));
        let region = strata(region_uv,span*scale)*weight;
        let fault = strata(vec2f(region_uv.y*6.0-region_uv.x*2.0,
                                 region_uv.x*6.0+region_uv.y*2.0)+region.ba*0.056,span*scale*6.325)*weight;
        let outcrop = strata(in.uv/64.0+0.086*fault.ba,span/64.0);
        let scree = strata(vec2f(-in.uv.y,in.uv.x)/8.0+0.046*outcrop.ba,span/8.0);
        let silt = strata(in.uv*0.5+0.027*scree.ba,span*0.5);
        let veins = region.b*0.43 + fault.b*0.49 + outcrop.b*0.38 + scree.b*0.32 + silt.b*0.24;
        let pits = fault.a*0.14 + outcrop.a*0.31 + scree.a*0.43 + silt.a*0.26;
        let scatter = clamp(veins*0.81 + pits*0.63,-0.53,0.51);
        let ridge = 0.24*outcrop.rg+0.34*vec2f(scree.g,-scree.r)+0.28*silt.rg;
        let cut = smoothstep(0.025,0.19,-pits-0.04*silt.b);
        let approach = survey.surface.z;
        var regional = vec3f(0.0);
        var latitude = 0.0;
        if approach > 0.0 {
            let chart = regional_colour(up);
            regional = chart.rgb*survey.surface.w;
            latitude = chart.a;
        }
        // The orbit shader uses diffuse radiance 1.35, while Bevy's
        // irradiance and EV100 yield about 3.34 for unit Lambert albedo.
        // Absorb the solar colour difference and avoid adding a second
        // specular lobe to the illuminated atlas at the handover.
        pbr.material.reflectance *= 1.0-0.65*approach;
        var roughness = 0.86-0.13*veins;
        var relief_scale = 0.72+0.56*grade;
        if !earth {
            let exposed = smoothstep(0.115,0.44,grade+0.19*outcrop.b+0.08*scree.a);
            let base = pbr.material.base_color.rgb;
            let ratio = in.color.gb/max(in.color.r,0.01);
            var tint = base;
            var slope = vec3f(0.0);
            var normal_strength = 0.72;
            var dust = 1.0-exposed;
            if body == 0u || body == 3u {
                // The lunar mare / highland and Mercurian thrust fields vary
                // in chromaticity even when the same ejecta brightens them.
                let moon = body == 3u;
                let mare = smoothstep(0.96,1.16,ratio.y);
                let fault_face = smoothstep(0.055,0.28,grade+0.17*fault.a+0.08*outcrop.b);
                let breaks = smoothstep(0.10,0.38,-scree.a-0.55*silt.a);
                if moon {
                    let gardened = (1.0-0.49*mare)*(1.0-0.47*exposed);
                    tint *= mix(vec3f(0.89,0.99,1.16),vec3f(0.73,0.82,0.96),mare);
                    tint *= 1.0+scatter*(0.60+0.22*exposed)-0.16*breaks*gardened;
                    dust = 1.0-0.82*exposed;
                    normal_strength = 0.73+0.19*exposed;
                    relief_scale *= 0.78+0.35*exposed;
                    tint = mix(tint,regional*vec3f(0.39,0.40,0.425)*(1.0+0.41*scatter),0.985*approach);
                } else {
                    // Smooth intercrater plains run up against compressed,
                    // broken scarps. Pale hollows collect along the breaks.
                    let scarp = profile(0.031*h+0.97*region.b+0.36*fault.b+0.10*scree.b);
                    let hollow = breaks*fault_face;
                    tint *= mix(vec3f(0.88,0.98,1.15),vec3f(0.68,0.72,0.82),fault_face);
                    tint *= 1.0+0.81*scatter+0.48*fault_face*scarp.x;
                    tint *= vec3f(1.0)+vec3f(0.25,0.43,0.62)*hollow;
                    slope -= uphill*(1.38*scarp.y*fault_face);
                    dust = 1.0-fault_face;
                    normal_strength = 0.78+0.17*fault_face;
                    tint = mix(tint,regional*vec3f(0.42,0.41,0.39)*(1.0+0.39*scatter),0.985*approach);
                }
                if span < 0.014 {
                    let impact = pit(in.uv,span,silt.b)*dust*select(0.43,1.0,moon);
                    slope += tbn*vec3f(impact.xy,0.0);
                    tint *= 1.0+impact.z;
                    pbr.diffuse_occlusion *= 1.0-0.44*impact.w;
                }
                roughness = 0.76+0.19*dust-0.08*veins;
            } else if body == 1u {
                // Crossing fractures expose dark basalt in the tesserae.
                // The lava plains carry fewer joints and longer flow fronts.
                let high = smoothstep(140.0,2850.0,h+470.0*region.b);
                let tectonic = max(high,exposed);
                let flow = profile(0.028*h+1.71*fault.b+0.53*outcrop.b+0.18*scree.a);
                let plates = vec2f(dot(in.uv,vec2f(13.0,-7.0)),dot(in.uv,vec2f(4.0,9.0)))
                    + 1.87*region.ba + 0.59*vec2f(scree.b,silt.b);
                let seam = fract(plates)-0.5;
                let face = 1.0-smoothstep(vec2f(0.0),vec2f(0.09),abs(seam));
                let resolved = 1.0-smoothstep(vec2f(0.015),vec2f(0.088),fwidth(plates));
                let cracks = face*resolved*tectonic*smoothstep(vec2f(-0.22),vec2f(0.17),-scree.ba);
                let joint = max(cut,cracks.x+cracks.y*(1.0-cracks.x));
                let basalt = clamp(0.16+0.48*tectonic+0.42*joint-0.72*veins,0.0,1.0);
                tint *= mix(vec3f(1.27,1.55,2.03),vec3f(0.66,0.89,1.37),basalt);
                tint *= 1.0+0.51*scatter-0.24*joint+flow.x*(0.28-0.18*tectonic);
                let taper = sign(seam)*cracks*(1.0-face);
                slope -= tbn*vec3f(1.34*taper.x+0.62*taper.y,1.42*taper.y-0.72*taper.x,0.0);
                slope -= uphill*flow.y*(0.83-0.43*tectonic);
                normal_strength = 0.42+0.23*basalt;
                relief_scale = 0.68+0.49*tectonic+0.39*joint;
                roughness = 0.89-0.17*basalt+0.08*joint;
                dust = 1.0-basalt;
            } else {
                // The green/red ratio tracks the exact mobile sand field
                // used by the mesh. Polar ice and volcanic summits exclude it.
                let ice = smoothstep(0.29,1.32,ratio.y);
                let shield = smoothstep(7100.0,16500.0,h);
                dust = smoothstep(0.418,0.487,ratio.x+0.023*scree.b-0.02*pits)
                    *(1.0-0.85*exposed)*(1.0-0.80*shield)*(1.0-ice);
                let rock_face = (1.0-dust)*(1.0-ice)*max(exposed,0.48*shield);
                let bed = profile(0.086*h+2.7*region.b+0.59*fault.b+0.21*outcrop.b+0.10*scree.a);
                let ledge = smoothstep(-0.16,0.42,bed.x+0.36*outcrop.a);
                let crust = mix(vec3f(0.45,0.65,1.03),vec3f(0.99,1.18,1.34),ledge);
                tint *= mix(vec3f(1.0,1.02,1.23),crust,rock_face);
                tint *= mix(vec3f(1.0),vec3f(1.06,1.07,1.01),dust);
                // Frost buries the dark pebbles in the sand scan. Exposed
                // scarps reveal ochre dust between the bright ice layers.
                let frost = mix(in.color.rgb*vec3f(0.28,0.30,0.31),base*vec3f(1.34,1.65,2.20),0.12);
                let scar = smoothstep(0.065,0.26,grade-0.24*veins);
                let buried = scar*smoothstep(0.02,0.44,-bed.x-0.31*outcrop.a);
                tint = mix(tint,frost*(vec3f(1.0)-vec3f(0.26,0.42,0.57)*buried),ice);
                tint *= 1.0+scatter*(0.78-0.31*dust-0.55*ice)-0.24*rock_face*cut;
                slope -= uphill*(1.25*bed.y*rock_face);
                // 131072 full ripples per 49152 m chart = 37.5 cm.
                // The projected gradient orients the shaded slip face even
                // where the pilot's tangent frame has crossed a pole.
                let phase = in.uv_b.x*131072.0+0.91*outcrop.b+0.42*scree.b+0.086*silt.b;
                let ripple = profile(phase)*dust*(1.0-smoothstep(0.006,0.024,span));
                let dx = dpdx(in.world_position.xyz);
                let dy = dpdy(in.world_position.xyz);
                let wind = dx*dpdy(phase)-dy*dpdx(phase);
                if abs(ripple.y) > 0.0001 {
                    let tangent = cross(wind,geometric_normal);
                    slope -= tangent*(0.39*ripple.y*inverseSqrt(max(1.0e-18,dot(tangent,tangent))));
                }
                tint *= 1.0+0.21*ripple.x;
                normal_strength = 0.68-0.25*dust-0.49*ice;
                relief_scale *= 1.0+0.52*rock_face-0.51*dust-0.55*ice;
                roughness = 0.84+0.10*dust-0.14*rock_face-0.11*ice;
                let cap = smoothstep(0.92,0.97,latitude);
                let polar = mix(regional*vec3f(1.19,0.88,0.81),vec3f(0.86,0.84,0.82)*survey.surface.w,0.28*cap);
                tint = mix(tint,polar*vec3f(0.39,0.40,0.415)*(1.0+0.36*scatter),approach*0.985);
            }
            // Bounded Lommel-Seeliger / Lambert ratio for regolith. Keep
            // the same particulate fraction as globe.wesl at high altitude.
            let particulate = select(0.66*mix(dust,1.0,approach),0.24*approach,body==4u);
            if body!=1u && particulate>0.0 && lights.n_directional_lights>0u {
                let solar = lights.directional_lights[0].direction_to_light;
                let mu = max(0.0,dot(geometric_normal,solar));
                let eye = max(0.0,dot(geometric_normal,pbr.V));
                tint *= mix(1.0,clamp(1.0/(mu+eye+0.022),0.48,1.85),particulate);
            }
            pbr.material.base_color = vec4f(tint,1.0);
            pbr.N = mix(geometric_normal,pbr.N,normal_strength)+slope;
            pbr.diffuse_occlusion *= 1.0-0.36*cut*(1.0-0.59*dust);
        } else {
            let metres = 6.0*span;
            let aerial = smoothstep(0.32,7.5,metres);
            let underfoot = 1.0-smoothstep(0.055,0.45,metres);
            // Drainage is independent of the rock's vertical projection.
            // Rotate the fine catchment in the same periodic chart. Its
            // x/y slope is rotated back before perturbing the normal.
            let chart_xy = in.uv - h*vec2f(0.09,0.12)/6.0;
            let basin_uv = chart_xy/192.0+0.050*region.ba+0.008*fault.ba;
            let cut_uv = vec2f(-chart_xy.y,chart_xy.x)/48.0+0.032*fault.ba+0.008*outcrop.ba;
            let basin = textureSampleGrad(relief,grain_sampler,basin_uv,7,dpdx(basin_uv),dpdy(basin_uv))
                - vec4f(0.5,0.5,0.5,0.446);
            let dell = textureSampleGrad(relief,grain_sampler,cut_uv,7,dpdx(cut_uv),dpdy(cut_uv))
                - vec4f(0.5,0.5,0.5,0.446);
            let spurs = 1.22*basin.b+0.86*dell.b;
            let runoff = 0.66*basin.a+0.42*dell.a;
            let broken = 0.34*outcrop.b+0.26*scree.b+0.18*silt.a+0.45*spurs-0.29*runoff;
            // The low frequencies are shared with the CPU geology. Add
            // variation to an existing boundary, never seed a new one.
            let aridity = clamp(min(in.color.a,1.0)+0.19*broken,0.0,1.0);
            let mobile = smoothstep(0.0,0.88,in.color.a-1.0);
            let alluvium = smoothstep(-0.02,0.91,-in.color.a+0.23*broken);
            // A negative extension of the floodplain channel marks
            // standing water. Its 50% contour agrees with is_water().
            let river = smoothstep(1.10,1.42,-in.color.a);
            let shade = smoothstep(0.06,0.88,in.uv_b.y+0.37*broken);
            let ice = smoothstep(0.0,0.90,-in.uv_b.y+min(0.0,veins*0.41));
            let tongue = smoothstep(0.0,0.91,-in.uv_b.y-1.0);
            let rock_limit = 0.39+0.12*shade-0.08*aridity+0.39*mobile+0.15*tongue;
            // Snow lies deepest in hollows and strips off exposed spurs.
            // The talus apron starts below the wall at the same break in grade.
            let cut_face = smoothstep(0.11,0.51,grade);
            let windward = grade+0.36*broken+ice*(0.28*veins+0.22*pits+0.08*fault.a)
                +cut_face*(1.0-0.79*mobile)*(0.49*spurs-0.36*runoff);
            let wall = smoothstep(rock_limit,rock_limit+0.23,windward);
            let fan = smoothstep(rock_limit-0.15,rock_limit+0.05,windward-0.15*pits)*(1.0-wall);
            let beach = 1.0-smoothstep(2.1,7.6,h+2.1*outcrop.b+0.53*silt.a);
            let damp = 1.0-smoothstep(0.21,1.79,h+0.35*silt.b);
            let desert = smoothstep(0.65,0.92,aridity)*(1.0-ice);
            let parcel = smoothstep(-0.32,0.32,fault.b+0.5*outcrop.a+0.4*region.b);
            let snow = ice*(1.0-wall*0.91);
            let gravel = clamp(wall+mix(0.35,0.63,ice)*fan,0.0,1.0);
            let strand = beach*(1.0-wall)*(1.0-ice);
            let meadow_weight = (1.0-gravel)*(1.0-snow)*(1.0-desert)*(1.0-strand);
            let base_normal = max(strand,desert*(1.0-gravel));

            // A scan covering less than a few pixels approaches its linear
            // mean. Fade there, then skip both colour and normal lookups.
            let soil_uv = vec2f(in.uv.y,-in.uv.x)*2.0+0.056*scree.ba;
            let bed_uv = in.uv*0.75+outcrop.ba*0.064;
            let field_uv = in.uv/32.0 + 0.014*fault.ba + 0.072*region.ba;
            let cross_uv = vec2f(region_uv.y*7.0-region_uv.x*4.0,
                                -region_uv.x*7.0-region_uv.y*4.0) + 0.10*region.ba;
            let d_soil_x = dpdx(soil_uv);
            let d_soil_y = dpdy(soil_uv);
            let d_bed_x = dpdx(bed_uv);
            let d_bed_y = dpdy(bed_uv);
            let d_field_x = dpdx(field_uv);
            let d_field_y = dpdy(field_uv);
            let d_cross_x = dpdx(cross_uv);
            let d_cross_y = dpdy(cross_uv);
            let fine = 1.0-smoothstep(0.30,1.80,metres);
            let close = 1.0-smoothstep(0.58,3.20,metres);
            // The aerial scan carries both the large heath patterns and
            // small relief. Ground scans already cover the latter nearby,
            // while oblique aerial views retain only the broader colours.
            let coarse = smoothstep(0.024,0.43,metres)*(1.0-smoothstep(17.0,78.0,metres));
            let coarse_n = coarse*(1.0-smoothstep(2.8,13.0,metres))*meadow_weight;
            var pasture = vec3f(0.92,0.93,0.88);
            var turf_n = vec2f(0.0);
            if meadow_weight*(1.0-shade)*fine > 0.001 {
                let field = textureSampleGrad(scans,grain_sampler,soil_uv,0,d_soil_x,d_soil_y);
                pasture = mix(pasture,field.rgb*vec3f(5.81,7.72,17.7),fine);
                turf_n = (textureSampleGrad(relief,grain_sampler,soil_uv,1,d_soil_x,d_soil_y).rg-0.5)*fine;
            }
            var mulch = vec3f(0.84,0.71,0.70);
            var leaf_n = vec2f(0.0);
            if meadow_weight*shade*close > 0.001 {
                let leaves = textureSampleGrad(scans,grain_sampler,in.uv,1,d_uv_x,d_uv_y);
                mulch = mix(mulch,leaves.rgb*vec3f(5.5,6.5,10.8),close);
                leaf_n = (textureSampleGrad(relief,grain_sampler,in.uv,2,d_uv_x,d_uv_y).rg-0.5)*close;
            }
            var stone = vec3f(0.96,0.95,0.87);
            var rock_n = vec2f(0.0);
            if gravel*close > 0.001 {
                let slab = textureSampleGrad(scans,grain_sampler,bed_uv,2,d_bed_x,d_bed_y);
                stone = mix(stone,slab.rgb*vec3f(4.11,6.47,10.3),close);
                rock_n = (textureSampleGrad(relief,grain_sampler,bed_uv,3,d_bed_x,d_bed_y).rg-vec2f(0.51,0.50))*close;
            }
            var frost = vec3f(0.97,0.97,0.99);
            var ice_n = vec2f(0.0);
            if snow*(1.0-gravel)*close > 0.001 {
                let powder = textureSampleGrad(scans,grain_sampler,in.uv,3,d_uv_x,d_uv_y);
                frost = mix(frost,powder.rgb*2.52,close);
                // The snow scan has a strong constant tilt. Remove its mean
                // before blending with rock or it lights even level fields.
                ice_n = (textureSampleGrad(relief,grain_sampler,in.uv,4,d_uv_x,d_uv_y).rg-0.580)*1.10*close;
            }
            var heath = vec3f(0.171,0.124,0.028);
            var hill_n = vec2f(0.0);
            var moor = heath;
            var heath_n = vec2f(0.0);
            if parcel < 0.999 && coarse > 0.001 {
                if meadow_weight > 0.001 {
                    let tract = textureSampleGrad(scans,grain_sampler,field_uv,4,d_field_x,d_field_y);
                    heath = mix(heath,tract.rgb,coarse);
                }
                if coarse_n > 0.001 {
                    hill_n = textureSampleGrad(relief,grain_sampler,field_uv,5,d_field_x,d_field_y).rg-0.5;
                }
            }
            if parcel > 0.001 && coarse > 0.001 {
                if meadow_weight > 0.001 {
                    let tract = textureSampleGrad(scans,grain_sampler,cross_uv,4,d_cross_x,d_cross_y);
                    moor = mix(moor,tract.rgb,coarse);
                }
                if coarse_n > 0.001 {
                    heath_n = textureSampleGrad(relief,grain_sampler,cross_uv,5,d_cross_x,d_cross_y).rg-0.5;
                }
            }
            let fields = mix(heath,moor,parcel)*vec3f(5.47,7.68,28.0);
            let grass = mix(pasture,mulch,shade)*mix(vec3f(1.0),fields,0.25+0.71*aerial);
            let canopy = shade*(1.0-wall)*(1.0-ice)*(1.0-desert);
            // Hand off the outer stand to filtered crowns before the last
            // geometry retires. Texture phase stays fixed to the same
            // chart across patch swaps. Cancel the wall projection so
            // neither tree tops nor crevasses stretch uphill.
            let range = distance(in.world_position.xyz,view.world_position);
            // In the outer cascades one shadow texel spans a large
            // fraction of a metre. Bias only the opaque soil receiver,
            // preserving a tight contact under boots and landing gear.
            // Bevy uses world_normal for shadow offsets and N for BRDF.
            pbr.world_normal *= 1.0+1.62*smoothstep(14.0,102.0,range);
            let forest_lod = smoothstep(mix(217.0,86.0,shade),mix(1280.0,635.0,shade),range);
            let wooded = canopy*forest_lod;
            let wide = in.uv/64.0 - h*(vec2f(0.09,0.12)/384.0);
            // The BA channels are continuous heights. Displacing with
            // the high frequency RG slopes folds the chart in on itself.
            let crown_uv = wide + 0.008*fault.ba + 0.037*region.ba;
            let ice_uv = vec2f(wide.x+wide.y,wide.y-wide.x)+0.041*region.ba+0.009*fault.ba;
            // As individual crowns fall below a pixel, resolve stands of
            // several trees. Keep both octaves fixed in the chart, two
            // and six repeats per wrap, and blend only over their overlap.
            let stand_uv = vec2f(-wide.y,wide.x)/3.0 + 0.004*fault.ba + 0.034*region.ba;
            let dx_s = dpdx(stand_uv);
            let dy_s = dpdy(stand_uv);
            let dx_c = dpdx(crown_uv);
            let dy_c = dpdy(crown_uv);
            let dx_i = dpdx(ice_uv);
            let dy_i = dpdy(ice_uv);
            let texture_fade = 1.0-smoothstep(6.0,27.0,metres);
            let stand = smoothstep(1.25,6.0,metres);
            let broad = stand*(1.0-smoothstep(12.0,46.0,metres));
            // Match both octaves to the last linear mip so an unresolved
            // stand retains its albedo and has no residual normal bias.
            let neutral = vec3f(0.506,0.506,0.439);
            var crowns = vec3f(0.0);
            if wooded*(1.0-stand) > 0.003 {
                let top = textureSampleGrad(relief,grain_sampler,crown_uv,6,dx_c,dy_c);
                crowns = (top.rgb-neutral)*(1.0-stand);
            }
            if wooded*broad > 0.003 {
                let cluster = textureSampleGrad(relief,grain_sampler,stand_uv,6,dx_s,dy_s);
                let axis = cluster.rgb-neutral;
                crowns += vec3f(axis.y,-axis.x,axis.z)*broad;
            }
            var fissure = 0.0;
            if tongue*texture_fade > 0.002 {
                fissure = textureSampleGrad(relief,grain_sampler,ice_uv,6,dx_i,dy_i).a*texture_fade;
            }
            let canopy_light = mix(vec3f(1.0),vec3f(0.54,0.64,0.56),canopy*(0.47+0.53*aerial));
            let tint = in.color.rgb*vec3f(0.24,0.18,0.115);
            let straw = smoothstep(0.37,0.82,aridity+0.33*broken)*(1.0-shade);
            // Dry stems and green blades coexist on the steppe. The
            // contrast of the individual tussocks is footprint limited.
            let tufts = smoothstep(-0.23,0.30,scree.b+0.66*silt.a+0.43*outcrop.b);
            let straw_mix = clamp(0.95*straw+0.29*(tufts-0.5),0.0,1.0);
            let field_tint = mix(vec3f(0.82,1.03,0.92),vec3f(1.47,1.04,0.71),straw_mix);
            // Connected damp hollows hold darker reeds. As the bar
            // rises into the adjoining meadow, individual patches of
            // golden stems and fresh growth interleave along its banks.
            let ribbon = smoothstep(-0.41,0.35,fault.b+0.59*region.a+0.52*outcrop.a);
            let heath_edge = smoothstep(-0.22,0.28,spurs-0.9*runoff+0.22*broken);
            let meadow_tone = mix(vec3f(0.59,0.78,0.65),vec3f(1.34,1.10,0.72),0.59*ribbon+0.41*heath_edge);
            let sward = grass*tint*canopy_light*field_tint*meadow_tone;
            // Leaf litter is brown even beneath a green canopy. Reusing the
            // decoded leaf scan here prevents a second vegetation tint and
            // a second baked shadow from turning the forest floor black.
            let understory_moss = smoothstep(-0.36,0.42,0.66*scree.b+0.31*silt.b+0.43*fault.a-0.34*runoff);
            let loam = mix(vec3f(0.083,0.047,0.022),vec3f(0.050,0.075,0.027),understory_moss);
            let litter = (vec3f(0.18)+mulch*0.95)*loam*(0.82+0.36*tufts);
            let soil_mask = canopy*meadow_weight*(1.0-forest_lod);
            let grassland = mix(sward,litter,soil_mask);
            // Sunlight scattered by the atmosphere and reflected off the
            // lower leaves. Scale with irradiance before tone mapping,
            // using the same eclipse/exposure as the direct-light pass.
            if lights.n_directional_lights > 0u {
                let daylight = smoothstep(-0.035,0.39,lights.directional_lights[0].direction_to_light.y);
                let open_sky = 0.26+0.74*max(0.0,dot(up,geometric_normal));
                let diffuse = (0.38*meadow_weight+soil_mask*1.56)*(1.0-aerial);
                sky_fill = lights.ambient_color.rgb * (view.exposure*daylight*open_sky*diffuse)
                    * vec3f(1.12,1.03,0.74);
            }
            let leaf = mix(vec3f(0.026,0.073,0.025),vec3f(0.100,0.106,0.042),aridity);
            let canopy_tone = mix(vec3f(0.61,0.79,0.76),vec3f(1.19,1.12,0.89),heath_edge);
            let crown_light = clamp(1.0+1.98*crowns.b+0.34*fault.a,0.24,1.86);
            let grove = mix(leaf,grassland,0.15)*crown_light*canopy_tone;
            let reed = mix(vec3f(0.022,0.056,0.033),vec3f(0.064,0.116,0.039),ribbon);
            let bar = smoothstep(0.48,0.97,alluvium+0.23*scree.b-0.15*silt.a);
            let sediment = mix(vec3f(0.093,0.066,0.041),vec3f(0.23,0.17,0.094),tufts);
            // A narrow wet floodplain can project to less than a mesh
            // cell. Keep dark bank colour at distance without expanding
            // the reflective or non-walkable part of a channel.
            let lowland = 1.0-smoothstep(38.0,79.0,h);
            let flood_shade = aerial*lowland*smoothstep(0.19,0.89,alluvium);
            let bank = mix(sediment,vec3f(0.026,0.052,0.041),flood_shade);
            let meadow = mix(mix(grassland,grove,wooded),mix(reed,bank,bar),alluvium);
            let sand = pbr.material.base_color.rgb;
            let rust = smoothstep(-0.28,0.35,region.b+0.65*fault.a);
            let pavement = mix(vec3f(0.23,0.155,0.095),vec3f(0.105,0.060,0.037),rust);
            let sand_tint = mix(vec3f(0.55,0.365,0.176),vec3f(0.385,0.145,0.042),rust);
            // 384 UV units per wrapping chart. Both wave vectors repeat
            // exactly there. Filter the asymmetric lee faces first.
            let wave_uv = chart_xy;
            let streak = profile(dot(wave_uv,survey.waves.xy)+1.3*outcrop.b+0.29*scree.a+1.35*dell.b);
            let ribs = profile(dot(wave_uv,survey.waves.zw)+1.8*scree.a+0.33*silt.b);
            let sweep = mobile*desert*(1.0-gravel);
            let dune_grain = sand/max(in.color.rgb,vec3f(0.015))*2.9;
            let drifts = mix(pavement,sand_tint,mobile)*mix(vec3f(1.0),dune_grain,0.53-0.46*aerial);
            let dunes = drifts*(1.0+(0.32*spurs-0.28*runoff)*(1.0-0.72*sweep))
                *(1.0+sweep*(0.086*streak.x+0.14*ribs.x));
            let firn = smoothstep(0.03,0.37,grade+0.29*veins-0.44*pits);
            let powder = frost*mix(vec3f(0.78,0.82,0.88),vec3f(0.42,0.52,0.63),firn);
            let open_ice = tongue*(1.0-gravel);
            let shear = smoothstep(-0.27,0.24,region.a+0.62*fault.b-0.39*outcrop.b);
            let fracture = smoothstep(0.035,0.68,fissure*(0.40+0.92*shear));
            let blue = mix(vec3f(0.34,0.54,0.65),vec3f(0.026,0.103,0.181),fracture);
            let glaze = mix(blue,vec3f(0.78,0.86,0.90),clamp(0.37+0.92*veins-fissure,0.0,1.0));
            let moraine = smoothstep(0.18,0.50,tongue)*(1.0-smoothstep(0.50,0.86,tongue))
                *smoothstep(0.04,0.36,veins+0.3*fault.a)*smoothstep(0.02,0.32,grade);
            let glacier = mix(mix(powder,glaze,open_ice),vec3f(0.16,0.14,0.13),0.57*moraine);
            let soil = mix(mix(meadow,dunes,desert),glacier,snow);
            // A continuous contour normal can catch the sun across the
            // entire shaded side of a peak. Break outcrops into jointed
            // sections and leave the rest to the rock scan.
            let seam = smoothstep(-0.14,0.27,fault.a+0.86*outcrop.b+0.41*scree.a);
            let bed = profile(0.047*h+3.81*region.b+1.41*fault.a+0.56*outcrop.b+0.17*scree.a)*seam;
            let oxide = mix(vec3f(0.114,0.105,0.102),vec3f(0.21,0.162,0.124),rust);
            let rock_hue = mix(oxide,vec3f(0.046,0.053,0.062)*(1.0+0.54*rust),0.86*ice);
            let mineral = rock_hue*clamp(1.0+1.29*spurs-0.61*runoff,0.42,1.8);
            let moss = (1.0-aridity)*(1.0-ice)*smoothstep(0.15,0.72,-in.world_normal.z)
                *smoothstep(0.2,0.65,shade+0.35)*0.24;
            let cliff = mix(stone*(0.91+0.27*bed.x+0.28*broken)*mineral,vec3f(0.06,0.11,0.04),moss);
            let pigment = vec3f(1.0+scatter*(0.75-0.46*snow-0.47*sweep))+vec3f(0.18,0.02,-0.12)*veins*(1.0-snow);
            let mantle = mix(mix(soil,cliff,gravel),sand,strand)*pigment;
            var dry = mantle;
            if river > 0.0 {
                // Opaque blackwater shallows. The pale bank sediment
                // disappears under tannin-rich water towards the thalweg.
                let deep = smoothstep(1.17,1.56,-in.color.a);
                let water = mix(vec3f(0.065,0.060,0.034),vec3f(0.011,0.026,0.024),deep);
                let sky = vec3f(0.18,0.31,0.48);
                let grazing = 1.0-clamp(dot(up,pbr.V),0.0,1.0);
                let fresnel = 0.048+0.73*pow(grazing,4.8);
                dry = mix(mantle,mix(water,sky,fresnel)*(1.0+0.22*scatter),river);
            }
            // As in the orbital shader, blend the broad satellite colour
            // with the reconstructed biomes away from the moving shoreline.
            let upland = smoothstep(55.0,240.0,h);
            var albedo = dry;
            if approach > 0.0 && lights.n_directional_lights > 0u {
                let earth_map = mix(dry*vec3f(0.43,0.45,0.48),regional*vec3f(0.49,0.51,0.56),0.52);
                // Above the air column the key light is no longer reddened
                // at the camera. Restore the Sun-to-ground path on the map.
                let mu = max(0.0,dot(up,lights.directional_lights[0].direction_to_light));
                let path = 1.0/(mu+0.048)-0.95;
                let beam = exp(-vec3f(0.032,0.078,0.174)*path);
                albedo = mix(dry,earth_map*beam*(1.0+0.22*scatter),approach*upland);
                // A vertical ray sees very little of the distant horizon
                // haze in globe.wesl. Retain it on slant rays and at sea.
                above_air = smoothstep(0.36,0.98,dot(up,pbr.V))*approach*upland;
            }
            pbr.material.base_color = vec4f(albedo*(1.0-damp*0.23),1.0);
            let bent = vec2f(-4.0*heath_n.x-7.0*heath_n.y,7.0*heath_n.x-4.0*heath_n.y)/8.062;
            let turf = mix(vec2f(-turf_n.y,turf_n.x),leaf_n,shade);
            let detail = mix(mix(turf,ice_n,snow),rock_n,gravel);
            let relief_xy = detail*(1.43+underfoot*0.44)+mix(hill_n,bent,parcel)*0.84*coarse_n;
            let normal = normalize(tbn*vec3f(relief_xy,1.0));
            pbr.N = mix(normal,pbr.N,base_normal)-uphill*(bed.y*gravel*0.32);
            let ripple = -sweep*(survey.waves.zw/25.0)*(0.29*streak.y+0.51*ribs.y);
            let rim = open_ice*fissure*(1.0-fracture);
            let organic = crowns.rg*(1.52*wooded)+ripple+rim*vec2f(-0.83,0.83);
            let eroded = basin.rg + 0.79*vec2f(dell.g,-dell.r);
            let amplitude = (0.31+0.91*gravel+0.32*cut_face)*(1.0-0.76*sweep)*(1.0-0.61*open_ice);
            pbr.N += tbn*vec3f(organic+amplitude*eroded,0.0);
            pbr.diffuse_occlusion *= clamp(1.0+0.65*spurs-0.63*runoff,0.53,1.0);
            pbr.diffuse_occlusion *= (1.0-canopy*(0.13+0.16*forest_lod))*(1.0-0.27*underfoot*cut);
            relief_scale *= 1.0-0.49*snow-0.64*sweep-0.38*wooded;
            roughness += 0.065*canopy+0.046*straw-0.10*gravel-0.11*snow;
            roughness = mix(roughness,0.41+0.13*firn+0.17*fracture,open_ice);
            roughness = mix(roughness,0.84+0.048*ribs.x,sweep);
            roughness = mix(roughness,0.51+0.19*tufts,alluvium*meadow_weight);
            // Unresolved wet sand retains a broad reflection. Thin specular
            // glints are restricted to footprints that resolve individual grains.
            roughness = mix(roughness,0.43-0.15*underfoot,damp);
            if river > 0.0 {
                // Periods divide the chart width and the 3600 s time wrap.
                // Suppress subpixel waves, especially on a grazing approach.
                let timer = fract(globals.time*vec2f(0.25,0.40));
                let phases = vec2f(dot(wave_uv,vec2f(1.75,2.75)),dot(wave_uv,vec2f(-7.5,4.0)));
                let waves = sin(6.2831853*(phases+timer+0.74*scree.ba+0.29*silt.ba));
                let chop = waves*(vec2f(1.0)-smoothstep(vec2f(0.09,0.035),vec2f(0.87,0.37),vec2f(metres)));
                pbr.N = mix(pbr.N,up+tbn*vec3f(chop*0.053,0.0),river);
                roughness = mix(roughness,0.285+0.12*aerial,river);
                relief_scale *= 1.0-0.96*river;
            }
        }
        pbr.N = normalize(pbr.N+tbn*vec3f(ridge*relief_scale,0.0));
        pbr.material.perceptual_roughness = clamp(roughness,0.28,0.98);
        pbr.diffuse_occlusion *= clamp(0.97+pits,0.54,1.0);
    }
    var out: FragmentOutput;
    var lit = apply_pbr_lighting(pbr);
    lit += vec4f(sky_fill*pbr.material.base_color.rgb*pbr.diffuse_occlusion,0.0);
    out.color = main_pass_post_lighting_processing(pbr,lit);
    @if(DISTANCE_FOG && !TONEMAP_IN_SHADER)
    out.color = mix(out.color,lit,above_air);
    return out;
}
