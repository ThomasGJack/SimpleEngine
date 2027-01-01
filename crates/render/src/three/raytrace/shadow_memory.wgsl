// Mémoire des ombres (Tamis) : ce que le décor immobile laisse passer vers le soleil ou vers une
// lampe ne change pas d'une image à l'autre. Un pixel garde donc la réponse de ses rayons, et la
// reprend à l'image suivante là où le même point du décor est affiché. Un rayon n'est relancé
// que si cette réponse n'est pas sûre : bord d'ombre, pénombre, surface qui vient d'apparaître. Ce qui
// bouge est cherché à chaque image, et chaque carré de 8 x 8 pixels est revérifié à tour de rôle.
//
// Lignes de `rt_shadow_rows` à partir de `MEMORY_ROWS` : x = 1 si l'image d'avant est relisible, y et
// z = taille de l'image, w = 1 si cette image s'écrit dans la deuxième moitié ; quatre lignes : matrice
// de l'image d'avant ; une ligne : numéros des seize lampes, quatre par nombre (5 bits chacun) ; puis
// huit boîtes de deux lignes : ce que le décor vient de gagner ou de perdre (w : leur nombre).
struct ShadowNote {
    // Profondeur linéaire du point affiché.
    depth: f32,
    // Soleil (bits 0 à 4), deux lampes (numéro puis réponse, bits 5 à 14 et 15 à 24), bit 27 : lumière
    // des lampes et du décor reprise (`surface_memory.wgsl`), bits 28 à 30 :
    // rayons épargnés (soleil, lampes), bit 31 : pixel écrit.
    word: u32,
};
@group(0) @binding(37) var<storage, read_write> shadow_notes: array<ShadowNote>;

override REMEMBER: bool = false;

const MEMORY_ROWS: u32 = 145u;
const NOTE_WRITTEN: u32 = 0x80000000u;
// Réponses : 0 mêlée ou inconnue, puis les trois suivantes.
const NOTE_LIT: u32 = 1u;
const NOTE_DARK: u32 = 2u;
// Rien à chercher ici (dos à la lumière) : ce pixel ne dit rien à ses voisins.
const NOTE_SILENT: u32 = 3u;
// Images d'accord avant de croire une réponse.
const NOTE_TRUSTED: u32 = 5u;
// Un carré sur tant est revérifié à chaque image.
const NOTE_REFRESH: u32 = 8u;
const NO_LAMP: u32 = 31u;

// Ce que ce pixel écrira, et ce qu'il relit.
// Au départ, rien n'est cherché vers le soleil et les deux places de lampe sont vides.
var<private> note: u32 = 0x000F83E3u;
var<private> lamp_notes: u32 = 0u;
var<private> old_cell: vec2<i32> = vec2<i32>(-1);
var<private> old_note: u32 = 0u;
// Ce pixel revérifie tout à cette image.
var<private> checks: bool = true;
// Réponse connue pour les rayons en cours, puis ce qu'ils trouvent : tous libres, tous arrêtés par
// le décor.
var<private> known: u32 = 0u;
var<private> all_clear: bool = true;
var<private> all_blocked: bool = true;
var<private> stopped_by_mover: bool = false;

fn notes_start(now: bool) -> u32 {
    let size = vec2<u32>(rt_shadow_rows[MEMORY_ROWS].yz);
    let second = (rt_shadow_rows[MEMORY_ROWS].w > 0.5) == now;
    return select(0u, size.x * size.y, second);
}

