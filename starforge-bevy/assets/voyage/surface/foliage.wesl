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
            // A shallow longitudinal fold and pale vein fade below
            // pixel size. The atlas and the seed heads are untouched.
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
                let still = in.uv.x + fwidth(in.uv.x) <= 0.000001;
                if still {
                    green = 0.0;
                    normal = pbr.N;
                    if st.y > 0.02 && distance2 < 81.0 {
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
                }
            }
            let strength = green*(1.0 - smoothstep(1.0, 23.0, distance2)) * (1.0 - step(0.95, in.color.a));
            normal += vec3f(normal.z, 0.0, -normal.x) * (0.78 * side * strength);
            let vein = 1.0 - smoothstep(0.014, 0.077, abs(side));
            let pigment = vec3f(0.022, 0.031, 0.005) * (vein * strength);
            pbr.material.base_color += vec4f(pigment, 0.0);
        }
        pbr.N = normalize(normal);
    } else {
        @if(VERTEX_UVS_A) {
            // The lower-left oak spray sits below the bark strip.
            green = max(step(0.13, in.uv.x), step(0.8, in.uv.y));
            // The trunk atlas is narrow. Cylindrical grain adds slender
            // furrows to its broad scanned patches without extra fetches.
            // Whole turn counts keep the trunk seam closed. Suppress
            // detail independently when its screen footprint is too small.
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
            if green < 0.5 && distance2 < 900.0 {
                let arc = 6.2831853*bark_uv.x;
                let y = bark_uv.y;
                let lobe = sin(7.0*arc+14.0*y);
                let fork = sin(11.0*arc-57.0*y+1.4*lobe);
                let phase = 31.0*arc + 3.2*lobe + 1.7*fork + 0.8*sin(5.0*arc+204.0*y);
                let edge = sin(phase);
                let scar = 0.5+0.5*sin(17.0*arc+346.0*y+2.2*fork);
                let far = 1.0-smoothstep(196.0,900.0,distance2);
                let span = 31.0*pixel.x + 43.0*pixel.y;
                let scale = far*(1.0-smoothstep(0.13,0.53,span));
                let split = smoothstep(0.34,0.98,edge)*(0.45+0.55*scar);
                let fleck = sin(3.0*phase+2.7*scar)*(1.0-smoothstep(0.05,0.18,span));
                // The relative pigments survive the vertex's scalar
                // shade. Pale aspen have horizontal lenticels; reddish
                // larch and stone pine have deeper broken furrows.
                var pale = 0.0;
                var plate = 0.0;
                @if(VERTEX_COLORS) {
                    let cool = in.color.b / max(in.color.r, 0.001);
                    pale = smoothstep(1.25, 1.40, cool);
                    plate = 1.0 - smoothstep(0.62, 0.81, cool);
                }
                let strength = (1.0 - 0.74*pale) * (1.0 + 0.21*plate);
                var pores = 0.0;
                if pale > 0.0 {
                    let marks = sin(726.0*y + 1.8*lobe + 0.8*fork);
                    let mask = 1.0 - smoothstep(0.11, 0.44, 116.0*pixel.y + 7.0*pixel.x);
                    pores = smoothstep(0.73, 0.97, marks) * smoothstep(0.14, 0.83, fork) * mask;
                }
                let groove = strength*split*scale + pale*pores*far;
                let gain = 1.0 + (0.105+0.083*lobe+0.111*fleck)*scale*strength - 0.62*groove;
                pbr.material.base_color = vec4f(pbr.material.base_color.rgb*gain,pbr.material.base_color.a);
                pbr.diffuse_occlusion *= 1.0 - 0.38*groove;
                // Recover the direction of increasing U on inclined
                // limbs. Include the orientation of mirrored trunks.
                let hand = sign(uv_x.x*uv_y.y - uv_x.y*uv_y.x);
                let along = dx * uv_y.y - dy * uv_x.y;
                let arc_dir = along - pbr.N*dot(along,pbr.N);
                let tangent = arc_dir * hand * inverseSqrt(max(dot(arc_dir,arc_dir), 1e-18));
                let wall = cos(phase)*(0.13+0.37*split)+0.052*fleck;
                pbr.N = normalize(pbr.N + tangent*(scale*strength*wall));
            }
            var wax = 0.0;
            let footprint = max(pixel.x * 0.0625, pixel.y) * 1024.0;
            if green > 0.5 && distance2 < 196.0 {
                let envelope = 1.0 - smoothstep(16.0, 196.0, distance2);
                let resolved = envelope * (1.0 - smoothstep(0.65, 2.8, footprint));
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
                let thin = resolved * (0.32 * underside + 0.56 * rim);
                let pale = vec3f(1.19, 1.09, 1.27);
                pbr.material.base_color *= vec4f(mix(vec3f(1.0), pale, thin), 1.0);
                wax = resolved * broad * (1.0 - underside) * (1.0 - rim);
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
                pbr.diffuse_occlusion *= 1.0 - 0.28*green*(1.0-exposed);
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
            let skin = mix(0.92,0.88-0.18*leather-0.14*wax,green);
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
        let scatter = (back * back) * (0.28 + 0.72 * grazing * grazing);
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
