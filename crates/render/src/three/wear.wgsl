// Usure des objets (phase 206), commune à l'image tramée (`pbr.wgsl`) et aux rayons
// (`reference/trace.wgsl`). Chacun fournit `wear_row(row)`, la ligne `row` des cartes d'usure, et
// les bruits et `Surface` du moteur.

// Gouttes d'une éclaboussure : au plus une par case de `1 / cells` mètre, à bord net, présente avec
// la chance `chance` (0 à 1). Chacune tient dans sa case : une seule lecture suffit.
fn splash_drops(p: vec3<f32>, cells: f32, chance: f32) -> f32 {
    // Le contour ondule un peu : une goutte de boue n'est pas un disque.
    let q = p * cells + 0.35 * (vec3<f32>(se_noise(p * cells * 1.7), se_noise(p * cells * 1.7 + vec3<f32>(5.3)), se_noise(p * cells * 1.7 + vec3<f32>(9.7))) - vec3<f32>(0.5));
    let cell = floor(q);
    let pick = se_hash(cell);
    // Beaucoup de petites gouttes, peu de grosses.
    let size = se_hash(cell + vec3<f32>(17.0, 3.0, 29.0));
    let radius = mix(0.13, 0.42, size * size * size);
    let room = 0.48 - radius;
    let center = vec3<f32>(0.5) + room * (2.0 * vec3<f32>(se_hash(cell + vec3<f32>(1.0, 7.0, 13.0)), se_hash(cell + vec3<f32>(23.0, 5.0, 2.0)), se_hash(cell + vec3<f32>(11.0, 31.0, 19.0))) - vec3<f32>(1.0));
    let d = distance(fract(q), center);
    return step(pick, chance) * (1.0 - smoothstep(radius * 0.72, radius, d));
}

// Pose une matière mate sur la part `k` d'une surface. Le reflet coloré d'un métal et la couleur
// mate de la couche s'ajoutent, chacun selon sa part : mélanger couleur et métal séparément
// donnerait à une boue mince sur une peinture métallisée la couleur de la rouille.
// Un verre propre n'a pas de couleur mate : seule compte sa part déjà opaque.
fn cover_matte(s: ptr<function, Surface>, color: vec3<f32>, roughness: f32, k: f32) {
    let old = (*s).base_color.rgb;
    let shiny = old * (*s).metallic * (1.0 - k);
    let solid = clamp((*s).opacity, 0.0, 1.0) * (1.0 - k);
    let matte = (old * (1.0 - (*s).metallic) * solid + color * k) / max(solid + k, 1e-4);
    let sum = shiny + matte;
    let luma = vec3<f32>(0.2126, 0.7152, 0.0722);
    (*s).base_color = vec4<f32>(sum, (*s).base_color.a);
    (*s).metallic = clamp(dot(shiny, luma) / max(dot(sum, luma), 1e-5), 0.0, 1.0);
    (*s).roughness = mix((*s).roughness, roughness, k);
    (*s).opacity = solid + k;
}

// Usure (phase 206) : carte de l'objet, onze entrées par place après l'entrée 0 (voir wear.rs).
// 0 : coin bas de la boîte, nombre de rayures ; 1 : inverse de sa taille, mètres par unité ;
// 2 : couleur de la corrosion, peint ; 3 : matière sous la peinture, peinture ternie ;
// 4 : couleur de la boue, coulures ; 5 à 52 : 96 cases, deux par vec4 ; 53 à 76 : rayures.
struct WornCell {
    // Peinture partie, corrosion, poussière.
    a: vec3<f32>,
    // Boue, lustre.
    b: vec2<f32>,
};

fn worn_cell(first: u32, face: u32, at: vec2<u32>) -> WornCell {
    let i = face * 16u + min(at.y, 3u) * 4u + min(at.x, 3u);
    let row = wear_row(first + 5u + i / 2u);
    let pair = select(row.xy, row.zw, (i & 1u) == 1u);
    let a = u32(pair.x + 0.5);
    let b = u32(pair.y + 0.5);
    return WornCell(
        vec3<f32>(f32(a & 255u), f32((a >> 8u) & 255u), f32(a >> 16u)) / 255.0,
        vec2<f32>(f32(b & 255u), f32((b >> 8u) & 255u)) / 255.0,
    );
}

