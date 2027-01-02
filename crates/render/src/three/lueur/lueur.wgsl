// Phase 70 — Lueur : passes de calcul de l'éclairage global dynamique.
//
// À chaque image (dans cet ordre) :
//   1. `clear` + `splat` + `finalize` (seulement si la scène ou une cascade a bougé) :
//      les champs de distance des modèles sont assemblés dans les volumes de la scène
//      (clé atomique = distance quantifiée | n° du travail, le plus proche gagne ; `finalize`
//      relit sa couleur et la lumière qu'il émet) ;
//   2. cache monde : `sort` trouve les faces de voxel qui portent une surface, `light` leur donne
//      le soleil (rayon d'ombre), les lumières ponctuelles et la lumière indirecte des sondes,
//      `gather` s'occupe de celles qu'aucune sonde ne voit ;
//   3. `relocate` : les sondes coincées dans un mur sont poussées dehors (ou éteintes) ;
//   4. `trace` : chaque sonde lance ses rayons (champ de distance, ou RT matériel) et lit
//      la lumière du cache monde au point touché (le ciel si le rayon se perd) ;
//   5. `blend` : intégration des rayons en irradiance (octaèdre 6×6) et en distances
//      moyennes (visibilité), mélangées à l'image précédente (cache de radiance).
// Les rebonds multiples viennent de la boucle cache monde → sondes → cache monde.

@group(0) @binding(0) var<uniform> lueur: LueurParams;
@group(0) @binding(1) var<storage, read_write> keys: array<atomic<u32>>;
@group(0) @binding(2) var<storage, read> mesh_fields: array<u32>;
@group(0) @binding(3) var<storage, read> splats: array<Splat>;
@group(0) @binding(5) var field_out: texture_storage_3d<rgba16float, write>;
@group(0) @binding(6) var lueur_field: texture_3d<f32>;
@group(0) @binding(7) var lueur_sampler: sampler;
@group(0) @binding(8) var lueur_irr: texture_2d<f32>;
@group(0) @binding(9) var lueur_vis: texture_2d<f32>;
@group(0) @binding(10) var<storage, read> lueur_probes: array<ProbeState>;
@group(0) @binding(11) var<storage, read_write> probes_rw: array<ProbeState>;
@group(0) @binding(12) var cache_out: texture_storage_3d<r32uint, read_write>;
@group(0) @binding(13) var lueur_cache: texture_3d<u32>;
@group(0) @binding(14) var<storage, read_write> rays_rw: array<vec4<f32>>;
@group(0) @binding(15) var<storage, read> rays_ro: array<vec4<f32>>;
@group(0) @binding(16) var irr_out: texture_storage_2d<rgba16float, write>;
@group(0) @binding(17) var vis_out: texture_storage_2d<rgba16float, write>;
// Lumière émise par la surface de chaque voxel (rgb9e5).
@group(0) @binding(19) var emission_out: texture_storage_3d<r32uint, write>;
@group(0) @binding(20) var emission_in: texture_3d<u32>;

// Faces à éclairer : groupes de `light`, nombre de faces, groupes de `gather`, nombre de faces sans
// sonde ; puis les faces, puis celles sans sonde avec leur lumière directe.
@group(0) @binding(23) var<storage, read_write> work: array<atomic<u32>>;

// Comme `WORK_HEAD`, `MOST_FACES` et `MOST_LONELY` (mod.rs). Trois faces par voxel en moyenne sur
// tous les volumes, air compris : aucune scène n'en approche.
const WORK_HEAD: u32 = 4u;
const MOST_FACES: u32 = 1179648u;
const MOST_LONELY: u32 = 131072u;

const VOXELS_PER_CASCADE: u32 = 131072u;
const MAX_RAYS: u32 = 64u;
const EMPTY_KEY: u32 = 0xFFFFFFFFu;
// Clé : distance en 1/16 de voxel sur 11 bits, puis n° du travail sur 21 bits.
const KEY_JOB_BITS: u32 = 21u;
const KEY_MAX_DIST: f32 = 2046.0;

struct Splat {
    // Monde → coordonnées continues du champ du modèle (en voxels du champ).
    inv: mat4x4<f32>,
    // Champ du modèle (en voxels du champ) → monde, partie linéaire : distances hors du
    // champ mesurées en mètres, même pour une instance étirée.
    fwd: mat4x4<f32>,
    // xyz : voxels du champ, w : premier mot dans `mesh_fields`.
    dims: vec4<u32>,
    // x : mètres par voxel du champ (échelle minimale de l'instance), yzw : teinte.
    scale_tint: vec4<f32>,
    // xyz : premier voxel de la boîte dans la cascade, w : cascade.
    box_min: vec4<i32>,
    // xyz : taille de la boîte en voxels, w : premier voxel de ce travail (somme préfixe).
    box_size: vec4<i32>,
    // rgb : lumière émise par toute la surface, w : premier mot du champ d'émission (0 : aucun).
    emission: vec4<f32>,
};

//#lueur_trace

// Phase 97 : période de mise à jour de la cascade `c` (0 = sautée cette image).
fn cascade_period(c: i32) -> u32 {
    return u32(max(lueur.bases[c].w, 0));
}

