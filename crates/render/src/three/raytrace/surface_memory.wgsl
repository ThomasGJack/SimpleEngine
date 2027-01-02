// Mémoire des surfaces (Tamis) : une surface immobile garde la lumière que lui envoient les lampes et
// le décor, sans sa matière. L'image suivante la relit au même point et y remet la matière, recalculée
// à chaque image : textures et bords restent nets. Le soleil est à part (`shadow_memory.wgsl`).
//
// La lumière d'un pixel est recalculée quand elle a pu changer : surface qui vient d'apparaître,
// lampe qui change, objet mobile entre une lampe et le point (`zones`), reflet vu sous un autre
// angle (`spent`), lumière trop inégale autour du point (`read_between`), et à son tour de rôle.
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
    // Part des reflets dans la lumière des lampes.
    shine: f32,
};

const SURFACE_ROWS: u32 = 167u;
// Écart relatif de lumière accepté entre les pixels mélangés quand la caméra bouge.
const UNEVEN: f32 = 0.15;
// Changement de lumière accepté quand un reflet de lampe se déplace sur la surface.
const SLIDE: f32 = 0.03;
const SURFACE_OLDEST: u32 = 7u;

// Lumière reprise, et celle que ce pixel vient de calculer.
var<private> lamps_kept: bool = false;
var<private> bounced_kept: bool = false;
var<private> kept: SurfaceNote;
var<private> kept_bounced: vec3<f32> = vec3<f32>(0.0);
var<private> fresh_bounced: vec4<f32> = vec4<f32>(0.0);
var<private> moved_share: f32 = 1.0;
var<private> surface_tag: u32 = 0u;
var<private> surface_shine: f32 = 0.0;
var<private> surface_lamps: u32 = 0u;
var<private> surface_bounced: u32 = 0u;

// ESSAI, jamais pour un lot : 1 lampes et rebonds gratuits, 2 soleil aussi, 3 toute la surface,
// 4 rebonds seuls, 5 lampes seules, 6 un pixel sur deux au hasard, 7 un carreau sur deux.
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
    let b = shadow_notes[at + 1u];
    return SurfaceNote(bitcast<u32>(a.depth), a.word, b.word, b.depth);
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

// Lumière relue entre les quatre pixels de l'image d'avant autour de `at`, sans ceux d'une autre
// surface. Faux si elle y varie trop pour être mélangée : bord d'ombre, lumière toute proche.
fn read_between(at: vec2<f32>, depth: f32, slack: f32, side: vec3<f32>) -> bool {
    let size = vec2<i32>(rt_shadow_rows[MEMORY_ROWS].yz);
    let corner = floor(at - 0.5);
    let part = at - 0.5 - corner;
    var lamps = vec3<f32>(0.0);
    var bounced = vec3<f32>(0.0);
    var sum = 0.0;
    var least = 1e9;
    var most = 0.0;
    for (var i = 0u; i < 4u; i++) {
        let step = vec2<u32>(i & 1u, i >> 1u);
        let cell = vec2<i32>(corner) + vec2<i32>(step);
        let sides = select(1.0 - part, part, step == vec2<u32>(1u));
        let weight = sides.x * sides.y;
        if weight < 0.02 || any(cell < vec2<i32>(0)) || any(cell >= size) {
            continue;
        }
        let old = shadow_notes[notes_start(false) + u32(cell.y * size.x + cell.x)];
        if old.word == 0u || abs(old.depth - depth) > 2.0 * slack {
            continue;
        }
        let there = read_surface(cell);
        if (there.tag >> 31u) == 0u || dot(unpack_side(there.tag), side) < 0.98 {
            continue;
        }
        let a = decode_light(there.lamps);
        let b = decode_light(there.bounced);
        lamps += a * weight;
        bounced += b * weight;
        sum += weight;
        let light = dot(a + b / PI, LUMA);
        least = min(least, light);
        most = max(most, light);
    }
    if sum < 0.2 || most - least > UNEVEN * most + 1e-4 {
        return false;
    }
    kept.lamps = encode_rgb9e5(lamps / sum);
    kept.bounced = encode_rgb9e5(bounced / sum);
    return true;
}

