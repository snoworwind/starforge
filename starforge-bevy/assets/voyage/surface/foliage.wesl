// Animated organic wind sway and sunlit subsurface translucency for Earth
// forests, shrubs and meadow grass. Roots and bark stay rigidly anchored.
import bevy_pbr::render::{
    mesh_bindings::mesh,
    mesh_functions,
    mesh_view_bindings::{view, lights},
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{alpha_discard, apply_pbr_lighting, main_pass_post_lighting_processing},
    forward_io::{Vertex, VertexOutput, FragmentOutput, decompress_vertex},
    view_transformations::position_world_to_clip,
};
@if(VISIBILITY_RANGE_DITHER)
import bevy_pbr::render::pbr_functions::visibility_range_dither;

import package::voyage::surface::wind::{surface_uv, wind_offset, wind_normal, params};
@group(constants::MATERIAL_BIND_GROUP) @binding(102) var<uniform> sun: vec4f;
@group(constants::MATERIAL_BIND_GROUP) @binding(104) var timber: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(105) var timber_sampler: sampler;

@vertex
fn vertex(vertex_in: Vertex) -> VertexOutput {
    var out: VertexOutput;
    let vertex = decompress_vertex(vertex_in, vertex_in.instance_index);
    let world_from_local = mesh_functions::get_world_from_local(vertex_in.instance_index);

@if(VERTEX_NORMALS)
    out.world_normal = mesh_functions::mesh_normal_local_to_world(
        vertex.normal,
        vertex_in.instance_index
    );

    var uv = vec2f(0.0);
@if(VERTEX_UVS_A) {
    uv = vertex.uv;
    out.uv = surface_uv(uv);
}
@if(VERTEX_UVS_B)
    out.uv_b = vertex.uv_b;

@if(VERTEX_POSITIONS) {
    var world_pos = mesh_functions::mesh_position_local_to_world(
        world_from_local,
        vec4<f32>(vertex.position, 1.0)
    );
    let sway = wind_offset(world_pos.xyz, uv, 0u);
    @if(VERTEX_NORMALS)
    out.world_normal = wind_normal(out.world_normal, sway);
    world_pos = vec4<f32>(world_pos.xyz + sway, world_pos.w);
    out.world_position = world_pos;
    out.position = position_world_to_clip(world_pos.xyz);
}

@if(VERTEX_TANGENTS)
    out.world_tangent = mesh_functions::mesh_tangent_local_to_world(
        world_from_local,
        vertex.tangent,
        vertex_in.instance_index
    );

@if(VERTEX_COLORS)
    out.color = vertex.color;

@if(VERTEX_OUTPUT_INSTANCE_INDEX)
    out.instance_index = vertex_in.instance_index;

@if(VISIBILITY_RANGE_DITHER)
    out.visibility_range_dither = mesh_functions::get_visibility_range_dither_level(
        vertex_in.instance_index, world_from_local[3]);

    return out;
}

