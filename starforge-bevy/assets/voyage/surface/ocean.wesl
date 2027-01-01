// Multi-directional animated ocean ripples, aerated surf foam and Fresnel sheen.
import bevy_pbr::render::{
    mesh_view_bindings::view,
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
    forward_io::{VertexOutput, FragmentOutput},
};
import package::voyage::sky::scattering::{chapman, twilight_arc, solar_scatter};
import package::voyage::surface::swell::{SWELL_E, SWELL_S, SWELL_SLOPE, SWELL_T, SWELL_OFFSET,
    shore_cycle, bore_time, wave_set, foam_rim};
@if(VISIBILITY_RANGE_DITHER)
import bevy_pbr::render::pbr_functions::visibility_range_dither;

@group(constants::MATERIAL_BIND_GROUP) @binding(101) var ripples: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(102) var ripple_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(103) var<uniform> params: vec4f;
@group(constants::MATERIAL_BIND_GROUP) @binding(104) var<uniform> haze: vec4f;
@group(constants::MATERIAL_BIND_GROUP) @binding(105) var<uniform> zenith: vec4f;

// Both polarisations at the air/water interface. The transmitted
// cosine is also the path correction for shallow seafloor colour.
fn interface_light(incidence: f32) -> vec2f {
    let index = 1.333;
    let c = clamp(incidence,0.0,1.0);
    let t = sqrt(1.0-(1.0-c*c)/(index*index));
    let rs = (c-index*t)/(c+index*t);
    let rp = (t-index*c)/(t+index*c);
    return vec2f(0.5*(rs*rs+rp*rp),t);
}

// Sea-level, upward half of the Earth sky in celestial.wesl. Reflect
// the molecular background and the broad aureole, leaving the solar
// disc to the shadowed direct specular lobe in Bevy. Both sky and fog
// already include the eclipse, independent of direct beam visibility.
fn reflected_air(ray: vec3f, radial: vec3f, spread: f32) -> vec3f {
    let solar_height = dot(radial,params.yzw);
    let c = clamp(dot(ray,params.yzw),-1.0,1.0);
    let y = clamp(dot(ray,radial),0.0,1.0);
    let ratio = 8400.0*zenith.w;
    let column = chapman(y,ratio);
    let mu = solar_height+(c-y*solar_height)*0.68*column*ratio;
    let ext = vec3f(0.07,0.13,0.28);
    let scatter = (vec3f(1.0)-exp(-column*ext))/(vec3f(1.0)-exp(-ext));
    let lift = sqrt(1.44*ratio);
    let dusk = smoothstep(-0.206,0.085,mu+0.56*lift);
    let day = dusk*dusk;
    let eclipse = 0.05+0.95*haze.w;
    let phase = 0.73+0.27*c*c;
    let blue = zenith.rgb*(1.55*scatter/(1.0+0.55*scatter))*(phase*day*eclipse);
    let night = vec3f(0.0008,0.0017,0.0045)*(1.0-day);
    let path = exp(-0.153*column*column/(column+1.5));
    var sky = mix(haze.rgb,blue+night,path);
    if solar_height > -0.22 && solar_height < 0.28 {
        sky = twilight_arc(sky,y,solar_height,c,1.0,day*eclipse);
        sky = solar_scatter(sky,y,solar_height,c,1.0,day*eclipse);
    }
    let gap = sqrt(max(0.0,2.0-2.0*c)+spread*spread);
    let twilight = exp(-abs(mu+0.32*lift)*11.0);
    let tint = mix(vec3f(1.0,0.92,0.78),vec3f(1.0,0.258,0.054),twilight);
    return sky+tint*((0.34*exp(-4.6*gap)+0.76*exp(-10.8*gap)+0.64*exp(-39.0*gap))*day*eclipse);
}

