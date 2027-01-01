// A wind-aligned radiating sheet. The hull's support normals are continuous
// even where the curved bow rolls onto the cooler, open wake.
import bevy_pbr::render::{
    mesh_view_bindings::view,
    forward_io::{VertexOutput, FragmentOutput},
};

struct PlasmaUniform {
    state: vec4f,
    tint: vec4f,
    ions: vec4f,
    axis: vec4f,
    cross: vec4f,
    field: vec4f,
}
@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> plasma: PlasmaUniform;

// Carry the phase and its two screen gradients together. Warping one
// filtered wave by another must not take derivatives of fwidth results.
fn phase_at(value: f32) -> vec3f {
    return vec3f(value, dpdx(value), dpdy(value));
}

fn band_weight(phase: vec3f) -> f32 {
    return 1.0 - smoothstep(0.85, 3.0, abs(phase.y) + abs(phase.z));
}

// The filter width is constant over a pixel. Propagate the local sine
// derivative analytically to the finer filaments.
fn warp(phase: vec3f) -> vec3f {
    return vec3f(sin(phase.x), cos(phase.x) * phase.yz) * band_weight(phase);
}

fn band(phase: vec3f) -> f32 {
    return sin(phase.x) * band_weight(phase);
}

// A wrapped lattice convects in metres along the relative wind. The
// integer hash is independent of fragment scheduling and screen position.
fn random_pair(cell: vec2i) -> f32 {
    let indices = vec2u(cell & vec2i(127));
    var h = (indices.x*16777619u) ^ (indices.y*374761393u);
    h = (h ^ (h>>13u))*1274126177u;
    return f32((h ^ (h>>16u)) & 65535u)*(2.0/65535.0)-1.0;
}

fn billow(u: vec3f, v: vec3f) -> f32 {
    let grid = vec2f(u.x,v.x);
    let cell = vec2i(floor(grid));
    let t = fract(grid);
    let k = t*t*(3.0-2.0*t);
    let a = mix(random_pair(cell),random_pair(cell+vec2i(1,0)),k.x);
    let b = mix(random_pair(cell+vec2i(0,1)),random_pair(cell+vec2i(1,1)),k.x);
    let footprint = max(dot(u.yz,u.yz),dot(v.yz,v.yz));
    return mix(a,b,k.y)*(1.0-smoothstep(0.15,1.30,footprint));
}