// Case adoucie : `uv` de 0 à 1 sur la face.
fn worn_at(first: u32, face: u32, uv: vec2<f32>) -> WornCell {
    let t = clamp(uv * 4.0 - 0.5, vec2<f32>(0.0), vec2<f32>(3.0));
    let c = vec2<u32>(t);
    let f = smoothstep(vec2<f32>(0.0), vec2<f32>(1.0), t - vec2<f32>(c));
    let p = worn_cell(first, face, c);
    let q = worn_cell(first, face, c + vec2<u32>(1u, 0u));
    let r = worn_cell(first, face, c + vec2<u32>(0u, 1u));
    let s = worn_cell(first, face, c + vec2<u32>(1u, 1u));
    return WornCell(
        mix(mix(p.a, q.a, f.x), mix(r.a, s.a, f.x), f.y),
        mix(mix(p.b, q.b, f.x), mix(r.b, s.b, f.x), f.y),
    );
}

// Taches qui couvrent la part `share` de la surface, là où le bruit `noise` (de moyenne 0,5) est
// le plus haut. De loin (`blur` 1), les taches se fondent en leur moyenne.
fn worn_patches(share: f32, noise: f32, soft: f32, blur: f32) -> f32 {
    let c = clamp(share, 0.0, 1.0);
    let edge = 0.5 - 0.1 * log(max(c, 1e-4) / max(1.0 - c, 1e-4));
    let sharp = smoothstep(edge - soft, edge + soft, noise) * step(0.004, c);
    return mix(sharp, c, blur);
}

