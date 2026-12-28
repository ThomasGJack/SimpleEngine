// Anticrénelage temporel et upscaling temporel (TAAU, phase 96).
//
// La passe tourne à la taille de sortie du post-traitement (`post.post_size`), qui vaut la
// résolution interne (TAA classique) ou la taille de l'écran (TAAU : la scène est rendue
// plus petite et l'historique accumule les détails des positions décalées de chaque image).
//
// - Image courante (src) reconstruite autour du point visé : les 3×3 échantillons voisins,
//   replacés à leur position sans gigue, pondérés par une gaussienne (≈ Blackman-Harris)
//   mesurée en pixels de sortie.
// - Historique (aux1) relu à la position de l'image précédente (profondeur la plus proche du
//   voisinage, pour suivre les bords des objets), filtré en Catmull-Rom (net, sans flou).
// - Historique ramené vers la boîte de variance du voisinage en YCoCg (pas de traînées).
// - Mélange pondéré par la luminance (moins de scintillement sur les reflets forts) ; le
//   poids de l'image courante suit la proximité de son échantillon le plus proche.

fn rgb_to_ycocg(c: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(
        0.25 * c.r + 0.5 * c.g + 0.25 * c.b,
        0.5 * c.r - 0.5 * c.b,
        -0.25 * c.r + 0.5 * c.g - 0.25 * c.b,
    );
}

fn ycocg_to_rgb(c: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(c.x + c.y - c.z, c.x + c.z, c.x - c.y - c.z);
}

// Historique en Catmull-Rom avec 5 lectures bilinéaires (coins négligés).
fn history_catmull_rom(uv: vec2<f32>) -> vec3<f32> {
    let dims = post.post_size.xy;
    let p = uv * dims;
    // Vue qui n'a pas bougé : le filtre rendrait ce pixel seul, une lecture suffit.
    let own = floor(p);
    if all(abs(p - own - 0.5) < vec2<f32>(0.004)) {
        return max(textureLoad(aux1_tex, vec2<i32>(own), 0).rgb, vec3<f32>(0.0));
    }
    let c1 = floor(p - 0.5) + 0.5;
    let f = p - c1;
    let w0 = f * (-0.5 + f * (1.0 - 0.5 * f));
    let w1 = 1.0 + f * f * (-2.5 + 1.5 * f);
    let w2 = f * (0.5 + f * (2.0 - 1.5 * f));
    let w3 = f * f * (-0.5 + 0.5 * f);
    let w12 = w1 + w2;
    let o12 = w2 / w12;
    let t0 = (c1 - 1.0) * post.post_size.zw;
    let t3 = (c1 + 2.0) * post.post_size.zw;
    let t12 = (c1 + o12) * post.post_size.zw;
    var sum = textureSampleLevel(aux1_tex, lin_sampler, vec2<f32>(t12.x, t0.y), 0.0).rgb * (w12.x * w0.y);
    sum += textureSampleLevel(aux1_tex, lin_sampler, vec2<f32>(t0.x, t12.y), 0.0).rgb * (w0.x * w12.y);
    sum += textureSampleLevel(aux1_tex, lin_sampler, vec2<f32>(t12.x, t12.y), 0.0).rgb * (w12.x * w12.y);
    sum += textureSampleLevel(aux1_tex, lin_sampler, vec2<f32>(t3.x, t12.y), 0.0).rgb * (w3.x * w12.y);
    sum += textureSampleLevel(aux1_tex, lin_sampler, vec2<f32>(t12.x, t3.y), 0.0).rgb * (w12.x * w3.y);
    let total = w12.x * w0.y + w0.x * w12.y + w12.x * w12.y + w3.x * w12.y + w12.x * w3.y;
    return max(sum / total, vec3<f32>(0.0));
}

// Un point très lumineux pèse moins : il scintille moins, mais perd de sa lumière. Pas avec la
// lumière des rayons (phase 121) : le halo d'un lampadaire s'assombrissait de 15 à 30 % dès que la
// caméra bougeait, et revenait à l'arrêt.
fn tone_weight(c: vec3<f32>) -> f32 {
    return select(1.0 / (1.0 + luma(c) / post.grading_highlights.w), 1.0, post.exposure2.w != 0.0);
}

