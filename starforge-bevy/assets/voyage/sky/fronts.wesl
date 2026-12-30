// The local 3D volume and the distant Earth atlas supply the same
// pressure samples. Keep circulation, shear and the moisture transfer
// identical whether viewed from the beach, orbit, or another body.
// The CPU reflection probe mirrors this in reflections/weather.rs.
struct Circulation {
    east: vec3f,
    north: vec3f,
    belts: vec3f,
    shear: f32,
    sample_at: vec3f,
}

fn circulation(n: vec3f, basin: f32) -> Circulation {
    // Both tangent vectors shrink with cos(latitude). Unlike normalized
    // east, this basis has no arbitrary direction at either pole.
    let east = vec3f(n.z,0.0,-n.x);
    let north = vec3f(0.0,1.0,0.0)-n*n.y;
    let latitude = abs(n.y+0.12*basin+0.035*n.x*n.z);
    let belts = vec3f(1.0)-smoothstep(vec3f(0.03,0.015,0.03),vec3f(0.205,0.19,0.27),
        abs(vec3f(latitude)-vec3f(0.0,0.43,0.76)));
    // Opposing trades, subtropical dry air and the midlatitude jet
    // bend the broad field into long, oblique storm tracks.
    let shear = dot(belts,vec3f(-0.66,-0.525,1.18));
    let wave = n+east*(0.235*basin+0.081*shear);
    let field = wave*vec3f(0.79,1.92,0.79)+north*(0.245*basin);
    let tilt = mat3x3f(vec3f(2.,1.,-2.),vec3f(-2.,2.,-1.),vec3f(1.,2.,2.));
    return Circulation(east,north,belts,shear,tilt*field/3.0);
}

// XYZ are bank coordinates before synoptic scaling. W is humidity bias.
fn project_front(globe: vec3f, air: Circulation, basin: f32, front: f32) -> vec4f {
    // Narrow the wet flank where a storm follows the high-latitude jet.
    let storm = air.belts.z;
    let crest = front-0.055-0.12*basin;
    let ridge = 1.0-smoothstep(0.012,0.19-0.067*storm,abs(crest));
    let bias = 0.297*basin+0.30*front+(0.138+0.083*storm)*ridge-0.0605
        +dot(air.belts,vec3f(0.049,-0.052,0.022));
    // Warp in tangent coordinates. Keeping the vertical component out
    // of this displacement prevents a front rolling back over itself.
    let q = globe + air.east*(1.51*basin+0.64*front+0.44*air.shear)
        + air.north*(0.53*front-0.65*basin);
    return vec4f(q,bias);
}

fn weather_gain(lod: f32) -> f32 {
    return 1.0-0.63*smoothstep(2.8,7.8,lod);
}

// Project cloud columns on a curved surface, in units of the receiver
// radius. The product of the roots is known, so keep the short positive
// root even at normal incidence. The caller supplies an outward ray.
fn deck_distance(mu: f32, height: f32) -> f32 {
    let gap = height*(2.0+height);
    return gap/max(1e-8,max(0.0,mu)+sqrt(mu*mu+gap));
}

fn deck_blur(pixel: f32) -> f32 {
    return smoothstep(0.007,0.126,pixel);
}

fn deck_cover(wet: f32, blur: f32) -> f32 {
    return mix(smoothstep(-0.115,0.179,wet),0.344,blur);
}

struct SolarFootprint {
    lower: vec3f,
    upper: vec3f,
    upper_weight: f32,
    lod: f32,
    blur: f32,
    contrast: f32,
}

// The illuminated cloud top seen from space and the mass casting its
// shadow occupy different levels. Follow the direction to the Sun to
// two representative heights (18% and 51% of the way up the deck).
// When both layers land in one pixel, merge at their weighted centre.
fn solar_footprint(n: vec3f, sun: vec3f, view: vec3f, pixel: f32) -> SolarFootprint {
    let mu = max(0.0,dot(n,sun));
    let a = deck_distance(mu,3553.0/6371000.0);
    let b = deck_distance(mu,6308.5/6371000.0);
    let centre = mix(a,b,0.30);
    let disc = 0.00805*centre;
    let width = sqrt(pixel*pixel+disc*disc);
    let spread = (b-a)*sqrt(max(0.0,1.0-mu*mu));
    let split = 0.30*smoothstep(0.24,1.25,spread/max(1e-8,width));
    let lower = normalize(n+sun*((centre-split*b)/(1.0-split)));
    let upper = normalize(n+sun*b);
    let lod = max(5.8,log2(max(1.0,width*(6371000.0/215000.0*1024.0))));
    let blur = deck_blur(width);
    // Unresolved cloud cover and the shadow below are correlated.
    // Estimate how much of that shadow can be seen through clear sky.
    // For coincident columns E[c*(1-c)] is about 0.5*E[c]*E[1-c];
    // separated by a synoptic weather system they become independent.
    let observer = deck_distance(max(0.0,dot(n,view)),7227.0/6371000.0);
    let apart = length(sun*centre-view*observer);
    let overlap = 1.0-0.50*blur*exp(-13.5*apart);
    let beam = 1.0-exp(-2.921/max(0.236,mu));
    let contrast = 0.48*beam*overlap*smoothstep(0.01,0.225,mu);
    return SolarFootprint(lower,upper,split,lod,blur,contrast);
}

// Henyey-Greenstein normalized to the mean over a sphere. Mix the
// forward peak and a broader backward lobe with diffuse scattering.
fn deck_lobe(mu: f32, g: f32) -> f32 {
    let k = inverseSqrt(1.0+g*g-2.0*g*mu);
    return (1.0-g*g)*k*k*k;
}

// Match the angular response of a resolved column: a low Sun lights
// the crowns but the lower flanks still sit in the overburden's shadow.
// Retain a soft rim on the thin edge of a bank.
fn deck_scatter(cover: f32, blur: f32, mu: f32, phase: f32,
                skylight: vec3f, beam: vec3f) -> vec3f {
    let mass = mix(cover,0.672,blur);
    let crown = 0.39+0.47*smoothstep(0.035,0.96,mu);
    let rim = (1.0-mass)*(1.0-mass);
    let top = (0.29+0.44*mass)*crown + 0.12*rim;
    return skylight*(0.59+0.09*mass) + beam*(phase*top);
}
