// Mémoire des surfaces (Tamis) : une surface immobile garde la lumière que lui envoient les lampes et
// le décor, sans sa matière. L'image suivante la relit au même point et y remet la matière, recalculée
// à chaque image : textures et bords restent nets. Le soleil est à part (`shadow_memory.wgsl`).
//
// La lumière d'un pixel est recalculée quand elle a pu changer : surface qui vient d'apparaître,
// lampe qui change, objet mobile entre une lampe et le point (`zones`), reflet vu sous un autre
// angle (`spent`), lumière inégale autour du point (`even_around`), et à son tour de rôle.
//
// Lignes de `rt_shadow_rows` à partir de `SURFACE_ROWS` : x = 1 si la mémoire sert, 2 si
// l'image d'avant l'a écrite, y = nombre de zones,
// z et w = décalage du TAA d'une image à l'autre (pixels) ; une ligne : place de la caméra d'avant ; puis
// deux lignes par zone : ce qui a bougé (centre, rayon), puis la lampe (centre, portée).
struct SurfaceNote {
    lamps: u32,
    bounced: u32,
    // Normale (bits 0 à 21), reflet déjà déplacé (22 à 27), âge (28 à 30), écrite (31).
    tag: u32,
};

const SURFACE_ROWS: u32 = 167u;
// Écart relatif de lumière accepté entre un point et ses voisins quand la caméra bouge.
const EVEN: f32 = 0.08;
const SURFACE_OLDEST: u32 = 7u;

// Lumière reprise, et celle que ce pixel vient de calculer.
var<private> lamps_kept: bool = false;
var<private> bounced_kept: bool = false;
var<private> kept: SurfaceNote;
var<private> kept_bounced: vec3<f32> = vec3<f32>(0.0);
var<private> fresh_bounced: vec4<f32> = vec4<f32>(0.0);
var<private> moved_share: f32 = 1.0;
var<private> surface_tag: u32 = 0u;
var<private> surface_lamps: u32 = 0u;
var<private> surface_bounced: u32 = 0u;

// ESSAI, jamais pour un lot : 1 lampes et rebonds gratuits, 2 soleil aussi, 3 toute la surface.
fn trial() -> u32 {
    if !REMEMBER {
        return 0u;
    }
    return u32(rt_shadow_rows[SURFACE_ROWS + 1u].w + 0.5);
}

fn surface_on() -> bool {
    return REMEMBER && rt_shadow_rows[SURFACE_ROWS].x > 0.5;
}

// Rang, dans `shadow_notes`, de la lumière du pixel `cell` : deux cases par pixel, après les ombres.
fn surface_at(cell: vec2<i32>, now: bool) -> u32 {
    let size = vec2<u32>(rt_shadow_rows[MEMORY_ROWS].yz);
    let all = size.x * size.y;
    let second = (rt_shadow_rows[MEMORY_ROWS].w > 0.5) == now;
    return select(2u, 4u, second) * all + 2u * (u32(cell.y) * size.x + u32(cell.x));
}

fn read_surface(cell: vec2<i32>) -> SurfaceNote {
    let at = surface_at(cell, false);
    let a = shadow_notes[at];
    return SurfaceNote(bitcast<u32>(a.depth), a.word, shadow_notes[at + 1u].word);
}

fn decode_light(x: u32) -> vec3<f32> {
    return vec3<f32>(vec3<u32>(x, x >> 9u, x >> 18u) & vec3<u32>(511u)) * exp2(f32(x >> 27u) - 24.0);
}

fn pack_side(n: vec3<f32>) -> u32 {
    let q = n.xy / (abs(n.x) + abs(n.y) + abs(n.z));
    let folded = (1.0 - abs(q.yx)) * select(vec2<f32>(-1.0), vec2<f32>(1.0), q >= vec2<f32>(0.0));
    let u = vec2<u32>(round((select(q, folded, n.z < 0.0) * 0.5 + 0.5) * 2047.0));
    return u.x | (u.y << 11u);
}

fn unpack_side(x: u32) -> vec3<f32> {
    let q = vec2<f32>(vec2<u32>(x, x >> 11u) & vec2<u32>(2047u)) / 2047.0 * 2.0 - 1.0;
    let z = 1.0 - abs(q.x) - abs(q.y);
    let t = max(-z, 0.0);
    return normalize(vec3<f32>(q + select(vec2<f32>(t), vec2<f32>(-t), q >= vec2<f32>(0.0)), z));
}

