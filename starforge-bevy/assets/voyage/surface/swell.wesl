// Chart windings and cycles per hour are integers. Rounding the deep
// water dispersion frequency to the nearest turn closes both seams.
const SWELL_E = vec4f(26.0,55.0,32.0,183.0);
const SWELL_S = vec4f(14.0,32.0,-105.0,103.0);
const SWELL_T = vec4f(509.0,748.0,982.0,1358.0);
const SWELL_OFFSET = vec4f(0.71,0.29,0.11,0.34);
const SWELL_SLOPE = vec4f(0.042,0.038,0.028,0.026);

fn swell_angle(chart: vec2f, hour: f32) -> vec4f {
    let phase = SWELL_E*chart.x+SWELL_S*chart.y;
    return 6.28318531*fract(phase+fract(SWELL_T*hour)+SWELL_OFFSET);
}

// The breaking front is the crest of the leading train. Both the
// wet sand and the open sea evaluate its envelope at the waterline.
fn shore_cycle(chart:vec2f) -> f32 {
    return dot(chart,vec2f(SWELL_E.x,SWELL_S.x))+(SWELL_OFFSET.x-0.25);
}

fn bore_time(cycle:f32,hour:f32) -> f32 {
    return fract(cycle+fract(SWELL_T.x*hour)+0.20)-0.20;
}

fn wave_set(chart:vec2f,hour:f32) -> f32 {
    let difference = vec2f(SWELL_E.y-SWELL_E.x,SWELL_S.y-SWELL_S.x);
    let beat = dot(chart,difference)+(SWELL_OFFSET.y-SWELL_OFFSET.x)
        +fract((SWELL_T.y-SWELL_T.x)*hour);
    return 0.86+0.14*cos(6.28318531*beat);
}

fn foam_rim(chart:vec2f,hour:f32,metres:f32) -> f32 {
    let cells = vec3f(dot(chart,vec2f(2472.0,4028.0)),
        dot(chart,vec2f(-3853.0,2890.0)),dot(chart,vec2f(7032.0,-1535.0)));
    let swirl = sin(6.28318531*fract(cells+fract(vec3f(71.0,-63.0,112.0)*hour)));
    return 1.0+dot(swirl,vec3f(0.23,0.17,0.14))*(1.0-smoothstep(0.045,0.12,metres));
}

// Current and previous time (hours modulo one) and displacement gain.
// Depth and colour use this exact function, including at a chart seam.
@group(constants::MATERIAL_BIND_GROUP) @binding(106) var<uniform> motion: vec4f;

fn heave(point: vec3f, uv: vec2f, depth: f32, clock: vec2f) -> f32 {
    // Stop below the shore and where the coarse mesh cannot carry a
    // crest. At these distances the fragment normal takes over.
    let r2 = dot(point.xz,point.xz);
    if depth <= 0.06 || r2 >= 90000.0 || clock.y <= 0.0 { return 0.0; }
    let range = sqrt(r2);
    let resolved = vec2f(1.0)-smoothstep(vec2f(120.0,50.0),vec2f(300.0,146.0),vec2f(range));
    let chart = uv/128.0;
    let angle = swell_angle(chart,clock.x).xy;
    // A = slope/k. Recover the amplitude from the very same wave
    // numbers that drive the highlights in the colour pass.
    let k = (6.28318531/2304.0)*sqrt(SWELL_E.xy*SWELL_E.xy+SWELL_S.xy*SWELL_S.xy);
    let level = dot(sin(angle),SWELL_SLOPE.xy/k*resolved);
    let wet = smoothstep(0.06,1.55,depth)*(0.28+0.72*smoothstep(0.0,5.4,depth));
    return level*min(wet,0.20*depth)*clock.y;
}
