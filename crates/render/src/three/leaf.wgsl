// Feuilles minces : une face reçoit la lumière, l'autre la laisse ressortir, plus jaune.
//
// Une feuille renvoie environ un dixième de la lumière verte et en laisse passer presque autant ;
// ce qui la traverse a parcouru plus de chlorophylle, qui absorbe le bleu et le rouge profond.

// Couleur de la lumière qui ressort par l'autre face, à partir de celle que la feuille renvoie.
fn leaf_through(color: vec3<f32>) -> vec3<f32> {
    return min(color * vec3<f32>(0.95, 1.1, 0.4), vec3<f32>(0.5));
}

// Normale tournée vers l'œil. Les plantes portent souvent la normale de leur couronne, sans lien
// avec la face vue : elle est rabattue vers l'œil au lieu d'être retournée, sans saut d'éclairage.
fn leaf_normal(n: vec3<f32>, v: vec3<f32>) -> vec3<f32> {
    let away = min(dot(n, v), 0.0);
    return normalize(n - v * (2.0 * away) + v * 1e-3);
}

// Soleil diffus d'une feuille par unité d'éclairement, cosinus compris. `n` est la normale du
// modèle, `seen` vaut 1 quand l'œil est du côté éclairé et 0 de l'autre.
fn leaf_sun(color: vec3<f32>, n: vec3<f32>, v: vec3<f32>, l: vec3<f32>, strength: f32) -> vec3<f32> {
    let facing = dot(n, l);
    let seen = smoothstep(-0.1, 0.1, facing * sign(dot(n, v)));
    let out = mix(leaf_through(color) * strength, color, seen);
    return out * abs(facing) / PI;
}

// Lumière indirecte : la face cachée en reçoit un peu moins, et la feuille en laisse passer.
fn leaf_ambient(color: vec3<f32>, strength: f32) -> vec3<f32> {
    return vec3<f32>(1.0) + leaf_through(color) / max(color, vec3<f32>(1e-3)) * (0.7 * strength);
}