// Vrai si le voxel `v` de la cascade `c` est à reconstruire.
fn voxel_dirty(c: u32, v: vec3<i32>) -> bool {
    if (lueur.frame.w & (1u << c)) == 0u {
        return false;
    }
    let b = vec3<u32>(v) / 4u;
    let bit = b.x + 16u * (b.z + 16u * b.y);
    return (lueur.dirty_blocks[c * 16u + (bit >> 7u)][(bit >> 5u) & 3u] & (1u << (bit & 31u))) != 0u;
}

// --- 1. Assemblage de la scène ------------------------------------------------------------

// Une face de voxel existe si la distance à la matière remonte au moins de cette part de voxel
// en un demi-voxel dans son sens.
const FACING: f32 = 0.25;

// Faces du voxel qui portent une surface (un bit par face). La distance n'a pas de signe : elle
// descend jusqu'à la surface puis remonte. 0 : on ne sait pas (creux d'un coin), toutes comptent.
fn lueur_facing(p: vec3<f32>, center: f32, voxel: f32) -> u32 {
    var bits = 0u;
    for (var axis = 0; axis < 3; axis++) {
        let half = lueur_axis(axis) * (0.5 * voxel);
        let a = lueur_distance(p - half * 2.0).x;
        let b = lueur_distance(p - half).x;
        let c = lueur_distance(p + half).x;
        let d = lueur_distance(p + half * 2.0).x;
        let up = max(max(center - b, c - center), d - c);
        let down = max(max(center - c, b - center), a - b);
        if up >= FACING * voxel {
            bits |= 1u << u32(axis);
        }
        if down >= FACING * voxel {
            bits |= 8u << u32(axis);
        }
    }
    return bits;
}

// Éclairement moyen, ombre comprise, d'une face de voxel par la lampe `i` : une lampe proche
// change vite d'un bord à l'autre, elle est vue de quatre points.
fn lueur_lamp_received(i: u32, p: vec3<f32>, n: vec3<f32>, voxel: f32) -> f32 {
    let lamp = lueur.points[i * 2u];
    let to = lamp.xyz - p;
    let near = dot(to, to) < 36.0 * voxel * voxel;
    let count = select(1u, 4u, near);
    let t = n.yzx * (0.25 * voxel);
    let b = n.zxy * (0.25 * voxel);
    var sum = 0.0;
    for (var k = 0u; k < count; k++) {
        var q = p;
        if near {
            q += t * (f32(k & 1u) * 2.0 - 1.0) + b * (f32(k >> 1u) * 2.0 - 1.0);
        }
        let dist = distance(lamp.xyz, q);
        if dist >= lamp.w || dist < 1e-3 {
            continue;
        }
        let received = lueur_lamp(i, q, n, (lamp.xyz - q) / dist);
        if received <= 0.0 {
            continue;
        }
        let height = max(dot(n, lamp.xyz - q), 0.0);
        let start = q + n * min(LAMP_RAY_START * voxel, 0.5 * height);
        let l = lamp.xyz - start;
        let far = length(l);
        sum += received * lueur_shadow(start, l / max(far, 1e-4), max(far - LAMP_RAY_END * voxel - 0.02, 0.0), 32);
    }
    return sum / f32(count);
}

fn lamp_word(i: u32) -> f32 {
    return lueur.lamp_rows[i / 4u][i % 4u];
}

// Éclairement de la lampe `i`, sans ombre ; son profil mesuré est moyenné autour de l'axe.
fn lueur_lamp(i: u32, p: vec3<f32>, n: vec3<f32>, dir: vec3<f32>) -> f32 {
    let shape = u32(lueur.points[i * 2u + 1u].w + 0.5);
    var received = lamp_irradiance(shape, lueur.points[i * 2u], p, n);
    if shape > 0u && received > 0.0 {
        let x = acos(clamp(dot(-dir, lamp_shape(shape).axis), -1.0, 1.0)) / LAMP_PI * 15.0;
        let k = min(u32(x), 14u);
        let row = 24u + i * 4u;
        let a = lueur.lamp_rows[row + k / 4u][k % 4u];
        let b = lueur.lamp_rows[row + (k + 1u) / 4u][(k + 1u) % 4u];
        received *= mix(a, b, x - f32(k));
    }
    return received;
}

@compute @workgroup_size(64)
fn clear(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= VOXELS_PER_CASCADE * 3u {
        return;
    }
    let k = i32(i % VOXELS_PER_CASCADE);
    let v = vec3<i32>(k % FIELD_X, (k / FIELD_X) % FIELD_Y, k / (FIELD_X * FIELD_Y));
    if !voxel_dirty(i / VOXELS_PER_CASCADE, v) {
        return;
    }
    atomicStore(&keys[i], EMPTY_KEY);
}

// Position de `p` (monde) dans le champ du modèle, en voxels.
fn field_position(s: Splat, p: vec3<f32>) -> vec3<f32> {
    return (s.inv * vec4<f32>(p, 1.0)).xyz - vec3<f32>(0.5);
}

fn field_index(s: Splat, v: vec3<i32>) -> u32 {
    let d = vec3<i32>(s.dims.xyz);
    let c = clamp(v, vec3<i32>(0), d - vec3<i32>(1));
    return u32(c.x + d.x * (c.y + d.y * c.z));
}

fn field_word(s: Splat, v: vec3<i32>) -> u32 {
    return mesh_fields[s.dims.w + field_index(s, v)];
}

fn field_dist(s: Splat, v: vec3<i32>) -> f32 {
    // Même code que `DIST_STEPS_PER_VOXEL` et `SIGNED_FROM` (field.rs).
    let q = field_word(s, v) >> 24u;
    return select(f32(q) * 0.25, (f32(q) - 224.0) / 16.0, q >= 192u);
}

