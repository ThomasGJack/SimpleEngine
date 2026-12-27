// Phase 193 : peau, yeux, dents et cheveux. Le même code sert au temps réel (`pbr.wgsl`) et à
// l'image de référence (`reference/trace.wgsl`) ; les lois sont écrites et vérifiées en Rust dans
// le crate `se_living`, avec leurs sources.
//
// Le fichier qui l'inclut fournit `fn living_row(row: u32) -> vec4<f32>` :
// 0 : distance de diffusion 1/σtr (m) ; w, film gras ;
// 1 : sueur, pores, rides, graine ;
// 2 : ce que devient la teinte sous une tache de rousseur ; w, quantité ;
// 3 : ce que devient la teinte quand le sang afflue ; w, rougeur ;
// 4 : rouge à lèvres ; w, quantité. 5 : fard à paupières ; w, quantité ;
// 6 : couleur des cheveux et des poils ; w, barbe rasée de près ;
// 7 : iris de l'œil gauche ; w, rayon de la pupille (mm) ;
// 8 : humidité de l'œil, blancheur des dents, rougeur de l'œil, trait d'eye-liner ;
// 9 : iris de l'œil droit ; w, fard à joues ;
// 10 : absorption d'un cheveu (1 / rayon) ; w, largeur du premier reflet (radians) ;
// 11 : inclinaison des écailles (radians), rugosité autour du cheveu, mèches croisées par mètre de
//   chevelure ; w, racines vues entre les mèches ;
// 12 : ouverture de la bouche ; plis du front, entre les sourcils, au coin des yeux ;
// 13 : sillons du nez aux lèvres, plis du nez, menton ; w, sang amené par l'émotion (-1 à 1).

const LIVING_SKIN: u32 = 1u;
const LIVING_EYE: u32 = 2u;
const LIVING_HAIR: u32 = 3u;
const LIVING_TEETH: u32 = 4u;
// Reflet de face d'un indice 1,4 (peau) et 1,376 (cornée).
const SKIN_F0: f32 = 0.0278;
const EYE_F0: f32 = 0.025;
const LIVING_PI: f32 = 3.14159265;

// Ce que la lumière trouve en un point vivant.
struct Living {
    // Couleur de ce qui diffuse, et sa normale (l'iris n'est pas la cornée).
    color: vec3<f32>,
    inner: vec3<f32>,
    // Normale et rugosité du reflet.
    normal: vec3<f32>,
    roughness: f32,
    f0: f32,
    // Film d'eau ou de sueur : part couverte, rugosité.
    film: f32,
    film_roughness: f32,
    // Creux que la lumière indirecte atteint mal.
    open: f32,
    // Part de la surface qui diffuse sous elle (0 : dent, œil, intérieur de la bouche).
    deep: f32,
};

fn living_hash(p: vec3<i32>) -> vec3<f32> {
    var v = bitcast<vec3<u32>>(p) * 1664525u + 1013904223u;
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    v ^= v >> vec3<u32>(16u);
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    return vec3<f32>(v >> vec3<u32>(8u)) / 16777216.0;
}

fn living_noise(p: vec3<f32>) -> f32 {
    let i = vec3<i32>(floor(p));
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = mix(living_hash(i).x, living_hash(i + vec3<i32>(1, 0, 0)).x, u.x);
    let b = mix(living_hash(i + vec3<i32>(0, 1, 0)).x, living_hash(i + vec3<i32>(1, 1, 0)).x, u.x);
    let c = mix(living_hash(i + vec3<i32>(0, 0, 1)).x, living_hash(i + vec3<i32>(1, 0, 1)).x, u.x);
    let d = mix(living_hash(i + vec3<i32>(0, 1, 1)).x, living_hash(i + vec3<i32>(1, 1, 1)).x, u.x);
    return mix(mix(a, b, u.y), mix(c, d, u.y), u.z);
}

// Pente du même bruit, par la dérivée exacte : huit tirages au lieu de trente-deux.
fn living_noise_slope(p: vec3<f32>) -> vec3<f32> {
    let i = vec3<i32>(floor(p));
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let du = 6.0 * f * (1.0 - f);
    let near = vec4<f32>(living_hash(i).x, living_hash(i + vec3<i32>(1, 0, 0)).x,
        living_hash(i + vec3<i32>(0, 1, 0)).x, living_hash(i + vec3<i32>(1, 1, 0)).x);
    let far = vec4<f32>(living_hash(i + vec3<i32>(0, 0, 1)).x, living_hash(i + vec3<i32>(1, 0, 1)).x,
        living_hash(i + vec3<i32>(0, 1, 1)).x, living_hash(i + vec3<i32>(1, 1, 1)).x);
    let flat = mix(near, far, u.z);
    let deep = far - near;
    let along = mix(flat.xy, flat.zw, u.y);
    let up = mix(flat.xz, flat.yw, u.x);
    let in_z = mix(mix(deep.x, deep.y, u.x), mix(deep.z, deep.w, u.x), u.y);
    return du * vec3<f32>(along.y - along.x, up.y - up.x, in_z);
}