// Transverse fold, reflected pigment and translucency of a living
// blade. Filter each band separately in screen space. A blade with only
// two pixels across still catches light on its fold but has no glinting
// veins. Phase is constant on a shoot, independent of the wind frame.
fn blade_profile(side: f32, phase: f32, span: f32, fade: f32, along: f32, step_u: f32) -> vec4f {
    let r = abs(side);
    let fold = fade * (1.0 - smoothstep(0.16,0.49,span));
    let rib = (1.0 - smoothstep(0.04,0.15,span)) *
        (1.0 - smoothstep(0.008,0.070,r));
    let rim = smoothstep(0.275,0.37,r)*(1.0-smoothstep(0.08,0.22,span));
    // U is the interpolated bending weight. Use it as a material
    // coordinate along a blade, so the colour follows the moving tip.
    // Slow ripples bend the parallel vascular bundles. Retire those
    // ripples independently when viewing along the length of the blade.
    let long_fade = 1.0 - smoothstep(0.031,0.13,step_u);
    let pulse = 6.2831853*phase;
    let bend = long_fade*sin(11.0*along+2.0*pulse);
    let fibre = (1.0 - smoothstep(0.019,0.062,span)) * (1.0-rib);
    let arc = side*(44.0+9.0*phase+2.8*bend) + pulse;
    let bundles = sin(arc);
    // Small dry interruptions along the older outer blades. Filter
    // both axes before thresholding to avoid flashing at oblique angles.
    let detail = 1.0-smoothstep(0.75,2.4,37.0*span+91.0*step_u);
    let dots = sin(89.0*along+31.0*side+pulse)*sin(37.0*side-52.0*along+2.4*pulse);
    let dry = detail*smoothstep(0.44,0.87,dots)*smoothstep(0.56,0.92,phase)*(1.0-rib);
    let slope = 0.72*side + 0.10*fibre*cos(arc) - 0.14*side*rim;
    let gain = 0.24*rib + 0.11*rim + 0.105*fibre*bundles + 0.044*bend*long_fade;
    return vec4f(slope,gain,0.28*rim-0.23*rib,dry)*fold;
}

// Interpolate random shoot heights and their exact derivatives. Each
// lane is one corner, ordered across first, then along the cushion.
fn moss_clumps(st: vec2f, frequency: f32, footprint: f32) -> vec3f {
    let p = st*frequency;
    let grid = vec2u(vec2i(floor(p)));
    let f = fract(p);
    let u = f*f*(3.0-2.0*f);
    let du = 6.0*f*(1.0-f);
    let ix = grid.x + vec4u(0u,1u,0u,1u);
    let iy = grid.y + vec4u(0u,0u,1u,1u);
    var code = ix*0x8da6b343u + iy*0xd8163841u + 0x77da2539u;
    code = (code ^ (code >> vec4u(16u)))*0x7feb352du;
    let h = vec4f(code >> vec4u(8u))*(2.0/16777216.0)-1.0;
    let rows = mix(h.xz,h.yw,u.x);
    let across = mix(h.y-h.x,h.w-h.z,u.y);
    let grade = du*vec2f(across,rows.y-rows.x);
    let fade = 1.0-smoothstep(0.23,0.87,footprint*frequency);
    return vec3f(grade,mix(rows.x,rows.y,u.y))*fade;
}