@compute @workgroup_size(64)
fn splat(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_index) local: u32) {
    let gi = (wg.y * lueur.jobs.z + wg.x) * 64u + local;
    if gi >= lueur.jobs.y || lueur.jobs.x == 0u {
        return;
    }
    // Travail qui contient ce voxel : dernière boîte dont le début est ≤ gi.
    var lo = 0u;
    var hi = lueur.jobs.x - 1u;
    while lo < hi {
        let mid = (lo + hi + 1u) / 2u;
        if u32(splats[mid].box_size.w) <= gi {
            lo = mid;
        } else {
            hi = mid - 1u;
        }
    }
    let s = splats[lo];
    let k = i32(gi) - s.box_size.w;
    let size = s.box_size.xyz;
    let local_v = vec3<i32>(k % size.x, (k / size.x) % size.y, k / (size.x * size.y));
    let v = s.box_min.xyz + local_v;
    let c = s.box_min.w;
    if any(v < vec3<i32>(0)) || any(v >= vec3<i32>(FIELD_X, FIELD_Y, FIELD_Z)) {
        return;
    }
    // La boîte d'un grand objet couvre aussi des places où rien n'a changé.
    if !voxel_dirty(u32(c), v) {
        return;
    }
    let voxel = lueur.cascades[c].w;
    let p = lueur.cascades[c].xyz + (vec3<f32>(v) + vec3<f32>(0.5)) * voxel;
    let fp = field_position(s, p);
    let dims = vec3<f32>(s.dims.xyz) - vec3<f32>(1.0);
    let g = clamp(fp, vec3<f32>(0.0), dims);
    let outside = length((s.fwd * vec4<f32>(fp - g, 0.0)).xyz);
    // Distance trilinéaire dans le champ du modèle.
    let b = vec3<i32>(floor(g));
    let f = g - vec3<f32>(b);
    let d00 = mix(field_dist(s, b), field_dist(s, b + vec3<i32>(1, 0, 0)), f.x);
    let d10 = mix(field_dist(s, b + vec3<i32>(0, 1, 0)), field_dist(s, b + vec3<i32>(1, 1, 0)), f.x);
    let d01 = mix(field_dist(s, b + vec3<i32>(0, 0, 1)), field_dist(s, b + vec3<i32>(1, 0, 1)), f.x);
    let d11 = mix(field_dist(s, b + vec3<i32>(0, 1, 1)), field_dist(s, b + vec3<i32>(1, 1, 1)), f.x);
    let d_in = abs(mix(mix(d00, d10, f.y), mix(d01, d11, f.y), f.z));
    // Intérieur : échelle minimale (borne basse sûre) ; extérieur : vraie distance en mètres.
    let world = max(outside, d_in * abs(s.scale_tint.x) - outside);
    let stored = world / voxel - lueur.misc.x;
    let enc = u32(clamp((stored + 4.0) * 16.0, 0.0, KEY_MAX_DIST));
    let key = (enc << KEY_JOB_BITS) | lo;
    let index = u32(c) * VOXELS_PER_CASCADE + u32(v.x + FIELD_X * (v.y + FIELD_Y * v.z));
    atomicMin(&keys[index], key);
}

// Part de la lumière que renvoie le reflet d'un non-métal, en moyenne sur toutes les directions
// (`brdf.wgsl`, `spec_avg`).
const DIELECTRIC_REFLECTED: f32 = 0.06;

@compute @workgroup_size(4, 4, 4)
fn finalize(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= u32(FIELD_X) || id.y >= u32(FIELD_Y * MAX_LUEUR_CASCADES) || id.z >= u32(FIELD_Z) {
        return;
    }
    let c = id.y / u32(FIELD_Y);
    let v = vec3<u32>(id.x, id.y % u32(FIELD_Y), id.z);
    if !voxel_dirty(c, vec3<i32>(v)) {
        return;
    }
    let voxel = lueur.cascades[c].w;
    let key = atomicLoad(&keys[c * VOXELS_PER_CASCADE + v.x + u32(FIELD_X) * (v.y + u32(FIELD_Y) * v.z)]);
    var out = vec4<f32>((lueur.misc.z - lueur.misc.x) * voxel, 0.0, 0.0, 0.0);
    var emission = 0u;
    if key != EMPTY_KEY {
        let d = (f32(key >> KEY_JOB_BITS) / 16.0 - 4.0) * voxel;
        let s = splats[key & ((1u << KEY_JOB_BITS) - 1u)];
        let p = lueur.cascades[c].xyz + (vec3<f32>(v) + vec3<f32>(0.5)) * voxel;
        let cell = vec3<i32>(round(clamp(field_position(s, p), vec3<f32>(0.0), vec3<f32>(s.dims.xyz) - vec3<f32>(1.0))));
        let word = field_word(s, cell);
        // Taille négative : la couleur du matériau remplace celle du modèle.
        let own = vec3<f32>(f32(word & 255u), f32((word >> 8u) & 255u), f32((word >> 16u) & 255u)) / 255.0;
        let rgb = select(own, vec3<f32>(1.0), s.scale_tint.x < 0.0) * s.scale_tint.yzw;
        let color = clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0));
        // Un non-métal renvoie aussi son reflet : sans lui, chaque rebond perdrait cette part.
        // (Pour un métal, déjà clair, l'écart est négligeable.)
        out = vec4<f32>(d, mix(color, vec3<f32>(1.0), DIELECTRIC_REFLECTED));
        // Seuls les voxels de surface sont lus : inutile d'allumer l'air autour.
        if d <= voxel * 1.5 {
            let block = bitcast<u32>(s.emission.w);
            if block != 0u {
                emission = mesh_fields[block + field_index(s, cell)];
            } else {
                emission = lueur_pack_rgb9e5(s.emission.rgb);
            }
        }
    }
    textureStore(field_out, vec3<i32>(id), out);
    textureStore(emission_out, vec3<i32>(id), vec4<u32>(emission));
}

