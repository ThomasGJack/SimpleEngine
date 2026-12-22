// Phase 149 : modèle de matériau du moteur, le même dans le rendu temps réel (`pbr.wgsl`) et
// dans l'image de référence (`reference/trace.wgsl`).
//
// - reflet : microfacettes GGX, masquage-ombrage de Smith corrélé en hauteur, Fresnel de
//   Schlick ;
// - rebonds multiples entre microfacettes : l'énergie perdue par le reflet simple est rendue
//   (un métal blanc rugueux reste blanc) ;
// - diffus : surface à relief (Oren-Nayar qui garde l'énergie : Fujii, Portsmouth et coll. 2025),
//   du même relief que le reflet. Une matière mate renvoie la lumière rasante vers sa source :
//   c'est ce qui rend une route visible derrière des phares. Une surface lisse suit Lambert ;
// - le diffus est sous la part réfléchie par la surface. Ce qui est réfléchi n'est pas
//   diffusé, dans les deux sens (entrée et sortie) : une surface blanche rend toute la lumière.
//
// Le fichier qui l'inclut fournit `fn brdf_table(i: u32) -> u32` (table de `brdf_table.rs`).

const BRDF_PI: f32 = 3.14159265;
const BRDF_TABLE_SIZE: u32 = 32u;
const BRDF_MIN_ROUGHNESS: f32 = 0.04;
// Part réfléchie de face par un matériau non métallique (indice de réfraction 1,5).
const BRDF_DIELECTRIC_F0: f32 = 0.04;

// Matériau vu depuis une direction : tout ce qui ne dépend pas de la lumière.
struct BrdfView {
    f0: vec3<f32>,
    // Couleur diffuse (nulle pour un métal).
    diffuse: vec3<f32>,
    // Part de lumière diffusée quand l'éclairage est uniforme (diffuse × (1 − reflet)).
    diffuse_albedo: vec3<f32>,
    // Part de lumière réfléchie quand l'éclairage est uniforme.
    specular_albedo: vec3<f32>,
    // Facteur des rebonds multiples, déjà multiplié par (1 − E(v)).
    multi: vec3<f32>,
    // Facteur du diffus, déjà multiplié par (1 − reflet(v)).
    diffuse_scale: f32,
    // Rebonds multiples d'un non-métal (scalaire), pour le partage diffus / reflet.
    dielectric_multi: f32,
    roughness: f32,
    n_dot_v: f32,
    // Relief du diffus : force (0 : Lambert), part simple, part des rebonds entre creux.
    relief: vec3<f32>,
};

// Diffus et reflet d'une lumière, cosinus compris.
struct BrdfParts {
    diffuse: vec3<f32>,
    specular: vec3<f32>,
};

// x : part réfléchie sans Fresnel ; y : part pondérée par (1 − v·h)^5.
fn brdf_energy(cos_theta: f32, roughness: f32) -> vec2<f32> {
    let last = f32(BRDF_TABLE_SIZE - 1u);
    let x = sqrt(clamp(cos_theta, 0.0, 1.0)) * last;
    let y = (clamp(roughness, BRDF_MIN_ROUGHNESS, 1.0) - BRDF_MIN_ROUGHNESS) / (1.0 - BRDF_MIN_ROUGHNESS) * last;
    let i = min(u32(x), BRDF_TABLE_SIZE - 2u);
    let j = min(u32(y), BRDF_TABLE_SIZE - 2u);
    let fx = x - f32(i);
    let k = j * BRDF_TABLE_SIZE + i;
    let a = mix(unpack2x16unorm(brdf_table(k)), unpack2x16unorm(brdf_table(k + 1u)), fx);
    let b = mix(unpack2x16unorm(brdf_table(k + BRDF_TABLE_SIZE)), unpack2x16unorm(brdf_table(k + BRDF_TABLE_SIZE + 1u)), fx);
    return mix(a, b, y - f32(j));
}

// Moyenne de `brdf_energy` sur l'hémisphère.
fn brdf_energy_average(roughness: f32) -> vec2<f32> {
    let y = (clamp(roughness, BRDF_MIN_ROUGHNESS, 1.0) - BRDF_MIN_ROUGHNESS) / (1.0 - BRDF_MIN_ROUGHNESS) * f32(BRDF_TABLE_SIZE - 1u);
    let j = min(u32(y), BRDF_TABLE_SIZE - 2u);
    let k = BRDF_TABLE_SIZE * BRDF_TABLE_SIZE + j;
    return mix(unpack2x16unorm(brdf_table(k)), unpack2x16unorm(brdf_table(k + 1u)), y - f32(j));
}

// Part de lumière renvoyée sans rebond entre les creux, pour un relief de force `r`.
fn brdf_relief_albedo(cos_theta: f32, r: f32, simple: f32) -> f32 {
    let k = 1.0 - clamp(cos_theta, 0.0, 1.0);
    return simple * (1.0 + r * k * (0.0571085 + k * (0.4918819 + k * (-0.3321814 + k * 0.0714430))));
}

// Force, part simple et part des rebonds vue depuis `cos_theta`.
fn brdf_relief(cos_theta: f32, roughness: f32) -> vec3<f32> {
    let r = roughness * roughness;
    let simple = 1.0 / (1.0 + 0.2877934 * r);
    let average = simple * (1.0 + 0.0724882 * r);
    let left = 1.0 - brdf_relief_albedo(cos_theta, r, simple);
    return vec3<f32>(r, simple, left / max(1.0 - average, 1e-4));
}