// Pastilles rondes posées au hasard, une par case de côté 1 : écart au centre de la plus proche
// (xyz) et son rayon (w), entre `small` et `large`. Les huit cases voisines suffisent.
fn living_dots(p: vec3<f32>, small: f32, large: f32, chance: f32) -> vec4<f32> {
    let base = vec3<i32>(floor(p - 0.5));
    var best = vec4<f32>(0.0, 0.0, 0.0, 0.0);
    var near = 1.0;
    for (var k = 0; k < 8; k++) {
        let cell = base + vec3<i32>(k & 1, (k >> 1u) & 1, k >> 2u);
        let h = living_hash(cell);
        let d = p - (vec3<f32>(cell) + 0.5 + (h - 0.5) * (1.0 - 2.0 * min(large, 0.45)));
        let d2 = dot(d, d);
        // Trop loin même pour la plus grande : le second tirage est inutile.
        if d2 >= large * large {
            continue;
        }
        let pick = living_hash(cell + 7919);
        if pick.x > chance {
            continue;
        }
        let r = mix(small, large, pick.y);
        let q = d2 / (r * r);
        if q < near {
            near = q;
            best = vec4<f32>(d, r);
        }
    }
    return best;
}

// Normale relevée : `slope` est la pente du relief dans le repère du modèle, `wx` et `wy` deux
// déplacements sur la surface dans le monde, `lx` et `ly` les mêmes dans le modèle.
fn living_bump(n: vec3<f32>, slope: vec3<f32>, wx: vec3<f32>, wy: vec3<f32>, lx: vec3<f32>, ly: vec3<f32>) -> vec3<f32> {
    let a = cross(wy, n);
    let b = cross(n, wx);
    let det = dot(wx, a);
    if abs(det) < 1e-20 {
        return n;
    }
    // Mètres du monde par mètre du modèle : la pente ne dépend pas de la taille du personnage.
    let grown = sqrt(max(dot(wx, wx) / max(dot(lx, lx), 1e-20), 1e-12));
    return normalize(n - (a * dot(slope, lx) + b * dot(slope, ly)) * (grown / det));
}

// Ombre d'un cil ou d'un trait : part de la largeur `w` couverte à la distance `d` du bord.
fn living_edge(d: f32, w: f32) -> f32 {
    return 1.0 - smoothstep(0.0, w, d);
}

// Creux d'une ligne de peau à la distance `d` (m) de son fond, large de `w` : pente dans le sens de
// `d`, puis ombre.
fn living_crease(d: f32, w: f32) -> vec2<f32> {
    let x = d / w;
    let hollow = exp(-x * x);
    return vec2<f32>(x * hollow, hollow);
}

// Du bord du nez à l'extérieur du coin des lèvres : départ, et direction en travers du pli (5,045 cm).
const CHEEK_FOLD_TOP: vec2<f32> = vec2<f32>(0.0195, 1.6405);
const CHEEK_FOLD_ACROSS: vec2<f32> = vec2<f32>(0.94152, 0.33696);