// --- 2. Cache monde -----------------------------------------------------------------------

const GATHER_RAYS: i32 = 6;

// Lumière émise par la surface du voxel (texel du champ).
fn voxel_emission(texel: vec3<i32>) -> vec3<f32> {
    return lueur_unpack_rgb9e5(textureLoad(emission_in, texel, 0).r);
}

// Irradiance mesurée sur place : rayons répartis selon le cosinus autour de `n`. Toujours les
// mêmes directions : pas de scintillement. Au point touché, le cache monde est en cours
// d'écriture ; on prend la couleur du champ éclairée par le soleil et par les sondes.
fn lueur_gather(origin: vec3<f32>, n: vec3<f32>, far: f32, steps: i32) -> vec3<f32> {
    let side = select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 0.0, 1.0), abs(n.x) > 0.5);
    let t0 = cross(n, side);
    let t1 = cross(n, t0);
    let to_sun = -normalize(lueur.sun_dir.xyz);
    var sum = vec3<f32>(0.0);
    var count = f32(GATHER_RAYS);
    for (var i = 0; i < GATHER_RAYS; i++) {
        let r2 = (f32(i) + 0.5) / f32(GATHER_RAYS);
        let phi = 2.39996323 * f32(i);
        let r = sqrt(r2);
        let dir = t0 * (r * cos(phi)) + t1 * (r * sin(phi)) + n * sqrt(1.0 - r2);
        let t = lueur_trace_outside(origin, dir, far, steps);
        if t < -1.5 {
            count -= 1.0;
            continue;
        }
        if t < 0.0 {
            sum += lueur_sky(dir);
            continue;
        }
        let emitted = hit_emission;
        let hit = origin + dir * t;
        let c = lueur_cascade_at(hit, 0.5);
        // Hors des volumes : ciel atténué, comme dans `trace`.
        if c < 0 {
            sum += lueur_sky(dir) * 0.25 + emitted;
            continue;
        }
        // Contact immédiat (champ grossier : le départ touche déjà la surface épaissie) : ce
        // rayon ne dit rien, les autres comptent pour lui. Y mettre du ciel éclairait les
        // coins d'une pièce fermée.
        if t < lueur_voxel(c) * 0.25 {
            count -= 1.0;
            continue;
        }
        let voxel = lueur_voxel(c);
        let v = clamp(
            vec3<i32>(floor((hit + dir * voxel * 0.5 - lueur.cascades[c].xyz) / voxel)),
            vec3<i32>(0),
            vec3<i32>(FIELD_X - 1, FIELD_Y - 1, FIELD_Z - 1),
        );
        let albedo = min(textureLoad(lueur_field, vec3<i32>(v.x, v.y + FIELD_Y * c, v.z), 0).gba, vec3<f32>(0.9));
        // Face touchée : axe principal du gradient du champ.
        let h = voxel;
        let g = vec3<f32>(
            lueur_distance(hit + vec3<f32>(h, 0.0, 0.0)).x - lueur_distance(hit - vec3<f32>(h, 0.0, 0.0)).x,
            lueur_distance(hit + vec3<f32>(0.0, h, 0.0)).x - lueur_distance(hit - vec3<f32>(0.0, h, 0.0)).x,
            lueur_distance(hit + vec3<f32>(0.0, 0.0, h)).x - lueur_distance(hit - vec3<f32>(0.0, 0.0, h)).x,
        );
        var hn = -dir;
        if dot(g, g) > 1e-8 {
            hn = normalize(g);
        }
        if dot(hn, dir) > 0.0 {
            hn = -hn;
        }
        let base = hit + hn * voxel;
        var e = lueur_irradiance(base, hn, hn, 0.0).rgb;
        let ndl = dot(hn, to_sun);
        if lueur.sun_dir.w > 0.5 && ndl > 0.0 {
            e += lueur.sun_color.rgb * ndl * lueur_shadow(base, to_sun, far, steps);
        }
        sum += albedo * e / LUEUR_PI + emitted + voxel_emission(vec3<i32>(v.x, v.y + FIELD_Y * c, v.z)) * EMISSION_IN_CACHE;
    }
    return sum / max(count, 1.0) * LUEUR_PI;
}

fn face_word(id: vec3<u32>, face: u32) -> u32 {
    return id.x | (id.y << 6u) | (id.z << 13u) | (face << 19u);
}

// Ajoute la face `face` du voxel à la liste des faces à éclairer. `work[0]` : groupes à lancer.
fn light_later(id: vec3<u32>, face: u32) {
    let at = atomicAdd(&work[1], 1u);
    if at < MOST_FACES {
        atomicStore(&work[WORK_HEAD + at], face_word(id, face));
        atomicMax(&work[0], at / 64u + 1u);
    }
}