// `face` : normale de la face, vers l'œil, dans le repère de l'objet ; `up` : hauteur de la normale
// du monde ; `grain` : taille du pixel sur la surface (m) ; `curv` : courbure à l'écran ; `soils` :
// vitre ou pneu, qui se salit seulement. Renvoie le vernis qui reste.
fn apply_wear(s: ptr<function, Surface>, slot: u32, p: vec3<f32>, face: vec3<f32>, up: f32, grain: f32, curv: f32, below: f32, soils: bool) -> f32 {
    let first = 77u * slot;
    let low = wear_row(first);
    let inverse = wear_row(first + 1u);
    let tarnish = wear_row(first + 2u);
    let under = wear_row(first + 3u);
    let mud = wear_row(first + 4u);
    let part = clamp((p - low.xyz) * inverse.xyz, vec3<f32>(0.0), vec3<f32>(1.0));
    // Mètres, pour que les taches aient leur vraie taille sur un objet agrandi.
    let q = (p - low.xyz) * inverse.w;
    // Ce qui regarde vers le dedans (sièges, planchers, murs d'une pièce) reste propre.
    let outside = smoothstep(-0.05, 0.15, dot(face, 2.0 * part - 1.0));

    // Trois faces de la boîte, chacune selon ce que la surface lui montre.
    var w = face * face;
    w = w * w;
    w /= max(w.x + w.y + w.z, 1e-6);
    var cell = WornCell(vec3<f32>(0.0), vec2<f32>(0.0));
    var sides = array<vec2<f32>, 3>(part.zy, part.xz, part.xy);
    for (var k = 0u; k < 3u; k++) {
        if w[k] > 0.03 {
            let c = worn_at(first, 2u * k + select(0u, 1u, face[k] > 0.0), sides[k]);
            cell.a += c.a * w[k];
            cell.b += c.b * w[k];
        }
    }

    let painted = tarnish.w > 0.5 && !soils;
    var coat = below;
    let blur = smoothstep(0.004, 0.05, grain);
    // De loin, ou dans un rebond de lumière, chaque dessin vaut sa moyenne : rien à calculer.
    let near = blur < 1.0;
    var coarse = 0.5;
    var fine = 0.5;
    var grit = 0.5;
    var scale = 0.5;
    if near {
        coarse = mix(se_fbm(q * 5.3 + vec3<f32>(4.7)), 0.5, blur);
        // Un grain plus petit que le pixel ne ferait que scintiller.
        let fine_fade = smoothstep(0.004, 0.014, grain);
        if fine_fade < 1.0 {
            fine = mix(se_noise(q * 61.0), 0.5, fine_fade);
        }
        let grit_fade = smoothstep(0.0012, 0.004, grain);
        if grit_fade < 1.0 {
            grit = mix(se_noise(q * 210.0), 0.5, grit_fade);
        }
        if cell.a.y > 0.004 || cell.b.x > 0.004 {
            scale = mix(se_fbm(q * 13.0 + vec3<f32>(9.1)), 0.5, blur);
        }
    }
    let edges = clamp(curv, 0.0, 1.0);
    if painted {
        // Peinture cuite par le soleil : plus pâle, plus mate, sans vernis.
        let old = under.w * outside;
        let luma = dot((*s).base_color.rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
        let pale = mix((*s).base_color.rgb, vec3<f32>(luma * 0.85 + 0.06), 0.4 * old * (0.7 + 0.6 * coarse));
        (*s).base_color = vec4<f32>(pale, (*s).base_color.a);
        (*s).roughness = mix((*s).roughness, 0.62, old * 0.8);
        coat *= 1.0 - 0.85 * old;
    } else if !soils {
        // Le lustre des mains et des pas.
        let k = cell.b.y * (1.0 - cell.a.z);
        (*s).roughness *= 1.0 - 0.55 * k;
        (*s).base_color = vec4<f32>((*s).base_color.rgb * (1.0 - 0.12 * k), (*s).base_color.a);
    }

    // Peinture partie, d'abord sur les arêtes, puis corrosion de ce qui est nu.
    var bare = select(1.0, 0.0, soils);
    if painted {
        bare = outside * worn_patches(cell.a.x, 0.75 * coarse + 0.25 * fine + 0.16 * edges, 0.025, blur);
        (*s).base_color = vec4<f32>(mix((*s).base_color.rgb, under.rgb, bare), (*s).base_color.a);
        (*s).metallic = mix((*s).metallic, 0.9, bare);
        (*s).roughness = mix((*s).roughness, 0.45, bare);
        coat *= 1.0 - bare;
    }
    // La rouille ronge par plaques ; l'oxyde d'un aluminium ou d'un cuivre le voile sans s'écailler.
    let soft = select(0.09, 0.35, mud.w == 0.0);
    let rot = bare * worn_patches(cell.a.y, 0.6 * scale + 0.4 * fine, soft, blur);
    // Croûte sombre, poudre claire au bord des taches.
    let tone = 0.55 + 0.9 * scale * (0.6 + 0.8 * grit) + 0.5 * (1.0 - smoothstep(0.3, 1.0, rot));
    var crust = tarnish.rgb * tone;
    if mud.w < 0.0 {
        // Bois grisé : le soleil lui prend sa couleur, pas son veinage, et ses fibres se creusent.
        let grey = dot((*s).base_color.rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
        crust = tarnish.rgb * clamp(0.25 + 1.6 * grey, 0.3, 1.7) * (0.82 + 0.36 * coarse) * (0.9 + 0.2 * grit);
    }
    (*s).base_color = vec4<f32>(mix((*s).base_color.rgb, crust, rot), (*s).base_color.a);
    (*s).metallic = mix((*s).metallic, 0.03, rot);
    (*s).roughness = mix((*s).roughness, 0.93, rot);

    // Coulures sous les taches, sur ce qui est debout : l'eau emporte la rouille vers le bas.
    let wall = 1.0 - smoothstep(0.35, 0.75, abs(up));
    let source = cell.a.x * cell.a.y * max(mud.w, 0.0) * wall * outside;
    if source > 0.004 && painted {
        var line = 0.5;
        if near {
            let thread = vec3<f32>(q.x * 23.0, q.y * 0.7, q.z * 23.0);
            line = 0.65 * se_noise(thread) + 0.35 * se_noise(thread * 2.03 + vec3<f32>(1.7, 9.2, 3.1));
        }
        let run = worn_patches(0.7 * source, line, 0.12, blur) * (1.0 - bare) * (0.35 + 0.4 * coarse);
        (*s).base_color = vec4<f32>(mix((*s).base_color.rgb, tarnish.rgb * 1.5, run), (*s).base_color.a);
        (*s).metallic *= 1.0 - run;
        (*s).roughness = mix((*s).roughness, 0.75, run);
        coat *= 1.0 - run;
    }

    // Rayures : la distance se mesure à plat sur leur face, et un trait plus fin que le pixel
    // n'en couvre que sa part.
    let count = select(u32(low.w + 0.5), 0u, soils || !near);
    for (var i = 0u; i < min(count, 12u); i++) {
        let a = wear_row(first + 53u + 2u * i);
        let b = wear_row(first + 54u + 2u * i);
        let kind = u32(b.w);
        let axis = kind & 3u;
        if w[min(axis, 2u)] < 0.2 {
            continue;
        }
        var flat_out = vec3<f32>(1.0);
        flat_out[min(axis, 2u)] = 0.0;
        let gap = p - a.xyz;
        let deep = (gap * inverse.xyz)[min(axis, 2u)];
        let line = (b.xyz - a.xyz) * flat_out;
        let to = gap * flat_out;
        let long = max(dot(line, line), 1e-8);
        let t = clamp(dot(to, line) / long, 0.0, 1.0);
        // La plupart des pixels sont loin du trait : rien d'autre à calculer pour eux.
        let reach = 0.0021 + 0.75 * a.w + 0.5 * grain;
        let off = (to - line * t) * inverse.w;
        if dot(off, off) > reach * reach {
            continue;
        }
        // La main tremble : quelques millimètres d'écart le long du trait.
        let along = t * sqrt(long) * inverse.w;
        let shake = 0.004 * (se_noise(vec3<f32>(along * 9.0, f32(i) * 7.3, 0.5)) - 0.5);
        // Écart signé en travers du trait, pour que le tremblement le déplace sans le dédoubler.
        var normal = vec3<f32>(0.0);
        normal[min(axis, 2u)] = 1.0;
        let across = dot(cross(normal, line), to) / sqrt(long) * inverse.w;
        let past = (dot(to, line) / long - t) * sqrt(long) * inverse.w;
        let d = length(vec2<f32>(across + shake, past));
        let width = a.w * (0.55 + 0.9 * se_noise(vec3<f32>(along * 60.0, f32(i), 2.5)));
        let share = min(width / max(grain, 1e-6), 1.0);
        let k = clamp((0.5 * (width + grain) - d) / max(grain, 1e-6), 0.0, share)
            * step(abs(deep), 0.3) * smoothstep(0.0, 0.06, min(t, 1.0 - t) + 0.01);
        if k <= 0.0 {
            continue;
        }
        let through = (kind & 4u) != 0u;
        let rusty = fract(b.w);
        // Vernis éraflé : blanchâtre. Métal : à vif, puis rouillé.
        // Sur une surface nue, le sillon se voit parce qu'il ne renvoie plus la lumière droit.
        let raw = select((*s).base_color.rgb * 0.3, under.rgb, painted);
        let metal = mix(raw, tarnish.rgb, rusty);
        let shown = select(mix((*s).base_color.rgb, vec3<f32>(0.6), 0.55), metal, through);
        (*s).base_color = vec4<f32>(mix((*s).base_color.rgb, shown, k), (*s).base_color.a);
        (*s).metallic = mix((*s).metallic, select((*s).metallic, 0.9 * (1.0 - rusty), through), k);
        (*s).roughness = mix((*s).roughness, 0.5 + 0.4 * rusty, k);
        (*s).opacity = max((*s).opacity, 0.7 * k);
        coat *= 1.0 - k;
    }

    // Poussière : voile mat, plus épais dans les creux que sur les arêtes.
    let veil = clamp(cell.a.z * outside * (0.8 + 0.4 * coarse) * (1.0 - 0.35 * edges), 0.0, 0.97);
    cover_matte(s, vec3<f32>(0.36, 0.31, 0.245) * (0.9 + 0.2 * fine), 0.95, veil);
    coat *= 1.0 - veil;

    // Boue : plaques et gouttes.
    if cell.b.x > 0.004 {
        var k = clamp(cell.b.x, 0.0, 1.0);
        if near {
            // Les bruits de la rouille, retournés : ses taches et celles de la boue diffèrent.
            let blot = 0.5 * (1.0 - coarse) + 0.2 * fine + 0.3 * (1.0 - scale);
            k = worn_patches(cell.b.x, blot, 0.05, blur);
            let drops_fade = smoothstep(0.004, 0.014, grain);
            if drops_fade < 1.0 {
                k = max(k, splash_drops(q, 41.0, cell.b.x * 1.2) * (1.0 - drops_fade));
            }
        }
        k = clamp(k * outside, 0.0, 0.98);
        cover_matte(s, mud.rgb * (0.6 + 0.45 * fine + 0.4 * grit), 0.92, k);
        coat *= 1.0 - k;
    }
    return clamp(coat, 0.0, 1.0);
}