// Plis d'expression au point `p` de la tête au repos : pente du relief, et ombre au fond du pli.
// Les places sont celles de la tête du catalogue, en mètres, gauche et droite confondues.
fn living_folds(p: vec3<f32>, fine: f32) -> vec4<f32> {
    let upper = living_row(12u);
    let lower = living_row(13u);
    if upper.y + upper.z + upper.w + lower.x + lower.y + lower.z < 0.01 || p.z < 0.02 {
        return vec4<f32>(0.0);
    }
    let q = vec2<f32>(abs(p.x), p.y);
    let side = select(-1.0, 1.0, p.x > 0.0);
    // Un pli plus fin qu'un pixel s'étale et s'efface.
    let wide = max(0.0011, fine * 0.8);
    let part = 0.0011 / wide;
    let wave = living_noise(p * 55.0) - 0.5;
    var slope = vec3<f32>(0.0);
    var dark = 0.0;
    // Front : quatre lignes en travers, qui ondulent et s'arrêtent avant les tempes.
    let brow = upper.y * smoothstep(1.700, 1.709, q.y) * (1.0 - smoothstep(1.738, 1.750, q.y))
        * (1.0 - smoothstep(0.030, 0.052, q.x));
    if brow > 0.0 {
        let y = (q.y - 1.708 + 0.004 * wave + 0.12 * q.x * q.x / 0.05) / 0.0098;
        let c = living_crease((fract(y) - 0.5) * 0.0098, wide * 1.25);
        slope.y += c.x * brow * 0.55;
        dark += c.y * brow * 0.30;
    }
    // Entre les sourcils : deux lignes droites.
    let frown = upper.z * smoothstep(1.674, 1.683, q.y) * (1.0 - smoothstep(1.700, 1.712, q.y));
    if frown > 0.0 {
        let c = living_crease(q.x - 0.0062 - 0.0006 * side - 0.18 * (q.y - 1.685) + 0.0035 * wave, wide * 1.2);
        slope.x += side * c.x * frown * 0.55;
        dark += c.y * frown * 0.24;
    }
    // Coin de l'œil : lignes en éventail.
    let from_eye = q - vec2<f32>(0.0465, 1.6655);
    let r = length(from_eye);
    let crow = upper.w * smoothstep(0.003, 0.007, r) * (1.0 - smoothstep(0.014, 0.024, r))
        * smoothstep(0.0, 0.004, from_eye.x);
    if crow > 0.0 {
        let turn = atan2(from_eye.y, max(from_eye.x, 1e-5)) / 0.40 + 0.6 * wave;
        let c = living_crease((fract(turn) - 0.5) * 0.40 * r, wide * 0.8);
        let across = vec2<f32>(-from_eye.y, from_eye.x) / max(r, 1e-5);
        slope += vec3<f32>(side * across.x, across.y, 0.0) * (c.x * crow * 0.50);
        dark += c.y * crow * 0.26;
    }
    // Du bord du nez au-delà du coin des lèvres.
    if lower.x > 0.0 {
        let along_nose = q - CHEEK_FOLD_TOP;
        let t = clamp(dot(along_nose, vec2<f32>(CHEEK_FOLD_ACROSS.y, -CHEEK_FOLD_ACROSS.x)) / 0.05045, 0.0, 1.0);
        let bow = 4.0 * t * (1.0 - t) * 0.0035;
        let d = dot(along_nose, CHEEK_FOLD_ACROSS) - bow;
        let along = smoothstep(0.0, 0.12, t) * (1.0 - smoothstep(0.75, 1.0, t));
        let c = living_crease(d, max(0.0021, wide));
        slope += vec3<f32>(side * CHEEK_FOLD_ACROSS.x, CHEEK_FOLD_ACROSS.y, 0.0) * (c.x * lower.x * along * 0.60);
        dark += c.y * lower.x * along * 0.34;
    }
    // Côtés du nez : lignes obliques.
    let nose = lower.y * smoothstep(1.652, 1.659, q.y) * (1.0 - smoothstep(1.674, 1.682, q.y))
        * smoothstep(0.001, 0.005, q.x) * (1.0 - smoothstep(0.012, 0.018, q.x));
    if nose > 0.0 {
        let y = (q.y - 0.55 * q.x + 0.002 * wave) / 0.0058;
        let c = living_crease((fract(y) - 0.5) * 0.0058, wide * 0.85);
        slope += vec3<f32>(-0.48 * side, 0.88, 0.0) * (c.x * nose * 0.50);
        dark += c.y * nose * 0.24;
    }
    // Menton : petites bosses serrées.
    let chin = lower.z * (1.0 - smoothstep(0.009, 0.019, length(q - vec2<f32>(0.0, 1.563))));
    if chin > 0.0 {
        slope += living_noise_slope(p * 300.0) * (0.30 * chin * part);
    }
    return vec4<f32>(slope, dark) * vec4<f32>(part, part, part, 1.0);
}