// Arrondi au hasard, juste en moyenne, vers une valeur que l'historique à 16 bits sait ranger. Le GPU
// arrondit toujours dans le même sens : répétée à chaque image, cette perte minuscule assombrissait
// peu à peu une vue immobile (1,3 % en une seconde). En mouvement, l'historique oublie avant.
fn round_fairly(c: vec3<f32>, at: vec2<f32>) -> vec3<f32> {
    let step = exp2(max(floor(log2(max(c, vec3<f32>(1e-9)))), vec3<f32>(-14.0)) - 10.0);
    // Mélange pcg3d.
    var h = vec3<u32>(vec2<u32>(at), u32(post.frame.z)) * 1664525u + 1013904223u;
    h += h.yzx * h.zxy;
    h ^= h >> vec3<u32>(16u);
    h += h.yzx * h.zxy;
    let dice = vec3<f32>(h >> vec3<u32>(8u)) / 16777216.0;
    return floor(c / step + dice) * step;
}

// Ramène `h` vers le centre de la boîte [lo, hi] (au lieu d'écrêter chaque canal).
fn clip_to_box(h: vec3<f32>, lo: vec3<f32>, hi: vec3<f32>) -> vec3<f32> {
    let center = 0.5 * (hi + lo);
    let extent = 0.5 * (hi - lo) + 1e-4;
    let offset = h - center;
    let ratio = abs(offset / extent);
    let m = max(ratio.x, max(ratio.y, ratio.z));
    if m > 1.0 {
        return center + offset / m;
    }
    return h;
}

fn load_clamped(tex: texture_2d<f32>, texel: vec2<i32>) -> vec2<f32> {
    let last = vec2<i32>(textureDimensions(tex)) - vec2<i32>(1);
    return textureLoad(tex, clamp(texel, vec2<i32>(0), last), 0).xy;
}

// Phase 124 : 1 si l'historique en `prev` montre autre chose que ce point : le décor qu'un
// objet vient de découvrir, ou un objet qui arrive. Reconnu à la vitesse de l'image
// précédente (aux3), différente de celle d'ici (`own`). Sans cela, l'objet laisse derrière
// lui une traînée que la boîte de variance ne retire qu'en partie.
fn revealed(own: vec2<f32>, prev: vec2<f32>, in_size: vec2<f32>) -> f32 {
    let texel = vec2<i32>(floor(prev * in_size));
    let speed = length(own * post.post_size.xy);
    var nearest = 1e9;
    var fastest = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let past = load_clamped(aux3_tex, texel + vec2<i32>(x, y));
            nearest = min(nearest, length((past - own) * post.post_size.xy));
            fastest = max(fastest, length(past * post.post_size.xy));
        }
    }
    if speed < 0.1 {
        return smoothstep(0.25, 1.0, fastest);
    }
    // Un objet qui accélère garde son historique.
    return smoothstep(1.0, 3.0, nearest - 0.5 * speed);
}

