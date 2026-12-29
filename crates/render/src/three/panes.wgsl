// Soleil renvoyé par une vitre plate. Une vitre est un miroir : son reflet se trouve directement, sans
// photon ni grain. Demande `pane_row(i) -> vec4<f32>`, quatre lignes par vitre (`PaneRaw`).

// Vitre plate où un point voit le soleil se refléter.
struct PaneSun {
    // Vers son image dans la vitre, et distance de la vitre (0 : aucune).
    dir: vec3<f32>,
    dist: f32,
    // Côté de la vitre où est ce point.
    side: vec3<f32>,
    // Part du soleil qu'elle renvoie.
    kept: vec3<f32>,
};

// Le soleil, vers `l`, renvoyé en `p` par la vitre `i`. Reste à compter : la pente de la surface face à
// `dir`, et l'ombre, de `p` à la vitre puis de la vitre au soleil.
fn pane_sun(i: u32, p: vec3<f32>, l: vec3<f32>) -> PaneSun {
    let none = PaneSun(vec3<f32>(0.0), 0.0, vec3<f32>(0.0), vec3<f32>(0.0));
    let center = pane_row(4u * i);
    let u = pane_row(4u * i + 1u);
    let v = pane_row(4u * i + 2u);
    let n = normalize(cross(u.xyz, v.xyz));
    let away = dot(center.xyz - p, n);
    let falls = dot(l, n);
    // Le soleil et le point sont du même côté ; la face qui renvoie est la plus proche.
    let gap = abs(away) - center.w;
    if away * falls >= 0.0 || gap <= 0.0 {
        return none;
    }
    let dir = l - 2.0 * falls * n;
    let t = gap / abs(falls);
    let at = p + dir * t - center.xyz;
    if abs(dot(at, u.xyz)) > dot(u.xyz, u.xyz) || abs(dot(at, v.xyz)) > dot(v.xyz, v.xyz) {
        return none;
    }
    // Fresnel, sans polarisation.
    let cos_i = min(abs(falls), 1.0);
    let cos_t = sqrt(max(1.0 - (1.0 - cos_i * cos_i) / (v.w * v.w), 0.0));
    let across = (cos_i - v.w * cos_t) / (cos_i + v.w * cos_t);
    let along = (v.w * cos_i - cos_t) / (v.w * cos_i + cos_t);
    let r = 0.5 * (across * across + along * along);
    // Les deux faces, et ce qui rebondit entre elles.
    let glass = pane_row(4u * i + 3u).rgb;
    let kept = u.w * (r + (1.0 - r) * (1.0 - r) * r * glass / max(1.0 - r * r, 1e-3));
    return PaneSun(dir, t, -sign(away) * n, kept);
}