// Peau. `masks` : lèvres (1 à 2 : intérieur de la bouche), sang, paupières, racines des cheveux
// (négatif : barbe) ; `p` : place dans le modèle (m) ; `fine` : taille d'un pixel (m) ; `slope`
// reçoit la pente du relief.
fn living_skin(tint: vec3<f32>, masks: vec4<f32>, p: vec3<f32>, fine: f32, slope: ptr<function, vec3<f32>>) -> Living {
    let look = living_row(0u);
    let grain = living_row(1u);
    var s: Living;
    var color = tint;
    let mouth = clamp(masks.x - 1.0, 0.0, 1.0);
    let lips = clamp(masks.x, 0.0, 1.0);
    let flush = living_row(3u);
    let joues = living_row(9u).w * smoothstep(0.25, 0.8, masks.y);
    // Le sang : plus dense aux oreilles, au nez, aux joues et surtout aux lèvres.
    // L'émotion en amène (honte, colère) ou en retire (peur).
    let blood = living_row(13u).w;
    let warm = max(blood, 0.0);
    let pale = max(-blood, 0.0);
    let shown_blood = masks.y * (0.45 + 1.4 * flush.w) + 1.3 * lips;
    color *= pow(flush.rgb, vec3<f32>(shown_blood * (1.0 - 0.75 * pale) + warm * (0.12 + 1.35 * masks.y) + 1.6 * joues));
    color = mix(color, vec3<f32>(dot(color, vec3<f32>(0.2126, 0.7152, 0.0722))) * vec3<f32>(1.10, 1.0, 0.88), 0.28 * pale * (1.0 - mouth));
    // Taches de rousseur : de la mélanine en plus, par petites pastilles sur le nez et les joues (0,6 à
    // 2,4 mm de large).
    let freckle = living_row(2u);
    if freckle.w > 0.0 && fine < 0.02 {
        let d = living_dots(p * 210.0 + grain.w, 0.07, 0.3, 0.35 + 0.6 * freckle.w);
        if d.w > 0.0 {
            let soft = clamp(fine * 210.0 / d.w, 0.0, 1.0);
            let spot = 1.0 - smoothstep(0.45 - 0.45 * soft, 1.0 + 0.4 * soft, length(d.xyz) / d.w);
            let where_ = (0.25 + 0.75 * smoothstep(0.05, 0.5, masks.y)) * (1.0 - lips);
            // Les plus petites sont aussi les plus pâles.
            let dark = 0.45 + 0.55 * smoothstep(0.07, 0.3, d.w);
            color *= pow(freckle.rgb, vec3<f32>(spot * where_ * dark * freckle.w));
        }
    }
    // Teint jamais uni.
    color *= 1.0 + 0.07 * (living_noise(p * 90.0 + grain.w) - 0.5) + 0.06 * (living_noise(p * 28.0) - 0.5);
    let rouge = living_row(4u);
    color = mix(color, rouge.rgb, rouge.w * smoothstep(0.35, 0.75, lips) * (1.0 - mouth));
    let shade = living_row(5u);
    color = mix(color, shade.rgb, shade.w * smoothstep(0.3, 0.9, masks.z));
    color *= 1.0 - 0.9 * living_row(8u).w * smoothstep(0.9, 1.0, masks.z);
    // Poils rasés : les racines teintent la peau.
    let beard = living_row(6u);
    let shaved = beard.w * clamp(-masks.w, 0.0, 1.0);
    color = mix(color, beard.rgb * 0.5 + 0.02, 0.45 * shaved);
    // Entre les mèches, on voit leurs racines plus que la peau du crâne.
    let covered = living_row(11u).w * smoothstep(0.0, 1.0, masks.w);
    color = mix(color, sqrt(color * beard.rgb) * 0.55, 0.85 * covered);
    // Dans la bouche : muqueuse rouge et mouillée, presque la même sous toutes les peaux.
    color = mix(color, mix(vec3<f32>(0.46, 0.17, 0.14), tint, 0.12), smoothstep(0.0, 0.45, mouth));

    let creased = living_folds(p, fine);
    color *= 1.0 - creased.w * (1.0 - lips);

    // Relief : pores (un par millimètre), et sillons qui dessinent des losanges avec l'âge.
    var bump = creased.xyz * (1.0 - lips);
    var lost = 0.0;
    let rough_part = (1.0 - lips) * (1.0 - mouth) * (1.0 - 0.6 * masks.z);
    let pores = grain.y * rough_part * (0.45 + 0.55 * masks.y);
    let shown = 1.0 - smoothstep(0.35, 1.1, fine * 900.0);
    if pores > 0.0 && shown > 0.0 {
        let d = living_dots(p * 900.0, 0.18, 0.42, 0.85);
        if d.w > 0.0 {
            let q = length(d.xyz) / d.w;
            // Creux en cloche : la pente est nulle au centre et au bord.
            bump += d.xyz / max(d.w, 1e-3) * (6.0 * (1.0 - q * q) * (1.0 - q * q) * 0.10 * pores * shown);
        }
    }
    lost += 0.004 * pores * (1.0 - shown);
    let folds = (0.25 + grain.z) * rough_part + 0.9 * lips * (1.0 - mouth);
    let plain = 1.0 - smoothstep(0.35, 1.1, fine * 420.0);
    if plain > 0.0 {
        bump += living_noise_slope(p * 420.0) * (0.16 * folds * plain);
    }
    lost += 0.005 * folds * folds * (1.0 - plain);

    // Film gras : front, nez et pommettes brillent plus que le reste.
    let oil = look.w * (0.55 + 0.45 * masks.y);
    var roughness = 0.52 - 0.2 * oil - 0.12 * lips + 0.05 * grain.z;
    // Sueur : un film d'eau, puis des gouttes.
    let sweat = grain.x * (1.0 - mouth);
    if sweat > 0.0 {
        let damp = smoothstep(1.0 - sweat, 1.4 - sweat, living_noise(p * 60.0) + 0.3 * masks.y);
        s.film = 0.75 * damp;
        let beads = 1.0 - smoothstep(0.3, 1.0, fine * 330.0);
        if sweat > 0.35 && beads > 0.0 {
            let d = living_dots(p * 330.0 + 3.0, 0.12, 0.4, 0.9 * (sweat - 0.35));
            if d.w > 0.0 {
                let q = length(d.xyz) / d.w;
                bump -= d.xyz / d.w * (0.9 * beads * (1.0 - smoothstep(0.8, 1.0, q)));
                s.film = max(s.film, beads);
            }
        }
    }
    s.film = max(s.film, max(mouth, 0.35 * lips * living_row(8u).x));
    s.film_roughness = mix(0.16, 0.08, mouth);
    let r2 = roughness * roughness;
    roughness = sqrt(sqrt(clamp(r2 * r2 + 2.0 * lost, 0.0, 1.0)));
    *slope = bump;
    s.color = clamp(color, vec3<f32>(0.0), vec3<f32>(0.95));
    s.roughness = clamp(roughness, 0.2, 1.0);
    s.f0 = SKIN_F0;
    // Le ciel n'entre pas entre les lèvres ; il n'éclaire l'intérieur que si la bouche s'ouvre.
    // Les gencives de devant (0,5) en reçoivent plus que la langue et la gorge.
    let sky = mix(0.65, 0.22, smoothstep(0.5, 0.7, mouth)) * smoothstep(0.0, 0.4, living_row(12u).x);
    s.open = mix(1.0, 0.04 + sky, smoothstep(0.0, 0.22, mouth));
    s.deep = 1.0 - mouth;
    return s;
}

