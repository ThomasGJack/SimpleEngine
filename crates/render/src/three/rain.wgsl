// Phase 194 — gouttes de pluie, éclaboussures et eau levée par les roues, une par instance.
// Concaténé derrière `nature/common.wgsl`, avec l'abri au groupe 2. Couleur prémultipliée.

struct Rain {
    // Une boîte de gouttes par ligne, de la plus proche à la plus large. x : demi-côté (m),
    // y : plus petite goutte (mm), z : gouttes, w : demi-côté de la boîte précédente.
    boxes: array<vec4<f32>, 3>,
    // x : décroissance de Marshall-Palmer (1/mm), y : temps de pose (s), z : temps (s),
    // w : éclaboussures réelles pour une dessinée.
    field: vec4<f32>,
    // xy : vent (m/s), zw : taille de l'image (pixels).
    motion: vec4<f32>,
    // xyz : vitesse de la caméra (m/s), w : part du soleil qui traverse les nuages.
    camera: vec4<f32>,
    // x : clarté du ciel visible, en parts de la lumière diffuse ; y : 1 si `cabin` compte.
    sky: vec4<f32>,
    // Du monde vers la boîte (−1 à 1) de l'habitacle où est la caméra.
    cabin: mat4x4<f32>,
    // Lampes proches, trois lignes chacune. xyz : place, w : portée ; rgb : intensité,
    // w : cosinus du bord du faisceau ; xyz : direction, w : cosinus du cœur.
    lamps: array<vec4<f32>, 24>,
    // Roues sur l'eau, deux lignes chacune. xyz : point de contact, w : brume (m³/s) ;
    // xy : vitesse (X, Z), z : lame d'eau (m³/s), w : rayon de la roue (m).
    wheels: array<vec4<f32>, 48>,
};

@group(1) @binding(0) var depth_tex: texture_2d<f32>;
@group(3) @binding(0) var<uniform> rain: Rain;
// Matière des gerbes (`rain_grain.rs`). r : bouffées de brume, g : filets d'eau le long de x,
// b : gouttes. Chaque couche a la même moyenne.
@group(3) @binding(1) var grain_tex: texture_2d<f32>;
@group(3) @binding(2) var grain_sampler: sampler;

const SPLASHES: u32 = 1048576u;
const SPRAY: u32 = 2097152u;
const PER_WHEEL: u32 = PARTICLES_PER_WHEELu;
const SPLASH_REACH: f32 = 9.0;
const SPLASH_TIME: f32 = 0.16;
const BIGGEST: f32 = 6.0;

// La brume des roues, floue et large, se dessine à mi-résolution, dans une couche à elle.
override MIST: bool = false;

struct Drop {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) light: vec4<f32>,
    // x : 0 goutte, 1 éclaboussure, 2 brume ; y : âge (0 à 1) ; z : hasard ; w : flou (m).
    @location(2) @interpolate(flat) kind: vec4<f32>,
    @location(3) away: f32,
};

// Dans l'habitacle, il ne pleut pas.
fn in_cabin(p: vec3<f32>) -> bool {
    let at = abs((rain.cabin * vec4<f32>(p, 1.0)).xyz);
    return rain.sky.y > 0.5 && max(at.x, max(at.y, at.z)) < 1.0;
}

fn shuffle(v: vec3<u32>) -> vec3<u32> {
    var h = v * 1664525u + 1013904223u;
    h.x += h.y * h.z;
    h.y += h.z * h.x;
    h.z += h.x * h.y;
    h = h ^ (h >> vec3<u32>(16u));
    h.x += h.y * h.z;
    h.y += h.z * h.x;
    h.z += h.x * h.y;
    return h;
}

fn chance(a: u32, b: u32) -> vec3<f32> {
    return vec3<f32>(shuffle(vec3<u32>(a, b, 77u)) >> vec3<u32>(8u)) / 16777216.0;
}

// Diamètre (mm) tiré parmi les gouttes de plus de `least` : `DropField::draw` de `se_sky`.
fn drop_size(least: f32, u: f32) -> f32 {
    let slope = rain.field.x;
    let last = 1.0 - exp(-slope * (BIGGEST - least));
    return least - log(max(1.0 - u * last, 1e-6)) / slope;
}

fn fall_speed(d: f32) -> f32 {
    return max(9.65 - 10.3 * exp(-0.6 * d), 4.0 * min(d, 0.5));
}