// Filter each travelling wave along its own projected frequency.
// Return chart slope, crest height and unresolved slope variance.
fn wind_band(chart: vec2f, east: vec4f, south: vec4f, offset: vec4f, steep: vec4f) -> vec4f {
    let phase = east*chart.x+south*chart.y;
    let w = abs(dpdx(phase))+abs(dpdy(phase));
    let resolved = vec4f(1.0)-smoothstep(vec4f(0.12),vec4f(0.46),w);
    let angle = 6.28318531*fract(phase+offset);
    let along = -steep*resolved*cos(angle)*inverseSqrt(east*east+south*south);
    let ridge = dot(resolved*sin(angle),vec4f(0.42,0.28,0.20,0.10));
    let variance = 0.5*dot(steep*steep,vec4f(1.0)-resolved*resolved);
    return vec4f(dot(along,east),dot(along,south),ridge,variance);
}

// Keep the displaced near field in phase with the depth pass. Beyond
// the displacement mesh spread the energy over crossing wind seas.
// Integer chart and clock windings close both seams. Each frequency is
// round(3600 * sqrt(g * length(winding) / (2*pi*2304))).
fn gravity_waves(chart: vec2f, hour: f32, dist: f32) -> vec4f {
    let offshore = smoothstep(95.0,490.0,dist);
    let drift = sin(6.28318531*fract(chart.x*vec4f(3,-5,9,13)+chart.y*vec4f(4,2,5,-11)
        +fract(hour*vec4f(6,4,-11,17))));
    let sea = chart+(drift.xy*vec2f(19,14)+drift.zw*vec2f(5,4))/2304.0;
    let main = wind_band(chart,SWELL_E,SWELL_S,fract(SWELL_T*hour)+SWELL_OFFSET,
        SWELL_SLOPE*(1.0-0.91*offshore));
    let band0 = wind_band(sea,vec4f(18.0,37.0,43.0,65.0),vec4f(-21.0,11.0,34.0,-13.0),
        fract(hour*vec4f(493.0,582.0,694.0,763.0))+vec4f(0.1,0.8,0.5,0.3),
        vec4f(0.026,0.023,0.022,0.021)*(0.54+0.46*offshore));
    let band1 = wind_band(sea,vec4f(81.0,47.0,102.0,118.0),vec4f(33.0,-75.0,-7.0,63.0),
        fract(hour*vec4f(876.0,882.0,948.0,1084.0))+vec4f(0.3,0.8,0.5,0.3),
        vec4f(0.026,0.023,0.022,0.021)*(0.54+0.46*offshore));
    let band2 = wind_band(sea,vec4f(53.0,152.0,164.0,247.0),vec4f(137.0,-48.0,114.0,35.0),
        fract(hour*vec4f(1136.0,1183.0,1324.0,1480.0))+vec4f(0.6,0.8,0.5,0.3),
        vec4f(0.026,0.023,0.022,0.021)*(0.54+0.46*offshore));
    let wind = band0+band1+band2;
    return vec4f(main.xy+wind.xy,main.z*(1.0-0.91*offshore)+0.54*wind.z,main.w+wind.w);
}

// A shallow bed receives more light where adjacent refracted rays
// converge. Use the area change of a projected wave packet, regularised
// at folds. This changes diffuse colour only, so shadows and night
// still remove the effect. Both position and clock periods are closed.
fn focus(uv: vec2f, hour: f32, depth: f32, footprint: f32) -> f32 {
    let daylight = smoothstep(0.06,0.54,params.z)*haze.w;
    let layer = smoothstep(0.08,0.95,depth)*(1.0-smoothstep(1.88,6.2,depth));
    let visible = layer*daylight*(1.0-smoothstep(0.036,0.17,footprint));
    if visible < 0.001 { return 1.0; }
    // Map from the seabed back to the surface along the refracted sun
    // ray. Cross seas curve the folds without introducing 8-bit steps.
    let horizontal = params.yw;
    let shift = horizontal*inverseSqrt(1.333*1.333-dot(horizontal,horizontal));
    let point = uv+shift*(depth/2304.0);
    let slow = vec2f(dot(point,vec2f(214.0,115.0)),dot(point,vec2f(-161.0,283.0)));
    let arc = sin(6.28318531*fract(slow+fract(hour*vec2f(1351.0,-1477.0))));
    let east = vec3f(981.0,559.0,-1410.0);
    let south = vec3f(379.0,-1121.0,-1334.0);
    let front = east*point.x+south*point.y+vec3f(arc.y,arc.x,arc.x+arc.y)*0.26;
    let wind = fract(hour*vec3f(3039.0,3315.0,-4129.0));
    let curvature = sin(6.28318531*fract(front+wind))*vec3f(0.69,0.61,0.45);
    // Sum the directional second derivatives to get the horizontal
    // Jacobian. Finite angular spread keeps a focused line bounded.
    let bend = curvature*(min(1.35,depth)/(east*east+south*south));
    let xx = dot(east*east,bend);
    let zz = dot(south*south,bend);
    let xz = dot(east*south,bend);
    let area = (1.0-xx)*(1.0-zz)-xz*xz;
    let concentrated = inverseSqrt(0.076+area*area);
    return 1.0+visible*0.21*(concentrated-1.37);
}