// Faces du voxel `id` qui portent une surface et reçoivent donc de la lumière (un bit chacune) ; les
// autres sont marquées enfouies.
fn faces_to_light(id: vec3<u32>) -> u32 {
    if id.x >= u32(FIELD_X) || id.y >= u32(FIELD_Y * MAX_LUEUR_CASCADES) || id.z >= u32(FIELD_Z) {
        return 0u;
    }
    let c = i32(id.y) / FIELD_Y;
    if c >= lueur_cascade_count() {
        return 0u;
    }
    let period = cascade_period(c);
    let v = vec3<i32>(i32(id.x), i32(id.y) % FIELD_Y, i32(id.z));
    // Mise à jour partielle (drapeau 64) : un bloc de 4³ voxels sur quatre par image, en
    // damier (des groupes entiers sautent : pas de fils inactifs dans un groupe actif).
    // Le damier avance d'une case à chaque mise à jour de la cascade (phase 97).
    // Un bloc touché par un objet qui bouge est toujours refait : sa matière vient de changer.
    let g = id / 4u;
    let touched = voxel_dirty(u32(c), v);
    if !touched && period == 0u {
        return 0u;
    }
    if !touched && (lueur.frame.y & 64u) != 0u && ((g.x + 2u * g.y + 3u * g.z + lueur.frame.x / period) & 3u) != 0u {
        return 0u;
    }
    let voxel = lueur_voxel(c);
    let field = textureLoad(lueur_field, vec3<i32>(id), 0);
    if field.r > voxel * 1.5 {
        // De l'air : marqué une fois pour toutes quand sa matière change.
        if touched {
            for (var face = 0; face < 6; face++) {
                textureStore(cache_out, lueur_cache_texel(c, v, face), vec4<u32>(LUEUR_BURIED));
                textureStore(cache_out, lueur_cache_texel(c, v, face + 6), vec4<u32>(LUEUR_BURIED));
            }
        }
        return 0u;
    }
    let p = lueur.cascades[c].xyz + (vec3<f32>(v) + vec3<f32>(0.5)) * voxel;
    let facing = lueur_facing(p, field.r, voxel);
    var found = 0u;
    for (var face = 0; face < 6; face++) {
        // Face enfouie (dans un mur, un sol) : personne ne la voit, et la lumière d'en
        // face (de l'autre côté du mur) fuirait par elle. Marquée pour être ignorée.
        // De même pour les côtés d'un sol : cette face sombre assombrirait les rebonds.
        if (facing != 0u && (facing & (1u << u32(face))) == 0u)
            || lueur_distance(p + lueur_axis(face) * voxel).x < -voxel * 0.25 {
            textureStore(cache_out, lueur_cache_texel(c, v, face), vec4<u32>(LUEUR_BURIED));
            textureStore(cache_out, lueur_cache_texel(c, v, face + 6), vec4<u32>(LUEUR_BURIED));
            continue;
        }
        found |= 1u << u32(face);
    }
    return found;
}

// Tri : range dans la liste les faces à éclairer.
@compute @workgroup_size(4, 4, 4)
fn sort(@builtin(global_invocation_id) id: vec3<u32>) {
    let found = faces_to_light(id);
    for (var face = 0u; face < 6u; face++) {
        if (found & (1u << face)) != 0u {
            light_later(id, face);
        }
    }
}

// Une face de la liste : son voxel, son volume et la place du point qui la représente.
struct LitFace {
    texel: vec3<i32>,
    c: i32,
    v: vec3<i32>,
    face: i32,
    n: vec3<f32>,
    voxel: f32,
    start: vec3<f32>,
};

fn lit_face(word: u32) -> LitFace {
    var f: LitFace;
    f.texel = vec3<i32>(vec3<u32>(word, word >> 6u, word >> 13u) & vec3<u32>(63u, 127u, 63u));
    f.c = f.texel.y / FIELD_Y;
    f.v = vec3<i32>(f.texel.x, f.texel.y % FIELD_Y, f.texel.z);
    f.face = i32(word >> 19u);
    f.n = lueur_axis(f.face);
    f.voxel = lueur_voxel(f.c);
    let p = lueur.cascades[f.c].xyz + (vec3<f32>(f.v) + vec3<f32>(0.5)) * f.voxel;
    f.start = p + f.n * f.voxel;
    return f;
}

// Range la lumière d'une face : `direct` du soleil et des lampes, `irr` renvoyée par le décor.
fn store_face(f: LitFace, direct: vec3<f32>, irr: vec3<f32>) {
    let albedo = min(textureLoad(lueur_field, f.texel, 0).gba, vec3<f32>(0.9));
    let radiance = albedo * (direct + irr) / LUEUR_PI + voxel_emission(f.texel) * EMISSION_IN_CACHE;
    textureStore(cache_out, lueur_cache_texel(f.c, f.v, f.face + 6), vec4<u32>(lueur_pack_rgb9e5(irr)));
    textureStore(cache_out, lueur_cache_texel(f.c, f.v, f.face), vec4<u32>(lueur_pack_rgb9e5(radiance)));
}

// Vrai si une face qu'aucune sonde ne voit doit relancer ses rayons. Toujours les mêmes directions :
// en régime calme (drapeau 64) le décor leur répond presque la même chose, une fois sur quatre suffit.
fn gather_due(f: LitFace) -> bool {
    if (lueur.frame.y & 64u) == 0u || voxel_dirty(u32(f.c), f.v) {
        return true;
    }
    // Un bloc revient toutes les quatre mises à jour de son volume : ses faces se relaient.
    let turn = lueur.frame.x / max(cascade_period(f.c), 1u) / 4u;
    return ((u32(f.v.x + f.v.y + f.v.z + f.face) + turn) & 3u) == 0u;
}

