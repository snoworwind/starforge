// The detail chart covers 2304 m between phase changes. One unit is 6 m
// on Earth and 9 m elsewhere. All tile rotations repeat on that boundary.
import package::voyage::surface::swell::{shore_cycle, bore_time, wave_set, foam_rim};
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
    shore: vec4f,
    water: array<vec4u,8>,
    incoming: vec4f,
    next_water: array<vec4u,8>,
};
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var relief: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(102) var grain_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(103) var scans: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(104) var atlas: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(105) var<uniform> survey: Survey;

// Bilinear support from the 32x32 mask of actual submerged cells.
// The field wraps at the same chart cuts as the incoming patch.
fn shore_row(cell: vec2u, incoming: bool) -> vec2f {
    let line = select(survey.water[cell.y >> 2u],survey.next_water[cell.y >> 2u],incoming)[cell.y & 3u];
    return vec2f((vec2u(line) >> vec2u(cell.x,cell.x+1u)) & vec2u(1u));
}

fn shore_support(chart: vec2f, origin: vec4f, incoming: bool) -> f32 {
    if origin.w == 0.0 { return 0.0; }
    let offset = chart*6.0-origin.xy;
    let delta = offset-2304.0*round(offset/2304.0);
    let p = clamp(delta/8.0+15.5,vec2f(0.0),vec2f(30.999));
    let edge = max(abs(delta.x),abs(delta.y));
    let cell = vec2u(p);
    let f = smoothstep(vec2f(0.0),vec2f(1.0),fract(p));
    let pair = mix(shore_row(cell,incoming),shore_row(cell+vec2u(0u,1u),incoming),f.y);
    return mix(pair.x,pair.y,f.x)*(1.0-smoothstep(88.0,112.0,edge));
}

fn swash_mask(chart: vec2f) -> f32 {
    let current = shore_support(chart,survey.shore,false);
    if survey.incoming.z <= 0.0 { return current; }
    let next = shore_support(chart,survey.incoming,true);
    return mix(current,next,survey.incoming.z);
}

// Some anisotropic lookups return a non-finite value at grazing
// incidence. Recover from the nearest matching mip rather than reading
// an isolated, full-resolution texel thousands of metres away.
fn filtered_relief(uv: vec2f, layer: i32, dx: vec2f, dy: vec2f, span: f32) -> vec4f {
    let sample = textureSampleGrad(relief,grain_sampler,uv,layer,dx,dy);
    if any(bitcast<vec4u>(sample) > vec4u(0x3f800000u)) {
        let texels = max(1.0,span*f32(textureDimensions(relief,0).x));
        let mip = min(i32(round(log2(texels))),i32(textureNumLevels(relief))-1);
        let size = vec2i(textureDimensions(relief,mip));
        let pixel = clamp(vec2i(fract(uv)*vec2f(size)),vec2i(0),size-vec2i(1));
        return textureLoad(relief,pixel,layer,mip);
    }
    return sample;
}

// A projected footprint with the same anisotropy limit as grain_sampler.
// An edge-on triangle still has a long axis even as its area vanishes.
fn footprint(dx: vec2f, dy: vec2f) -> f32 {
    let area = abs(dx.x*dy.y-dx.y*dy.x);
    return sqrt(max(area,0.0625*max(dot(dx,dx),dot(dy,dy))));
}

// Drainage has signed banks and a positive accumulation channel. Fade
// both to zero before the last mip can tint a distant horizon or lean
// all the normals in one direction. Gradients include the chart warp.
fn drainage(uv: vec2f) -> vec4f {
    let dx = dpdx(uv);
    let dy = dpdy(uv);
    let span = footprint(dx,dy);
    if span >= 0.21 { return vec4f(0.0); }
    let field = filtered_relief(uv,8,dx,dy,span) - vec4f(0.5,0.5,0.5,0.446);
    return field*(1.0-smoothstep(0.034,0.21,span));
}

// The last mip of the linear mineral field has a small positive bias,
// particularly in blue. Fade to zero before an octave is wholly unresolved.
fn strata(uv: vec2f, span: f32) -> vec4f {
    let dx = dpdx(uv);
    let dy = dpdy(uv);
    if span >= 0.24 { return vec4f(0.0); }
    let sample = filtered_relief(uv,0,dx,dy,span);
    return (sample-vec4f(0.502,0.502,0.533,0.50))*(1.0-smoothstep(0.06,0.24,span));
}

// Linear relief layers 0 and 1 are shared by every solid world. Earth
// follows them with five normal scans, forest cover, drainage, soil and gneiss.
struct SurfaceSample {
    albedo: vec3f,
    slope: vec2f,
};

// The GL scans encode +Y up the image. These gradients operate on
// increasing texture V, which runs down the image. The generated data
// textures already follow increasing V and must not be flipped again.
fn scan_slope(value: vec2f, mean: vec2f) -> vec2f {
    return (value-mean)*vec2f(1.0,-1.0);
}

// The generated relief uses four signed channels centred on byte 128.
// Give each projection its own fade, especially at a grazing angle.
fn soil_detail(uv: vec2f, layer: i32, dx: vec2f, dy: vec2f) -> vec4f {
    let span = footprint(dx,dy);
    if span >= 0.0625 { return vec4f(0.0); }
    let detail = filtered_relief(uv,layer,dx,dy,span)-vec4f(128.0/255.0);
    return detail*(1.0-smoothstep(0.008,0.0625,span));
}

struct RockFace {
    albedo: vec3f,
    slope: vec2f,
    polish: f32,
};

fn bedrock(uv: vec2f, dx: vec2f, dy: vec2f) -> RockFace {
    let pigment = textureSampleGrad(scans,grain_sampler,uv,2,dx,dy).rgb;
    let normal = textureSampleGrad(relief,grain_sampler,uv,4,dx,dy).rg;
    let face = scan_slope(normal,vec2f(0.518,0.502));
    // Three folded seams across an eight-metre slab. Quartz is pale,
    // relatively smooth and resistant to erosion. Darker mica erodes
    // in narrow bands, leaving thin lips along the vein.
    let seam = soil_detail(3.0*uv,10,3.0*dx,3.0*dy);
    let mineral = vec3f(1.0+0.46*seam.a)+vec3f(0.92,1.12,1.30)*seam.b;
    let polished = 0.17*seam.b+0.11*seam.a;
    return RockFace(pigment*mineral,face+0.74*seam.rg,polished);
}

// Rows 0 and 1 are the turf and forest-floor scans. Keep the same
// gradients, offsets and mip choice on both pigment and microrelief.
fn ground_scan(uv: vec2f, dx: vec2f, dy: vec2f, row: i32) -> SurfaceSample {
    let pigment = textureSampleGrad(scans,grain_sampler,uv,row,dx,dy).rgb;
    if row == 3 {
        // The snow scan's tilt differs slightly from its rounded mip
        // chain. Remove both means before rotating either projection.
        let span = footprint(dx,dy);
        let normal = filtered_relief(uv,5,dx,dy,span).rg;
        let neutral = mix(vec2f(0.576,0.577),vec2f(148.0/255.0),smoothstep(0.002,0.11,span));
        let colour = clamp(pigment/vec3f(0.379,0.379,0.389),vec3f(0.44),vec3f(1.21));
        return SurfaceSample(colour,scan_slope(normal,neutral));
    }
    let slope = textureSampleGrad(relief,grain_sampler,uv,row+2,dx,dy).rg;
    return SurfaceSample(pigment,scan_slope(slope,vec2f(select(0.506,0.502,row==1))));
}

fn quarter_turn(v: vec2f) -> vec2f {
    return vec2f(-v.y,v.x);
}

// Exchange the two orientations along natural catchments. Use one
// scan pair inside each island and both only in the narrow overlap.
// A quarter turn preserves the chart's integer winding at a rebase.
fn rotated_scan(uv: vec2f, dx: vec2f, dy: vec2f, row: i32, turn: f32) -> SurfaceSample {
    if turn <= 0.001 {
        return ground_scan(uv,dx,dy,row);
    }
    let second = ground_scan(quarter_turn(uv)+vec2f(0.371,0.613),
                              quarter_turn(dx),quarter_turn(dy),row);
    // Pull the second normal back by the transpose of the UV rotation.
    let slope = vec2f(second.slope.y,-second.slope.x);
    if turn >= 0.999 {
        return SurfaceSample(second.albedo,slope);
    }
    let first = ground_scan(uv,dx,dy,row);
    return SurfaceSample(mix(first.albedo,second.albedo,turn),mix(first.slope,slope,turn));
}

// Convert a pair of screen derivatives into a gradient in metres
// along the rendered surface. The geometric normal may depart from
// the triangle normal on a ridge. Divide by true area and taper the
// response there instead of amplifying a near-singular determinant.
fn surface_gradient(dx: vec3f, dy: vec3f, n: vec3f) -> mat2x3f {
    let area = cross(dx,dy);
    let gain = dot(area,n)/max(1.0e-22,dot(area,area));
    return mat2x3f(cross(dy,n)*gain,cross(n,dx)*gain);
}

// Reconstruct one physical slope from two independently warped
// surfaces. The dot products put each scan into common screen units
// before blending. This follows local compression and shear as well
// as rotation. Limit extreme slopes at a collapsed texture seam.
fn organic_relief(frame: mat2x3f, turf: vec2f, litter: vec2f, cover: f32) -> vec3f {
    let slope = frame*mix(turf*3.024,litter*6.018,cover);
    return slope*inverseSqrt(max(1.0,3.24*dot(slope,slope)));
}

// Sharpen the joint between the two upright stone projections.
// A face within about 21 degrees of a primary axis needs just one
// side scan. Ease to pure stone without ever losing pigment.
fn side_weights(facing: vec2f, upright: f32) -> vec2f {
    let square = facing*facing;
    let fourth = square*square;
    let share = fourth.x/max(1.0e-8,fourth.x+fourth.y);
    let x = smoothstep(0.022,0.978,share);
    return upright*vec2f(x,1.0-x);
}

// Match the albedo compositing order. Turf, snow, stone and the
// shared sand scan form a partition even on a half-submerged cliff.
// Taking the maximum of the three sand masks loses the other two.
fn surface_weights(gravel: f32, strand: f32, snow: f32, desert: f32, deposited: f32) -> vec4f {
    let inland = (1.0-gravel)*(1.0-strand);
    let soil = inland*(1.0-snow);
    let sand = desert+(1.0-desert)*deposited;
    return vec4f(soil*(1.0-sand),inland*snow,(1.0-strand)*gravel,strand+soil*sand);
}

// Give the resolving part of a mixed surface to its local high
// points. The bounded shift leaves clearings and closed stands intact,
// is monotone for either sign of the relief and returns exactly to
// the original area at the far mip.
fn relief_cover(area: f32, bias: f32) -> f32 {
    return area + area*(1.0-area)*clamp(bias,-1.0,1.0);
}

// At walking distance a patch of snow either lies on top of the
// rock or exposes it. Keep both pure endpoints and restore fractional
// coverage as individual ledges recede below the pixel footprint.
fn snow_edge(area: f32, drift: f32, resolved: f32) -> f32 {
    let cover = relief_cover(area,drift*resolved);
    return mix(cover,smoothstep(0.30,0.70,cover),resolved);
}