// Diffus d'une surface à relief, rapporté à Lambert ; vaut 1 en moyenne dans toute direction.
fn brdf_relief_shape(relief: vec3<f32>, n_dot_v: f32, n_dot_l: f32, v_dot_l: f32) -> f32 {
    let s = v_dot_l - n_dot_v * n_dot_l;
    let t = select(1.0, max(max(n_dot_v, n_dot_l), 1e-4), s > 0.0);
    return relief.y * (1.0 + relief.x * s / t)
        + relief.z * (1.0 - brdf_relief_albedo(n_dot_l, relief.x, relief.y));
}

fn brdf_view(base: vec3<f32>, metallic: f32, roughness_in: f32, n_dot_v_in: f32) -> BrdfView {
    var m: BrdfView;
    m.roughness = clamp(roughness_in, BRDF_MIN_ROUGHNESS, 1.0);
    m.n_dot_v = clamp(n_dot_v_in, 1e-4, 1.0);
    m.relief = brdf_relief(m.n_dot_v, m.roughness);
    m.f0 = mix(vec3<f32>(BRDF_DIELECTRIC_F0), base, metallic);
    m.diffuse = base * (1.0 - metallic);
    let e = brdf_energy(m.n_dot_v, m.roughness);
    let avg = brdf_energy_average(m.roughness);
    let lost = 1.0 - avg.x;
    // Couleur des rebonds multiples : Fresnel moyen, répété à chaque rebond.
    let f_avg = (1.0 + 20.0 * m.f0) / 21.0;
    let f_multi = f_avg * f_avg * avg.x / (1.0 - f_avg * lost);
    m.multi = f_multi * (1.0 - e.x) / (BRDF_PI * max(lost, 1e-5));
    m.specular_albedo = m.f0 * e.x + (1.0 - m.f0) * e.y + f_multi * (1.0 - e.x);
    // Reflet d'un non-métal : ce qu'il renvoie n'atteint pas le diffus.
    let d_avg = (1.0 + 20.0 * BRDF_DIELECTRIC_F0) / 21.0;
    m.dielectric_multi = d_avg * d_avg * avg.x / (1.0 - d_avg * lost);
    let spec_v = mix(e.y, e.x, BRDF_DIELECTRIC_F0) + m.dielectric_multi * (1.0 - e.x);
    let spec_avg = mix(avg.y, avg.x, BRDF_DIELECTRIC_F0) + m.dielectric_multi * lost;
    m.diffuse_albedo = m.diffuse * (1.0 - spec_v);
    m.diffuse_scale = (1.0 - spec_v) / (BRDF_PI * max(1.0 - spec_avg, 1e-4));
    return m;
}

// Densité GGX ; `sin2` = |n × h|², plus précis que 1 − (n·h)² pour les surfaces lisses.
fn brdf_ggx(n_dot_h: f32, sin2: f32, alpha: f32) -> f32 {
    let a2 = alpha * alpha;
    let d = a2 * n_dot_h * n_dot_h + sin2;
    return a2 / (BRDF_PI * max(d * d, 1e-20));
}

// Smith corrélé en hauteur, déjà divisé par 4 (n·v)(n·l).
fn brdf_smith_visibility(n_dot_v: f32, n_dot_l: f32, alpha: f32) -> f32 {
    let a2 = alpha * alpha;
    let gv = n_dot_l * sqrt(n_dot_v * n_dot_v * (1.0 - a2) + a2);
    let gl = n_dot_v * sqrt(n_dot_l * n_dot_l * (1.0 - a2) + a2);
    return 0.5 / max(gv + gl, 1e-8);
}

fn brdf_fresnel(cos_theta: f32, f0: vec3<f32>) -> vec3<f32> {
    let k = clamp(1.0 - cos_theta, 0.0, 1.0);
    let k2 = k * k;
    return f0 + (vec3<f32>(1.0) - f0) * (k2 * k2 * k);
}

// Lumière de direction `l` (vers la lumière) sur le matériau `m` vu depuis `v`.
fn brdf_eval(m: BrdfView, n: vec3<f32>, v: vec3<f32>, l: vec3<f32>) -> BrdfParts {
    var out: BrdfParts;
    let n_dot_l = min(dot(n, l), 1.0);
    if n_dot_l <= 0.0 {
        return out;
    }
    let h = normalize(v + l);
    let c = cross(n, h);
    let alpha = m.roughness * m.roughness;
    let f = brdf_fresnel(dot(v, h), m.f0);
    let single = brdf_ggx(max(dot(n, h), 0.0), dot(c, c), alpha) * brdf_smith_visibility(m.n_dot_v, n_dot_l, alpha);
    let e = brdf_energy(n_dot_l, m.roughness);
    out.specular = (f * single + m.multi * (1.0 - e.x)) * n_dot_l;
    let spec_l = mix(e.y, e.x, BRDF_DIELECTRIC_F0) + m.dielectric_multi * (1.0 - e.x);
    out.diffuse = m.diffuse * (m.diffuse_scale * (1.0 - spec_l) * n_dot_l
        * brdf_relief_shape(m.relief, m.n_dot_v, n_dot_l, dot(v, l)));
    return out;
}
