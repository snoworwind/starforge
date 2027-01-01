// Match Atmosphere::outward on the CPU, including the tangent limit.
// The rational form is finite at both zenith and grazing incidence.
fn chapman(x: f32, e: f32) -> f32 {
    let q = 0.63661977;
    let b2 = q*e*(1.0-x*x);
    let b = sqrt(b2);
    let xb = x*b;
    let x2 = x*x;
    let d = b*(b2+0.20649*x2)+x*((1.32261-q)*b2+q*0.04420*x2);
    let curvature = e*b*(0.375*b2+0.40882*xb-0.01650*x2);
    return (d+curvature)/(x*d+b2*(b2+0.32261*xb+0.04420*x2));
}

// The blue shadow rises opposite sunset, edged by the rose-tinted
// Belt of Venus. Both the primary sky and the reflected sky use the
// same signed elevation measured from the apparent horizon.
fn twilight_arc(colour: vec3f, elevation: f32, mu: f32, cosine: f32,
                density: f32, light: f32) -> vec3f {
    let window = smoothstep(-0.18,-0.05,mu)*(1.0-smoothstep(-0.028,0.066,mu));
    let anti = smoothstep(0.26,0.98,-cosine);
    let weight = window*anti*density*smoothstep(0.0,0.065,elevation);
    if weight<=0.0 { return colour; }
    let arc = (elevation-0.082-1.18*max(0.0,-mu))/0.079;
    let edge = 1.0-smoothstep(-mu-0.057,-mu+0.054,elevation);
    let shadow = mix(colour,vec3f(0.056,0.116,0.26)*light,edge*weight*0.88);
    return mix(shadow,vec3f(0.68,0.29,0.32)*light,exp(-arc*arc)*weight*0.57);
}

// Approximate the extra path from the Sun to the low aerosol layer.
// Preferential extinction of the shorter wavelengths gives way to a
// softer mauve band above it. Preserve the distance fog at the skyline.
fn solar_scatter(colour: vec3f, elevation: f32, mu: f32, cosine: f32,
                 density: f32, light: f32) -> vec3f {
    let dusk = smoothstep(-0.22,-0.035,mu)*(1.0-smoothstep(0.044,0.28,mu));
    let forward = smoothstep(-0.48,0.98,cosine);
    let weight = dusk*forward*density*smoothstep(0.0,0.029,elevation);
    if weight<=0.0 { return colour; }
    let path = 1.0/(0.041+0.56*(elevation+max(0.0,mu)));
    let amber = exp(-vec3f(0.0,0.084,0.22)*path);
    let source = amber*exp(-6.4*elevation);
    let sky = colour*mix(vec3f(1.0),amber,0.68*weight);
    // Above the amber aerosol layer the longer, ozone-filtered path
    // mixes red sunlight with blue skylight. Fade the broad violet band
    // away from the solar vertical and as the Sun climbs.
    let z = (elevation-0.21+0.48*mu)/0.135;
    let violet = exp(-z*z)*(1.0-smoothstep(0.0,0.14,mu));
    let secondary = vec3f(0.142,0.042,0.198)*violet;
    return sky+(source*1.36+secondary)*(weight*light);
}