@fragment
fn fragment(in: VertexOutput) -> FragmentOutput {
    let to_eye = view.world_position - in.world_position.xyz;
    let range = length(to_eye);
    let ray = to_eye / max(0.0001,range);
    let mu = clamp(abs(dot(ray, normalize(in.world_normal))),0.0,1.0);
    let t = plasma.state.x;
    let heat = plasma.state.y;
    let excitation = plasma.state.z;
    let compression = plasma.state.w;
    if plasma.field.z>0. {
        // Each local nozzle carries its own commanded flow, including
        // opposed attitude jets that produce no net linear acceleration.
        let h=in.color.y;
        let theta=in.color.x;
        let clock=plasma.field.w;
        let flutter=sin(7.*theta+14.*h-20.*clock)+0.37*sin(13.*theta-31.*h+16.*clock);
        let knots=0.84+0.16*cos(31.*h-9.*clock+0.53*flutter);
        let shimmer=1.+0.27*flutter*smoothstep(0.08,0.62,h);
        let core=mix(vec3f(0.12,0.30,1.0),vec3f(0.68,0.91,1.),1.-h);
        let strength=plasma.field.z*(1.-h)*(1.-h)*knots*shimmer*(1.12-0.67*mu);
        var exhaust: FragmentOutput;
        exhaust.color=vec4f(core*strength*5.4,0.);
        return exhaust;
    }

    let lane=phase_at(in.color.x);
    let distance=phase_at(in.color.y);
    // Volumetric strands follow the open stream tubes, with different
    // speeds in the hot filament, mixing layer and diffuse red afterglow.
    if in.color.w>1.5 {
        let seed=in.color.z;
        let u=in.color.y;
        let drive=in.color.w-2.;
        let seconds=vec3f(t,0.,0.);
        let offset=vec3f(seed*83.,0.,0.);
        let convect=(128./62.8318530718)*seconds;
        let swirl=warp(distance*17.-seconds*6.1+offset);
        let bend=lane+0.13*swirl+0.045*warp(36.*distance+3.*lane-seconds*8.8+offset);
        let clouds=billow(1.81*bend+offset,6.23*distance-3.*convect);
        let clumps=billow(4.7*lane+offset+0.44*swirl,18.*distance-8.*convect);
        let s=bend.x+0.22*clouds;
        let footprint=min(1.,length(bend.yz));
        let width=0.075+0.11*u+0.5*footprint;
        let core=exp2(-2.36*s*s/(width*width))*(1.-0.62*footprint);
        let mist=exp2(-4.7*s*s)*(1.-smoothstep(0.57,1.,abs(lane.x)));
        let fuel=max(0.,0.76+0.86*clouds+0.45*clumps+0.15*swirl.x);
        let fade=smoothstep(0.,0.095,u)*(1.-smoothstep(0.16,0.99,u));
        let power=drive*heat*excitation*plasma.tint.w*smoothstep(2.,13.,range)*fade;
        let hot=mix(vec3f(1.,0.49,0.16),vec3f(1.,0.058,0.005),smoothstep(0.,0.82,u));
        let ash=mix(vec3f(1.,0.105,0.011),vec3f(0.65,0.012,0.007),u);
        let ions=plasma.ions.rgb*plasma.field.x*exp2(-4.8*u)*0.19;
        let glow=hot*core*(1.65+1.38*fuel)+mist*(0.94*ash+ions);
        var filament: FragmentOutput;
        filament.color=vec4f(glow*power*fuel,0.);
        return filament;
    }
    let outer = in.color.w < 0.0;
    let along = in.color.y;
    let tail = smoothstep(-0.29,0.37,along);
    let crest = smoothstep(-0.91,-0.22,along);
    let azimuth = lane;
    let axis = distance;
    let clock = vec3f(t,0.0,0.0);

    // Evaluate metres in the transported frame. The second set of
    // coordinates keeps the streaks fine on long, nearly flat panels
    // where many metres of hull fit into a tiny interval of azimuth.
    let right = plasma.cross.xyz;
    let down = plasma.axis.xyz;
    let p = in.world_position.xyz;
    let x = phase_at(dot(p,right));
    let y = phase_at(dot(p,cross(right,down)));
    let z = phase_at(dot(p,down));
    let along_flow = 0.47*z + 6.0*axis;
    let advance = along_flow - 7.8*clock;
    let swirl = warp(0.34*x+0.19*y+0.66*along_flow-5.1*clock);
    let braid = warp(6.0*azimuth - 4.0*axis + 0.6*clock);
    let arc = azimuth + 0.038*braid + 0.016*warp(13.0*azimuth+11.0*axis-3.6*clock);
    let lanes = band(17.0*arc+1.9*swirl+0.51*braid);
    let ripple = 1.0+0.14*swirl.x;

    // A grazing chord through a finite thickness sheet is brightest
    // just inside the tangent. Smooth the outside edge over a pixel.
    let width = min(0.29,fwidth(mu));
    let edge = smoothstep(0.023,0.26+width,mu);
    let limb = 1.0-smoothstep(0.18,0.64+width,mu);
    let length_factor = inverseSqrt(0.076 + 5.4*mu*mu);
    let depth = edge*(0.086+0.23*length_factor+1.02*limb);
    // The free camera can pass through the thin wake. Feather its
    // near clip rather than filling the image with one bright streak.
    let glow = in.color.z*abs(in.color.w)*heat*plasma.tint.w*smoothstep(0.15,1.85,range);

    // The exterior ionisation front is thin and fast. Broader warm
    // radiation comes from the compressed gas and its recombining wake.
    let energy = clamp(heat*(0.73+0.27*excitation),0.0,1.0);
    let line = smoothstep(0.18,0.78,0.59*heat+0.41*excitation)*plasma.ions.w;
    let lines = mix(vec3f(1.0,0.155,0.024),plasma.ions.rgb,line);
    let narrow = 0.046+0.41*limb+0.03*crest;
    let arc_light = lines*(0.92+0.51*excitation)*narrow*(1.0+0.11*crest*lanes)*ripple;
    // The exterior layer is still laminar. Only the inner wake
    // needs the two hash fields and high-frequency mixing.
    var radiance = arc_light*glow*depth;
    if !outer {
        let shear = warp(3.0*arc+0.21*x-0.13*y+0.7*along_flow-5.4*clock);
        let eddies = band(31.0*arc+0.53*y-0.42*x+advance+2.65*shear);
        let thread = band(69.0*arc+0.88*x+0.75*y+0.5*advance+2.2*swirl);
        let filament = band(2.82*x-2.17*y+29.0*arc+1.5*advance+3.5*shear+1.8*swirl);
        let micro = band(3.91*x+3.02*y+0.72*z+82.0*arc+3.2*shear+2.3*swirl-8.9*clock);
        // One or two full lattice turns per 20 pi seconds.
        let drift = (128.0/62.8318530718)*clock;
        let coarse = billow(0.77*x+0.36*y+0.43*shear,0.126*z+1.14*axis-drift);
        let fine = billow(1.43*y-0.67*x+0.68*swirl,0.252*z+2.28*axis-2.0*drift);
        let texture = 0.22*lanes+0.16*eddies+0.16*thread+0.15*filament+0.11*micro+
                      0.41*coarse+0.33*fine;
        let variation = crest*texture;
        let contrast = 0.96+1.27*tail;
        let stream = max(0.0,1.0+variation*contrast);
        let ridge = smoothstep(0.082,0.71,variation);
        let cooling = smoothstep(-0.39,0.42,along);
        let afterglow = mix(vec3f(1.0,0.009,0.0003),vec3f(1.0,0.118,0.003),energy);
        let thermal = plasma.tint.rgb*vec3f(1.0,0.89,0.36);
        let hot = mix(thermal,afterglow,clamp(0.73+0.36*cooling-0.24*ridge,0.0,1.0));
        let core = hot*(3.32+1.62*compression+4.2*ridge)
            + plasma.ions.rgb*line*(0.013+0.09*ridge)*(1.0-cooling);
        let edge_glow = (1.0-0.71*tail)*(0.39+0.68*energy)*limb;
        let hot_edge = vec3f(1.0,0.68,0.13)*edge_glow;
        // Dense leading filaments go through a yellow-white continuum
        // before oxygen-rich afterglow takes over behind the ridges.
        let contact=pow(max(0.,ridge),3.)*(1.-0.74*tail);
        let incandescent=vec3f(2.4,2.12,1.42)*contact*(0.43+1.86*energy);
        let light = (core+hot_edge+incandescent)*stream*ripple;
        // Looking straight down the open wake projects its entire length
        // around the aft silhouette. Preserve holes between separate jets.
        let aft = smoothstep(0.60,0.98,dot(ray,down));
        let breakup = smoothstep(-0.16,0.47,0.56*coarse+0.44*lanes+0.23*thread);
        let gaps = mix(1.0,0.26+0.88*breakup,tail*(0.58+0.42*aft));
        let fade = 1.0-smoothstep(0.01,0.66,along)*(0.24+0.34*aft);
        let intensity = glow*depth*gaps*fade;
        radiance = light*intensity;
    }
    let guard=plasma.field.x*smoothstep(0.11,0.64,energy);
    if outer {
        // Bright doublets follow the stand-off sheet, separating the
        // electric-blue upstream edge from the orange boundary layer.
        let bow=smoothstep(-0.92,-0.36,along)*(1.-smoothstep(-0.04,0.18,along));
        let knot=warp(8.*arc+11.*axis+1.3*swirl-2.1*clock);
        let sheet=0.70+0.17*lanes+0.13*band(33.*arc+7.3*axis+4.6*swirl-5.4*clock);
        let banding=band(47.*axis+0.85*knot+0.39*braid-0.6*clock);
        let electric=vec3f(0.054,0.39,1.0)+0.27*plasma.ions.rgb;
        let violet=vec3f(0.35,0.052,1.);
        let colour=mix(electric,violet,0.5+0.5*knot.x);
        let twin=smoothstep(0.39,0.97,banding);
        let luminous=colour*(0.57+1.45*twin)+vec3f(0.26,0.7,1.)*twin*twin;
        radiance+=guard*luminous*glow*sheet*depth*bow*(0.82+2.6*limb+0.47*compression);
    }
    // Near Mach one the pressure expansion forms an unheated vapour
    // collar. Never paint a red re-entry wake in a transonic pass.
    if plasma.field.y>0. || (excitation==0. && heat<0.30) {
        let collar=(1.-smoothstep(0.025,0.26,abs(along-0.078)))*(0.87+0.13*lanes);
        radiance=vec3f(0.69,0.83,0.98)*collar*depth*plasma.field.y*plasma.tint.w*0.22;
    }
    var out: FragmentOutput;
    // Optically thin, depth tested against the ship and instruments.
    if plasma.tint.w < 1.0 {
        // Simulate a protective visor. A smooth highlight shoulder
        // leaves the pilot's sightline legible through hot filaments.
        // The low-energy glow remains visible in the periphery.
        let local = (view.view_from_world * vec4f(ray,0.0)).xyz;
        let centre = smoothstep(0.64,0.995,local.z);
        let peak = max(radiance.x,max(radiance.y,radiance.z));
        radiance /= 1.0 + peak * mix(6.0,25.0,centre);
    }
    out.color = vec4f(radiance,0.0);
    return out;
}