// Derivatives of a low mat and progressively finer upright shoots.
// Rotated octaves avoid an orthogonal pattern across the whole cap.
fn cushion(st: vec2f, span: vec2f) -> vec3f {
    let footprint = max(span.x,span.y);
    let turn = mat2x2f(vec2f(0.6,0.8),vec2f(-0.8,0.6));
    let pad = moss_clumps(st,41.0,footprint);
    let moss = moss_clumps(turn*st+vec2f(0.56,0.32),117.0,footprint);
    let top = moss_clumps(st*turn-vec2f(0.13,0.47),291.0,footprint);
    let slope = 0.11*pad.xy + 0.19*(moss.xy*turn) + 0.13*(turn*top.xy);
    return vec3f(slope,0.18*pad.z+0.27*moss.z+0.17*top.z);
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) front: bool) -> FragmentOutput {
    @if(VISIBILITY_RANGE_DITHER)
    visibility_range_dither(in.position, in.visibility_range_dither);
    var pbr = pbr_input_from_standard_material(in, front);
    // Preserve filtered coverage before the alpha test makes the
    // retained fragments opaque. Thin margins scatter more light.
    let coverage = pbr.material.base_color.a;
    pbr.material.base_color = alpha_discard(
        pbr.material.flags,
        pbr.material.alpha_cutoff,
        pbr.material.base_color,
    );
    // A blade represents a small fan of waxy fibres. Bias its shading
    // normal toward the sky so a vertical strip does not go black at
    // noon. Keep the geometric normal for shadow bias and the prepass.
    var green = 1.0;
    var membrane = 1.0;
    let eye = in.world_position.xyz-view.world_position;
    let distance2 = dot(eye,eye);
    if params.z < 0.5 {
        let wrap = 0.42 * (1.0 - abs(pbr.N.y));
        var normal = pbr.N + vec3f(0.0, wrap, 0.0);
        @if(VERTEX_COLORS) {
            // Only the opaque meadow mesh uses alpha for blade width.
            // The atlas, seed heads and petals never use this profile.
            let side = in.color.a - 0.5;
            @if(VERTEX_UVS_A) {
                // Rigid floor geometry has zero flex throughout a face.
                // V is then available for the leaf axis (.04-.40), broken
                // wood (.45-.53) or the long grain of bark (.56-.98).
                // Keep live grass roots on the original blade path.
                let st = vec2f(side,in.uv.y);
                let sx = dpdx(st);
                let sy = dpdy(st);
                let pixel = abs(sx) + abs(sy);
                let dx = dpdx(in.world_position.xyz);
                let dy = dpdy(in.world_position.xyz);
                let step_u = fwidth(in.uv.x);
                let still = in.uv.x + step_u <= 0.000001;
                if still {
                    green = 0.0;
                    normal = pbr.N;
                    if st.y > 0.001 && st.y < 0.019 && distance2 < 25.0 {
                        let scale = vec2f(1.0/1.8,1.0/0.032);
                        let point = (st-vec2f(0.0,0.010))*scale;
                        let fade = 1.0-smoothstep(2.25,25.0,distance2);
                        let tufts = cushion(point,pixel*scale)*fade;
                        let field = tufts.xy*scale;
                        let rays = vec2f(dot(sx,field),dot(sy,field));
                        let area = cross(dx,dy);
                        let correction = dot(area,pbr.N)/max(dot(area,area),1.0e-22);
                        let slope = (cross(dy,pbr.N)*rays.x+cross(pbr.N,dx)*rays.y)*correction;
                        normal -= slope*inverseSqrt(max(1.0,3.2*dot(slope,slope)));
                        pbr.material.base_color *= vec4f(1.0+vec3f(1.23,1.0,0.78)*tufts.z,1.0);
                        pbr.material.perceptual_roughness = mix(
                            pbr.material.perceptual_roughness,0.93-0.08*tufts.z,fade);
                    } else if st.y > 0.02 && distance2 < 81.0 {
                        let fade = 1.0 - smoothstep(9.0,81.0,distance2);
                        var gain = 0.0;
                        var slope = 0.0;
                        if st.y < 0.425 {
                            // Pale midrib and feathered secondary veins.
                            let detail = fade*(1.0-smoothstep(0.12,0.52,5.0*pixel.x+12.0*pixel.y));
                            let rib = 1.0-smoothstep(0.008,0.056,abs(side));
                            let branch = sin(74.0*st.y-22.0*abs(side)+1.4*sin(12.0*st.y));
                            let fleck = sin(43.0*side+16.0*st.y)*sin(52.0*st.y-19.0*side);
                            gain = detail*(0.38*rib+0.22*smoothstep(0.49,1.0,branch)+0.19*fleck-0.04);
                            slope = detail*sign(side)*(0.18*rib+0.047*branch);
                        } else if st.y < 0.545 {
                            let r = length(vec2f(side,5.1*(st.y-0.47)));
                            let detail = fade*(1.0-smoothstep(0.15,0.5,7.0*pixel.x+36.0*pixel.y));
                            gain = 0.23*detail*sin(42.0*r+0.84*sin(12.0*side));
                        } else {
                            let detail = fade*(1.0-smoothstep(0.12,0.53,13.0*pixel.x+5.0*pixel.y));
                            let grain = 73.0*side+1.43*sin(23.0*st.y+11.0*side)+0.8*sin(43.0*st.y);
                            let groove = smoothstep(0.32,0.98,sin(grain));
                            gain = detail*(0.13-0.49*groove+0.09*sin(29.0*side+13.0*st.y));
                            slope = detail*(0.17+0.18*groove)*cos(grain);
                        }
                        // Use the mesh tangent, so rotating the eye never
                        // changes the direction of the furrows.
                        let hand = sign(sx.x*sy.y-sx.y*sy.x);
                        let across = dx*sy.y-dy*sx.y;
                        let tangent = across - pbr.N*dot(across,pbr.N);
                        normal += tangent * (hand*slope*inverseSqrt(max(dot(tangent,tangent),1e-18)));
                        pbr.material.base_color *= vec4f(vec3f(1.0+gain),1.0);
                        pbr.material.perceptual_roughness = clamp(0.90-0.13*gain,0.69,0.98);
                    }
                } else if side < 0.45 && distance2 < 64.0 && pixel.x < 0.49 {
                    // Differentiate the transverse coordinate on the bent
                    // ribbon. Unlike rotating about world Y this follows
                    // horizontal and twisted leaves, even on a steep bank.
                    // The reciprocal basis keeps the fold invariant under
                    // camera roll. Back faces use the opposite normal.
                    let fade = 1.0-smoothstep(2.25,64.0,distance2);
                    let shape = blade_profile(side,st.y,pixel.x,fade,in.uv.x,step_u);
                    let tx = cross(dy,pbr.N);
                    let ty = cross(pbr.N,dx);
                    let rise = tx*sx.x+ty*sy.x;
                    let hand = sign(dot(dx,tx))*sign(dot(pbr.N,in.world_normal));
                    normal += rise*(shape.x*hand*inverseSqrt(max(dot(rise,rise),1e-18)));
                    // Pigment follows the actual blade colour so pale veins
                    // on dry oat stems do not turn green near the eye.
                    let mark = vec3f(1.0+shape.y) + shape.w*vec3f(0.25,-0.31,-0.43);
                    pbr.material.base_color *= vec4f(mark,1.0);
                    membrane += shape.z-0.29*shape.w;
                    pbr.material.perceptual_roughness = clamp(
                        pbr.material.perceptual_roughness-0.25*shape.y+0.11*shape.w,0.42,1.0);
                } else if side > 0.455 && side < 0.498 && distance2 < 20.25 {
                    // Meadow alpha codes 245..254 run from the dome of
                    // the pollen disc to the petal edges. Seed heads are
                    // 255. The pigment follows the flower in the wind.
                    let r = clamp((255.0*in.color.a-245.0)/9.0,0.0,1.0);
                    let span = (255.0/9.0)*pixel.x;
                    let fade = (1.0-smoothstep(1.0,20.25,distance2))*
                        (1.0-smoothstep(0.08,0.32,span));
                    let heart = 1.0-smoothstep(0.28,0.44,r);
                    // Resolve pollen only on the inner fan. Its amber
                    // gradient is a local coordinate which stays fixed
                    // on the flower through wind and camera movement.
                    let q = (in.color.rg*255.0-vec2f(160.,72.))/vec2f(44.,28.);
                    let fine = (1.0-smoothstep(0.27,0.333,r))*
                        (1.0-smoothstep(0.017,0.076,span))*
                        (1.0-smoothstep(2.0e-8,1.0e-6,dot(dx,dx)+dot(dy,dy)));
                    let field = q*vec2f(4.3,4.95)+vec2f(0.17,0.23);
                    let row = floor(field.y+0.5);
                    let cell = fract(field+vec2f(0.5*row,0.0)+0.5)-0.5;
                    let light = cell-vec2f(-0.11,0.09);
                    let grain = 1.0-smoothstep(0.031,0.19,dot(cell,cell));
                    let glint = 1.0-smoothstep(0.0,0.057,dot(light,light));
                    let glow = 0.54+0.49*smoothstep(0.0,0.27,r);
                    let pollen = vec3f(0.88,0.36,0.016)*
                        (glow+fine*(0.44*grain+0.26*glint-0.18));
                    pbr.material.base_color = vec4f(
                        mix(pbr.material.base_color.rgb,pollen,heart*fade),
                        pbr.material.base_color.a);
                    membrane += (0.18-0.52*heart)*fade;
                    pbr.material.perceptual_roughness = mix(
                        pbr.material.perceptual_roughness,0.58+0.31*heart,fade);
                }
            }
        }
        pbr.N = normalize(normal);
    } else {
        @if(VERTEX_UVS_A) {
            // The lower-left oak spray sits below the bark strip.
            green = max(step(0.13, in.uv.x), step(0.8, in.uv.y));
            // The diffuse atlas covers one full turn. Its colour and the
            // three periodic relief layers share the same cylinder seam.
            let bark_uv = vec2f((in.uv.x-0.046875)*16.0,in.uv.y);
            let uv_x = dpdx(bark_uv);
            let uv_y = dpdy(bark_uv);
            let pixel = abs(uv_x) + abs(uv_y);
            let dx = dpdx(in.world_position.xyz);
            let dy = dpdy(in.world_position.xyz);
            // Use the actual filtered leaf pigment as a relief signal.
            // Its screen derivatives already carry mip selection and
            // the curvature of the folded sprays. No second texture.
            let chlorophyll = pbr.material.base_color.g;
            let relief = vec2f(dpdx(chlorophyll), dpdy(chlorophyll));
            var wood_roughness = 0.92;
            if green < 0.5 && distance2 < 1600.0 {
                // Vertex tint ratios survive scalar variation along a stem.
                // Blend near the damp root flare rather than switching layers
                // across a triangle. Only transitional tints need two reads.
                var cool = 1.0;
                @if(VERTEX_COLORS)
                cool = in.color.b / max(in.color.r, 0.001);
                let pale = smoothstep(1.24, 1.40, cool);
                let flakes = 1.0 - smoothstep(0.63, 0.81, cool);
                let blend = pale + flakes;
                // Integer wraps around U close the seam. Stagger each
                // layer vertically so a diagonal split cannot repeat in
                // the same place on adjacent turns around the trunk.
                let coarse = vec2f(2.0, 4.4);
                let fine = vec2f(9.0, 22.0);
                let angle = 6.2831853*bark_uv.x + 7.0*bark_uv.y;
                let st = bark_uv * coarse + vec2f(0.0,0.009*sin(angle));
                let shear = 0.009*cos(angle)*vec2f(6.2831853,7.0);
                let st_x = uv_x*coarse + vec2f(0.0,dot(shear,uv_x));
                let st_y = uv_y*coarse + vec2f(0.0,dot(shear,uv_y));
                var grain = vec4f(0.0);
                if blend < 1.0 {
                    grain = textureSampleGrad(timber,timber_sampler,st,0,st_x,st_y);
                }
                if blend > 0.0 {
                    let layer = select(1,2,pale > 0.0);
                    let special = textureSampleGrad(timber,timber_sampler,st,layer,st_x,st_y);
                    grain = mix(grain,special,blend);
                }
                let footprint = max(pixel.x*256.0,pixel.y*1024.0);
                let detail = (1.0 - smoothstep(0.28, 1.6, footprint)) * (1.0 - smoothstep(25.0, 196.0, distance2));
                var grain2 = vec3f(0.0);
                if detail > 0.0 {
                    let micro = textureSampleGrad(timber,timber_sampler,bark_uv*fine,0,uv_x*fine,uv_y*fine);
                    grain2 = (micro.rgb*255.0 - vec3f(128.0)) / 127.0 * detail * (1.0-0.66*pale);
                }
                // R/G are derivatives of a measured height in metres per UV
                // period. Reconstruct the gradient in the surface plane, even
                // on mirrored, tapering shafts and inclined plate roots.
                let field = (grain.rgb*255.0 - vec3f(128.0)) / 127.0;
                let etched = field.xy * vec2f(0.65,2.4);
                let slope = (etched*coarse + shear*etched.y)*0.88 +
                    grain2.xy*vec2f(0.65,2.4)*fine*0.092;
                let tx = cross(dy,pbr.N);
                let ty = cross(pbr.N,dx);
                let det = dot(dx,tx);
                let bump = (tx*dot(uv_x,slope) + ty*dot(uv_y,slope))*sign(det);
                // Limit the slope on twigs that pack the complete cylinder
                // onto a few millimetres. Keep glancing light continuous.
                let h = max(abs(det),1e-10);
                let cap = inverseSqrt(h*h + 1.95*dot(bump,bump));
                let near = 1.0 - smoothstep(324.0,1600.0,distance2);
                let slope_scale = near * cap;
                pbr.N = normalize(pbr.N - bump*slope_scale);
                let pigment = (field.z*1.49 + grain2.z*0.97);
                let cavity = clamp(-pigment,0.0,1.0);
                let worn = max(pigment,0.0);
                let tint = vec3f(1.0) + vec3f(1.04,0.95,0.81)*worn - vec3f(0.72,0.79,0.85)*cavity;
                pbr.material.base_color *= vec4f(mix(vec3f(1.0),tint,near),1.0);
                pbr.diffuse_occlusion *= 1.0 - 0.32*cavity*near;
                // The filtered relief becomes flatter with distance. Return
                // its unresolved glints to a broad specular lobe.
                wood_roughness = mix(0.92,grain.a,near*(1.0-smoothstep(2.0,21.0,footprint)));
            }
            var wax = 0.0;
            let footprint = max(pixel.x * 0.0625, pixel.y) * 1024.0;
            // The cutout contains woody leaders as well as leaves. Cancel
            // the vertex tint before comparing the linear atlas channels,
            // otherwise the same twig glows green under a spruce tint but
            // looks dry on a larch. Keep young bronze margins translucent.
            @if(VERTEX_COLORS) {
                let chroma = pbr.material.base_color.gr * in.color.rg;
                let red = max(0.000001, chroma.y);
                let cork = 1.0 - smoothstep(0.71*red, 0.98*red, chroma.x);
                let solid = smoothstep(0.62, 0.97, coverage);
                let visible = 1.0 - smoothstep(1.5, 6.0, footprint);
                green *= 1.0 - 0.94*cork*solid*visible;
            }
            if green > 0.0 && distance2 < 196.0 {
                let envelope = 1.0 - smoothstep(16.0, 196.0, distance2);
                let resolved = green * envelope * (1.0 - smoothstep(0.65, 2.8, footprint));
                // Differentiate the leaf height field on the actual
                // folded surface. The reciprocal basis cancels changes
                // in projection, viewport resolution and camera roll.
                let tx = cross(dy, pbr.N);
                let ty = cross(pbr.N, dx);
                let det = dot(dx, tx);
                let ridge = (tx * relief.x + ty * relief.y) * sign(det);
                let slope = min(0.006 / max(abs(det), 1e-9),
                    0.31 * inverseSqrt(max(dot(ridge,ridge), 1e-14)));
                pbr.N = normalize(pbr.N - ridge * (slope * resolved));

                // The lower-right atlas window holds broad evergreen
                // leaves. Their adaxial surface is glossy, the underside
                // paler and more diffuse. Use the same filtered coverage
                // as the silhouette so the pale rim retires before aliasing.
                let broad = step(0.813, in.uv.x) * step(0.80, in.uv.y);
                let underside = 1.0 - smoothstep(-0.72, 0.08, pbr.N.y);
                let rim = 1.0 - smoothstep(0.31, 0.88, coverage);
                // The veins are raised and carry more tissue than the
                // blade. Damp their transmitted highlight while keeping
                // the thin cut edge warm under backlighting.
                let vein = smoothstep(0.17,0.43,chlorophyll) * (1.0-rim);
                let thin = resolved * (0.32*underside + 0.56*rim);
                membrane *= 1.0 - 0.20*resolved*vein;
                let pale = vec3f(1.19, 1.09, 1.27);
                pbr.material.base_color *= vec4f(mix(vec3f(1.0), pale, thin), 1.0);
                wax = resolved * broad * (1.0 - underside) * (1.0 - rim) * (1.0 - 0.45*vein);
                membrane += thin;
            }
            // A spray contains leaflets at many different angles. Blend
            // their lighting hemisphere toward the sky. Retain the bark
            // normal and the geometric normals used in the shadow pass.
            // Vertex shades follow the branch from its sheltered heel
            // to its lit shoulders. Occlude sky bounce beneath the crown
            // without multiplying the directional shadow a second time.
            @if(VERTEX_COLORS) {
                let exposed = smoothstep(0.14, 1.07, in.color.g);
                pbr.diffuse_occlusion *= 1.0 - 0.49*green*(1.0-exposed);
                // Cooler shaded leaves and brighter terminal shoots.
                let canopy_tint = mix(vec3f(0.64,0.83,0.86),vec3f(1.14,1.18,0.83),exposed);
                pbr.material.base_color *= vec4f(mix(vec3f(1.0),canopy_tint,green),1.0);
            }
            // At grazing angles a projected leaf spans many texels per
            // pixel. Average the lighting lobe toward the sky and soften
            // narrow backlit highlights as the tiled canopy takes over.
            let unresolved = green*smoothstep(2.5,13.0,footprint)
                * smoothstep(900.0,40000.0,distance2);
            let wrap = (0.36+0.28*unresolved)*(1.0-abs(pbr.N.y))*green;
            membrane *= 1.0-0.35*unresolved;
            pbr.N = normalize(pbr.N + vec3f(0.0,wrap,0.0));
            // Break up the highlight with the filtered atlas pigment.
            let leather = smoothstep(0.031,0.17,pbr.material.base_color.g);
            let skin = mix(wood_roughness,0.88-0.18*leather-0.14*wax,green);
            pbr.material.perceptual_roughness = mix(skin,0.94,unresolved);
        }
    }
    var color = apply_pbr_lighting(pbr);
    // Irradiance from the sky and the lower hemisphere. The material
    // preserves its own albedo and follows daylight and eclipse strength.
    let horizon = smoothstep(-0.025,0.46,sun.y);
    let near = 1.0-smoothstep(14400.0,480000.0,distance2);
    let fill = mix(0.70,1.20,green)*(0.85+0.27*pbr.N.y)*horizon*near;
    let bounce = lights.ambient_color.rgb*(view.exposure*fill)*vec3f(1.13,1.0,0.72);
    color += vec4f(pbr.material.base_color.rgb*bounce*pbr.diffuse_occlusion,0.0);

    if sun.w > 0.001 {
        var leaf_mask = 1.0;
        @if(VERTEX_UVS_A) {
            leaf_mask = select(
                smoothstep(0.05, 0.69, in.uv.x),
                green,
                params.z > 0.5,
            );
        }
        // sun.xyz and pbr.V are already unit directions. Scatter through
        // the thin edge of a leaf when it lies between the eye and Sun.
        let forward = max(dot(-pbr.V, sun.xyz), 0.0);
        let back = forward * forward;
        let grazing = 1.0 - abs(dot(pbr.N, pbr.V));
        let scatter = (0.29*back+0.91*back*back) * (0.46 + 0.68 * grazing * grazing);
        // Sunlit spring growth transmits more yellow-green than dense
        // inner foliage. The daylight response still vanishes in eclipse.
        let tender = smoothstep(0.025, 0.22, pbr.material.base_color.g);
        let transmission = pbr.material.base_color.rgb
            * mix(vec3f(0.36, 0.56, 0.21), vec3f(0.88, 1.02, 0.30), tender);
        // Limit the effect under deep crown shade.
        color = vec4f(color.rgb + min(transmission, color.rgb) * (scatter * sun.w * leaf_mask * membrane), color.a);
    }
    var out: FragmentOutput;
    out.color = main_pass_post_lighting_processing(pbr, color);
    return out;
}