// Lumière d'une face : soleil et lampes, puis ce que les sondes lui renvoient (noir si aucune ne la voit).
struct FaceLight {
    direct: vec3<f32>,
    irr: vec3<f32>,
};

fn face_light(f: LitFace) -> FaceLight {
    let to_sun = -normalize(lueur.sun_dir.xyz);
    let far = length(lueur_extent(lueur_cascade_count() - 1));
    var out = FaceLight(vec3<f32>(0.0), vec3<f32>(0.0));
    let ndl = dot(f.n, to_sun);
    if lueur.sun_dir.w > 0.5 && ndl > 0.0 {
        out.direct += lueur.sun_color.rgb * ndl * lueur_shadow(f.start, to_sun, far, i32(lueur.misc.w));
    }
    // Lampes : reçues sur la surface elle-même, pas au centre du voxel (une applique est à
    // quelques centimètres de son mur).
    // Cherchée depuis l'air : le centre du voxel peut être derrière un mur mince.
    let ahead = lueur_distance(f.start).x;
    let on_surface = f.start - f.n * clamp(ahead + lueur.misc.x * f.voxel, 0.0, 1.5 * f.voxel);
    for (var i = 0u; i < lueur.frame.z; i++) {
        out.direct += lueur.points[i * 2u + 1u].rgb * lueur_lamp_received(i, on_surface, f.n, f.voxel);
    }
    // Lumière indirecte (image précédente) : un rebond de plus à chaque image.
    // Mesurée devant la surface : le centre du voxel peut être dans le mur, où le test de
    // segment laisserait passer des sondes de l'autre côté.
    out.irr = lueur_irradiance(on_surface + f.n * f.voxel * 0.25, f.n, f.n, 0.0).rgb;
    return out;
}

// Un fil par face à éclairer : aucun n'attend les voxels d'air ni les faces enfouies.
@compute @workgroup_size(64)
fn light(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= min(atomicLoad(&work[1]), MOST_FACES) {
        return;
    }
    let word = atomicLoad(&work[WORK_HEAD + id.x]);
    let f = lit_face(word);
    let got = face_light(f);
    var irr = got.irr;
    if irr.r + irr.g + irr.b <= 0.0 {
        let before = textureLoad(cache_out, lueur_cache_texel(f.c, f.v, f.face + 6)).r;
        if !gather_due(f) && before != LUEUR_BURIED {
            irr = lueur_unpack_rgb9e5(before);
        } else {
            // Aucune sonde ne voit cette face (ruelle plus étroite que l'écart des sondes,
            // bord des volumes) : sans rien, elle resterait noire. Quelques rayons d'ici (`gather`).
            let at = atomicAdd(&work[3], 1u);
            if at < MOST_LONELY {
                let to = WORK_HEAD + MOST_FACES + at * 4u;
                atomicStore(&work[to], word);
                atomicStore(&work[to + 1u], bitcast<u32>(got.direct.r));
                atomicStore(&work[to + 2u], bitcast<u32>(got.direct.g));
                atomicStore(&work[to + 3u], bitcast<u32>(got.direct.b));
                atomicMax(&work[2], at / 64u + 1u);
                return;
            }
        }
    }
    store_face(f, got.direct, irr);
}

// Image isolée (capture) : la même lumière, voxel par voxel et sans liste. L'ordre de la liste change
// d'un calcul à l'autre ; ici il est toujours le même, donc deux captures sont identiques.
@compute @workgroup_size(4, 4, 4)
fn light_still(@builtin(global_invocation_id) id: vec3<u32>) {
    let found = faces_to_light(id);
    let far = length(lueur_extent(lueur_cascade_count() - 1));
    for (var face = 0u; face < 6u; face++) {
        if (found & (1u << face)) == 0u {
            continue;
        }
        let f = lit_face(face_word(id, face));
        let got = face_light(f);
        var irr = got.irr;
        if irr.r + irr.g + irr.b <= 0.0 {
            irr = lueur_gather(f.start, f.n, far, i32(lueur.misc.w));
        }
        store_face(f, got.direct, irr);
    }
}

// Les faces qu'aucune sonde ne voit, à part : leurs rayons coûtent dix fois plus que les autres.
@compute @workgroup_size(64)
fn gather(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= min(atomicLoad(&work[3]), MOST_LONELY) {
        return;
    }
    let from_ = WORK_HEAD + MOST_FACES + id.x * 4u;
    let f = lit_face(atomicLoad(&work[from_]));
    let e = bitcast<vec3<f32>>(vec3<u32>(atomicLoad(&work[from_ + 1u]), atomicLoad(&work[from_ + 2u]), atomicLoad(&work[from_ + 3u])));
    let far = length(lueur_extent(lueur_cascade_count() - 1));
    store_face(f, e, lueur_gather(f.start, f.n, far, i32(lueur.misc.w)));
}

// --- 3. Sondes : sortie des murs ----------------------------------------------------------

fn local_probe(l: i32) -> vec3<i32> {
    return vec3<i32>(l % PROBE_X, (l / PROBE_X) % PROBE_Y, l / (PROBE_X * PROBE_Y));
}

