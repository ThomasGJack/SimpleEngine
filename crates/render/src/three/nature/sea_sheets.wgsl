// Nappes de la mer (phase 196) : la surface autour de la caméra, en carrés emboîtés deux fois plus
// larges chacun ; les plus lointains servent plusieurs images. Chaque nappe ne garde que les vagues que son pas peut
// montrer ; ce qu'elle perd devient de l'éclat. Seuls les carreaux que l'image lira sont calculés.

@group(0) @binding(0) var<uniform> sea: Sea;
@group(0) @binding(1) var bends: texture_2d_array<f32>;
@group(0) @binding(2) var turns: texture_2d_array<f32>;
@group(0) @binding(3) var bed: texture_2d<f32>;
@group(0) @binding(4) var smooth_: sampler;

// Points par côté d'un carreau, comme `TILE` dans `sea.rs`.
const TILE: f32 = 32.0;

struct SheetOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) level: u32,
};

// `tile` : colonne et rangée du carreau, huit bits chacune, puis la nappe.
@vertex
fn vs_sheet(@builtin(vertex_index) vi: u32, @location(0) tile: u32) -> SheetOut {
    let corner = vec2<f32>(f32((0x32u >> vi) & 1u), f32((0x2cu >> vi) & 1u));
    let at = vec2<f32>(f32(tile & 255u), f32((tile >> 8u) & 255u));
    let uv = (at + corner) * TILE / sea.white.z;
    return SheetOut(vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0), uv, tile >> 16u);
}

struct RipplesIn {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_ripples(@builtin(vertex_index) vi: u32) -> RipplesIn {
    let uv = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    return RipplesIn(vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0), uv);
}

struct Sheet {
    // Hauteur, pentes X et Z, écume.
    @location(0) surface: vec4<f32>,
    // Avancée de la lèvre d'un rouleau (X, Z), sa chute, écart type de la hauteur ici.
    @location(1) lip: vec4<f32>,
};

// Ce qui reste d'une écume après 1,2, 2,8 et 5 secondes : elle s'efface en 3,5 s (Monahan).
const FADED: vec3<f32> = vec3<f32>(0.71, 0.45, 0.24);

struct Bent {
    k: vec2<f32>,
    a: f32,
    phase: f32,
    // Taille de `k`.
    steep: f32,
};

// Vague `i` au point `p` : ce que le fond en a fait.
fn bent(i: i32, p: vec2<f32>, uv: vec2<f32>, coast: bool, sheet: SeaSheet) -> Bent {
    let w = sea.waves[i];
    var out: Bent;
    out.k = w.wave.xy;
    out.a = w.wave.z;
    out.steep = w.more.w;
    out.phase = dot(w.wave.xy, p) + w.wave.w;
    if sheet.clock.x > 0.0 {
        out.phase += sqrt(SEA_GRAVITY * out.steep) * sheet.clock.x;
    }
    if coast {
        let layer = i32(w.more.x);
        let b = textureSampleLevel(bends, smooth_, uv, layer, 0.0);
        let t = textureSampleLevel(turns, smooth_, uv, layer, 0.0);
        out.phase += b.x * 8.0 + b.y;
        out.k += t.xy;
        out.a *= t.z;
        out.steep = max(length(out.k), 1e-5);
    }
    // Une vague plus courte que quatre pas ne tient pas dans la nappe.
    if !coast && f32(i) < sheet.clock.y {
        return out;
    }
    out.a *= sea_step(2.2, 4.5, 2.0 * PI / (out.steep * sheet.place.z));
    return out;
}

fn in_coast(p: vec2<f32>) -> bool {
    if sea.grids.x < 1.0 {
        return false;
    }
    let far = sea.coast.xy + (sea.grids.zw - 1.0) * sea.coast.w;
    return all(p >= sea.coast.xy) && all(p <= far);
}