// --- Œil ------------------------------------------------------------------------------------

// Longueurs en rayons du globe (12 mm) : bord et courbure de la cornée, son centre, plan de l'iris.
const EYE_LIMBUS: f32 = 0.4917;
const EYE_CORNEA: f32 = 0.65;
const EYE_CENTER: f32 = 0.4456;
const EYE_IRIS: f32 = 0.8373;
const EYE_IOR: f32 = 1.336;
const EYE_MM: f32 = 12.0;

// Œil vu depuis `v`, au point `at` (en rayons, vu de face). `n`, `t` : normale et tangente du monde.
fn living_eye(at: vec2<f32>, left: bool, open: f32, n: vec3<f32>, t: vec3<f32>, v: vec3<f32>, fine: f32) -> Living {
    var s: Living;
    let wet = living_row(8u);
    let r2 = dot(at, at);
    let r = sqrt(r2);
    let inside = r < EYE_LIMBUS;
    // Même point et même repère dans l'œil : x à droite, y en haut, z vers l'avant.
    var place = vec3<f32>(at, sqrt(max(1.0 - r2, 0.0)));
    var nl = place;
    if inside {
        nl = vec3<f32>(at, sqrt(max(EYE_CORNEA * EYE_CORNEA - r2, 0.0)));
        place.z = EYE_CENTER + nl.z;
        nl /= EYE_CORNEA;
    }
    let tl = normalize(vec3<f32>(1.0, 0.0, 0.0) - nl * nl.x + vec3<f32>(0.0, 0.0, 1e-5));
    let bl = cross(nl, tl);
    let tw = normalize(t - n * dot(n, t));
    let bw = cross(n, tw);
    let vl = tl * dot(v, tw) + bl * dot(v, bw) + nl * dot(v, n);

    // Blanc de l'œil : jamais blanc, rosé vers les coins, veiné loin de l'iris.
    var color = mix(vec3<f32>(0.70, 0.66, 0.61), vec3<f32>(0.60, 0.36, 0.30), smoothstep(0.55, 1.0, abs(at.x)) * 0.55);
    let veins = 1.0 - smoothstep(0.0, 0.9, fine * 12.0);
    if !inside && veins > 0.0 {
        let q = vec3<f32>(at * vec2<f32>(5.0, 16.0), select(3.0, 11.0, left));
        let twist = living_noise(q * 0.7) * 2.5;
        let line = abs(living_noise(vec3<f32>(at.x * 6.0, at.y * 15.0 + twist, q.z)) - 0.5);
        let vein = (1.0 - smoothstep(0.0, 0.035, line)) * smoothstep(0.55, 0.95, r) * veins;
        color *= mix(vec3<f32>(1.0), vec3<f32>(0.92, 0.45, 0.38), vein * (0.25 + 0.75 * wet.z));
    }
    color *= mix(vec3<f32>(1.0), vec3<f32>(1.0, 0.72, 0.66), wet.z * 0.6);
    var inner_l = nl;
    if inside && vl.z > 0.0 {
        // Le rayon entre dans la cornée, puis atteint le plan de l'iris.
        let d = refract(-vl, nl, 1.0 / EYE_IOR);
        let q = place.xy + d.xy * ((EYE_IRIS - place.z) / min(d.z, -1e-3));
        let rq = length(q);
        // La cornée grossit la pupille de 13 % : la mesure publiée est celle qu'on voit.
        let pupil = living_row(7u).w / (1.13 * EYE_MM);
        let edge = max(fine, 0.004);
        let across = clamp((rq - pupil) / max(0.47 - pupil, 1e-3), 0.0, 1.0);
        let turn = atan2(q.y, q.x);
        // Fibres : elles rayonnent de la pupille et se plissent quand elle s'ouvre.
        let ring = vec2<f32>(cos(turn), sin(turn));
        let seen = 1.0 - smoothstep(0.004, 0.03, fine);
        let threads = living_noise(vec3<f32>(ring * 26.0, across * 1.7 + select(0.0, 5.0, left)));
        let thin = living_noise(vec3<f32>(ring * 60.0, across * 3.0));
        let iris = select(living_row(9u).rgb, living_row(7u).rgb, left);
        var tone = iris * (0.55 + 0.9 * mix(0.5, 0.65 * threads + 0.35 * thin, seen));
        // Collerette plus chaude autour de la pupille, bord extérieur sombre.
        tone = mix(tone, tone * vec3<f32>(1.35, 1.1, 0.8) + 0.01, (1.0 - smoothstep(0.12, 0.42, across)) * 0.6);
        tone *= 1.0 - 0.75 * smoothstep(0.72, 1.0, across);
        tone *= smoothstep(pupil - edge, pupil + edge, rq);
        let white = smoothstep(EYE_LIMBUS - 0.055, EYE_LIMBUS, r);
        color = mix(tone, color * 0.75, white);
        // L'iris est un bol : la lumière venue d'un côté éclaire l'autre.
        inner_l = normalize(mix(vec3<f32>(-q * 0.9, 1.0), nl, white));
    }
    // Vers le monde.
    s.inner = tw * dot(inner_l, tl) + bw * dot(inner_l, bl) + n * dot(inner_l, nl);
    s.color = color;
    s.normal = n;
    s.roughness = mix(0.16, 0.05, clamp(wet.x + select(0.0, 0.3, inside), 0.0, 1.0));
    s.f0 = EYE_F0;
    s.open = open;
    // Trait sombre et mouillé le long des paupières.
    s.color *= 0.35 + 0.65 * smoothstep(0.0, 0.45, open);
    return s;
}