// Lumière qu'une goutte renvoie vers la caméra : elle montre, à l'envers, presque tout ce qui
// l'entoure (165° de champ), et envoie droit devant elle la lumière du soleil et des lampes.
fn drop_light(p: vec3<f32>) -> vec3<f32> {
    let away = normalize(p - nature.camera.xyz);
    var sum = 0.94 * rain.sky.x * nature.ambient.rgb;
    let ahead = max(dot(away, nature.sun.xyz), 0.0);
    sum += nature.sun_color.rgb * nature.sun_color.w * rain.camera.w * (0.06 + 0.9 * pow(ahead, 12.0));
    for (var i = 0u; i < 8u; i++) {
        let place = rain.lamps[3u * i];
        if place.w <= 0.0 {
            break;
        }
        let to = place.xyz - p;
        let near = max(dot(to, to), 0.04);
        let dir = to / sqrt(near);
        let color = rain.lamps[3u * i + 1u];
        let beam = rain.lamps[3u * i + 2u];
        let edge = clamp(1.0 - near / (place.w * place.w), 0.0, 1.0);
        let cone = smoothstep(color.w, max(beam.w, color.w + 1e-3), dot(-dir, beam.xyz));
        let forward = 0.06 + 0.9 * pow(max(dot(away, dir), 0.0), 8.0);
        sum += color.rgb * edge * edge * cone * forward / near;
    }
    return sum;
}

fn hidden() -> Drop {
    return Drop(vec4<f32>(0.0, 0.0, -1.0, 1.0), vec2<f32>(0.0), vec4<f32>(0.0), vec4<f32>(0.0), 1.0);
}

fn corner(v: u32) -> vec2<f32> {
    return vec2<f32>(f32(v & 1u), f32((v >> 1u) & 1u));
}

// Taille (m) d'un pixel à la distance `w` devant la caméra.
fn pixel_at(w: f32) -> f32 {
    let up = vec3<f32>(nature.view_proj[0].y, nature.view_proj[1].y, nature.view_proj[2].y);
    return 2.0 * w / (length(up) * rain.motion.w);
}

// Vrai si un trait de `a` à `b` passe tout entier d'un même côté de l'image.
fn beside(a: vec4<f32>, b: vec4<f32>) -> bool {
    // Les gouttes les plus proches dépassent leur trait de quelques pixels.
    let edge = 1.05;
    let low = max(a.xy + edge * a.w, b.xy + edge * b.w);
    let high = min(a.xy - edge * a.w, b.xy - edge * b.w);
    return any(low < vec2<f32>(0.0)) || any(high > vec2<f32>(0.0));
}

fn falling(v: u32, index: u32) -> Drop {
    var i = index;
    var k = 0u;
    while k < 2u && f32(i) >= rain.boxes[k].z {
        i -= u32(rain.boxes[k].z);
        k += 1u;
    }
    let volume = rain.boxes[k];
    let side = 2.0 * volume.x;
    let r = chance(i, k + 1u);
    let d = drop_size(volume.y, chance(i, k + 9u).x);
    let velocity = vec3<f32>(rain.motion.x, -fall_speed(d), rain.motion.y);
    let cam = nature.camera.xyz;
    let turn = fract(r + fract(velocity * rain.field.z / side) - fract(cam / side));
    let off = (turn - 0.5) * side;
    // La boîte précédente couvre déjà le milieu de celle-ci, avec des gouttes plus fines.
    if max(abs(off.x), max(abs(off.y), abs(off.z))) < volume.w {
        return hidden();
    }
    let p = cam + off;
    // Traînée laissée pendant la pose, vue depuis la caméra qui avance.
    let trail = (velocity - rain.camera.xyz) * rain.field.y;
    let head = nature.view_proj * vec4<f32>(p, 1.0);
    let tail = nature.view_proj * vec4<f32>(p - trail, 1.0);
    // Trois gouttes sur quatre sont hors de l'image : inutile de chercher leur abri.
    if head.w < 0.15 || tail.w < 0.15 || beside(head, tail) {
        return hidden();
    }
    // Part de la pose pendant laquelle la goutte est devant un point de sa traînée.
    let sharp = 0.785 * 0.001 * d / (0.001 * d + length(trail));
    let rim = 1.0 - smoothstep(0.8, 1.0, max(abs(off.x), max(abs(off.y), abs(off.z))) / volume.x);
    // Trop fine et trop loin : même au milieu de sa traînée, aucun pixel ne la montrerait.
    let most = 0.001 * d / pixel_at(min(head.w, tail.w));
    if 1.5 * sharp * rim * min(most, 1.0) < FAINT {
        return hidden();
    }
    if !drop_falls(p) || in_cabin(p) {
        return hidden();
    }
    let size = rain.motion.zw;
    let a = head.xy / head.w;
    let b = tail.xy / tail.w;
    var along = (a - b) * size;
    let long = length(along);
    along = select(vec2<f32>(0.0, 1.0), along / max(long, 1e-6), long > 1e-3);
    let across = vec2<f32>(-along.y, along.x);
    let uv = corner(v);
    let end = mix(tail, head, uv.y);
    let real = 0.001 * d / pixel_at(end.w);
    let wide = max(real, 1.0);
    let ndc = end.xy / end.w + (across * (uv.x * 2.0 - 1.0) * wide + along * (uv.y * 2.0 - 1.0) * wide * 0.5) / size;
    let covered = sharp * min(real / wide, 1.0);
    return Drop(
        vec4<f32>(ndc * end.w, end.z, end.w),
        uv,
        vec4<f32>(drop_light(p), min(covered * rim, 0.9)),
        vec4<f32>(0.0),
        end.w,
    );
}

