// Fraction of direct irradiance for a body-fixed sample, in equatorial
// radii. shadow.rs rejects days when the two cones are disjoint. Project
// both discs onto the companion plane before evaluating their overlap.
fn disc_light(point: vec3f, occultor: vec4f, solar_disc: vec4f) -> f32 {
    if occultor.w <= 0.0 { return 1.0; }
    let moon = occultor.xyz-point;
    let sun = solar_disc.xyz-point*solar_disc.w;
    let k = inverseSqrt(dot(sun,sun));
    let r = length(moon)*k;
    let m = occultor.w;
    let d = length(cross(moon,sun))*k;
    if d>=r+m { return 1.0; }
    if d<=abs(r-m) { return max(0.0,1.0-(m*m)/(r*r)); }
    // Shared chord via factored Heron terms, as in shadow.rs.
    let sum = r+m;
    let diff = abs(r-m);
    let chord = sqrt((sum-d)*(sum+d)*(d-diff)*(d+diff));
    let delta = (r-m)*sum;
    let covered = r*r*atan2(chord,d*d+delta)
                + m*m*atan2(chord,d*d-delta)
                - 0.5*chord;
    return clamp(1.0-covered/(3.14159265*r*r),0.0,1.0);
}