// `depth` : place dans l'arcade, 0 pour les incisives, 1 pour la dernière molaire.
fn living_teeth(p: vec3<f32>, depth: f32, fine: f32) -> Living {
    var s: Living;
    let white = living_row(8u).y;
    s.color = mix(vec3<f32>(0.52, 0.43, 0.27), vec3<f32>(0.80, 0.78, 0.72), white);
    s.color *= 0.92 + 0.12 * living_noise(p * vec3<f32>(900.0, 140.0, 900.0));
    s.roughness = 0.22;
    s.f0 = 0.05;
    // Entre des lèvres fermées, les dents ne voient pas le ciel.
    // Les joues cachent celles du fond. La lumière arrive aussi par les lèvres et les gencives, qui la
    // rougissent.
    let gap = smoothstep(0.0, 0.35, living_row(12u).x);
    s.open = (0.10 + 0.80 * gap) * mix(1.0, 0.10, depth);
    s.color *= mix(vec3<f32>(1.10, 0.72, 0.60), vec3<f32>(1.14, 0.96, 0.82), gap * (1.0 - 0.6 * depth));
    return s;
}

// Matériau d'une matière vivante vue depuis `v` : reflet `f0`, diffus sans relief.
fn living_view(color: vec3<f32>, f0: f32, roughness: f32, n_dot_v: f32) -> BrdfView {
    var m = brdf_view(color, 0.0, roughness, n_dot_v);
    let e = brdf_energy(m.n_dot_v, m.roughness);
    m.f0 = vec3<f32>(f0);
    m.multi = vec3<f32>(0.0);
    m.specular_albedo = vec3<f32>(f0 * e.x + (1.0 - f0) * e.y);
    m.relief = vec3<f32>(0.0, 1.0, 0.0);
    return m;
}

// --- Peau : étalement --------------------------------------------------------------------------