fn splash(v: u32, index: u32) -> Drop {
    if cover.area.w < 0.5 {
        return hidden();
    }
    let start = chance(index, 21u);
    let turns = rain.field.z / SPLASH_TIME + start.x;
    let r = chance(index, 100u + u32(floor(turns)));
    let age = fract(turns);
    let cam = nature.camera.xyz;
    let near = SPLASH_REACH * sqrt(r.x);
    let at = cam.xz + near * vec2<f32>(cos(6.2831853 * r.y), sin(6.2831853 * r.y));
    let ground = cover_top(vec2<i32>(floor(cover_at(vec3<f32>(at.x, 0.0, at.y)))));
    if ground < cam.y - 30.0 {
        return hidden();
    }
    let d = drop_size(1.2, r.z);
    // Couronne d'une goutte sur un sol mouillé : quelques fois son diamètre.
    let wide = 0.001 * d * 9.0;
    let base = vec3<f32>(at.x, ground, at.y);
    let away = base - cam;
    let right = normalize(vec3<f32>(-away.z, 0.0, away.x) + vec3<f32>(1e-5, 0.0, 0.0));
    let uv = corner(v);
    let p = base + right * (uv.x - 0.5) * 2.0 * wide + vec3<f32>(0.0, uv.y * wide * 1.1, 0.0);
    let clip = nature.view_proj * vec4<f32>(p, 1.0);
    if clip.w < 0.15 {
        return hidden();
    }
    let seen = clamp(2.0 * wide / pixel_at(clip.w) / 3.0, 0.0, 1.0);
    let rim = 1.0 - smoothstep(0.7, 1.0, near / SPLASH_REACH);
    let light = vec4<f32>(drop_light(base), seen * rim * min(rain.field.w, 1.0));
    return Drop(clip, uv, light, vec4<f32>(1.0, age, r.z * 41.0 + start.y * 13.0, 0.0), clip.w);
}

// Ce qui cache moins que cela n'est pas dessiné ; sous `THIN`, un grain ne lit pas sa matière.
const FAINT: f32 = 0.0015;
const THIN: f32 = 0.001;

// Inverse de `smoothstep(0.0, 1.0, x)`.
fn rising(y: f32) -> f32 {
    return 0.5 - sin(asin(1.0 - 2.0 * clamp(y, 0.0, 1.0)) / 3.0);
}