@fragment
fn fs_sheet(in: SheetOut) -> Sheet {
    let sheet = sea.sheets[in.level];
    let cell = sheet.place.z;
    let count = i32(sheet.place.w);
    let p = sheet.place.xy + in.uv * sea.white.z * cell;
    let coast = in_coast(p);
    let uv = ((p - sea.coast.xy) / sea.coast.z + 0.5) / max(sea.grids.xy, vec2<f32>(1.0));
    var shore = vec2<f32>(1e4, 0.0);
    if coast {
        shore = textureSampleLevel(bed, smooth_, ((p - sea.coast.xy) / sea.coast.w + 0.5) / sea.grids.zw, 0.0).xy;
    }
    // Déplacement horizontal des grains d'eau et ses variations.
    var shift = vec2<f32>(0.0);
    var stretch = vec3<f32>(0.0);
    var energy = 0.0;
    // Cambrure de l'eau : maintenant, puis à trois instants passés au même endroit.
    var curl = 0.0;
    var curls = vec3<f32>(0.0);
    for (var i = 0; i < count; i++) {
        let w = bent(i, p, uv, coast, sheet);
        let u = w.k / w.steep;
        let s = w.a * sin(w.phase);
        let c = w.a * cos(w.phase);
        shift -= u * s;
        stretch -= vec3<f32>(u.x * w.k.x, u.x * w.k.y, u.y * w.k.y) * c;
        energy += w.a * w.a;
        curl += w.steep * c;
        let wave = sea.waves[i];
        let cosines = vec3<f32>(wave.past.xz, wave.more.y);
        let sines = vec3<f32>(wave.past.yw, wave.more.z);
        curls += w.steep * (c * cosines - s * sines);
    }
    let kept = max(sheet.lost.y, 1e-3);
    let local = sqrt(energy / 2.0) / kept;
    let form = sea_form(sea.state, shore.x, shore.y, local);
    let loose = sea_loose(form);
    let rest = p - shift * loose;
    let coast_there = coast && in_coast(rest);
    let uv_there = ((rest - sea.coast.xy) / sea.coast.z + 0.5) / max(sea.grids.xy, vec2<f32>(1.0));
    var c = 0.0;
    var s = 0.0;
    var dc = vec2<f32>(0.0);
    var ds = vec2<f32>(0.0);
    var along = vec2<f32>(0.0);
    for (var i = 0; i < count; i++) {
        let w = bent(i, rest, uv_there, coast_there, sheet);
        let wc = w.a * cos(w.phase);
        let ws = w.a * sin(w.phase);
        c += wc;
        s += ws;
        dc -= w.k * ws;
        ds += w.k * wc;
        along += w.k * w.a * w.a;
    }
    // Les grains se serrent sous les crêtes : la pente y est plus raide que la somme.
    let xx = 1.0 - stretch.x * loose;
    let xz = -stretch.y * loose;
    let zz = 1.0 - stretch.z * loose;
    dc = vec2<f32>(dc.x * xx + dc.y * xz, dc.x * xz + dc.y * zz);
    ds = vec2<f32>(ds.x * xx + ds.y * xz, ds.x * xz + ds.y * zz);
    let here = sea_surface(form, c, s);
    let e = 0.02 / max(form.number, 0.02);
    let next_x = sea_surface(form, c + dc.x * e, s + ds.x * e).x;
    let next_z = sea_surface(form, c + dc.y * e, s + ds.y * e).x;
    let slope = vec2<f32>(next_x - here.x, next_z - here.x) / e;

    // Temps écoulé depuis que la crête est passée ici, en part de période.
    let size = length(vec2<f32>(c, s));
    let age = fract(-atan2(s, c) / (2.0 * PI) + 1.0);
    // Les vagues courtes, montées sur les grandes, décident de la place de chaque mouton.
    if cell < CHOP_CELL {
        let q = p + sea.tiles[0].xy;
        for (var i = 0; i < 32; i++) {
            let w = sea.ripples[i];
            let k = length(w.xy);
            let phase = dot(w.xy, q) + w.w;
            let turns = sqrt(SEA_GRAVITY * k) * (vec4<f32>(0.0, 1.2, 2.8, 5.0) + sheet.clock.x);
            let crests = k * w.z * cos(phase + turns);
            curl += crests.x;
            curls += crests.yzw;
        }
    }
    // Au large, une crête trop cambrée moutonne, et son écume reste sur place un moment.
    let first = max(sheet.lost.z, 1e-5) * sea.white.x;
    let shares = vec4<f32>(curl, curls) / first;
    let caps = smoothstep(vec4<f32>(0.9), vec4<f32>(1.5), shares) * vec4<f32>(1.0, FADED);
    var foam = max(max(caps.x, caps.y), max(caps.z, caps.w));
    // Une nappe trop grossière ne sait plus où : il reste la part de mer blanche.
    let known = smoothstep(0.35, 0.7, sheet.lost.w);
    foam = mix(sea.white.y, foam, known);
    // Près du bord, c'est le fond qui les brise.
    foam *= sea_step(0.4, 1.4, shore.x / max(sea.state.y, 0.1));
    var out: Sheet;
    out.lip = vec4<f32>(0.0, 0.0, 0.0, local);
    if form.shallow {
        let broken = sea_step(0.9, 1.3, here.y);
        // La mousse suit la crête, puis se défait ; il n'en reste qu'un voile avant la suivante.
        let fresh_foam = exp(-6.0 * max(age - 0.06, 0.0));
        // Sur le sable, l'eau n'en porte plus que des traînées.
        let spread_out = mix(0.42, 1.0, sea_step(-0.1, 0.5, shore.x / max(sea.state.y, 0.1)));
        foam = max(foam, broken * (0.12 + 0.88 * fresh_foam) * spread_out);
        // La crête d'une vague plongeante se jette en avant juste après avoir cédé.
        let xi = iribarren(shore.y, sea.state.y, sea.state.z);
        let plunging = sea_step(0.4, 0.65, xi) * sea_step(3.6, 3.0, xi);
        let fresh = sea_step(0.85, 1.05, here.y) * sea_step(1.7, 1.25, here.y);
        let crest = exp(-pow(atan2(s, c) / 0.4, 2.0));
        let throw_ = plunging * fresh * crest * min(size, form.limit) * step(0.15, shore.x);
        let ahead = along / max(length(along), 1e-6);
        out.lip = vec4<f32>(ahead * throw_ * 1.7, -0.55 * throw_, local);
    }
    out.surface = vec4<f32>(here.x, slope, clamp(foam, 0.0, 1.0));
    return out;
}

// Motif `which` de rides, qui se répète : pentes seules.
fn motif(uv: vec2<f32>, which: i32) -> vec4<f32> {
    let p = uv * tile_side(which);
    var slope = vec2<f32>(0.0);
    let from_ = which * 32;
    for (var i = from_; i < from_ + 32; i++) {
        let w = sea.ripples[i];
        slope -= w.xy * w.z * sin(dot(w.xy, p) + w.w);
    }
    return vec4<f32>(slope, 0.0, 0.0);
}

struct Motifs {
    @location(0) longest: vec4<f32>,
    @location(1) long: vec4<f32>,
    @location(2) short: vec4<f32>,
    @location(3) shortest: vec4<f32>,
};

@fragment
fn fs_ripples(in: RipplesIn) -> Motifs {
    return Motifs(motif(in.uv, 0), motif(in.uv, 1), motif(in.uv, 2), motif(in.uv, 3));
}