fn living_burley_shape(albedo: vec3<f32>) -> vec3<f32> {
    let d = albedo - 0.33;
    let d2 = d * d;
    return 3.5 + 100.0 * d2 * d2;
}

fn living_single_albedo(albedo: vec3<f32>) -> vec3<f32> {
    let a = clamp(albedo, vec3<f32>(0.0), vec3<f32>(0.999));
    return 1.0 - exp(-a * (4.94138 + a * (-3.03446 + a * (12.62184 + a * (-21.5219 + 15.34981 * a)))));
}

// Libre parcours en distances de diffusion : κ = tanh(κ/α).
fn living_free_path(alpha: vec3<f32>) -> vec3<f32> {
    let a = clamp(alpha, vec3<f32>(1e-3), vec3<f32>(0.9999));
    var k = min(sqrt(3.0 * (1.0 - a)), vec3<f32>(1.0));
    for (var i = 0; i < 5; i++) {
        let t = tanh(k / a);
        k -= (k - t) / (1.0 - (1.0 - t * t) / a);
    }
    return clamp(k, vec3<f32>(1e-3), vec3<f32>(1.0));
}

// Ce qu'une peau courbée rend de plus qu'une peau plate (`bend` : 1/m, positif sur une bosse) :
// la lumière y ressort plus vite. Ajusté sur des marches au hasard dans des boules et autour d'elles.
fn living_bent(bend: f32, spread: vec3<f32>, albedo: vec3<f32>) -> vec3<f32> {
    let x = clamp(bend * spread, vec3<f32>(-0.3), vec3<f32>(0.36));
    let hollow = 1.35 * (1.0 - albedo) * (1.0 + x);
    // Une peau foncée absorbe ce qui voyage : ressortir plus tôt lui profite bien plus.
    let bump = 1.453 * (1.0 - albedo) + x * (0.56 / max(albedo, vec3<f32>(0.04)) - 1.0);
    return 1.0 + x * select(bump, hollow, x < vec3<f32>(0.0));
}

// Part de la lumière reçue au dos d'une lame d'épaisseur `depth` (m) qui ressort devant.
// `free` : `living_free_path(living_single_albedo(albedo))`, le même à toutes les épaisseurs.
fn living_through(depth: f32, spread: vec3<f32>, albedo: vec3<f32>, free: vec3<f32>) -> vec3<f32> {
    let t = min(depth / spread, vec3<f32>(30.0));
    return sinh(1.3333333 * free) / sinh(t + 1.4208 * free) * exp(-0.36 * t * exp(-albedo / 0.095));
}

// --- Cheveu ----------------------------------------------------------------------------------

const FIBER_IOR: f32 = 1.55;

fn fiber_log_bessel(x: f32) -> f32 {
    // Approximation d'Abramowitz et Stegun (9.8.1 et 9.8.2), en logarithme.
    if x < 3.75 {
        let t = (x / 3.75) * (x / 3.75);
        return log(1.0 + t * (3.5156229 + t * (3.0899424 + t * (1.2067492 + t * (0.2659732 + t * (0.0360768 + t * 0.0045813))))));
    }
    let t = 3.75 / x;
    return x - 0.5 * log(x) + log(0.39894228 + t * (0.01328592 + t * (0.00225319 + t * (-0.00157565 + t * (0.00916281
        + t * (-0.02057706 + t * (0.02635537 + t * (-0.01647633 + t * 0.00392377))))))));
}

// Répartition le long du cheveu (d'Eon et coll. 2011).
fn fiber_along(cos_i: f32, cos_o: f32, sin_i: f32, sin_o: f32, v: f32) -> f32 {
    let a = cos_i * cos_o / v;
    let b = sin_i * sin_o / v;
    // 1 / (2 v sinh(1/v)), en logarithme : 1/v dépasse 50.
    let norm = -1.0 / v - log(v * (1.0 - exp(-2.0 / v)));
    return exp(fiber_log_bessel(a) - b + norm);
}

fn fiber_logistic(x: f32, s: f32) -> f32 {
    let e = exp(-abs(x) / s);
    return e / (s * (1.0 + e) * (1.0 + e));
}

fn fiber_wrap(x: f32) -> f32 {
    return x - 2.0 * LIVING_PI * round(x / (2.0 * LIVING_PI));
}

struct Fiber {
    absorption: vec3<f32>,
    // Largeur du premier reflet (écart type du demi-angle), inclinaison des écailles.
    width: f32,
    tilt: f32,
    // Largeur autour du cheveu (échelle de la loi logistique).
    around: f32,
};