// A crevasse narrows to one texel in the depth field. Measure across
// both lips in texture space: screen differences of an 8-bit depth
// create terraces when viewed from a few centimetres away.
fn ice_bank(uv: vec2f, dx: vec2f, dy: vec2f) -> vec2f {
    let texels = f32(textureDimensions(relief,0).x);
    let x = vec2f(1.0/texels,0.0);
    let y = x.yx;
    let right = textureSampleLevel(relief,grain_sampler,uv+x,7,0.0).a;
    let left = textureSampleLevel(relief,grain_sampler,uv-x,7,0.0).a;
    let upper = textureSampleLevel(relief,grain_sampler,uv-y,7,0.0).a;
    let lower = textureSampleLevel(relief,grain_sampler,uv+y,7,0.0).a;
    let slope = 0.5*texels*vec2f(right-left,lower-upper);
    return vec2f(dot(dx,slope),dot(dy,slope));
}

// At a woodland margin, grass blades project through the litter and
// fallen leaves bridge the hollows. Compare local scan brightness relative
// to each linear mip mean. A bounded preference keeps both pure habitats
// intact. Darken the contact in proportion to the displaced area and the
// local contrast, compensating for preferentially revealing bright tips.
fn litter_cover(shade: f32, turf: f32, leaves: f32, metres: f32) -> vec2f {
    let detail = 1.0-smoothstep(0.004,0.075,metres);
    let a = leaves*0.943;
    let b = turf*0.712;
    let bias = clamp(2.15*(a-b)/(a+b+0.12),-1.0,1.0);
    let shift = shade*(1.0-shade)*bias*detail;
    return vec2f(shade+shift,1.0-0.72*shift*bias);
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

// Invert terrain/geology/mars.rs::mixture in ratio space. Interpolating
// vertices produces red-radiance-weighted fractions. Common exposure,
// grain tint and local shadows cannot turn rock into mobile sand.
fn mars_cover(ratio: vec2f) -> vec2f {
    let d=ratio-vec2f(0.39,0.28);
    let mix_rg=vec2f(dot(d,vec2f(1.08,-0.75)),dot(d,vec2f(0.04,0.13)));
    return clamp(mix_rg/0.1704,vec2f(0.0),vec2f(1.0));
}

// The 49,152 m chart can put the phase tens of thousands of periods
// from zero. Reduce it before adding a fractional displacement, keeping
// derivatives on the original continuous coordinates through tile cuts.
fn mars_wave(carrier: f32, offset: f32, width: vec2f) -> vec2f {
    let t=fract(fract(carrier)+offset);
    let x=min(t/0.69,(1.0-t)/0.31);
    let slope=x*(1.0-x)*select(1.0,-0.69/0.31,t>0.69);
    let resolved=1.0-smoothstep(0.064,0.31,abs(width.x)+abs(width.y));
    return vec2f(x*x*(3.0-2.0*x)-0.5,slope)*resolved;
}


// Pull a body-fixed displacement back to the local tangent chart.
// The derivative of dot(normalize(p)*radius, axis) is analytic. It
// survives the last few quantization steps of a deeply zoomed UV.
fn mars_wind(axis: vec3f, up: vec3f, scale: f32) -> vec3f {
    let q=survey.spin;
    let v=axis+2.0*cross(q.xyz,cross(q.xyz,axis)-q.w*axis);
    return (v-up*dot(v,up))*scale;
}

// Two overlapping charts cover the sphere. Return a metric gradient
// (xyz) and the iron-rich deposits on the lee of each crest (w).
fn mars_ripples(axis: f32, phases: vec2f, phase_dx: vec2f, phase_dy: vec2f,
                cut: f32, wind: vec3f, dx: vec3f, dy: vec3f, n: vec3f, bend: vec3f) -> vec4f {
    let carrier=vec2f(dot(dx,wind),dot(dy,wind))/0.375;
    let ribs=mars_wave(axis,phases.x,carrier+vec2f(phase_dx.x,phase_dy.x));
    let small=mars_wave(4.0*axis,phases.y,4.0*carrier+vec2f(phase_dx.y,phase_dy.y));
    let gradient=wind-n*dot(wind,n)+bend;
    let tangent=gradient*inverseSqrt(max(0.63,dot(gradient,gradient)));
    let fines=0.61+0.53*ribs.x-0.35*cut;
    let slope=0.43*ribs.y+0.215*fines*small.y;
    return vec4f(tangent*slope,0.245*ribs.x+0.17*fines*small.x);
}

// Two scales of impacts below the last triangulated crater size. Their
// elliptical footprints include the full ejecta apron before any cell
// boundary. Each field wraps after an integer number of 256 unit charts.
fn pit(uv:vec2f, span:f32, cells:u32, wear:f32, seed:u32) -> vec4f {
    let q=uv*f32(cells);
    let cell=vec2u(vec2i(floor(q)))&vec2u(256u*cells-1u);
    var bits=(cell.x*0x32bd3663u)^(cell.y*0x70eeca35u)^seed;
    bits=(bits^(bits>>16u))*0x7feb352du;
    bits=(bits^(bits>>15u))*0x846ca68bu;
    let jitter=vec2f(vec2u(bits,bits>>8u)&vec2u(255u))*(0.46/255.);
    let d=fract(q)-0.27-jitter;
    let scale=f32((bits>>16u)&255u)*(1./255.);
    let radius=(0.047+0.105*scale*scale)*(1.+0.10*clamp(wear,-0.5,0.5));
    let pixel=span*f32(cells)/radius;
    if dot(d,d)>0.071 || pixel>=0.78 {return vec4f(0.);}
    let age=f32(bits>>24u)/255.;
    let angle=6.2831853*fract(age*7.31+scale*3.13);
    let axis=vec2f(cos(angle),sin(angle));
    let skew=0.54*age;
    let delta=d+skew*axis*dot(d,axis);
    let length_r=sqrt(max(1.e-12,dot(d,delta)));
    let r=length_r/radius;
    let depth=(0.28+0.72*age)*(1.-smoothstep(0.12,0.78,pixel));
    let t=clamp((r-0.105)/0.895,0.,1.);
    let prominence=1.-smoothstep(0.065,0.34,pixel);
    let apron=clamp((r-1.)*1.6,0.,1.);
    let rim=clamp(1.-abs(r-1.)*3.2,0.,1.);
    let slope=-1.75*t*(1.-t)+0.91*sign(r-1.)*rim*(1.-rim)*prominence;
    let basin=1.-t*t*(3.-2.*t);
    let ejecta=(1.-apron)*(1.-apron)*smoothstep(0.85,1.,r);
    let deposit=0.26*rim*rim*(3.-2.*rim)*prominence+0.095*ejecta-0.155*basin;
    return vec4f(delta*(slope/length_r),deposit,basin)*depth;
}

// Broad particulate backscatter and a narrow opposition lobe. Finite
// solar half angles at the three mean distances limit the peak.
// The underlying PBR direct light already accounts for incidence.
fn dusty_phase(body:u32, cosine:f32) -> vec2f {
    var k=vec4f(0.46,0.042,0.19,0.77);
    var radius=0.00465;
    var ls=0.78;
    if body==0u {k=vec4f(0.31,0.056,0.15,0.81);radius=0.012;ls=0.64;}
    if body==4u {k=vec4f(0.105,0.087,0.08,0.96);radius=0.00305;ls=0.23;}
    let g=clamp(cosine,-1.,1.);
    let x=sqrt((1.-g+0.5*radius*radius)/max(1.+g,1.e-6));
    let d=1.+k.z*k.z-2.*k.z*g;
    return vec2f(k.w*(1.-k.z*k.z)*(1.+k.x*k.y/(k.y+x))/(d*sqrt(d)),ls);
}

// The atlas has already received its exposure. Apply the same
// hue-preserving shoulder as rocky() before the ground light conversion.
fn atlas_shoulder(rgb:vec3f, limit:f32) -> vec3f {
    let peak=max(rgb.x,max(rgb.y,rgb.z));
    let start=0.82*limit;
    if peak<=start {return rgb;}
    let tail=peak-start;
    return rgb*((start+tail/(1.+tail/(0.18*limit)))/peak);
}

struct Ejecta {
    albedo: vec3f,
    relief: vec3f,
    cavities:f32,
}

// Both chart rotations close at the same physical 2304 m seam. The
// second orientation has an unrelated period to the underlying scan.
// Compute derivatives before branching on the varying material weights.
fn regolith(uv:vec2f, warp:vec2f, curl:vec2f, fragments:f32, turn:f32,
            frame:mat2x3f, span:f32) -> Ejecta {
    // Recover the fractional position before adding a sub-centimetre
    // warp. The integral part is exact in units of 1/256. Differentiate
    // the continuous factors separately, never a wrapped texture UV.
    let bed_axes=mat2x2f(vec2f(234.,99.),vec2f(-99.,234.))*(1./256.);
    let slab_axes=mat2x2f(vec2f(242.,-392.),vec2f(392.,242.))*(1./256.);
    let whole=floor(uv);
    let local=uv-whole;
    let w1=warp+0.015*curl;
    let w2=0.122*curl+0.68*warp;
    let bed=fract(bed_axes*whole)+bed_axes*local+w1;
    let slab=fract(slab_axes*whole)+slab_axes*local+w2;
    let bx=bed_axes*dpdx(uv)+dpdx(w1);
    let by=bed_axes*dpdy(uv)+dpdy(w1);
    let sx=slab_axes*dpdx(uv)+dpdx(w2);
    let sy=slab_axes*dpdy(uv)+dpdy(w2);
    let mean=vec3f(0.208,0.184,0.152);
    let resolved=1.-smoothstep(0.025,0.17,span);
    if resolved<=0. {return Ejecta(mean,vec3f(0.),0.);}
    let dust=rotated_scan(bed,bx,by,0,turn);
    let powder=(dust.albedo-mean)*1.54;
    var colour=powder;
    var slope=vec2f(dot(bx,dust.slope),dot(by,dust.slope))*14.2;
    var cavities=0.;
    if fragments>0.001 {
        let rock=ground_scan(slab,sx,sy,1);
        let contrast=rock.albedo*vec3f(0.52,0.543,0.56)-mean;
        let grain=vec2f(dot(sx,rock.slope),dot(sy,rock.slope))*15.9;
        colour=mix(powder,contrast,fragments);
        slope=mix(slope,grain,fragments);
        cavities=fragments*smoothstep(0.007,0.138,-contrast.g);
    }
    let normal=frame*slope;
    let limited=normal*inverseSqrt(max(1.,2.25*dot(normal,normal)));
    return Ejecta(max(mean+colour*resolved,mean*0.21),limited*resolved,cavities*resolved);
}

// Extend the root-zone response in meadow/bank.rs beyond the last
// individual blades. Grade here is the sine of the surface inclination,
// whereas the two soil probes measure its tangent. The first channel
// follows live rhizomes and the second an exposed, waterlogged bar.
fn bank_cover(h: f32, soil: f32, grade: f32, polar: f32, wetland: f32) -> vec2f {
    let flood = -soil;
    let coast = 0.79*(1.0-smoothstep(6.5,12.0,h))*smoothstep(2.6,5.0,h);
    let pool = 1.0-smoothstep(0.0064,0.0844,grade*grade/max(0.01,1.0-grade*grade));
    let inland = smoothstep(0.025,0.395,flood);
    let freeze = max(polar,smoothstep(1280.0,2090.0,h));
    let washed = smoothstep(0.47,0.70,flood);
    let growing = smoothstep(2.4,5.6,h)*(1.0-freeze)*(1.0-smoothstep(0.41,0.72,soil));
    let reeds = max(coast,inland)*pool*growing*(1.0-washed)*(0.30+0.70*wetland);
    let mud = washed*(1.0-smoothstep(0.88,1.1,flood));
    return vec2f(reeds,mud);
}

fn planet_axis(up: vec3f) -> vec3f {
    let q = survey.spin;
    return up+2.0*cross(q.xyz,cross(q.xyz,up)+q.w*up);
}

// Same inverse spin and pixel-centred longitude convention as globe.wesl.
// Correct the gradients at the date line. Clamp the footprint at both poles
// because the shared mineral sampler repeats along both axes.
fn regional_colour(up: vec3f) -> vec4f {
    let n = planet_axis(up);
    let east = select(n.x,1.0,abs(n.x)+abs(n.z)<0.0000001);
    var uv = vec2f(0.5-atan2(n.z,east)*0.159154943,0.5-atan2(n.y,length(n.xz))*0.318309886);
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
        var region_uv = select(in.uv_b,in.uv/384.0,earth);
        if body==4u {
            // UV1 stores the displacement from one 3072 m anchor.
            // The approximate spin need only pick the nearest anchor.
            // Add its fractional region here, never to the fine waves.
            let pos = planet_axis(up)*(survey.surface.y/49152.);
            let estimate = vec2f(dot(pos,vec3f(0.49,-0.23,0.841)),pos.y+0.2734375*pos.z);
            let tile = round((estimate-in.uv_b)*16.)/16.;
            region_uv += tile-floor(tile+0.5);
        }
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
        // Differentiate a continuous displacement, never a sampled
        // 8-bit height. One rounding step in the latter can otherwise
        // become a several-texel jump across a close-up pixel quad.
        // Integer turns close at both chart periods. The largest
        // singular value of this displacement gradient is below 0.12
        // even on the shorter chart, well below the narrowest scan.
        let chart_xy = in.uv - select(vec2f(0.0),h*vec2f(0.09,0.12)/6.0,earth);
        let arc_phase = chart_xy*select(6.28318531/256.0,6.28318531/384.0,earth);
        let broad_arc = sin(vec2f(dot(arc_phase,vec2f(9.0,-13.0)),dot(arc_phase,vec2f(17.0,8.0))));
        let short_arc = vec2f(dot(arc_phase,vec2f(39.0,21.0)),dot(arc_phase,vec2f(18.0,-47.0)));
        let curl = sin(short_arc+1.48*broad_arc.yx);
        let warp = 0.102*broad_arc+0.027*curl;
        // Resolve individual grains only out to a few centimetres per
        // pixel. Integer rotations wrap after 384 Earth or 256 other
        // chart units. The lower-frequency field bends each repetition.
        let grain_axis = select(vec2f(6.0,-4.0),vec2f(5.0,8.0),earth);
        let grain_cross = vec2f(-grain_axis.y,grain_axis.x);
        let grain_uv = vec2f(dot(grain_axis,in.uv),dot(grain_cross,in.uv))
            + 0.51*warp.yx + 0.11*curl;
        let grain_dx = dpdx(grain_uv);
        let grain_dy = dpdy(grain_uv);
        let grain_span = footprint(grain_dx,grain_dy);
        let world_dx = dpdx(in.world_position.xyz);
        let world_dy = dpdy(in.world_position.xyz);
        var grain_load = 1.0-smoothstep(0.009,0.048,grain_span);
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
            if body >= 9u {
                // Use the local regolith scans as neutral grain on each
                // world's mineral/ice pigment, retaining the orbital colour.
                let grains=regolith(in.uv,warp,curl,exposed,0.5+0.4*outcrop.b,
                    surface_gradient(world_dx,world_dy,geometric_normal),span);
                let facets=dot(grains.albedo,vec3f(1.6,1.8,2.2));
                let ice=smoothstep(0.42,0.91,in.color.b);
                tint=in.color.rgb*mix(facets,1.,0.52*ice);
                tint=mix(tint,regional*vec3f(0.405,0.42,0.431),approach);
                slope+=grains.relief*(1.-0.41*ice);
                roughness=mix(roughness,0.47,ice);
                pbr.diffuse_occlusion*=1.-0.39*grains.cavities;
            } else if body == 0u || body == 3u {
                // The lunar mare / highland and Mercurian thrust fields vary
                // in chromaticity even when the same ejecta brightens them.
                let moon = body == 3u;
                let mare = smoothstep(0.96,1.16,ratio.y);
                let fault_face = smoothstep(0.055,0.28,grade+0.17*fault.a+0.08*outcrop.b);
                let breaks = smoothstep(0.10,0.38,-scree.a-0.55*silt.a);
                // Correct the green ratio for the local basalt or
                // highland continuum before isolating young ejecta.
                let continuum=select(0.600+0.380*ratio.y,0.670+0.330*ratio.y,moon);
                let fresh=clamp((ratio.x-continuum)/0.042,0.,1.);
                let rubble=0.42*exposed+0.24*fresh+select(0.38*fault_face,0.11*breaks,moon);
                let pieces=smoothstep(0.075,0.71,rubble+0.31*scree.b+0.16*silt.a-0.18*pits);
                let turn=smoothstep(-0.068,0.073,outcrop.b+0.48*fault.a+0.11*broad_arc.y);
                let grains=regolith(in.uv,warp,curl,pieces,turn,
                    surface_gradient(world_dx,world_dy,geometric_normal),span);
                tint=in.color.rgb*grains.albedo;
                slope+=grains.relief*(0.92+0.31*fresh+0.21*pieces);
                pbr.diffuse_occlusion*=1.-0.49*grains.cavities;
                if moon {
                    let gardened = (1.0-0.49*mare)*(1.0-0.47*exposed);
                    tint *= mix(vec3f(0.89,0.99,1.16),vec3f(0.73,0.82,0.96),mare);
                    tint *= 1.0+scatter*(0.60+0.22*exposed)-0.16*breaks*gardened;
                    dust = 1.0-0.82*exposed;
                    normal_strength = 0.73+0.19*exposed;
                    relief_scale *= 0.78+0.35*exposed;
                    // Match rocky() including its measured albedo and
                    // relative solar colour (1.25 / 3.34 at handover).
                    if approach>0. {
                        let width=max(length(world_dx),length(world_dy))/survey.surface.y;
                        let atlas_colour=regional*vec3f(0.67,0.67,0.68);
                        let low=(1.-smoothstep(-2150.,-450.,h))*smoothstep(-0.33,0.56,planet_axis(up).x);
                        let dark=1.-smoothstep(0.11,0.26,atlas_colour.r/survey.surface.w);
                        let plain=(1.-smoothstep(0.003,0.011,width))*(1.-smoothstep(0.009,0.095,grade))*low*dark;
                        let basalt=mix(vec3f(1.017,1.012,1.008),vec3f(0.88,0.96,1.12),plain);
                        let orbit=atlas_shoulder(atlas_colour*basalt,0.405*survey.surface.w)*vec3f(0.374,0.390,0.403);
                        tint=mix(tint,orbit*(1.+0.41*scatter),0.985*approach);
                    }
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
                    // Ease the baked polar lighting out before applying
                    // the current Sun and the steep-scarp grade.
                    let parallel=sqrt(max(0.,1.-latitude*latitude));
                    let neutral=vec3f(0.100,0.093,0.087)*survey.surface.w;
                    let atlas_colour=regional*vec3f(1.085,1.028,0.957);
                    let near_pole=mix(neutral,atlas_colour,0.15+0.69*smoothstep(0.01,0.29,parallel));
                    let mature=mix(vec3f(1.06,1.015,0.931),vec3f(0.93,0.97,1.06),smoothstep(0.009,0.095,grade));
                    let orbit=atlas_shoulder(near_pole*mature,0.44*survey.surface.w)*vec3f(0.374,0.390,0.403);
                    tint=mix(tint,orbit*(1.+0.39*scatter),0.985*approach);
                }
                dust*=1.-0.59*pieces;
                if span < 0.016 {
                    let primary=pit(in.uv,span,8u,silt.b,0x1634589bu);
                    var fine=vec4f(0.);
                    if span < 0.004 {
                        fine=pit(in.uv,span,32u,scree.a,0x7bb09ae5u);
                    }
                    let impact=(primary+0.73*fine)*dust*select(0.57,1.,moon);
                    let local=vec2f(dot(d_uv_x,impact.xy),dot(d_uv_y,impact.xy));
                    slope+=surface_gradient(world_dx,world_dy,geometric_normal)*(9.*local);
                    tint*=1.+impact.z;
                    pbr.diffuse_occlusion*=1.-0.47*impact.w;
                }
                roughness=0.76+0.19*dust-0.08*veins-0.092*fresh+0.09*grains.cavities;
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
                let cover = mars_cover(ratio);
                let shield = smoothstep(7100.0,16500.0,h);
                let plate = 0.086*h+2.7*region.b+0.59*fault.b+0.21*outcrop.b;
                let bed = profile(plate+0.10*scree.a);
                // Smaller sedimentary laminations cut through the colour
                // bands at varying spacing. Both slopes retire with fwidth.
                let lamina = profile(5.63*plate+1.24*outcrop.a+0.23*scree.b);
                let ledge = smoothstep(-0.28,0.36,bed.x+0.22*lamina.x+0.36*outcrop.a);
                let scar = smoothstep(0.075,0.29,grade-0.23*veins);
                let ice = relief_cover(cover.y,0.81*bed.x+0.46*scree.b-0.52*scar);
                let lee = 0.91*scree.b-0.87*pits-0.29*lamina.x;
                dust = min(1.0-ice,relief_cover(cover.x,lee)*(1.0-0.59*exposed));
                let bare = max(0.0,1.0-ice-dust);
                let rock_face = bare*max(exposed,0.52*shield);
                let crust = mix(vec3f(0.55,0.73,1.08),vec3f(1.13,1.23,1.39),ledge);
                let clinker = shield*smoothstep(-0.18,0.27,fault.a+0.82*scree.b-0.55*veins);
                let basalt = mix(crust,vec3f(0.66,0.82,1.34),0.63*clinker);
                tint *= mix(vec3f(1.0,1.04,1.19),basalt,rock_face);
                tint *= mix(vec3f(1.0),vec3f(1.08,1.1,1.12),dust);
                tint *= 1.0+0.28*lamina.x*rock_face-0.17*clinker*bare;
                slope -= uphill*(1.21*bed.y+0.54*lamina.y)*rock_face;
                // Oxide bands interrupt the stepped margins of both ice
                // sheets. On broad ice suppress the sand scan and pebbles.
                let frost = mix(in.color.rgb*vec3f(0.28,0.30,0.31),base*vec3f(1.34,1.65,2.20),0.12);
                let buried = scar*smoothstep(0.02,0.44,-bed.x-0.31*outcrop.a-0.24*lamina.x);
                tint = mix(tint,frost*(vec3f(1.0)-vec3f(0.26,0.42,0.57)*buried),ice);
                tint *= 1.0+scatter*(0.74-0.31*dust-0.55*ice)-0.24*rock_face*cut;
                slope -= uphill*(0.51*bed.y+0.39*lamina.y)*scar*ice;
                grain_load *= 1.0-0.92*ice;
                // Interleaved 37.5 cm and 9.375 cm ripples. Near the
                // primary wind axis (including Valles Marineris), the
                // second transport direction preserves the ridge spacing.
                let axes = in.uv_b*131072.0;
                // Sand moving around a hard patch forks around it. Two
                // oblique phase bends close exactly at the 256-unit cut.
                let uv = fract(in.uv/16.0)*16.0;
                let bends = vec2f(dot(uv,vec2f(1.5,-0.375)),dot(uv,vec2f(0.75,2.25)));
                let turn = sin(6.2831853*fract(bends)+3.1*vec2f(outcrop.a,scree.a));
                let curve = dot(turn,vec2f(0.41,0.19));
                let shift = 0.78*outcrop.b+0.39*scree.b+0.13*silt.b+curve;
                let drift = 2.85*shift+0.47*silt.a+0.28*scree.a+0.48*turn.y;
                // Differentiate before either branch. A distant pixel
                // evaluates no waves. Outside the broad overlap band
                // only one wind direction can contribute.
                let phases = vec4f(shift,drift,shift+0.29*outcrop.a,drift-0.31*silt.b);
                let phase_dx = dpdx(phases);
                let phase_dy = dpdy(phases);
                let curvature = vec2f(dpdx(curve),dpdy(curve));
                let banked = smoothstep(-0.21,0.19,silt.a+0.58*scree.a-0.45*outcrop.b);
                let transport = dust*(1.0-smoothstep(0.006,0.024,span))*(0.42+0.58*banked);
                var ripples = vec4f(0.0);
                if transport>0.0 {
                    let frame = surface_gradient(world_dx,world_dy,geometric_normal);
                    let bend = frame*(0.375*curvature);
                    let scale_m = survey.surface.y/(survey.surface.y+h);
                    let main_wind = mars_wind(vec3f(0.49,-0.23,0.841),up,scale_m);
                    let trade = 1.0-smoothstep(0.09,0.32,dot(main_wind,main_wind));
                    if trade<1.0 {
                        ripples = mars_ripples(axes.x,phases.xy,phase_dx.xy,phase_dy.xy,
                            cut,main_wind,world_dx,world_dy,geometric_normal,bend);
                    }
                    if trade>0.0 {
                        let side_wind = mars_wind(vec3f(0.0,1.0,0.2734375),up,scale_m);
                        let crossing = mars_ripples(axes.y,phases.zw,phase_dx.zw,phase_dy.zw,
                            cut,side_wind,world_dx,world_dy,geometric_normal,bend);
                        ripples = mix(ripples,crossing,trade);
                    }
                }
                slope -= ripples.xyz*transport;
                // A mobile blanket hides the beach pebbles in the scan.
                // Retain the wind-scoured outcrops between adjacent drifts.
                let blanket = in.color.rgb*vec3f(0.38,0.325,0.265)*(1.0+0.31*scatter);
                tint = mix(tint,blanket,dust*(0.43+0.32*transport));
                tint *= 1.0+ripples.w*transport;
                normal_strength = 0.65-0.50*dust-0.49*ice;
                relief_scale *= 1.0+0.52*rock_face-0.70*dust-0.55*ice;
                roughness = 0.84+0.10*dust-0.14*rock_face-0.11*ice
                    -0.049*ledge*rock_face+0.061*buried*ice-0.12*ripples.w*transport;
                // Match the two different residual caps and the rock
                // and sand endmembers of rocky() during orbital handover.
                if approach>0.0 {
                    let north = planet_axis(up).y>0.0;
                    let cap = smoothstep(select(0.994,0.983,north),select(0.999,0.996,north),latitude);
                    let width = max(length(world_dx),length(world_dy))/survey.surface.y;
                    let resolved = 1.0-smoothstep(0.001,0.0046,width);
                    let cliff = max(smoothstep(0.009,0.095,grade),smoothstep(5200.0,15600.0,h));
                    let local_rock = mix(vec3f(1.0,0.52,0.24),vec3f(1.0,0.39,0.28),cliff);
                    let globe = regional*vec3f(1.15,0.88,0.79);
                    let pigment = local_rock*max(0.094*survey.surface.w,globe.r);
                    let cover_map = mix(globe,pigment,0.48*resolved);
                    let ice_colour = mix(cover_map,vec3f(0.67,0.774,0.864)*survey.surface.w,0.81*cap);
                    let polar = atlas_shoulder(ice_colour,0.63*survey.surface.w);
                    tint = mix(tint,polar*vec3f(0.39,0.40,0.415)*(1.0+0.36*scatter),approach*0.985);
                }
            }
            // Fine ejecta coats lunar and Mercurian plains. Loose sand
            // on Mars fills crevices and obscures the individual stones.
            grain_load *= (0.73+0.27*exposed)*(1.0-select(0.19,0.67,body==4u)*dust);
            // The visible slope already modulates direct irradiance.
            // Fade the phase correction out of the night-time bounce.
            if body!=1u && lights.n_directional_lights>0u {
                let solar=lights.directional_lights[0].direction_to_light;
                let mu=max(0.,dot(geometric_normal,solar));
                let eye=max(0.,dot(geometric_normal,pbr.V));
                let phase=dusty_phase(body,dot(pbr.V,solar));
                let powder=mix(0.52+0.48*dust,1.,approach);
                let ls=2./(mu+eye+0.022);
                let local=clamp(phase.x*mix(1.,min(2.85,ls),phase.y),0.35,3.4);
                // Converge to the orbital lobe as the local lighting
                // retires. Limit amplification at double grazing angles
                // so the indirect component cannot flare at the limb.
                let orbital=min(15.,phase.x*mix(1.,ls,phase.y));
                let gain=mix(local,orbital,approach);
                tint*=mix(1.,gain,powder*smoothstep(0.,mix(0.072,0.012,approach),mu));
            }
            pbr.material.base_color = vec4f(tint,1.0);
            pbr.N = mix(geometric_normal,pbr.N,normal_strength)+slope;
            pbr.diffuse_occlusion *= 1.0-0.36*cut*(1.0-0.59*dust);
        } else {
            // The terrain chart is nearly horizontal. Extend its long
            // axis with the actual height change over a cliff pixel.
            let rise = fwidth(h);
            let metres = max(6.0*span,0.25*rise);
            let aerial = smoothstep(0.32,7.5,metres);
            let underfoot = 1.0-smoothstep(0.055,0.45,metres);
            // Drainage is independent of the rock's vertical projection.
            // Rotate the fine catchment in the same periodic chart. Its
            // x/y slope is rotated back before perturbing the normal.
            let basin_uv = chart_xy/192.0+0.050*region.ba+0.008*fault.ba;
            let cut_uv = vec2f(-chart_xy.y,chart_xy.x)/48.0+0.032*fault.ba+0.008*outcrop.ba;
            let basin = drainage(basin_uv);
            let dell = drainage(cut_uv);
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
            let flood = -in.color.a;
            let bank_width = clamp(0.5*fwidth(flood),0.16,0.38);
            let river = smoothstep(1.26-bank_width,1.26+bank_width,flood);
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
            // Recesses stay dark after nearby ridges have dried. The
            // salt line shares the 1.46 m datum of the granite stacks.
            let pocket = smoothstep(-0.27,0.24,runoff-0.54*spurs-0.49*scree.a-0.26*silt.b);
            let tide = h + 0.41*(0.5-pocket) + 0.19*scree.b + 0.074*silt.a;
            let bare = (1.0-ice)*(1.0-river);
            let damp = (1.0-smoothstep(-0.09,1.47,tide))*bare;
            let seep = smoothstep(0.57,1.18,flood+0.12*(pocket-0.5))*bare;
            let shore_distance = distance(in.world_position.xyz,view.world_position);
            var wash = vec2f(0.0);
            var tide_rim = 0.0;
            var froth = 0.0;
            var contact = 0.0;
            if (survey.shore.w+survey.incoming.w) > 0.0 && h < 0.75 && shore_distance < 108.0 {
                // Same tide as the zero-depth bore_phase in ocean.wesl. Sand
                // remains saturated briefly after the moving rim retreats.
                let coast = swash_mask(chart_xy)*bare*(1.0-smoothstep(0.04,0.56,flood));
                let reach = coast*(1.0-smoothstep(66.0,108.0,shore_distance))
                    *(1.0-smoothstep(0.08,0.34,metres));
                let water_uv = chart_xy/384.0;
                let hour = survey.shore.z;
                let shore_phase = shore_cycle(water_uv);
                let bore_phase = bore_time(shore_phase,hour);
                let set_gain = wave_set(water_uv,hour);
                let runup = set_gain*(0.29+0.074*pocket+0.046*spurs)*(1.0-0.54*cut_face);
                let bore = smoothstep(-0.06,0.18,bore_phase)*(1.0-smoothstep(0.20,0.54,bore_phase));
                let drain = smoothstep(-0.03,0.21,bore_phase)*(1.0-smoothstep(0.28,0.80,bore_phase));
                let high = h+0.045*scree.a+0.018*silt.b+0.043*(0.5-pocket);
                let band = 0.03+min(0.11,0.5*rise);
                let tide_height = vec2f(bore,drain)*runup-high;
                let film = smoothstep(vec2f(-band),vec2f(band),tide_height)*vec2f(bore,drain);
                wash = film*reach;
                // Between breaking waves the wetted toe remains a little
                // reflective. Scatter isolated patches of residual bubbles
                // along the advancing rim, breaking them up on withdrawal.
                contact = reach*(1.0-smoothstep(0.008,0.083,abs(h)));
                tide_rim = reach*(1.0-smoothstep(0.051,0.224,abs(high)));
                let edge = 1.0-smoothstep(0.0,band+0.053,abs(tide_height.x));
                let flake = smoothstep(-0.085,0.24,silt.a+0.57*scree.b-0.34*spurs);
                let lace = smoothstep(-0.17,0.22,0.17+spurs-0.61*runoff);
                let breakers = smoothstep(-0.16,-0.015,bore_phase)*(1.0-smoothstep(0.018,0.23,bore_phase));
                let wake = smoothstep(-0.10,0.07,bore_phase)*(1.0-smoothstep(0.09,0.69,bore_phase));
                let thin = 0.28*contact*(0.36+set_gain*(0.85*breakers+0.47*wake));
                // The film crosses the mesh boundary. Match both its
                // motion and its broken edge to ocean.wesl at depth zero.
                let rim = foam_rim(water_uv,hour,metres);
                let bubbles = 0.93*thin*rim;
                let line = edge*reach*flake*lace*bore*(1.0-smoothstep(0.22,0.44,bore_phase));
                let fringe = 1.0-smoothstep(0.032,0.143,abs(high));
                let residual = reach*flake*lace*fringe*(0.15+0.24*bore);
                froth = max(bubbles,(1.0-contact)*max(residual,0.29*line));
            }
            let wet = max(damp,seep);
            let resolved = 1.0-smoothstep(0.16,1.13,rise);
            let salt = (1.0-smoothstep(0.06,0.55,abs(tide-1.46)))*resolved*bare;
            // Sorting by height leaves fine pale laminae along a bar.
            // A river's water table can be well above sea level, so its
            // deposits follow the signed flood field as well as height.
            let sediment_phase = 2.85*tide+7.0*max(0.0,flood)+0.42*scree.b+0.17*silt.b;
            let layers = profile(sediment_phase);
            // Banks wind across level ground too. Follow the actual
            // pigment bands, including the flood field and the tide.
            let deposit_screen = vec2f(dpdx(sediment_phase),dpdy(sediment_phase));
            let sorted = max(0.78*salt+0.32*damp,seep)*resolved;
            var deposit_slope = vec3f(0.0);
            if abs(layers.y)*sorted > 0.0001 {
                let deposit = surface_gradient(world_dx,world_dy,geometric_normal)*deposit_screen;
                deposit_slope = deposit*(layers.y*sorted*0.22*inverseSqrt(1.4+dot(deposit,deposit)));
            }
            let desert = smoothstep(0.65,0.92,aridity)*(1.0-ice);
            let parcel = smoothstep(-0.32,0.32,fault.b+0.5*outcrop.a+0.4*region.b);
            // The wall already exposes rock through the gravel weight.
            // Stripping snow a second time would reveal a green fringe
            // between solid ice and cliffs high above the tree line.
            let drift = 1.42*scree.a-2.34*silt.b-1.65*silt.a+0.69*runoff;
            let snow_resolved = 1.0-smoothstep(0.025,0.64,metres);
            let snow = snow_edge(ice,drift,snow_resolved);
            let talus = clamp(wall+mix(0.35,0.63,ice)*fan,0.0,1.0);
            let gravel = snow_edge(talus,-drift,snow_resolved*ice);
            let strand = beach*(1.0-gravel)*(1.0-ice);
            let meadow_weight = (1.0-gravel)*(1.0-snow)*(1.0-desert)*(1.0-strand);
            let bar = smoothstep(0.48,0.97,alluvium+0.23*scree.b-0.15*silt.a);
            let deposited = alluvium*bar;
            let fines = seep*(0.29+0.53*pocket);
            // Fine particles settle in sheltered hollows. The wettest
            // deposits fill spaces between the individual coarse grains.
            let settled = fines*deposited*meadow_weight;
            // Opaque water and exposed bars replace the turf. Retire
            // colour and relief together, including the aerial scans.
            let skin = surface_weights(gravel,strand,snow,desert,deposited);
            let visible_soil = skin.x*(1.0-river);

            // A scan covering less than a few pixels approaches its linear
            // mean. Fade there, then skip both colour and normal lookups.
            // Rotate the pasture and litter scans independently of the
            // six-metre sand tile. Both transforms have integer windings
            // over 384 chart units. The same displacements bend their seams.
            let soil_axis = vec2f(-0.9375,1.75);
            let leaf_axis = vec2f(0.84375,-0.53125);
            let turf_chart = mat2x2f(soil_axis,vec2f(-soil_axis.y,soil_axis.x));
            let litter_chart = mat2x2f(leaf_axis,vec2f(-leaf_axis.y,leaf_axis.x));
            let soil_uv = in.uv*turf_chart+warp+0.021*curl;
            let leaf_uv = in.uv*litter_chart+warp.yx+0.019*curl.yx;
            // Both axes turn through whole tiles over the 384-unit
            // chart period. Keep roots independent of the pasture scan.
            let root_axis = vec2f(1.25,2.1875);
            let soil_chart = mat2x2f(root_axis,quarter_turn(root_axis));
            let loam_uv = chart_xy*soil_chart+0.34*warp+0.023*curl.yx;
            let loam_dx = dpdx(loam_uv);
            let loam_dy = dpdy(loam_uv);
            let bed_uv = in.uv*0.75+warp*0.64;
            // On headwalls the horizontal projection stretches across
            // many metres of vertical rock. Blend the two steep charts
            // by facing direction, then retire the roof projection.
            let upright = smoothstep(0.50,0.86,grade);
            let sides = side_weights(geometric_normal.xz,upright);
            let wall_uv = vec3f(chart_xy*0.75,-h*0.125);
            let wall_x = wall_uv.yz + 0.64*warp.yx;
            let wall_z = wall_uv.xz + 0.64*warp + vec2f(0.31,0.48);
            let dx_x = dpdx(wall_x);
            let dy_x = dpdy(wall_x);
            let dx_z = dpdx(wall_z);
            let dy_z = dpdy(wall_z);
            // At walking height the pasture scan carries this detail.
            // On climb-out shift to broader contours. Keep the map
            // differentiable through the hand-off, as for the near scans.
            let fold = sin(vec2f(dot(arc_phase,vec2f(2.0,3.0)),dot(arc_phase,vec2f(-3.0,1.0))));
            let field_uv = in.uv/32.0 + 0.105*fold + 0.014*broad_arc;
            let cross_uv = vec2f(region_uv.y*7.0-region_uv.x*4.0,
                                -region_uv.x*7.0-region_uv.y*4.0) + 0.086*fold.yx - 0.011*broad_arc;
            let d_soil_x = dpdx(soil_uv);
            let d_soil_y = dpdy(soil_uv);
            let d_leaf_x = dpdx(leaf_uv);
            let d_leaf_y = dpdy(leaf_uv);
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
            let coarse_n = coarse*(1.0-smoothstep(2.8,13.0,metres))*visible_soil;
            // Match the linear albedo of each final sRGB mip, including
            // the scan-specific gains. Centre slopes on the filtered mean
            // before reducing detail, even for the tilted snow scan.
            // Break the 3 m and 6 m repeats with contours from the
            // same filtered, planet-anchored relief as the stream banks.
            let seam_field = 0.68*scree.b+0.94*outcrop.b+0.38*dell.b+0.21*fault.a;
            let feather = 0.025+min(0.11,0.59*fwidth(seam_field));
            let turn = smoothstep(-feather,feather,seam_field);
            var pasture = vec3f(0.924,0.943,0.908);
            var turf_n = vec2f(0.0);
            if visible_soil*(1.0-shade)*fine > 0.001 {
                let field = rotated_scan(soil_uv,d_soil_x,d_soil_y,0,turn);
                pasture = mix(pasture,field.albedo*vec3f(5.81,7.72,17.7),fine);
                turf_n = field.slope*fine;
            }
            var mulch = vec3f(0.841,0.712,0.700);
            var leaf_n = vec2f(0.0);
            if visible_soil*shade*close > 0.001 {
                let leaves = rotated_scan(leaf_uv,d_leaf_x,d_leaf_y,1,1.0-turn);
                mulch = mix(mulch,leaves.albedo*vec3f(5.5,6.5,10.8),close);
                leaf_n = leaves.slope*close;
            }
            var stone = vec3f(0.964,0.951,0.869);
            var rock_n = vec2f(0.0);
            var polish = 0.0;
            if skin.z*close*(1.0-river) > 0.001 {
                var pigment = vec3f(0.0);
                var screen_slope = vec2f(0.0);
                if upright < 0.999 {
                    let cap = bedrock(bed_uv,d_bed_x,d_bed_y);
                    pigment += (1.0-upright)*cap.albedo;
                    polish += (1.0-upright)*cap.polish;
                    screen_slope += (1.0-upright)*vec2f(dot(d_bed_x,cap.slope),dot(d_bed_y,cap.slope));
                }
                if sides.x > 0.001 {
                    let face = bedrock(wall_x,dx_x,dy_x);
                    pigment += sides.x*face.albedo;
                    polish += sides.x*face.polish;
                    screen_slope += sides.x*vec2f(dot(dx_x,face.slope),dot(dy_x,face.slope));
                }
                if sides.y > 0.001 {
                    let face = bedrock(wall_z,dx_z,dy_z);
                    pigment += sides.y*face.albedo;
                    polish += sides.y*face.polish;
                    screen_slope += sides.y*vec2f(dot(dx_z,face.slope),dot(dy_z,face.slope));
                }
                // All three scans span 8 m. Pull their blended
                // slope back through the actual UVs in one operation.
                // Bound extreme gradients near a folded texture seam.
                let slope = surface_gradient(world_dx,world_dy,geometric_normal)*(8.0*screen_slope);
                let limit = inverseSqrt(max(1.0,3.24*dot(slope,slope)));
                rock_n = close*limit*vec2f(dot(tbn[0],slope),dot(tbn[1],slope));
                stone = mix(stone,pigment*vec3f(4.11,6.47,10.3),close);
            }
            // Rotate away from the sand chart. Both basis vectors
            // wind an integer number of turns over the 384-unit wrap.
            let snow_axis = vec2f(0.84375,0.53125);
            let snow_uv = in.uv*mat2x2f(snow_axis,vec2f(-snow_axis.y,snow_axis.x))
                + 0.93*warp + 0.023*curl.yx;
            let dx_snow = dpdx(snow_uv);
            let dy_snow = dpdy(snow_uv);
            let join = 0.08+min(0.27,0.53*fwidth(drift));
            let snow_turn = smoothstep(-join,join,drift);
            // Blue ice retains a little fine frost near the boots.
            // Retire it with the hairline cracks, well before the
            // larger banks and wind-blown powder become unresolved.
            let fine_ice = 1.0-smoothstep(0.034,0.19,metres);
            let snow_detail = close*mix(1.0,fine_ice,smoothstep(0.55,0.90,tongue));
            var frost = vec3f(1.0);
            var ice_n = vec2f(0.0);
            if skin.y*snow_detail*(1.0-river) > 0.001 {
                let scan = rotated_scan(snow_uv,dx_snow,dy_snow,3,snow_turn);
                let screen = vec2f(dot(dx_snow,scan.slope),dot(dy_snow,scan.slope));
                let slope = surface_gradient(world_dx,world_dy,geometric_normal)*(6.6*screen);
                let limit = inverseSqrt(max(1.0,6.25*dot(slope,slope)));
                frost = mix(frost,scan.albedo,snow_detail);
                ice_n = snow_detail*limit*vec2f(dot(tbn[0],slope),dot(tbn[1],slope));
            }
            var heath = vec3f(0.1714,0.1248,0.0284);
            var hill_n = vec2f(0.0);
            var moor = heath;
            var heath_n = vec2f(0.0);
            if parcel < 0.999 && coarse > 0.001 {
                if visible_soil > 0.001 {
                    let tract = textureSampleGrad(scans,grain_sampler,field_uv,4,d_field_x,d_field_y);
                    heath = mix(heath,tract.rgb,coarse);
                }
                if coarse_n > 0.001 {
                    hill_n = scan_slope(textureSampleGrad(relief,grain_sampler,field_uv,6,d_field_x,d_field_y).rg,vec2f(0.502,0.506));
                }
            }
            if parcel > 0.001 && coarse > 0.001 {
                if visible_soil > 0.001 {
                    let tract = textureSampleGrad(scans,grain_sampler,cross_uv,4,d_cross_x,d_cross_y);
                    moor = mix(moor,tract.rgb,coarse);
                }
                if coarse_n > 0.001 {
                    heath_n = scan_slope(textureSampleGrad(relief,grain_sampler,cross_uv,6,d_cross_x,d_cross_y).rg,vec2f(0.502,0.506));
                }
            }
            let fields = mix(heath,moor,parcel)*vec3f(5.47,7.68,28.0);
            let cover = litter_cover(shade,pasture.g,mulch.g,metres);
            let grass = mix(pasture,mulch,cover.x)*mix(vec3f(1.0),fields,0.25+0.71*aerial);
            let habitat = (1.0-wall)*(1.0-ice)*(1.0-desert)*(1.0-deposited);
            let canopy = shade*habitat;
            // Hand off the outer stand to filtered crowns before the last
            // geometry retires. Texture phase stays fixed to the same
            // chart across patch swaps. Cancel the wall projection so
            // neither tree tops nor crevasses stretch uphill.
            let range = shore_distance;
            // In the outer cascades one shadow texel spans a large
            // fraction of a metre. Bias only the opaque soil receiver,
            // preserving a tight contact under boots and landing gear.
            // Bevy uses world_normal for shadow offsets and N for BRDF.
            pbr.world_normal *= 1.0+1.62*smoothstep(14.0,102.0,range);
            // The shorter cohort fades between 62 and 355 m above
            // local ground. Bring the stand texture in at the same
            // time on descent, leaving a horizontal view through a
            // clearing free of the overhead proxy.
            let height_above = dot(view.world_position-in.world_position.xyz,up);
            let overhead = smoothstep(62.0,355.0,height_above);
            let stand_range = smoothstep(mix(217.0,86.0,shade),mix(1280.0,635.0,shade),range);
            let forest_lod = mix(stand_range,1.0,overhead*(0.38+0.41*shade));
            let canopy_area = canopy*forest_lod;
            let wide = in.uv/64.0 - h*(vec2f(0.09,0.12)/384.0);
            let crown_uv = wide + 0.016*fold + 0.0032*broad_arc;
            // Even a single byte step in a regional warp would shift
            // a close-up crevasse by several centimetres. Both smooth
            // displacements follow the chart through its periodic wrap.
            let ice_uv = vec2f(wide.x+wide.y,wide.y-wide.x)+0.009*broad_arc+0.0016*curl.yx;
            // As individual crowns fall below a pixel, resolve stands of
            // several trees. Keep both octaves fixed in the chart, two
            // and six repeats per wrap, and blend only over their overlap.
            let stand_uv = vec2f(-wide.y,wide.x)/3.0 + 0.011*fold.yx + 0.0017*broad_arc;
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
            // Combine both lobes in screen space. Their periods are
            // 384 and 1152 metres, with independent bends and rotation.
            var crown_screen = vec2f(0.0);
            var crown_cover = 0.0;
            if canopy_area*(1.0-stand) > 0.003 {
                let top = textureSampleGrad(relief,grain_sampler,crown_uv,7,dx_c,dy_c);
                let crown = (top.rgb-neutral)*(1.0-stand);
                crown_cover = crown.b;
                crown_screen = 384.0*vec2f(dot(dx_c,crown.rg),dot(dy_c,crown.rg));
            }
            if canopy_area*broad > 0.003 {
                let cluster = textureSampleGrad(relief,grain_sampler,stand_uv,7,dx_s,dy_s);
                let axis = cluster.rgb-neutral;
                crown_cover += axis.b*broad;
                crown_screen += 1152.0*broad*vec2f(dot(dx_s,axis.rg),dot(dy_s,axis.rg));
            }
            // Retire grass below high branches first. Gaps reveal
            // the soil longer as the observer climbs through the
            // crown layer. Hold the mean canopy density for coarse
            // aerial views, even on the transition to satellite colour.
            let wooded = relief_cover(canopy_area,3.7*crown_cover*texture_fade);
            // A second, oblique family of fractures along the lips
            // of the larger crevasses resolves down to two centimetres.
            let joint_uv = in.uv*mat2x2f(vec2f(0.1875,0.15625),vec2f(-0.1875,0.21875))
                + 0.32*warp.yx + 0.013*curl;
            let dx_joint = dpdx(joint_uv);
            let dy_joint = dpdy(joint_uv);
            var fissure = 0.0;
            var hairline = 0.0;
            if tongue*skin.y*texture_fade > 0.002 {
                fissure = filtered_relief(ice_uv,7,dx_i,dy_i,footprint(dx_i,dy_i)).a*texture_fade;
                if fine_ice > 0.001 {
                    let span_joint = footprint(dx_joint,dy_joint);
                    hairline = filtered_relief(joint_uv,7,dx_joint,dy_joint,span_joint).a*fine_ice;
                }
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
            // Keep large-scale sky occlusion tied to the actual canopy.
            // Local pigment, slope and moisture follow the same cutout.
            let floor_weight = habitat*meadow_weight*(1.0-forest_lod);
            let soil_mask = shade*floor_weight;
            let litter_mask = cover.x*floor_weight;
            // Crown edges drip onto the exposed litter. Retain the
            // drainage signal in depressions, even between open stands.
            let fringe = 4.0*shade*(1.0-shade);
            let moisture = smoothstep(0.08,0.92,0.62*pocket+0.38*shade
                +0.17*fringe+0.29*runoff-0.42*aridity);
            let understory_moss = moisture*smoothstep(-0.36,0.42,
                0.66*scree.b+0.31*silt.b+0.43*fault.a+0.39*(pocket-0.5));
            let humic = mix(vec3f(0.123,0.071,0.031),vec3f(0.063,0.038,0.022),moisture);
            let loam = mix(humic,vec3f(0.050,0.075,0.027),understory_moss);
            let litter = (vec3f(0.18)+mulch*0.95)*loam*(0.82+0.36*tufts);
            // Water in the low parts of resolved leaves broadens into
            // a single matte response as those hollows become subpixel.
            let gloss = litter_mask*moisture*underfoot*(1.0-understory_moss)
                * smoothstep(-0.31,0.37,0.712-mulch.g+0.28*silt.b);
            // Broken turf exposes humus in the troughs and ochre fines
            // on the dry rims. The broad gaps remain as the blades retire.
            // Centre the fine breakup on the final linear mip of each
            // scan so a retreating camera reveals no ring of bare earth.
            let pore = mix(0.943-pasture.g,0.712-mulch.g,cover.x);
            let gaps = 0.44*aridity+0.37*(1.0-tufts)+0.37*cut+0.29*silt.b-0.22*shade;
            let clods = smoothstep(0.25,0.79,gaps+0.21*underfoot*clamp(pore,-0.69,0.69));
            let exposed_soil = clods*visible_soil*(1.0-wooded)*(1.0-aerial);
            // Root filaments and rounded soil aggregates show through
            // gaps in the turf. Damp clay fills small pores first. Work
            // on the existing substrate, leaving bare bars and ice alone.
            let clod_cover = (0.29+0.71*clods)*visible_soil*(1.0-wooded)*(1.0-aerial);
            var aggregate = vec4f(0.0);
            if clod_cover > 0.001 {
                aggregate = soil_detail(loam_uv,9,loam_dx,loam_dy)*clod_cover;
            }
            let pores = min(0.0,aggregate.a);
            let trapped = moisture*(-pores);
            let fibre = vec3f(1.16,0.94,0.63)*aggregate.b;
            let crust_tint = vec3f(1.0+0.50*aggregate.a-0.51*trapped)+fibre;
            let clay = mix(vec3f(0.152,0.091,0.047),vec3f(0.047,0.030,0.014),moisture);
            let humus = clay*clamp(1.0-0.56*pore+0.27*scree.a,0.44,1.72);
            let grassland = mix(mix(sward,litter,litter_mask)*cover.y,humus,0.71*exposed_soil)
                *max(crust_tint,vec3f(0.19));
            // Sunlight scattered by the atmosphere and reflected off the
            // lower leaves. Scale with irradiance before tone mapping,
            // using the same eclipse/exposure as the direct-light pass.
            if lights.n_directional_lights > 0u {
                let daylight = smoothstep(-0.035,0.39,lights.directional_lights[0].direction_to_light.y);
                let open_sky = 0.26+0.74*max(0.0,dot(up,geometric_normal));
                let diffuse = (0.38*visible_soil+soil_mask*(1.62-0.50*shade))*(1.0-aerial);
                sky_fill = lights.ambient_color.rgb * (view.exposure*daylight*open_sky*diffuse)
                    * vec3f(1.12,1.03,0.74);
            }
            let leaf = mix(vec3f(0.026,0.073,0.025),vec3f(0.100,0.106,0.042),aridity);
            let canopy_tone = mix(vec3f(0.61,0.79,0.76),vec3f(1.19,1.12,0.89),heath_edge);
            // Shadowed gaps sit below the averaged crown height. Fade
            // the high-contrast edge with the derivative footprint so
            // subpixel tree tops cannot leave a sparkling horizon.
            let gaps_in_stand = smoothstep(0.01,0.26,-crown_cover)*texture_fade;
            let crown_light = clamp(1.0+(1.64+0.34*texture_fade)*crown_cover
                +0.34*fault.a-0.13*gaps_in_stand,0.24,1.86);
            let grove = mix(leaf,grassland,0.15)*crown_light*canopy_tone;
            // Match both limits of the scatter lattice, including the
            // shorter growing season on the southern maritime fringe.
            let latitude = planet_axis(up).y;
            let frozen = max(smoothstep(0.90631,0.94552,latitude),
                             smoothstep(0.80902,0.88295,-latitude));
            let hollow = smoothstep(0.12,0.87,0.62*pocket+0.38*ribbon+0.16*runoff);
            let roots = bank_cover(h,in.color.a,grade,frozen,hollow)*bare;
            let reed_cover = roots.x*(1.0-gravel)*(1.0-0.84*wooded);
            let reed = mix(vec3f(0.023,0.054,0.028),vec3f(0.085,0.133,0.041),ribbon);
            // Oat straw and last year's reed litter collect on the
            // upstream shoulders. Reuse the macro and blade footprints.
            let wrack = smoothstep(0.25,0.78,0.38*heath_edge+0.58*tufts-0.24*runoff);
            let mat = mix(reed,vec3f(0.156,0.114,0.046),wrack*0.67);
            let marsh = mat*clamp(1.0-0.62*pore*underfoot+0.22*silt.b,0.47,1.58);
            let film = roots.y*meadow_weight*pocket*underfoot;
            let sediment = mix(vec3f(0.093,0.066,0.041),vec3f(0.23,0.17,0.094),tufts);
            // A narrow wet floodplain can project to less than a mesh
            // cell. Keep dark bank colour at distance without expanding
            // the reflective or non-walkable part of a channel.
            let lowland = 1.0-smoothstep(38.0,79.0,h);
            let flood_shade = aerial*lowland*smoothstep(0.19,0.89,alluvium);
            let bank = mix(sediment,vec3f(0.026,0.052,0.041),flood_shade);
            // A receding channel exposes dark, fine mud in hollows and
            // leaves pale sandy patches on slightly higher ground.
            let mud = mix(vec3f(0.046,0.035,0.023),vec3f(0.111,0.088,0.057),tufts);
            // Reuse the six-metre sand scan already fetched by PBR.
            // Its linear green mean is 0.174. Divide out vertex tint
            // before applying the grain to the contrasting mud tones.
            let grit = pbr.material.base_color.g/max(in.color.g,0.015);
            let bank_grain = clamp((grit-0.174)*4.6,-0.66,1.04)*underfoot;
            let glaze_weight = max(fines,0.83*film);
            let bank_skin = mix(bank,mud,glaze_weight)*(1.0+bank_grain*(0.73-0.56*glaze_weight));
            let meadow = mix(mix(grassland,grove,wooded),mix(reed,bank_skin,bar),alluvium);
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
            // Loose talus and gravel bars concentrate chips. Roots and
            // windblown sand bury them. Keep the standing water smooth.
            let residue = clamp(0.43+0.42*fan+0.44*gravel+0.57*alluvium
                +0.34*desert+0.21*strand+0.38*runoff-0.13*soil_mask+0.38*exposed_soil,0.05,1.0);
            grain_load *= residue*(1.0-skin.y)*(1.0-river)*(1.0-0.76*sweep)
                *(1.0-0.67*upright)*(1.0-0.87*settled);
            let dune_grain = sand/max(in.color.rgb,vec3f(0.015))*2.9;
            let drifts = mix(pavement,sand_tint,mobile)*mix(vec3f(1.0),dune_grain,0.53-0.46*aerial);
            let dunes = drifts*(1.0+(0.32*spurs-0.28*runoff)*(1.0-0.72*sweep))
                *(1.0+sweep*(0.086*streak.x+0.14*ribs.x));
            // Compute derivatives before the material branch.
            let wind = dot(chart_xy,vec2f(1.5,-3.75))+dot(curl,vec2f(0.38,0.78));
            // A single continuous phase shapes both the ridge and its
            // normal. Quantized scree and silt modulate height only.
            let crest = profile(wind);
            let wind_screen = vec2f(dpdx(wind),dpdy(wind));
            let open_ice = skin.y*tongue;
            var snow_slope = vec3f(0.0);
            var glacier = vec3f(0.0);
            var snow_roughness = 0.0;
            if skin.y > 0.0 {
                // Wind pares the exposed shoulders down to firn. Sheltered
                // snow forms low asymmetric ridges and bridges small cracks.
                let firn = smoothstep(0.03,0.43,grade+0.29*veins-0.44*pits+0.14*spurs);
                let lee = smoothstep(-0.19,0.30,0.51*runoff-spurs+0.36*scree.b+0.23*dell.b);
                let crust_depth = clamp(0.91+0.29*scree.b+0.17*silt.b,0.64,1.0);
                let drift_depth = (1.0-firn)*(0.23+0.77*lee)*crust_depth;
                let rime = drift_depth*crest.x;
                let melt = (1.0-ice)*smoothstep(-0.09,0.36,runoff+0.49*scree.b-pits);
                let powder = frost*mix(vec3f(0.76,0.81,0.86),vec3f(0.43,0.53,0.64),firn)
                    *(1.0+0.13*rime-0.33*melt);
                let shear = smoothstep(-0.27,0.24,region.a+0.62*fault.b-0.39*outcrop.b);
                let tension = (0.48+0.92*shear)*(1.0-0.46*lee)*(1.0+0.56*scree.b+0.33*silt.a);
                let stress = fissure*tension;
                let fracture = smoothstep(0.035,0.66,stress);
                let splinter = smoothstep(0.085,0.72,hairline)*smoothstep(0.0,0.24,stress+0.074*shear);
                let cleft_ice = fracture+0.58*splinter*(1.0-fracture);
                let blue = mix(vec3f(0.30,0.51,0.63),vec3f(0.017,0.085,0.16),cleft_ice);
                let mantle_ice = clamp(0.29+0.84*veins+0.39*lee-1.27*stress-0.51*splinter,0.0,1.0);
                let glaze = mix(blue,0.68*powder+vec3f(0.23,0.27,0.28),mantle_ice);
                let moraine = smoothstep(0.18,0.50,tongue)*(1.0-smoothstep(0.50,0.86,tongue))
                    *smoothstep(0.04,0.36,veins+0.3*fault.a)*smoothstep(0.02,0.32,grade);
                let dust = relief_cover(moraine,underfoot*(2.2*silt.a-1.73*silt.b));
                // Leave room for the remaining mineral tint on solid snow.
                // Roll the brightest grains off together so blue highlights
                // retain their colour while diffuse reflectance stays below one.
                glacier = mix(mix(powder,glaze,tongue),vec3f(0.15,0.13,0.115),0.67*dust);
                let peak = max(glacier.r,max(glacier.g,glacier.b))*(1.0+0.29*scatter);
                if peak > 0.90 {
                    let excess = peak-0.90;
                    glacier *= 1.0-excess*excess/(peak*(0.095+excess));
                }
                // The drift profile rises above the surface. Crevasses
                // cut into it, with both banks facing the axis of the cut.
                if skin.y > 0.001 {
                    var screen = wind_screen*(0.54*drift_depth*crest.y*(1.0-tongue));
                    let lip = smoothstep(0.014,0.14,stress)*(1.0-smoothstep(0.54,0.91,stress));
                    let major = max(dot(dx_i,dx_i),dot(dy_i,dy_i));
                    let texels = sqrt(major)*f32(textureDimensions(relief,0).x);
                    let resolved_lip = tongue*lip*(1.0-smoothstep(0.45,1.9,texels));
                    if resolved_lip > 0.002 {
                        screen -= ice_bank(ice_uv,dx_i,dy_i)*(0.69*tension*resolved_lip);
                    }
                    let slope = surface_gradient(world_dx,world_dy,geometric_normal)*screen;
                    snow_slope = skin.y*slope*inverseSqrt(1.0+1.96*dot(slope,slope));
                    ice_n *= 1.0-tongue*(0.79-0.57*mantle_ice);
                }
                let crust_snow = 0.81-0.14*firn-0.24*melt+0.063*rime;
                let ice_gloss = 0.39+0.23*mantle_ice+0.17*cleft_ice+0.14*dust;
                snow_roughness = mix(crust_snow,ice_gloss,tongue);
                pbr.diffuse_occlusion *= 1.0-0.43*open_ice*cleft_ice;
            }
            let soil = mix(mix(meadow,dunes,desert),glacier,snow);
            // A continuous contour normal can catch the sun across the
            // entire shaded side of a peak. Break outcrops into jointed
            // sections and leave the rest to the rock scan.
            let seam = smoothstep(-0.14,0.27,fault.a+0.86*outcrop.b+0.41*scree.a);
            // A dipping bed can cross a hillside or run nearly parallel
            // to it. The same folded plane controls colour and relief.
            // Keep quantized fields in the mask, outside the derivative.
            let bedding = 0.047*h+dot(chart_xy,vec2f(13.0,-8.0)/384.0)
                +dot(broad_arc,vec2f(0.24,0.13))+0.032*curl.x;
            // Above the forest line, kilometre-high headwalls expose too
            // many courses to keep a continuous periodic bedding normal.
            // Follow the local drainage and fracture fields instead.
            let alpine_wall = smoothstep(1550.0,2800.0,h);
            let bed = profile(bedding)*seam*(1.0-alpine_wall);
            let lamina = profile(7.0*bedding+0.15*broad_arc.y);
            let section = seam*lamina*(0.58+0.84*bed.x)*(1.0-alpine_wall);
            let dip = vec2f(dpdx(bedding),dpdy(bedding));
            let strike = surface_gradient(world_dx,world_dy,geometric_normal)*dip;
            // Cap the response at silhouettes and at LOD transitions.
            let ledge = strike*inverseSqrt(0.047*0.047+dot(strike,strike));
            let lip = ledge*(0.41*bed.y+0.17*section.y);
            let oxide = mix(vec3f(0.114,0.105,0.102),vec3f(0.21,0.162,0.124),rust);
            let rock_hue = mix(oxide,vec3f(0.046,0.053,0.062)*(1.0+0.54*rust),0.86*ice);
            let mineral = rock_hue*clamp(1.0+1.29*spurs-0.61*runoff,0.42,1.8);
            // Moist talus beneath the forest edge supports moss. Keep
            // the relief and mineral variation underneath the pigment.
            let shelter = smoothstep(0.04,0.89,0.54*shade+0.45*fan+0.64*pocket-0.29*grade);
            let moss_area = (1.0-aridity)*bare*shelter*(0.22+0.36*pocket);
            // Fine cushions occupy shadowed fissures and break up over
            // exposed ridges. Use the actual triplanar pigment and the
            // sheltered side of pebbles, without any further sampling.
            let cleft = (0.951-stone.g)*1.78 + 0.82*silt.b - 0.59*scree.a;
            let moss = relief_cover(moss_area,cleft*underfoot);
            let lichen = mix(vec3f(0.085,0.10,0.047),vec3f(0.028,0.063,0.025),pocket);
            // Small iron-rich seams lose their tint beneath wet moss.
            let stained = mineral*(vec3f(1.0)+vec3f(0.29,0.14,0.06)*section.x);
            let cliff = stone*(0.91+0.27*bed.x+0.28*broken)*mix(stained,lichen,moss);
            let pigment = vec3f(1.0+scatter*(0.75-0.46*skin.y-0.47*sweep))+vec3f(0.18,0.02,-0.12)*veins*(1.0-skin.y);
            let substrate = mix(mix(soil,cliff,gravel),sand,strand);
            let base = mix(substrate,marsh,0.76*reed_cover)*pigment;
            // Salt efflorescence is strongest on exposed shoulders.
            // Algae survive below it on recessed, frequently wet stone.
            let crust = salt*(1.0-pocket)*(0.32+0.68*gravel);
            let algae = damp*gravel*pocket*(1.0-smoothstep(0.12,0.61,abs(tide-0.33)));
            // Salt collects in porous fissures, while receding water
            // leaves dark, cooler sand underneath a smoother surface film.
            let brine = max(wash.x,0.79*wash.y);
            let cover_colour = base*(1.0+0.25*layers.x*sorted)
                *mix(vec3f(1.0),vec3f(0.54,0.62,0.71),brine)
                *mix(vec3f(1.0),vec3f(0.65,0.75,0.82),wet)
                *mix(vec3f(1.0),vec3f(0.48,1.07,0.53),algae)
                +vec3f(0.082,0.076,0.066)*crust;
            // At the contact line, submerged vertices carry a blue water
            // tint. Reconstruct the bare wet sand from its scan instead of
            // exposing blue-black facets between the sea and the dry beach.
            let apron = max(contact,tide_rim*(1.0-0.64*gravel));
            let bed_tint = vec3f(0.085,0.070,0.052)*(1.0+bank_grain*0.62);
            let mantle = mix(mix(cover_colour,bed_tint,apron),vec3f(0.65,0.79,0.79),froth);
            // Diffuse wrap in snow and backlit vegetation. Modulate the
            // material before PBR so cast shadows and eclipses still apply.
            // Moist ravines hold deeper evergreen cover. Windward rock
            // beds follow the survey elevation across adjacent triangles.
            let slope_cover = smoothstep(3.0,30.0,h)*(1.0-desert)*(1.0-snow)
                *(1.0-approach)*(1.0-apron)*(1.0-smoothstep(95.0,280.0,metres));
            let ravine = smoothstep(-0.32,0.33,runoff-0.73*spurs+0.26*veins);
            let scrub = (0.43+0.57*ravine)*(1.0-0.52*aridity)*meadow_weight;
            let rock_slope = smoothstep(0.18,0.57,grade+0.16*broken);
            let strata_lines = sin(h*0.31+3.7*spurs+2.2*veins)*(1.0-smoothstep(2.0,10.0,metres));
            let banding = mix(strata_lines,clamp(0.91*spurs-0.68*runoff+0.55*veins,-1.0,1.0),alpine_wall);
            let ledge_tint = mix(vec3f(0.59,0.63,0.68),vec3f(1.23,1.15,1.04),
                smoothstep(-0.42,0.43,spurs-0.72*runoff+0.23*banding));
            let growth = mix(vec3f(1.0),vec3f(0.19,0.54,0.25),scrub);
            var dry = mantle*mix(vec3f(1.0),mix(growth,ledge_tint,rock_slope),slope_cover);
            // Rock ribs punch through snow on steep alpine faces.
            // Use the survey normal for masks so near-field grain cannot
            // create unstable snow speckles as the camera turns.
            let bare_face = smoothstep(0.37,0.78,grade+0.22*spurs-0.11*runoff)
                *smoothstep(380.0,1560.0,h)*(1.0-approach)*(1.0-desert);
            let granite = mix(vec3f(0.051,0.061,0.078),vec3f(0.245,0.226,0.195),
                smoothstep(-0.33,0.42,spurs+0.34*banding-0.69*runoff+0.28*veins));
            dry = mix(dry,granite,bare_face*(0.38+0.47*snow));
            if lights.n_directional_lights > 0u {
                let key = lights.directional_lights[0].direction_to_light;
                let facing_sun = dot(geometric_normal,key);
                let grazing = 1.0-clamp(dot(geometric_normal,pbr.V),0.0,1.0);
                let backlit = smoothstep(0.26,0.96,-dot(pbr.V,key));
                let solar = smoothstep(-0.05,0.14,dot(up,key));
                let foliage = meadow_weight*(1.0-exposed_soil)*(1.0-alluvium);
                let rim = grazing*grazing*backlit*(0.42+0.58*wooded);
                let wrap = smoothstep(-0.25,0.35,facing_sun);
                let leaf_light = vec3f(0.55,0.73,0.23)*(rim*foliage*wrap);
                let blue_ice = vec3f(0.72,0.87,1.06);
                let snow_light = mix(blue_ice,vec3f(1.04,1.01,0.96),wrap)-1.0;
                let bounce = leaf_light+skin.y*snow_light;
                dry *= vec3f(1.0)+bounce*(solar*(1.0-approach)*(1.0-apron));
            }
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
            pbr.material.base_color = vec4f(albedo,1.0);
            let physical = surface_gradient(world_dx,world_dy,geometric_normal);
            var highland = vec2f(0.0);
            if coarse_n > 0.001 {
                let near = vec2f(dot(d_field_x,hill_n),dot(d_field_y,hill_n));
                let far_field = vec2f(dot(d_cross_x,heath_n),dot(d_cross_y,heath_n));
                let slope = physical*mix(192.0*near,285.77*far_field,parcel);
                highland = vec2f(dot(tbn[0],slope),dot(tbn[1],slope))
                    *inverseSqrt(max(1.0,4.0*dot(slope,slope)));
            }
            // Warp, chart axis and the direction of the actual rendered
            // slope all affect the normal of a blade or fallen leaf.
            var turf = vec2f(0.0);
            if visible_soil*close > 0.001 {
                let field = vec2f(dot(d_soil_x,turf_n),dot(d_soil_y,turf_n));
                let leaves = vec2f(dot(d_leaf_x,leaf_n),dot(d_leaf_y,leaf_n));
                let slope = organic_relief(surface_gradient(world_dx,world_dy,geometric_normal),
                                           field,leaves,cover.x);
                turf = vec2f(dot(tbn[0],slope),dot(tbn[1],slope));
            }
            // Dense moss fills microrelief on wet stone. Retain the
            // broader bedding and surface slope underneath the patch.
            let cushion = moss*underfoot;
            // Pull both derivatives back through the skewed chart.
            // The stored relief is measured in texels. A full tile spans
            // 6 / length(root_axis) metres including its coordinate warp.
            let clod_field = vec2f(dot(loam_dx,aggregate.rg),dot(loam_dy,aggregate.rg));
            let clod_n = physical*clod_field*(6.0*inverseSqrt(dot(root_axis,root_axis)));
            let clay_n = clod_n*inverseSqrt(max(1.0,5.0*dot(clod_n,clod_n)));
            let detail = turf*skin.x+ice_n*skin.y+rock_n*skin.z*(1.0-0.52*cushion);
            let relief_xy = detail*(1.43+underfoot*0.44)+highland*0.84*coarse_n;
            let normal = tbn*vec3f(relief_xy,1.0-skin.w);
            // On fresh bars the sand normal replaces the obsolete
            // grass blades. Saturated silt fills the finer depressions.
            let sand_normal = mix(pbr.N,geometric_normal,max(0.72*glaze_weight,0.81*wash.x));
            pbr.N = normalize(normal+sand_normal*skin.w)
                - lip*skin.z*(1.0-0.52*cushion) - deposit_slope;
            let ripple = -sweep*(survey.waves.zw/25.0)*(0.29*streak.y+0.51*ribs.y);
            pbr.N -= snow_slope;
            let crowns = physical*crown_screen;
            pbr.N += crowns*(1.52*wooded*inverseSqrt(max(1.0,3.24*dot(crowns,crowns))));
            let eroded = basin.rg + 0.79*vec2f(dell.g,-dell.r);
            let amplitude = (0.31+0.91*gravel+0.32*cut_face)*(1.0-0.76*sweep)*(1.0-0.61*open_ice);
            pbr.N += clay_n*(1.78-0.94*moisture);
            pbr.diffuse_occlusion *= 1.0+0.78*pores;
            roughness -= 0.46*trapped + 0.11*aggregate.a + polish*skin.z*(1.0-cushion);
            pbr.N += tbn*vec3f(ripple+amplitude*(1.0-0.45*settled)*eroded,0.0);
            pbr.diffuse_occlusion *= clamp(1.0+0.65*spurs-0.63*runoff,0.53,1.0);
            pbr.diffuse_occlusion *= (1.0-canopy*(0.13+0.16*forest_lod))*(1.0-0.27*underfoot*cut);
            // The thin reflecting sheet lies nearer level than the bed.
            // Otherwise the steep last half-cell above a shoal turns away
            // from the sky and shows up as a dark triangular boundary.
            let shelf = tide_rim*(1.0-smoothstep(0.51,0.82,grade));
            let level = max(0.94*contact,max(0.83*shelf,0.58*wash.x));
            pbr.N = mix(pbr.N,up,level);
            relief_scale *= 1.0-0.77*level;
            relief_scale *= 1.0-0.49*skin.y-0.64*sweep-0.38*wooded-0.56*settled;
            roughness += exposed_soil*(0.04-0.22*moisture) - 0.23*gloss;
            roughness += 0.065*canopy+0.046*straw-0.10*gravel;
            roughness = mix(roughness,snow_roughness,skin.y);
            roughness = mix(roughness,0.84+0.048*ribs.x,sweep);
            roughness = mix(roughness,0.51+0.19*tufts+0.093*bank_grain,alluvium*meadow_weight);
            // Unresolved wet sand retains a broad reflection. Thin specular
            // glints are restricted to footprints that resolve individual grains.
            roughness = mix(roughness,0.48-0.15*underfoot+0.088*gravel-0.05*pocket,wet);
            roughness = mix(roughness,0.73+0.14*wrack,reed_cover);
            roughness = mix(roughness,0.36+0.13*tufts,film);
            roughness = mix(roughness,0.87,cushion*skin.z*(1.0-wet));
            roughness = mix(roughness,0.295+0.065*gravel,max(0.63*wash.y,0.87*apron));
            roughness = mix(roughness,0.267+0.108*gravel,wash.x);
            roughness = mix(roughness,0.67,froth);
            roughness = mix(roughness,0.82,crust);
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
        if grain_load > 0.001 {
            // One filtered field controls the mineral colour, contact
            // darkening, slope and specular response of each fragment.
            let data = filtered_relief(grain_uv,1,grain_dx,grain_dy,grain_span);
            let grain = (data-vec4f(0.50))*grain_load;
            // The local chart can stretch or shear at a cliff. Pull
            // through the actual warp instead of assuming a flat tile.
            let length_m = select(9.0,6.0,earth)*inverseSqrt(dot(grain_axis,grain_axis));
            let slopes = vec2f(dot(grain_dx,grain.rg),dot(grain_dy,grain.rg));
            let relief_n = surface_gradient(world_dx,world_dy,geometric_normal)*(length_m*select(1.0,1.38,earth)*slopes);
            pbr.N += relief_n*inverseSqrt(max(1.0,3.24*dot(relief_n,relief_n)));
            let stain = 1.0+dot(grain.ba,select(vec2f(0.83,0.46),vec2f(1.13,0.59),earth));
            pbr.material.base_color *= vec4f(vec3f(stain),1.0);
            pbr.diffuse_occlusion *= 1.0+0.77*min(0.0,grain.a);
            roughness -= 0.16*grain.a+0.066*grain.b;
        }
        pbr.N = normalize(pbr.N+tbn*vec3f(ridge*relief_scale,0.0));
        if earth {
            // Broaden the GGX lobe where adjacent wet facets point in
            // different directions. Use the final normal so the estimate
            // includes ripples, pebbles and boundaries between materials.
            let nx = dpdx(pbr.N);
            let ny = dpdy(pbr.N);
            let variance = min(0.018,0.0625*(dot(nx,nx)+dot(ny,ny)));
            let alpha = roughness*roughness;
            roughness = sqrt(sqrt(alpha*alpha+variance));
        }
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