@compute @workgroup_size(64)
fn relocate(@builtin(global_invocation_id) id: vec3<u32>) {
    let idx = i32(id.x);
    let c = idx / PROBES_PER_CASCADE;
    if c >= lueur_cascade_count() || cascade_period(c) == 0u {
        return;
    }
    let i = local_probe(idx % PROBES_PER_CASCADE);
    let slot = lueur_probe_slot(c, i);
    let index = lueur_probe_index(c, slot);
    let coord = lueur.bases[c].xyz + i;
    let old = probes_rw[index];
    let reset = any(old.coord.xyz != coord) || (lueur.frame.y & 8u) != 0u;
    let center = lueur_probe_center(c, i);
    let spacing = lueur_spacing(c);
    let voxel = lueur_voxel(c);
    let want = 0.3 * spacing;
    var pos = center;
    for (var k = 0; k < 3; k++) {
        let d = lueur_distance(pos).x;
        if d >= want {
            break;
        }
        let h = voxel;
        let grad = vec3<f32>(
            lueur_distance(pos + vec3<f32>(h, 0.0, 0.0)).x - lueur_distance(pos - vec3<f32>(h, 0.0, 0.0)).x,
            lueur_distance(pos + vec3<f32>(0.0, h, 0.0)).x - lueur_distance(pos - vec3<f32>(0.0, h, 0.0)).x,
            lueur_distance(pos + vec3<f32>(0.0, 0.0, h)).x - lueur_distance(pos - vec3<f32>(0.0, 0.0, h)).x,
        );
        if dot(grad, grad) < 1e-10 {
            break;
        }
        // À égale distance de deux surfaces, la pente est presque nulle : la sonde y reste, au lieu
        // de partir d'un côté ou de l'autre selon l'arrondi de la carte.
        pos += grad / max(length(grad), h) * (want - d);
        let off = pos - center;
        let len = length(off);
        if len > 0.45 * spacing {
            pos = center + off / len * 0.45 * spacing;
        }
    }
    // Place arrondie au quart de voxel : les cartes graphiques ne filtrent pas le champ avec la même
    // finesse, et une sonde décalée d'un rien voit d'autres voxels. Le petit décalage évite les
    // égalités, fréquentes dans une scène aux cotes rondes.
    let cell = voxel * 0.25;
    pos = center + round((pos - center) / cell + vec3<f32>(0.03)) * cell;
    let alive = lueur_distance(pos).x > voxel * lueur.misc.y * 2.0;
    probes_rw[index] = ProbeState(
        vec4<f32>(pos - center, select(0.0, 1.0, alive)),
        vec4<i32>(coord, select(0, 1, reset)),
    );
}

// --- 4. Rayons des sondes -----------------------------------------------------------------

fn hash_u32(x: u32) -> u32 {
    var h = x * 747796405u + 2891336453u;
    h = ((h >> ((h >> 28u) + 4u)) ^ h) * 277803737u;
    return (h >> 22u) ^ h;
}

// Suite de Roberts en trois dimensions : chaque tirage tombe loin des précédents. Une petite tache
// de soleil est vue aussi souvent qu'elle le mérite, là où le hasard ferait battre la lumière.
fn spread(n: u32, salt: u32, axis: u32) -> f32 {
    let step = select(select(2360945575u, 2882110345u, axis == 1u), 3518319155u, axis == 0u);
    return f32((n * step + hash_u32(salt * 3u + axis)) >> 8u) / 16777216.0;
}

// Rotation des rayons de la sonde `index` à cette image : quaternion uniforme. Chaque sonde a la
// sienne : leurs erreurs se compensent au lieu de faire varier toute la pièce ensemble.
fn probe_rotation(index: i32) -> mat3x3<f32> {
    let f = lueur.frame.x;
    let salt = u32(index) + 1u;
    let u1 = spread(f, salt, 0u);
    let u2 = spread(f, salt, 1u) * 2.0 * LUEUR_PI;
    let u3 = spread(f, salt, 2u) * 2.0 * LUEUR_PI;
    let a = sqrt(1.0 - u1);
    let b = sqrt(u1);
    let q = vec4<f32>(a * sin(u2), a * cos(u2), b * sin(u3), b * cos(u3));
    let x = q.x;
    let y = q.y;
    let z = q.z;
    let w = q.w;
    return mat3x3<f32>(
        vec3<f32>(1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y + w * z), 2.0 * (x * z - w * y)),
        vec3<f32>(2.0 * (x * y - w * z), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z + w * x)),
        vec3<f32>(2.0 * (x * z + w * y), 2.0 * (y * z - w * x), 1.0 - 2.0 * (x * x + y * y)),
    );
}

// Spirale de Fibonacci sur la sphère.
fn ray_direction(ray: u32, count: u32, rot: mat3x3<f32>) -> vec3<f32> {
    let golden = 2.39996323;
    let z = 1.0 - (2.0 * f32(ray) + 1.0) / f32(count);
    let r = sqrt(max(1.0 - z * z, 0.0));
    let phi = golden * f32(ray);
    return rot * vec3<f32>(r * cos(phi), z, r * sin(phi));
}

