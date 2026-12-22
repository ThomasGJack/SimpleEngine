// Phase 121 : part de lumière laissée par les objets transparents entre un point et une lampe. Les
// objets sont rangés en trois classes par leur masque (`through_mask` de `raytrace/mod.rs`) ; un
// rayon court par classe suffit. Demande `fn mask_blocked(origin, dir, t_max, mask) -> bool`.
fn light_through(origin: vec3<f32>, dir: vec3<f32>, t_max: f32) -> f32 {
    if !mask_blocked(origin, dir, t_max, 0x02u) {
        return 1.0;
    }
    var through = 1.0;
    if mask_blocked(origin, dir, t_max, 0x04u) {
        through *= 0.87;
    }
    if mask_blocked(origin, dir, t_max, 0x08u) {
        through *= 0.57;
    }
    if mask_blocked(origin, dir, t_max, 0x10u) {
        through *= 0.2;
    }
    return through;
}