// Retrouve le point dans l'image d'avant. `footprint` : ses dérivées à l'écran.
fn recall(p: vec3<f32>, pixel: vec2<f32>, footprint: mat2x3<f32>) {
    let row = rt_shadow_rows[MEMORY_ROWS];
    if row.x < 0.5 {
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
    let ndc = clip.xy / clip.w;
    let at = vec2<f32>(0.5 + 0.5 * ndc.x, 0.5 - 0.5 * ndc.y) * row.yz;
    if any(at < vec2<f32>(0.0)) || any(at >= row.yz) {
        return;
    }
    let cell = vec2<i32>(at);
    let old = shadow_notes[notes_start(false) + u32(cell.y) * u32(row.y) + u32(cell.x)];
    // Un pixel et demi de pente, sans dépasser deux centièmes de la distance.
    let slack = 1.5 * (length(footprint[0]) + length(footprint[1]));
    if old.word == 0u || abs(old.depth - clip.w) > min(slack, 0.02 * clip.w) + 0.0005 * clip.w {
        return;
    }
    old_cell = cell;
    old_note = old.word;
    let tile = vec2<u32>(pixel) / 8u;
    checks = (tile.x * 5u + tile.y * 3u + u32(rt_shadow_rows[0].z)) % NOTE_REFRESH == 0u;
}

// Le soleil arrivait-il en `p` à travers ce que le décor vient de gagner ou de perdre ? Les boîtes sont
// élargies par le processeur de l'étendue du soleil.
fn scenery_changed(p: vec3<f32>, dir: vec3<f32>) -> bool {
    let count = u32(rt_shadow_rows[MEMORY_ROWS + 6u].w);
    // Pas de sortie en cours de boucle : le rendu logiciel (lavapipe) plante sur les rayons qui suivent.
    var met = false;
    for (var i = 0u; i < count; i++) {
        met = met || meets_box(MEMORY_ROWS + 6u + 2u * i, p, dir, 2000.0);
    }
    return met;
}

// Réponse notée pour la lumière `lamp` (`NO_LAMP` : le soleil), avec son âge.
fn note_of(word: u32, lamp: u32) -> u32 {
    if word == 0u {
        return 0u;
    }
    if lamp == NO_LAMP {
        return word & 31u;
    }
    if ((word >> 5u) & 31u) == lamp {
        return (word >> 10u) & 31u;
    }
    if ((word >> 15u) & 31u) == lamp {
        return (word >> 20u) & 31u;
    }
    return NOTE_SILENT;
}

// Réponse sûre de l'image d'avant, 0 sinon : le point et ses voisins, jusqu'à deux pixels, disent
// la même chose depuis plusieurs images.
fn sure_answer(lamp: u32) -> u32 {
    if checks || old_note == 0u {
        return 0u;
    }
    let own = note_of(old_note, lamp);
    let answer = own & 3u;
    if answer == 0u || answer == NOTE_SILENT || (own >> 2u) < NOTE_TRUSTED {
        return 0u;
    }
    let size = vec2<i32>(rt_shadow_rows[MEMORY_ROWS].yz);
    let first = notes_start(false);
    var agree = 0u;
    for (var i = 0u; i < 8u; i++) {
        // Quatre coins à un pixel, puis quatre points à deux pixels.
        let s = select(-1, 1, (i & 1u) == 1u);
        let t = select(-1, 1, (i & 2u) == 2u);
        let step = select(vec2<i32>(s + t, s - t), vec2<i32>(s, t), i < 4u);
        let cell = old_cell + step;
        if any(cell < vec2<i32>(0)) || any(cell >= size) {
            continue;
        }
        let there = note_of(shadow_notes[first + u32(cell.y * size.x + cell.x)].word, lamp);
        if (there & 3u) == NOTE_SILENT {
            continue;
        }
        if (there & 3u) != answer || (there >> 2u) < NOTE_TRUSTED {
            return 0u;
        }
        agree++;
    }
    return select(0u, answer, agree >= 4u);
}

// À appeler avant les rayons d'une lumière ; `NOTE_DARK` : aucun n'est utile.
fn begin_rays(lamp: u32) -> u32 {
    known = 0u;
    if !REMEMBER {
        return 0u;
    }
    all_clear = true;
    all_blocked = true;
    stopped_by_mover = false;
    known = sure_answer(lamp);
    return known;
}

// Un rayon a laissé passer `part` à travers le décor et ce qui bouge.
fn ray_answered(part: vec3<f32>) {
    all_clear = all_clear && all(part == vec3<f32>(1.0));
    all_blocked = all_blocked && all(part == vec3<f32>(0.0)) && !stopped_by_mover;
}

fn still_clear() -> bool {
    return REMEMBER && known == NOTE_LIT;
}

fn mover_stops() {
    stopped_by_mover = true;
}

// Un rayon s'est arrêté dans l'eau : il ne dit rien du décor.
fn forget_rays() {
    all_clear = false;
    all_blocked = false;
}

// Note à garder une fois tous les rayons de la lumière lancés.
fn rays_noted(lamp: u32) -> u32 {
    let before = note_of(old_note, lamp);
    if known != 0u {
        return before;
    }
    let answer = select(select(0u, NOTE_DARK, all_blocked), NOTE_LIT, all_clear);
    if answer == 0u {
        return 0u;
    }
    let age = select(0u, before >> 2u, (before & 3u) == answer);
    return answer | (min(age + 1u, 7u) << 2u);
}

fn note_sun() {
    if REMEMBER {
        note = (note & ~31u) | rays_noted(NO_LAMP) | select(0u, 1u << 28u, known != 0u);
    }
}

// Numéro qui suit la lampe `index` d'une image à l'autre ; `NO_LAMP` : elle vient de changer.
fn lamp_name(index: u32) -> u32 {
    if !REMEMBER {
        return NO_LAMP;
    }
    let four = u32(rt_shadow_rows[MEMORY_ROWS + 5u][index >> 2u]);
    return (four >> (5u * (index & 3u))) & 31u;
}

fn note_lamp(lamp: u32) {
    if REMEMBER && lamp != NO_LAMP && lamp_notes < 2u {
        let place = 5u + 10u * lamp_notes;
        note = (note & ~(1023u << place)) | ((lamp | (rays_noted(lamp) << 5u)) << place);
        note |= select(0u, 1u << (29u + lamp_notes), known != 0u);
        lamp_notes++;
    }
}

fn write_note(clip: vec4<f32>) {
    let size = vec2<u32>(rt_shadow_rows[MEMORY_ROWS].yz);
    let pixel = vec2<u32>(clip.xy);
    if size.x == 0u || any(pixel >= size) {
        return;
    }
    shadow_notes[notes_start(true) + pixel.y * size.x + pixel.x] = ShadowNote(1.0 / clip.w, note | NOTE_WRITTEN);
    write_surface(pixel);
}