fn wheel_spray(v: u32, index: u32) -> Drop {
    let w = index / PER_WHEEL;
    let i = index % PER_WHEEL;
    let place = rain.wheels[2u * w];
    let run = rain.wheels[2u * w + 1u];
    let speed = length(run.xy);
    // La moitié des grains fait la lame d'eau d'une flaque, le reste la brume du film.
    let sheet = i % 2u == 0u;
    if sheet == MIST {
        return hidden();
    }
    let flow = select(place.w, run.z, sheet);
    if flow <= 1e-7 || speed < 1.0 {
        return hidden();
    }
    let life = select(1.1, 0.55, sheet);
    let start = chance(index, 31u);
    let turns = rain.field.z / life + start.x;
    let r = chance(index, 300u + u32(floor(turns)));
    let q = chance(index, 9000u + u32(floor(turns)));
    let age = fract(turns) * life;
    let ahead = vec3<f32>(run.x, 0.0, run.y) / speed;
    let side = vec3<f32>(-ahead.z, 0.0, ahead.x);
    // La roue était plus loin en arrière quand ce grain est parti.
    var p = place.xyz - ahead * speed * age;
    var radius = 0.0;
    var drop = 0.0;
    // Vitesse du grain, pour le flou que laisse la pose.
    var velocity = vec3<f32>(0.0);
    if sheet {
        // Lame chassée de chaque côté, qui retombe.
        let sign = select(-1.0, 1.0, r.x > 0.5);
        let out = speed * (0.12 + 0.28 * r.y);
        let up = min(speed * (0.05 + 0.2 * r.z), 6.0);
        p += side * sign * (0.1 + out * age) + ahead * speed * 0.35 * q.x * age;
        p.y += up * age - 4.9 * age * age;
        if p.y < place.y {
            return hidden();
        }
        velocity = side * sign * out + ahead * speed * 0.35 * q.x + vec3<f32>(0.0, up - 9.8 * age, 0.0);
        radius = 0.12 + 1.1 * age;
        // Une lame se déchire en gouttes de quelques millimètres, bien plus claires qu'une brume.
        drop = 0.003;
    } else {
        // Film arraché par la bande de roulement : il suit le pneu, puis l'air l'arrête.
        let angle = 0.25 + 1.0 * r.y;
        let brake = 0.12;
        let slowed = brake * (1.0 - exp(-age / brake));
        p += -ahead * run.w * sin(angle) + vec3<f32>(0.0, run.w * (1.0 - cos(angle)), 0.0);
        p += ahead * speed * ((1.0 - cos(angle)) * slowed + 0.3 * (age - slowed));
        p.y += speed * sin(angle) * slowed * 0.6 + 0.25 * age;
        p += side * (r.x - 0.5) * (0.2 + speed * 0.09 * age);
        p += vec3<f32>(rain.motion.x, 0.0, rain.motion.y) * 0.5 * (age - slowed);
        velocity = ahead * speed * (0.3 + 0.5 * exp(-age / brake));
        radius = 0.1 + (0.35 + 0.02 * speed) * age;
        drop = 0.0002;
    }
    let clip = nature.view_proj * vec4<f32>(p, 1.0);
    if clip.w < 0.3 {
        return hidden();
    }
    // Eau portée par ce grain, étalée sur son disque : épaisseur optique `1,5 V / (d S)`.
    let share = 2.0 / f32(PER_WHEEL);
    let water = flow * life * share;
    let tau = 1.5 * water / (drop * 3.14159 * radius * radius);
    let fade = smoothstep(0.0, 0.05, age) * (1.0 - smoothstep(0.5, 1.0, age / life));
    let alpha = (1.0 - exp(-tau)) * fade * smoothstep(0.3, 1.5, clip.w);
    if alpha < 0.002 {
        return hidden();
    }
    // Le grain s'étire le long de sa course pendant la pose, et pâlit d'autant.
    let round = radius / pixel_at(clip.w);
    let tail = nature.view_proj * vec4<f32>(p - (velocity - rain.camera.xyz) * rain.field.y, 1.0);
    var along = (clip.xy / clip.w - tail.xy / max(tail.w, 0.3)) * rain.motion.zw * 0.5;
    let long = min(length(along), 3.0 * round);
    along = select(vec2<f32>(1.0, 0.0), along / max(length(along), 1e-6), long > 1e-3);
    let across = vec2<f32>(-along.y, along.x);
    let pale = alpha * round / (round + 0.5 * long);
    // Le carré laisse le bord du disque, où il n'y a presque plus rien à voir : il s'arrête là où
    // même le point le plus clair de la matière ne serait pas dessiné. `least` : `body` à ce bord.
    var least = max(THIN, FAINT * GRAIN_MEAN) / pale;
    if !sheet {
        least = max(THIN / pale, (0.1 + 0.9 * rising(FAINT / (0.8 * pale))) / (0.25 + 0.75 / GRAIN_MEAN));
    }
    let uv = (corner(v) * 2.0 - 1.0) * min(1.0 - rising(least), 0.92);
    let shift = 2.0 * (along * uv.x * (round + 0.5 * long) + across * uv.y * round) / rain.motion.zw;
    let kind = vec4<f32>(select(2.0, 3.0, sheet), age / life, q.y * 50.0, radius);
    let light = vec4<f32>(drop_light(p), pale);
    return Drop(clip + vec4<f32>(shift * clip.w, 0.0, 0.0), uv, light, kind, clip.w);
}