// Un fil par rayon, tous utiles : un groupe sert autant de sondes que leurs rayons le permettent.
@compute @workgroup_size(64)
fn trace(@builtin(global_invocation_id) id: vec3<u32>) {
    let rays = u32(lueur.settings.y);
    let idx = i32(id.x / rays);
    let ray = id.x % rays;
    let c = idx / PROBES_PER_CASCADE;
    if c >= lueur_cascade_count() || cascade_period(c) == 0u {
        return;
    }
    let i = local_probe(idx % PROBES_PER_CASCADE);
    let slot = lueur_probe_slot(c, i);
    let index = lueur_probe_index(c, slot);
    let state = lueur_probes[index];
    if state.offset.w < 0.5 {
        return;
    }
    let origin = lueur_probe_center(c, i) + state.offset.xyz;
    let dir = ray_direction(ray, rays, probe_rotation(index));
    let far = length(lueur_extent(lueur_cascade_count() - 1));
    let t = lueur_trace(origin, dir, far, i32(lueur.misc.w));
    var out = vec4<f32>(lueur_sky(dir), 1e4);
    if t >= 0.0 {
        let hit = origin + dir * (t + lueur_voxel(c) * HIT_DEPTH);
        // Touché hors des volumes (RT matériel seulement) : pas de cache, ciel atténué.
        var radiance = lueur_sky(dir) * 0.25;
        if lueur_cascade_at(hit, 0.0) >= 0 {
            radiance = lueur_cache_radiance(hit, dir);
        }
        out = vec4<f32>(radiance + hit_emission, t);
    }
    rays_rw[u32(index) * MAX_RAYS + ray] = out;
}

// --- 5. Intégration dans l'atlas (cache de radiance) --------------------------------------

var<workgroup> shared_dir: array<vec3<f32>, 64>;
var<workgroup> shared_ray: array<vec4<f32>, 64>;

// Texel intérieur (coordonnées de tuile 1..6) que recopie un texel de bordure.
fn border_source(t: vec2<i32>) -> vec2<i32> {
    var s = t;
    let edge_x = t.x == 0 || t.x == TILE - 1;
    let edge_y = t.y == 0 || t.y == TILE - 1;
    if edge_x && edge_y {
        s = vec2<i32>(select(1, TILE - 2, t.x == 0), select(1, TILE - 2, t.y == 0));
    } else if edge_y {
        s = vec2<i32>(TILE - 1 - t.x, select(TILE - 2, 1, t.y == 0));
    } else if edge_x {
        s = vec2<i32>(select(TILE - 2, 1, t.x == 0), TILE - 1 - t.y);
    }
    return s;
}

@compute @workgroup_size(8, 8)
fn blend(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_id) lid: vec3<u32>) {
    let idx = i32(wg.x);
    let c = idx / PROBES_PER_CASCADE;
    // Cascade sautée : l'atlas de sortie garde la valeur de l'image précédente (copiée).
    if c >= lueur_cascade_count() || cascade_period(c) == 0u {
        return;
    }
    let i = local_probe(idx % PROBES_PER_CASCADE);
    let slot = lueur_probe_slot(c, i);
    let index = lueur_probe_index(c, slot);
    let state = lueur_probes[index];
    let rays = u32(lueur.settings.y);
    let flat_id = lid.x + lid.y * 8u;
    let rot = probe_rotation(index);
    if flat_id < rays {
        shared_dir[flat_id] = ray_direction(flat_id, rays, rot);
        shared_ray[flat_id] = rays_ro[u32(index) * MAX_RAYS + flat_id];
    }
    workgroupBarrier();
    let tile = vec2<i32>(slot.x + PROBE_X * slot.y, slot.z + PROBE_Z * c);
    let texel = tile * TILE + vec2<i32>(lid.xy);
    if state.offset.w < 0.5 {
        textureStore(irr_out, texel, vec4<f32>(0.0));
        textureStore(vis_out, texel, vec4<f32>(0.0));
        return;
    }
    let src = border_source(vec2<i32>(lid.xy));
    let oct = (vec2<f32>(src - vec2<i32>(1)) + vec2<f32>(0.5)) / TILE_IN * 2.0 - vec2<f32>(1.0);
    let n = lueur_oct_decode(oct);
    let max_d = lueur_spacing(c) * 1.5;
    var irr = vec3<f32>(0.0);
    var irr_w = 0.0;
    var mom = vec2<f32>(0.0);
    var mom_w = 0.0;
    for (var r = 0u; r < rays; r++) {
        let d = shared_dir[r];
        let cosine = max(dot(n, d), 0.0);
        let value = shared_ray[r];
        irr += value.rgb * cosine;
        irr_w += cosine;
        let wm = pow(cosine, 40.0);
        let dist = min(value.w, max_d);
        mom += vec2<f32>(dist, dist * dist) * wm;
        mom_w += wm;
    }
    let new_irr = irr / max(irr_w, 1e-4) * LUEUR_PI;
    var new_mom = vec2<f32>(max_d, max_d * max_d);
    if mom_w > 1e-5 {
        new_mom = mom / mom_w;
    }
    // Une cascade mise à jour toutes les `période` images rattrape le même chemin.
    var k = 1.0 - pow(1.0 - lueur.settings.z, f32(cascade_period(c)));
    if state.coord.w == 1 {
        k = 1.0;
    }
    let old_irr = textureLoad(lueur_irr, texel, 0).rgb;
    let old_mom = textureLoad(lueur_vis, texel, 0).rg;
    textureStore(irr_out, texel, vec4<f32>(mix(old_irr, new_irr, k), 1.0));
    textureStore(vis_out, texel, vec4<f32>(mix(old_mom, new_mom, k), 0.0, 1.0));
}