// `dark` : 0 pour les cheveux, 0,5 pour les sourcils, 1 pour les cils, chargés de plus de pigment.
fn living_fiber(dark: f32) -> Fiber {
    let a = living_row(10u);
    let b = living_row(11u);
    let r = b.y;
    let r2 = r * r;
    let r4 = r2 * r2;
    let r8 = r4 * r4;
    let r22 = r8 * r8 * r4 * r2;
    return Fiber(a.rgb * (1.0 + 3.0 * dark), a.w, b.x, 0.62665707 * (0.265 * r + 1.194 * r2 + 5.372 * r22));
}

// Part de chaque chemin (R, TT, TRT, suite) pour une fibre touchée à `h` de son axe.
fn fiber_shares(f: Fiber, sin_o: f32, cos_o: f32, h: f32) -> array<vec3<f32>, 4> {
    let sin_t = sin_o / FIBER_IOR;
    let cos_t = sqrt(max(1.0 - sin_t * sin_t, 1e-6));
    let sin_g = h * max(cos_o, 1e-4) / sqrt(FIBER_IOR * FIBER_IOR - sin_o * sin_o);
    let cos_g = sqrt(max(1.0 - sin_g * sin_g, 0.0));
    let c = clamp(cos_o * sqrt(max(1.0 - h * h, 0.0)), 0.0, 1.0);
    let ct = sqrt(max(1.0 - (1.0 - c * c) / (FIBER_IOR * FIBER_IOR), 0.0));
    let p = (FIBER_IOR * c - ct) / (FIBER_IOR * c + ct);
    let q = (c - FIBER_IOR * ct) / (c + FIBER_IOR * ct);
    let fr = 0.5 * (p * p + q * q);
    let t = exp(-f.absorption * (2.0 * cos_g / cos_t));
    let tt = (1.0 - fr) * (1.0 - fr) * t;
    let trt = tt * t * fr;
    return array<vec3<f32>, 4>(vec3<f32>(fr), tt, trt, trt * fr * t / max(1.0 - t * fr, vec3<f32>(1e-4)));
}

// Décalage des écailles (sinus, cosinus de l'angle entier) et variance le long, par chemin.
fn fiber_lobe(f: Fiber, p: u32) -> vec3<f32> {
    let first = 4.0 * f.width * f.width;
    switch p {
        case 0u: { return vec3<f32>(sin(2.0 * f.tilt), cos(2.0 * f.tilt), first); }
        case 1u: { return vec3<f32>(sin(-f.tilt), cos(f.tilt), 0.25 * first); }
        case 2u: { return vec3<f32>(sin(-3.0 * f.tilt), cos(3.0 * f.tilt), 4.0 * first); }
        default: { return vec3<f32>(0.0, 1.0, 4.0 * first); }
    }
}

// Lumière renvoyée vers `o` pour une lumière venue de `i` (monde, vers l'œil et vers la lumière) ;
// `x` le long du cheveu vers la pointe, `y` et `z` en travers. Cosinus compris.
fn fiber_eval(f: Fiber, x: vec3<f32>, y: vec3<f32>, z: vec3<f32>, h: f32, o: vec3<f32>, i: vec3<f32>) -> vec3<f32> {
    let sin_o = clamp(dot(o, x), -1.0, 1.0);
    let sin_i = clamp(dot(i, x), -1.0, 1.0);
    let cos_o = sqrt(max(1.0 - sin_o * sin_o, 0.0));
    let cos_i = sqrt(max(1.0 - sin_i * sin_i, 0.0));
    let phi = atan2(dot(i, z), dot(i, y)) - atan2(dot(o, z), dot(o, y));
    let gamma_o = asin(clamp(h, -1.0, 1.0));
    let gamma_t = asin(clamp(h * max(cos_o, 1e-4) / sqrt(FIBER_IOR * FIBER_IOR - sin_o * sin_o), -1.0, 1.0));
    let shares = fiber_shares(f, sin_o, cos_o, h);
    let inside = 2.0 / (1.0 + exp(-LIVING_PI / f.around)) - 1.0;
    var sum = vec3<f32>(0.0);
    for (var p = 0u; p < 4u; p++) {
        let lobe = fiber_lobe(f, p);
        let sin_p = sin_o * lobe.y + cos_o * lobe.x;
        let cos_p = abs(cos_o * lobe.y - sin_o * lobe.x);
        var around = 0.5 / LIVING_PI;
        if p < 3u {
            let center = f32(p) * (2.0 * gamma_t + LIVING_PI) - 2.0 * gamma_o;
            around = fiber_logistic(fiber_wrap(phi - center), f.around) / inside;
        }
        sum += shares[p] * (fiber_along(cos_i, cos_p, sin_i, sin_p, lobe.z) * around);
    }
    return sum;
}
