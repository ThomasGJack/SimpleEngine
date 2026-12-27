// Programmes qui ne lisent pas les photons (`HAS_CAUSTICS` faux) : rien de tout cela n'est appelé.
struct WaterMeet {
    found: bool,
    t: f32,
    normal: vec3<f32>,
    inside: bool,
    water: u32,
};
fn water_meet(origin: vec3<f32>, dir: vec3<f32>, reach: f32) -> WaterMeet {
    return WaterMeet();
}
fn water_ior(i: u32) -> f32 {
    return 1.0;
}
fn water_thins(p: vec3<f32>) -> f32 {
    return 1.0;
}
fn water_kept(p: vec3<f32>, d: f32) -> vec3<f32> {
    return vec3<f32>(1.0);
}
fn water_straight(origin: vec3<f32>, dir: vec3<f32>, reach: f32) -> vec3<f32> {
    return vec3<f32>(1.0);
}
fn wave_of(u: f32) -> f32 {
    return u;
}
fn wave_color(wave: f32) -> vec3<f32> {
    return vec3<f32>(1.0);
}
fn glass_ior(ior: f32, wave: f32) -> f32 {
    return ior;
}
fn photon_albedo(m: BrdfView) -> vec3<f32> {
    return m.diffuse_albedo;
}
fn grid_is_bound() -> bool {
    return true;
}
fn photon_light(p: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(0.0);
}