// Une lampe a changé, ou quelque chose qui bouge passe entre elle et `p`.
fn in_a_zone(p: vec3<f32>) -> bool {
    let count = u32(rt_shadow_rows[SURFACE_ROWS].y);
    // Pas de sortie en cours de boucle, comme `scenery_changed`.
    var crossed = false;
    for (var i = 0u; i < count; i++) {
        let thing = rt_shadow_rows[SURFACE_ROWS + 2u + 2u * i];
        let lamp = rt_shadow_rows[SURFACE_ROWS + 3u + 2u * i];
        let way = lamp.xyz - p;
        if dot(way, way) >= lamp.w * lamp.w {
            continue;
        }
        let t = clamp(dot(thing.xyz - p, way) / max(dot(way, way), 1e-6), 0.0, 1.0);
        let gap = thing.xyz - p - way * t;
        crossed = crossed || dot(gap, gap) < thing.w * thing.w;
    }
    return crossed;
}

fn near_light(a: vec3<f32>, b: vec3<f32>) -> bool {
    return all(abs(a - b) <= EVEN * max(a, b) + 1e-4);
}

// La lumière varie-t-elle assez peu autour du point pour qu'un décalage d'une fraction de pixel ne se
// voie pas ?
fn even_around(cell: vec2<i32>, here: SurfaceNote) -> bool {
    let size = vec2<i32>(rt_shadow_rows[MEMORY_ROWS].yz);
    let lamps = decode_light(here.lamps);
    let bounced = decode_light(here.bounced);
    var even = true;
    for (var i = 0u; i < 4u; i++) {
        let s = select(-1, 1, (i & 1u) == 1u);
        let step = select(vec2<i32>(0, s), vec2<i32>(s, 0), i < 2u);
        let at = cell + step;
        if any(at < vec2<i32>(0)) || any(at >= size) {
            continue;
        }
        let there = read_surface(at);
        // Un pixel d'une autre image, vide ou non, n'a pas de marque à cette place.
        if shadow_notes[notes_start(false) + u32(at.y * size.x + at.x)].word == 0u {
            continue;
        }
        even = even && (there.tag >> 31u) != 0u && near_light(lamps, decode_light(there.lamps))
            && near_light(bounced, decode_light(there.bounced));
    }
    return even;
}