// À appeler avant la lumière des lampes.
fn recall_surface(p: vec3<f32>, n: vec3<f32>, pixel: vec2<f32>, footprint: mat2x3<f32>, roughness: f32) {
    if trial() > 0u {
        let grid = vec2<u32>(pixel) / select(1u, 8u, trial() == 7u);
        let free = trial() < 6u || (((grid.x * 1597334677u) ^ (grid.y * 3812015801u)) * 2654435769u) >> 31u == 0u;
        lamps_kept = free && trial() != 4u;
        bounced_kept = free && trial() != 5u;
        kept = SurfaceNote(encode_rgb9e5(vec3<f32>(0.1)), encode_rgb9e5(vec3<f32>(0.1)), 0u, 0.0);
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
    let gap = min(slack, 0.02 * clip.w) + 0.0005 * clip.w;
    if old.word == 0u || abs(old.depth - clip.w) > gap {
        return;
    }
    let note = read_surface(cell);
    if (note.tag >> 31u) == 0u || dot(unpack_side(note.tag), n) < 0.99 {
        return;
    }
    // Angle dont le point de vue a tourné autour du point, en part de ce que le reflet supporte.
    let v0 = normalize(rt_shadow_rows[SURFACE_ROWS + 1u].xyz - p);
    let v1 = normalize(scene.camera_pos.xyz - p);
    // Un reflet de lampe est large comme la rugosité, moins de côté quand la vue est rasante.
    let width = max(roughness * roughness, 0.002) * clamp(dot(n, v1), 0.1, 1.0);
    let turned = length(v1 - v0) * (note.shine + 0.02) / (width * SLIDE);
    let still = all(abs(at - pixel) < vec2<f32>(0.02)) && turned < 1e-3;
    let spent = ((note.tag >> 22u) & 63u) + select(u32(min(ceil(turned * 63.0), 63.0)), 0u, still);
    let age = (note.tag >> 28u) & 7u;
    kept = note;
    let even = still || read_between(at, clip.w, gap, n);
    // Chaque nouveau calcul affine la moyenne, longue au repos, courte en mouvement.
    let known = min(age, select(1u, SURFACE_OLDEST, still));
    // Sans tirage au sort des lampes, il n'y a pas de grain à lisser en mouvement.
    let drawn = (myriade.grid.w & 3u) == 3u;
    moved_share = select(1.0, 1.0 / f32(known + 2u), even && (still || drawn));
    surface_tag |= select(0u, min(known + 1u, SURFACE_OLDEST) << 28u, even);
    let tile = vec2<u32>(pixel) / 8u;
    let turn = (tile.x * 5u + tile.y * 3u + u32(rt_shadow_rows[0].z)) % NOTE_REFRESH == 0u;
    if turn || spent >= 63u || !even {
        return;
    }
    surface_tag = pack_side(unpack_side(note.tag)) | 0x80000000u | (spent << 22u) | (age << 28u);
    lamps_kept = true;
    bounced_kept = true;
    kept_bounced = decode_light(kept.bounced);
}

// Lumière des lampes, reprise. Leurs ombres notées sont reprises avec elle.
fn kept_lamps(albedo: vec3<f32>) -> vec3<f32> {
    surface_lamps = kept.lamps;
    surface_shine = kept.shine;
    note = (note & 31u) | (old_note & 0x01FFFFE0u) | (note & (1u << 28u)) | 0x68000000u;
    return decode_light(kept.lamps) * albedo;
}

// Garde la lumière des lampes `light` qui vient d'être calculée ; rend celle à montrer.
fn keep_lamps(light: vec3<f32>, albedo: vec3<f32>) -> vec3<f32> {
    if !surface_on() {
        return light;
    }
    var bare = light / max(albedo, vec3<f32>(1e-3));
    surface_shine = clamp(lamp_shine / max(dot(light, LUMA), 1e-5), 0.0, 1.0);
    if moved_share < 1.0 {
        let old = decode_light(kept.lamps);
        // Un vrai changement de lumière se montre tout de suite.
        let whole = dot(max(bare, old) + decode_light(kept.bounced) / PI, LUMA);
        if all(abs(bare - old) <= 0.5 * max(bare, old) + 0.1 * whole + 1e-3) {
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
    shadow_notes[at + 1u] = ShadowNote(surface_shine, surface_tag);
}