@fragment
fn fs_taa(in: FsIn) -> @location(0) vec4<f32> {
    let in_dims = vec2<i32>(textureDimensions(src_tex));
    let in_size = vec2<f32>(in_dims);
    // Point visé (UV sans gigue), puis sa position dans la grille de l'image interne : la
    // gigue a décalé la géométrie de `jitter` (en UV), donc le pixel interne qui voit ce
    // point est décalé d'autant.
    let target_uv = in.uv;
    let p = (target_uv + post.jitter.xy) * in_size - 0.5;
    let center = vec2<i32>(round(p));
    let out_per_in = post.post_size.xy / in_size;

    var sum = vec3<f32>(0.0);
    var total = 0.0;
    var best = 0.0;
    var alpha = 1.0;
    var m1 = vec3<f32>(0.0);
    var m2 = vec3<f32>(0.0);
    var closest = 1.0;
    var closest_texel = center;
    var own_sample = vec3<f32>(0.0);
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let texel = clamp(center + vec2<i32>(x, y), vec2<i32>(0), in_dims - vec2<i32>(1));
            let c = textureLoad(src_tex, texel, 0);
            let rgb = max(c.rgb, vec3<f32>(0.0));
            // Distance (en pixels de sortie) entre l'échantillon et le point visé : le noyau
            // garde la finesse de la sortie, l'historique comble les trous entre images.
            let d = (vec2<f32>(texel) - p) * out_per_in;
            let w = exp(-2.29 * dot(d, d));
            // Poids « tonemappé » : un pixel très lumineux ne domine pas la moyenne.
            let tw = w * tone_weight(rgb);
            sum += rgb * tw;
            total += tw;
            if w > best {
                best = w;
                alpha = c.a;
                own_sample = rgb;
            }
            let y_c = rgb_to_ycocg(rgb);
            m1 += y_c;
            m2 += y_c * y_c;
            let tuv = (vec2<f32>(texel) + 0.5) / in_size - post.jitter.xy;
            let z = depth_at(tuv);
            if z < closest {
                closest = z;
                closest_texel = texel;
            }
        }
    }
    let current = sum / max(total, 1e-5);
    if post.frame.w > 0.5 {
        return vec4<f32>(current, alpha);
    }

    // Reprojection par la profondeur la plus proche (bords nets des objets en mouvement).
    // Phase 124 : un objet qui bouge ajoute son propre déplacement à celui de la caméra.
    let own = load_clamped(aux2_tex, closest_texel);
    let prev = previous_uv(target_uv, closest) - own;
    if any(prev < vec2<f32>(0.0)) || any(prev > vec2<f32>(1.0)) {
        return vec4<f32>(current, alpha);
    }
    let mean = m1 / 9.0;
    let sigma = sqrt(max(m2 / 9.0 - mean * mean, vec3<f32>(0.0)));
    // Phase 121 : ni la vue, ni les objets ne changent, et la lumière vient des rayons.
    if post.exposure2.w > -1.0 && post.exposure2.w != 0.0 {
        // Sur un contour, l'échantillon le plus proche seul : la gigue le promène dans tout le pixel,
        // et leur moyenne couvre exactement ce pixel. Le noyau, plus large, faisait déborder le côté
        // clair sur le côté sombre. Ailleurs, il efface du grain sans rien flouter. Scène rendue plus
        // petite : il comble les trous, on le garde partout.
        var kept = textureSampleLevel(aux1_tex, lin_sampler, target_uv, 0.0).rgb;
        let contrast = sigma.x / max(mean.x, 1e-4);
        let edge = smoothstep(0.05, 0.2, contrast) * f32(max(out_per_in.x, out_per_in.y) < 1.01);
        let now = mix(current, own_sample, edge);
        if post.exposure2.w < 0.0 {
            // Le soleil ou le ciel change : l'historique reste dans ce que montrent les voisins, un
            // éclair ou un nuage qui passe se voit tout de suite.
            kept = max(ycocg_to_rgb(clip_to_box(rgb_to_ycocg(kept), mean - 1.75 * sigma, mean + 1.75 * sigma)), vec3<f32>(0.0));
        }
        // Rien ne change : vraie moyenne des images, comme la référence, sans historique à corriger.
        return vec4<f32>(round_fairly(mix(kept, now, abs(post.exposure2.w)), in.pos.xy), alpha);
    }
    // Boîte large au repos (les détails plus fins qu'un pixel interne, vus une image sur
    // deux, restent), serrée dès que l'image bouge (pas de fantômes).
    let motion_px = length((prev - target_uv) * post.post_size.xy);
    let gamma = mix(1.75, 1.0, clamp(motion_px / 2.0, 0.0, 1.0));
    let history_y = clip_to_box(
        rgb_to_ycocg(history_catmull_rom(prev)),
        mean - sigma * gamma,
        mean + sigma * gamma,
    );
    let history = max(ycocg_to_rgb(history_y), vec3<f32>(0.0));

    // Poids de l'image courante : un échantillon pile sur le point compte plein, un point
    // entre deux échantillons (TAAU) garde surtout l'historique.
    let base = clamp(0.1 * best / 0.95, 0.03, 0.1);
    var blend = clamp(base + motion_px * 0.015, base, 0.5);
    blend = mix(blend, 1.0, revealed(own, prev, in_size));
    let wc = blend * tone_weight(current);
    let wh = (1.0 - blend) * tone_weight(history);
    return vec4<f32>((current * wc + history * wh) / (wc + wh), alpha);
}