// À appeler avant la lumière des lampes. `shine` : part du reflet dans ce que renvoie la matière.
fn recall_surface(p: vec3<f32>, n: vec3<f32>, pixel: vec2<f32>, footprint: mat2x3<f32>, roughness: f32, shine: f32) {
    if trial() > 0u {
        lamps_kept = true;
        bounced_kept = true;
        kept = SurfaceNote(encode_rgb9e5(vec3<f32>(0.1)), encode_rgb9e5(vec3<f32>(0.1)), 0u);
        kept_bounced = vec3<f32>(0.1);
        return;
    }
    if !surface_on() {
        return;
    }
    if in_a_zone(p) {
        // Rien n'est gardé non plus : l'ombre qui passe sera partie à l'image suivante.
        return;
    }
    surface_tag = pack_side(n) | 0x80000000u;
    let row = rt_shadow_rows[MEMORY_ROWS];
    if row.x < 0.5 || rt_shadow_rows[SURFACE_ROWS].x < 1.5 {
        return;
    }
    let before = mat4x4<f32>(
        rt_shadow_rows[MEMORY_ROWS + 1u], rt_shadow_rows[MEMORY_ROWS + 2u],
        rt_shadow_rows[MEMORY_ROWS + 3u], rt_shadow_rows[MEMORY_ROWS + 4u],
    );
    let clip = before * vec4<f32>(p, 1.0);
    if clip.w <= 0.0 {
        return;
    }
    // Sans le décalage du TAA, une caméra arrêtée relit toujours son propre pixel.
    let ndc = clip.xy / clip.w;
    let at = vec2<f32>(0.5 + 0.5 * ndc.x, 0.5 - 0.5 * ndc.y) * row.yz + rt_shadow_rows[SURFACE_ROWS].zw;
    if any(at < vec2<f32>(0.0)) || any(at >= row.yz) {
        return;
    }
    let cell = vec2<i32>(at);
    let old = shadow_notes[notes_start(false) + u32(cell.y) * u32(row.y) + u32(cell.x)];
    let slack = 1.5 * (length(footprint[0]) + length(footprint[1]));
    if old.word == 0u || abs(old.depth - clip.w) > min(slack, 0.02 * clip.w) + 0.0005 * clip.w {
        return;
    }
    let note = read_surface(cell);
    if (note.tag >> 31u) == 0u || dot(unpack_side(note.tag), n) < 0.99 {
        return;
    }
    // Angle dont le point de vue a tourné autour du point, en part de ce que le reflet supporte.
    let v0 = normalize(rt_shadow_rows[SURFACE_ROWS + 1u].xyz - p);
    let v1 = normalize(scene.camera_pos.xyz - p);
    let alpha = roughness * roughness;
    let most = clamp(0.03 * alpha / max(shine, 0.02), 0.002, 0.5 * alpha + 0.002);
    let turned = length(v1 - v0) / most;
    let still = all(abs(at - pixel) < vec2<f32>(0.02)) && turned < 1e-3;
    let spent = ((note.tag >> 22u) & 63u) + select(u32(min(ceil(turned * 63.0), 63.0)), 0u, still);
    let age = (note.tag >> 28u) & 7u;
    kept = note;
    // Au repos, chaque nouveau calcul affine la moyenne ; en mouvement il la remplace.
    moved_share = select(1.0, 1.0 / f32(min(age, SURFACE_OLDEST) + 2u), still);
    surface_tag |= select(0u, min(age + 1u, SURFACE_OLDEST) << 28u, still);
    let tile = vec2<u32>(pixel) / 8u;
    let turn = (tile.x * 5u + tile.y * 3u + u32(rt_shadow_rows[0].z)) % NOTE_REFRESH == 0u;
    if turn || spent >= 63u || !(still || even_around(cell, note)) {
        return;
    }
    surface_tag = pack_side(unpack_side(note.tag)) | 0x80000000u | (spent << 22u) | (age << 28u);
    lamps_kept = true;
    bounced_kept = true;
    kept_bounced = decode_light(note.bounced);
}

// Lumière des lampes, reprise. Leurs ombres notées sont reprises avec elle.
fn kept_lamps(albedo: vec3<f32>) -> vec3<f32> {
    surface_lamps = kept.lamps;
    note = (note & 31u) | (old_note & 0x01FFFFE0u) | (note & (1u << 28u)) | 0x68000000u;
    return decode_light(kept.lamps) * albedo;
}

// Garde la lumière des lampes `light` qui vient d'être calculée ; rend celle à montrer.
fn keep_lamps(light: vec3<f32>, albedo: vec3<f32>) -> vec3<f32> {
    if !surface_on() {
        return light;
    }
    var bare = light / max(albedo, vec3<f32>(1e-3));
    if moved_share < 1.0 {
        let old = decode_light(kept.lamps);
        // Un vrai changement de lumière se montre tout de suite.
        if all(abs(bare - old) <= 0.5 * max(bare, old) + 1e-3) {
            bare = mix(old, bare, moved_share);
        }
    }
    surface_lamps = encode_rgb9e5(bare);
    return bare * max(albedo, vec3<f32>(1e-3));
}

fn surface_bounce_known() -> bool {
    return REMEMBER && bounced_kept;
}

fn keep_bounced(light: vec4<f32>) -> vec4<f32> {
    fresh_bounced = light;
    return light;
}

fn write_surface(cell: vec2<u32>) {
    if !surface_on() {
        return;
    }
    let at = surface_at(vec2<i32>(cell), true);
    if bounced_kept {
        surface_bounced = kept.bounced;
    } else {
        surface_bounced = encode_rgb9e5(fresh_bounced.rgb);
        if fresh_bounced.a <= 0.0 {
            surface_tag = 0u;
        }
    }
    shadow_notes[at] = ShadowNote(bitcast<f32>(surface_lamps), surface_bounced);
    shadow_notes[at + 1u] = ShadowNote(0.0, surface_tag);
}