// Pull a chart slope through the streamed mesh's displacement and UV
// shear. A near-degenerate projection tapers instead of blowing up.
fn wave_gradient(a: vec3f, b: vec3f, n: vec3f, delta: vec2f) -> vec3f {
    let area = cross(a,b);
    let gain = dot(n,area)/max(1.0e-20,dot(area,area));
    return (delta.x*cross(b,n)+delta.y*cross(n,a))*gain;
}

// RG are mean signed slopes, B is the mean squared slope magnitude.
// The variance carries unresolved facets into the specular lobe instead
// of making distant water become a perfect mirror. Suppress residuals
// below half an 8-bit step in the second moment.
fn ripple_packet(uv: vec2f, dx: vec2f, dy: vec2f, detail: f32) -> vec3f {
    // Match the four-tap anisotropy limit, including edge-on triangles.
    let area = abs(dx.x * dy.y - dx.y * dy.x);
    let span = sqrt(max(area, 0.0625 * max(dot(dx, dx), dot(dy, dy))));
    let gain = detail * (1.0 - smoothstep(0.042, 0.19, span));
    let sea = vec3f(0.0, 0.0, 0.0176);
    if gain <= 0.001 { return sea; }
    let pixel = textureSampleGrad(ripples, ripple_sampler, uv, dx, dy).rgb;
    if any(bitcast<vec3u>(pixel) > vec3u(0x3f800000u)) { return sea; }
    let s = (pixel.rg - vec2f(128.0 / 255.0)) * 1.2;
    let lost = max(0.0, 0.16 * pixel.b - dot(s, s) - 0.000314);
    return vec3f(gain * s, mix(sea.z, lost, gain * gain));
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) front: bool) -> FragmentOutput {
    @if(VISIBILITY_RANGE_DITHER)
    visibility_range_dither(in.position, in.visibility_range_dither);
    var pbr = pbr_input_from_standard_material(in, front);
    var reflected_sky = vec3f(0.0);
    @if(VERTEX_UVS_A && VERTEX_TANGENTS) {
        // The chart wraps every 2304 m (128 water tiles), the clock
        // every hour. Integer windings close both cycles in every layer.
        let hour = params.x / 3600.0;
        let dist = distance(in.world_position.xyz, view.world_position);
        let close = 1.0 - smoothstep(140.0, 2600.0, dist);
        let micro = 1.0 - smoothstep(25.0, 420.0, dist);
        let chart = in.uv / 128.0;
        // Differentiate before wrapping. Reducing the chart keeps enough
        // precision for the rotated short waves through a patch change.
        // Offset each train after reducing the clock, so the fixed part
        // of its phase is bit-identical at 0 and 3600 seconds.
        let local_chart = chart - round(chart);
        let dx = dpdx(chart);
        let dy = dpdy(chart);
        let uv_a = (128.0 * local_chart) + fract(vec2f(277.0, 99.0) * hour);
        let turn_b = mat2x2f(-14.0, 234.0, -234.0, -14.0);
        let turn_c = mat2x2f(526.0, -281.0, 281.0, 526.0);
        let uv_b = turn_b * local_chart + fract(vec2f(363.0, 129.0) * hour) + vec2f(0.249, 0.614);
        let uv_c = turn_c * local_chart + fract(vec2f(474.0, 177.0) * hour) + vec2f(0.863, 0.352);
        let packet_a = ripple_packet(uv_a, 128.0 * dx, 128.0 * dy, 0.38 + 0.62 * close);
        let packet_b = ripple_packet(uv_b, turn_b * dx, turn_b * dy, 0.38 + 0.62 * close);
        let packet_c = ripple_packet(uv_c, turn_c * dx, turn_c * dy, micro);
        // Rotate the slopes back to the common chart. The columns
        // are orthogonal and have equal length in each transform.
        let n_a = packet_a.xy;
        let n_b = (packet_b.xy * turn_b) / length(turn_b[0]);
        let n_c = (packet_c.xy * turn_c) / length(turn_c[0]);
        let gains = vec3f(0.68, 0.44, 0.28);
        var slope = n_a * gains.x + n_b * gains.y + n_c * gains.z;
        // A larger patch keeps irregular chop visible after centimetre
        // ripples have filtered out in a grazing view.
        let turn_d = mat2x2f(11.0,7.0,-7.0,11.0);
        let chop = ripple_packet(turn_d*local_chart+fract(vec2f(62,17)*hour),
            turn_d*dx,turn_d*dy,1.0);
        let chop_gain = 0.32+0.31*(1.0-close);
        slope += (chop.xy*turn_d)*(chop_gain/length(turn_d[0]));
        // At grazing incidence a single wave can survive directional
        // filtering long after its neighbours disappear. Let broad,
        // irregular patches carry the last visible slopes there.
        let step_m = 18.0*max(length(dpdx(in.uv)),length(dpdy(in.uv)));
        let grazing_sea = smoothstep(1.6,16.0,step_m);
        let turn_e = mat2x2f(2.0,-3.0,3.0,2.0);
        let gust = ripple_packet(turn_e*local_chart+fract(vec2f(19,-7)*hour),
            turn_e*dx,turn_e*dy,grazing_sea);
        slope += (gust.xy*turn_e)*(0.38/length(turn_e[0]));
        let micro_variance = gust.z*0.38*0.38+chop.z*chop_gain*chop_gain
            +dot(vec3f(packet_a.z, packet_b.z, packet_c.z), gains * gains);
        let swell = gravity_waves(chart,hour,dist);
        var swell_depth = 8.0;
        @if(VERTEX_UVS_B) {
            swell_depth = max(0.0,in.uv_b.x);
        }
        // The water film tapers to wet mineral colour. As the camera
        // moves away, retire subpixel bathymetric tint long before the
        // coarsest mesh can interpolate a dark wedge across a bay.
        let shallow = (1.0-smoothstep(0.015,0.39,swell_depth))
            *(1.0-smoothstep(34.0,114.0,dist));
        let wet_sand = vec3f(0.085,0.070,0.052)*(1.0+0.31*(n_a.x+n_b.y));
        let bed = mix(pbr.material.base_color.rgb,wet_sand,shallow);
        let caustics = focus(chart,hour,swell_depth,step_m);
        var froth = vec3f(0.0);
        var foam = 0.0;
        @if(VERTEX_UVS_B) {
            // Refract the leading swell into shallower water. The
            // square-root depth term shortens the wave fronts near land.
            // The phase at d=0 also drives drying sand in strata.wesl.
            let depth = in.uv_b.x;
            let coverage = clamp(in.uv_b.y,0.0,1.0);
            let swell_cycle = shore_cycle(chart);
            let shore_phase = swell_cycle+0.72*(sqrt(max(0.0,depth)+0.09)-0.30);
            // Compress the wave front, not the advected cells. A phase
            // derivative across a steep shoal can fold their UV field.
            let advance = vec2f(dpdx(swell_cycle),dpdy(swell_cycle));
            let front_width = fwidth(shore_phase);
            let dx_chart = dpdx(chart);
            let dy_chart = dpdy(chart);
            if coverage > 0.0 {
                let breaker = bore_time(shore_phase,hour);
                // The two largest swell trains beat against one another.
                // Keep a short breaking lip and a longer decaying wake.
                let set_gain = wave_set(chart,hour);
                let attack = smoothstep(-0.16,-0.015,breaker);
                let lip = attack*(1.0-smoothstep(0.018,0.23,breaker));
                let wake = smoothstep(-0.10,0.07,breaker)*(1.0-smoothstep(0.09,0.69,breaker));
                let resolved = 1.0-smoothstep(0.057,0.39,front_width);
                let swash = 1.0-smoothstep(0.0,0.23,swell_depth);
                let shape = 0.26+set_gain*(0.85*lip+0.47*wake)+0.10*swash;
                let mist = mix(0.56,shape,resolved);
                // The air-cell channel is a linear, filtered coverage
                // field with mean 1/3. Pull it forward with each bore
                // and back more slowly as the film drains. Neither offset
                // uses a differentiated 8-bit flow sample.
                let spin = 6.28318531*fract(swell_cycle+fract(SWELL_T.x*hour));
                let current = vec2f(-0.171,-0.096);
                let tide = current*sin(spin);
                let flow = current*(6.28318531*cos(spin));
                let large = mat2x2f(927.0,481.0,-481.0,927.0);
                // Divergent flow stretches the froth into rafts. Preserve
                // integer windings on both axes, including the slow eddy.
                let eddy = mat2x2f(631.0,247.0,-159.0,518.0);
                let curl = 6.28318531*fract(eddy*chart+fract(vec2f(38.0,-71.0)*hour));
                let pull = vec2f(0.059,0.056)*sin(curl);
                let stretch = vec2f(0.059,0.056)*6.28318531*cos(curl);
                let df = large*dx_chart+advance.x*flow+stretch*(eddy*dx_chart);
                let dg = large*dy_chart+advance.y*flow+stretch*(eddy*dy_chart);
                let scale = 0.48*sqrt(max(dot(df,df),dot(dg,dg)));
                var patches = 0.0;
                if scale < 0.64 {
                    let raft = mat2x2f(85.0,28.0,-37.0,91.0);
                    let drift = raft*chart+0.12*tide+fract(vec2f(21.0,7.0)*hour);
                    let cloud = textureSampleGrad(ripples,ripple_sampler,drift,
                        raft*dx_chart+advance.x*flow*0.12,raft*dy_chart+advance.y*flow*0.12);
                    if all(bitcast<vec4u>(cloud) <= vec4u(0x3f800000u)) {
                        // Break the broad Voronoi rims using the same
                        // tile's signed capillary signal, without another tap.
                        let surge = dot(cloud.rg-vec2f(128.0/255.0),vec2f(2.71,1.93));
                        let density = clamp(surge+0.59*(cloud.a-1.0/3.0),-0.70,0.87);
                        patches = density*(1.0-smoothstep(0.12,0.64,scale));
                    }
                }
                var lace = 0.0;
                var bubbles = 0.0;
                // The smallest cells span about 14 mm. Bound the last
                // two texture lookups by the actual footprint, even
                // where a contracting eddy reduces the advected gradient.
                if scale < 0.15 && step_m < 0.20 {
                    let coarse = large*chart+tide+pull+fract(vec2f(129.0,49.0)*hour);
                    let film = textureSampleGrad(ripples,ripple_sampler,coarse,df,dg);
                    if all(bitcast<vec4u>(film) <= vec4u(0x3f800000u)) {
                        // A breaking wave ruptures the thinnest cell walls
                        // first. Reuse signed slopes from the same tap to
                        // leave discontinuous threads rather than a net.
                        let shear = clamp(dot(film.rg-vec2f(128.0/255.0),vec2f(-2.1,2.8)),-0.77,0.77);
                        let thread = (film.a-1.0/3.0)*(0.56+0.55*shear)+0.44*shear;
                        lace = thread*(1.0-smoothstep(0.027,0.15,scale))
                            *(1.0-smoothstep(0.042,0.20,step_m));
                    }
                }
                if scale < 0.026 && step_m < 0.032 {
                    let small = mat2x2f(4797.0,-3327.0,3327.0,4797.0);
                    let fine = small*chart+1.86*tide+fract(vec2f(274.0,-131.0)*hour);
                    let cell = textureSampleGrad(ripples,ripple_sampler,fine,
                        small*dx_chart+advance.x*flow*1.86,small*dy_chart+advance.y*flow*1.86).a;
                    if bitcast<u32>(cell) <= 0x3f800000u {
                        bubbles = (cell-1.0/3.0)*(1.0-smoothstep(0.006,0.026,scale))
                            *(1.0-smoothstep(0.009,0.032,step_m));
                    }
                }
                let age = clamp(resolved*(wake-lip),0.0,1.0);
                let sheet = mix(0.28,1.0,smoothstep(0.0,0.09,swell_depth));
                let toe = 1.0-smoothstep(0.0,0.064,swell_depth);
                let edge_cover = 0.93*smoothstep(0.0,0.46,coverage);
                let crest = mix(coverage,edge_cover,toe)*mist*sheet;
                let gap = max(0.0,1.0+lace*(0.69+0.51*age)+0.62*bubbles
                    +patches*(1.14+0.46*age));
                var factor = gap;
                if toe > 0.0 {
                    // The film crosses the mesh boundary. Match both its
                    // motion and its broken edge to strata.wesl at depth zero.
                    let rim = foam_rim(chart,hour,step_m);
                    factor = mix(gap,rim,toe);
                }
                foam = clamp(crest*factor,0.0,1.0);
                let white = mix(vec3f(0.77,0.89,0.88),vec3f(0.51,0.72,0.72),age);
                froth = white*(1.0+0.14*bubbles+0.049*lace);
            }
        }
        let view_dir = normalize(view.world_position-in.world_position.xyz);
        let radial_xz = in.world_position.xz*zenith.w;
        let radial = normalize(vec3f(radial_xz.x,sqrt(max(0.0,1.0-dot(radial_xz,radial_xz))),radial_xz.y));
        let geometric = normalize(in.world_normal);
        // Drag against the bed attenuates capillary waves. Continue the
        // roughness of the wet mineral film through the last centimetres.
        let film = (1.0-smoothstep(0.0,0.135,swell_depth))*(1.0-smoothstep(52.0,108.0,dist));
        let wave_strength = mix(1.0,0.28,foam)*(1.0-0.88*film);
        let deep = smoothstep(0.0,5.4,swell_depth);
        let swell_gain = (0.28+0.72*deep)*(1.0-smoothstep(8200.0,50000.0,dist));
        // Intersecting crests break in small patches. Filter out the
        // caps before they become isolated bright pixels at the horizon.
        let cap = smoothstep(0.87,1.34,swell.z+2.2*length(chop.xy))
            *deep*(1.0-smoothstep(0.8,4.2,step_m))*0.56;
        froth = mix(froth,vec3f(0.62,0.79,0.80),cap/max(0.001,foam+cap));
        foam = min(1.0,foam+cap);
        let visible_swell = (1.0-grazing_sea)*(1.0-grazing_sea);
        let field = slope+swell.xy*(swell_gain*visible_swell);
        let delta = 18.0*vec2f(dot(dpdx(in.uv),field),dot(dpdy(in.uv),field));
        let normal_shift = wave_gradient(dpdx(in.world_position.xyz),dpdy(in.world_position.xyz),geometric,delta);
        let bounded = normal_shift*inverseSqrt(max(1.0,3.24*dot(normal_shift,normal_shift)));
        let surface = normalize(geometric+bounded*wave_strength);
        // At grazing incidence, microfacets facing below the horizon
        // are masked by the nearer wave. Keep the visible normal in
        // the eye hemisphere, without flipping it at a crest.
        let facing = dot(surface,view_dir);
        pbr.N = normalize(surface+view_dir*max(0.0,0.018-facing));
        let angle = interface_light(dot(pbr.N,view_dir));
        let fresh = 1.0-foam;
        let open_rough = mix(0.104,0.061,angle.x);
        let sx = dpdx(bounded);
        let sy = dpdy(bounded);
        let lost_swell = dot(swell.xy,swell.xy)*(1.0-visible_swell*visible_swell);
        let unresolved = micro_variance+(swell.w+lost_swell)*swell_gain*swell_gain;
        let variance = min(0.008,(0.04*(dot(sx,sx)+dot(sy,sy))+0.13*unresolved)*wave_strength*wave_strength);
        let alpha = open_rough*open_rough;
        let filtered = sqrt(sqrt(alpha*alpha+variance));
        pbr.material.perceptual_roughness = mix(mix(filtered,0.321,film),mix(0.72,0.67,film),foam);
        let reflected = reflect(-view_dir,pbr.N);
        let roughness = pbr.material.perceptual_roughness;
        let width = roughness*roughness;
        let air = reflected_air(reflected,radial,width);
        // Only the transmitted fraction reaches the bed. The vertical
        // attenuation is already present in the bathymetric colours.
        let extra = min(swell_depth,8.0)*(1.0/angle.y-1.0);
        let attenuation = exp(-extra*vec3f(0.41,0.107,0.056));
        let crest_gain = 1.0+0.145*swell.z*swell_gain*visible_swell;
        let transmission = attenuation*((1.0-angle.x)*crest_gain);
        // The foam sits above the water column. Apply the longer
        // submerged optical path only to the exposed portion of bed.
        // Sunlight transmitted through steep wave faces reveals a
        // turquoise crest just before it breaks. Water depth limits
        // the path, and foam and mirror reflection mask the volume.
        let against = smoothstep(0.23,0.97,-dot(view_dir,params.yzw));
        let lit_face = smoothstep(0.015,0.24,dot(normal_shift,params.yzw));
        let crest = smoothstep(-0.12,0.74,swell.z)*swell_gain*visible_swell;
        let scatter = vec3f(0.009,0.138,0.119)*against*lit_face*crest
            *smoothstep(0.08,0.9,swell_depth)*(1.0-angle.x)
            *smoothstep(0.0,0.18,dot(radial,params.yzw));
        let water_light = bed*caustics*transmission*mix(vec3f(1.0),vec3f(0.67,0.89,0.96),deep)+scatter;
        pbr.material.base_color = vec4f(mix(water_light,froth,foam),1.0);
        // Where a local environment map exists, keep its clouds,
        // landscape and vessel lighting. Replace only a fraction of
        // the indirect reflection with the sharper sea-level horizon.
        // Neither path duplicates the direct specular response.
        // A reflected ray below the horizon sees the adjoining trough.
        // Only the angular tail of the rough lobe can still see sky.
        let sky_fraction = smoothstep(-0.025-1.25*width,0.0,dot(reflected,radial));
        // Without a probe the next face returns diffuse sky fill, not
        // a black silhouette. Suppress the solar halo on this bounce.
        let trough = haze.rgb*vec3f(0.51,0.72,0.79);
        var indirect = mix(trough,air,sky_fraction);
        var share = fresh;
        @if(ENVIRONMENT_MAP) {
            indirect = air;
            share *= sky_fraction*(0.31+0.53*angle.x);
        }
        reflected_sky = indirect*(angle.x*share*pbr.specular_occlusion);
        pbr.specular_occlusion *= 1.0-share;
    }
    var out: FragmentOutput;
    var lit = apply_pbr_lighting(pbr);
    lit += vec4f(reflected_sky,0.0);
    out.color = main_pass_post_lighting_processing(pbr,lit);
    return out;
}
