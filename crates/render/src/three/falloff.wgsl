// Rayon d'une ampoule (m) : en dessous, l'éclairement d'une lampe ponctuelle n'augmente plus.
const LIGHT_MIN_RADIUS: f32 = 0.05;

// Éclairement d'une lampe ponctuelle : loi en 1/d². `range` éteint doucement la lampe à sa
// portée (réglage du créateur, pour le coût) ; moins de 1 % d'écart jusqu'au quart de la portée.
fn light_falloff(dist2: f32, range: f32) -> f32 {
    let r2 = dist2 / max(range * range, 1e-8);
    let window = clamp(1.0 - r2 * r2, 0.0, 1.0);
    return window * window / max(dist2, LIGHT_MIN_RADIUS * LIGHT_MIN_RADIUS);
}