@vertex
fn vs_rain(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> Drop {
    if i >= SPRAY {
        return wheel_spray(v, i - SPRAY);
    }
    if i >= SPLASHES {
        return splash(v, i - SPLASHES);
    }
    return falling(v, i);
}

@fragment
fn fs_rain(in: Drop) -> @location(0) vec4<f32> {
    // La brume lit le décor au premier pixel de son carré de deux sur deux (`post.wgsl`).
    let at = select(in.clip.xy, 2.0 * floor(in.clip.xy) + 0.5, MIST);
    let depth = textureLoad(depth_tex, vec2<i32>(at), 0).r;
    let ndc = vec2<f32>(at.x / rain.motion.z, 1.0 - at.y / rain.motion.w) * 2.0 - 1.0;
    // Dernière composante d'un point ramené de l'écran : l'inverse de sa distance.
    let inverse = nature.inv_view_proj;
    let behind = 1.0 / max(inverse[0].w * ndc.x + inverse[1].w * ndc.y + inverse[2].w * depth + inverse[3].w, 1e-6);
    if behind < in.away {
        discard;
    }
    var alpha = in.light.a;
    if in.kind.x < 0.5 {
        let x = in.uv.x * 2.0 - 1.0;
        alpha *= (1.0 - x * x) * 1.5 * smoothstep(0.0, 0.15, in.uv.y) * smoothstep(1.0, 0.85, in.uv.y);
    } else if in.kind.x < 1.5 {
        // Couronne qui s'ouvre, et ses gouttelettes en cloche.
        let age = in.kind.y;
        let q = vec2<f32>(in.uv.x * 2.0 - 1.0, in.uv.y);
        var ink = 0.0;
        for (var i = 0; i < 6; i++) {
            let h = fract(sin(vec2<f32>(f32(i) * 12.9898 + in.kind.z, f32(i) * 78.233 + in.kind.z)) * 43758.547);
            let across = (f32(i) - 2.5) / 2.5 * (0.35 + 0.65 * h.x);
            let high = (0.4 + 0.6 * h.y) * 4.0 * age * (1.0 - age);
            let gap = distance(q, vec2<f32>(across * age, high));
            ink = max(ink, smoothstep(0.13, 0.05, gap));
        }
        let ring = abs(length(vec2<f32>(q.x, q.y * 4.0)) - 0.2 - 0.6 * age);
        ink = max(ink, smoothstep(0.1, 0.0, ring) * 0.6);
        alpha *= ink * (1.0 - age) * 0.6;
    } else {
        let r = length(in.uv);
        // Les coins du carré sont vides.
        if r >= 1.0 {
            discard;
        }
        let sheet = in.kind.x > 2.5;
        let soft = clamp((behind - in.away) / max(in.kind.w, 0.05), 0.0, 1.0);
        // Bords nuls au bord du carré, quel que soit le bruit.
        let body = smoothstep(1.0, 0.0, r);
        // Presque rien à voir : inutile de lire la matière.
        if alpha * body * soft < THIN {
            discard;
        }
        // Une lame d'eau garde sa taille réelle, filets et gouttes ; une brume s'étire avec le grain.
        let across = select(0.4, in.kind.w / GRAIN_SPAN, sheet);
        let start = vec2<f32>(in.kind.z, in.kind.z * 7.13);
        let texel = GRAIN_SIDE * across * pixel_at(in.away) * select(1.0, 2.0, MIST) / in.kind.w;
        let grain = textureSampleLevel(grain_tex, grain_sampler, in.uv * across + start, log2(max(texel, 1.0))).rgb / GRAIN_MEAN;
        // En vieillissant, les filets se défont en gouttes.
        let water = mix(grain.g, grain.b, smoothstep(0.1, 0.5, in.kind.y));
        // Une brume s'effiloche : son bord suit les bouffées, pas le disque du grain.
        let wisp = smoothstep(0.1, 1.0, body * (0.25 + 0.75 * grain.r)) * 0.8;
        alpha = min(alpha * soft * select(wisp, body * water, sheet), 0.95);
    }
    if alpha < FAINT {
        discard;
    }
    return vec4<f32>(in.light.rgb * alpha, alpha);
}
