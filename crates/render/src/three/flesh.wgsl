// Chair d'un personnage (phase 181) : écart d'un sommet à sa place donnée par les os, et normale
// de la peau déformée. Copie de `FleshBody::displace` (se_anim) ; rangement : `FleshBody::pack`.
// Lit le tableau `joints` du shader qui l'inclut.

struct Fleshed {
    position: vec3<f32>,
    normal: vec3<f32>,
    // Écart (m) avec la peau au repos, −1 hors de la carte de déformation.
    strain: f32,
};

// Bits de poids fort de `start` (`FleshLook`).
const FLESH_STRAIN: u32 = 0x80000000u;
const FLESH_HIDDEN: u32 = 0x40000000u;

// Couleur linéaire de la carte de déformation : du bleu (0) au rouge (35 mm).
fn strain_color(strain: f32) -> vec3<f32> {
    let t = clamp(strain / 0.035, 0.0, 1.0);
    var c = mix(vec3<f32>(0.107, 0.187, 0.571), vec3<f32>(0.107, 0.479, 0.708), clamp(t / 0.12, 0.0, 1.0));
    c = mix(c, vec3<f32>(0.263, 0.672, 0.604), clamp((t - 0.12) / 0.28, 0.0, 1.0));
    c = mix(c, vec3<f32>(0.979, 0.745, 0.171), clamp((t - 0.40) / 0.22, 0.0, 1.0));
    return mix(c, vec3<f32>(0.847, 0.089, 0.033), clamp((t - 0.62) / 0.38, 0.0, 1.0));
}

// Poids de la surface lisse (B-spline quadratique) et leurs pentes.
fn flesh_weights(f: f32) -> mat2x3<f32> {
    let a = 0.5 - f;
    let b = 0.5 + f;
    return mat2x3<f32>(
        vec3<f32>(0.5 * a * a, 0.75 - f * f, 0.5 * b * b),
        vec3<f32>(-a, -2.0 * f, b),
    );
}

fn flesh_fade(k: u32, along: f32) -> f32 {
    return clamp((0.40 - abs(along - 0.15 - 0.35 * f32(k))) / 0.10, 0.0, 1.0);
}

// `position`, `normal` : sommet au repos ; `skinned` : le même placé par les os ; `turned` :
// sa normale.
fn flesh(place: u32, base: u32, position: vec3<f32>, normal: vec3<f32>, ids: vec4<u32>, weights: vec4<f32>, skinned: vec3<f32>, turned: vec3<f32>) -> Fleshed {
    var out = Fleshed(skinned, turned, -1.0);
    if place == 0u {
        return out;
    }
    if (place & FLESH_HIDDEN) != 0u {
        // Tous les sommets au même point : rien à dessiner.
        out.position = vec3<f32>(0.0);
        return out;
    }
    let start = place & ~(FLESH_STRAIN | FLESH_HIDDEN);
    var shift = vec3<f32>(0.0);
    var tilt = vec3<f32>(0.0);
    var along = vec4<f32>(0.0);
    for (var b = 0u; b < 4u; b++) {
        let head = start + 2u * ids[b];
        let info = joints[head][3];
        if weights[b] <= 0.0 || info.y == 0.0 {
            continue;
        }
        let row0 = joints[head][0];
        let row1 = joints[head][1];
        let row2 = joints[head][2];
        let rest = vec4<f32>(position, 1.0);
        let p = vec3<f32>(dot(row0, rest), dot(row1, rest), dot(row2, rest));
        along[b] = clamp(p.z * info.w, 0.0, 1.0);
        let columns = i32(info.y);
        let lines = i32(info.z);
        let u = fract(atan2(p.y, p.x) / 6.28318531) * info.y;
        let v = clamp(p.z * info.w * info.z - 0.5, 0.0, info.z - 1.0);
        let near = vec2<f32>(floor(u + 0.5), floor(v + 0.5));
        let across = flesh_weights(u - near.x);
        let down = flesh_weights(v - near.y);
        var d = vec3<f32>(0.0);
        var du = vec3<f32>(0.0);
        var dv = vec3<f32>(0.0);
        for (var j = 0; j < 3; j++) {
            let line = clamp(i32(near.y) + j - 1, 0, lines - 1) * columns;
            for (var i = 0; i < 3; i++) {
                let cell = u32(line + (i32(near.x) + i - 1 + columns) % columns);
                let c = joints[start + u32(info.x) + cell / 4u][cell % 4u].xyz;
                d += c * (across[0][i] * down[0][j]);
                du += c * (across[1][i] * down[0][j]);
                dv += c * (across[0][i] * down[1][j]);
            }
        }
        // Relevé → liaison : rotation inverse, à l'échelle près.
        let turn = mat3x3<f32>(row0.xyz, row1.xyz, row2.xyz);
        let shrink = 1.0 / max(dot(row0.xyz, row0.xyz), 1e-12);
        let m = joints[base + ids[b]];
        let bone = mat3x3<f32>(m[0].xyz, m[1].xyz, m[2].xyz);
        shift += bone * (turn * d) * (shrink * weights[b]);
        // La peau penche quand l'écart change d'une cellule à l'autre.
        let n = normalize(vec3<f32>(dot(row0.xyz, normal), dot(row1.xyz, normal), dot(row2.xyz, normal)));
        let r = max(length(p.xy), 0.01);
        let around = vec3<f32>(-p.y, p.x, 0.0) / r;
        let slope = around * (dot(du, n) * info.y / (6.28318531 * r))
            + vec3<f32>(0.0, 0.0, dot(dv, n) * info.w * info.z);
        tilt += normalize(bone * (turn * (n - slope))) * weights[b];
    }
    let skin = skinned + shift;
    // Un os qui porte la moitié d'un sommet suffit à le sortir : son voisin ne voit pas toujours
    // la même surface.
    var held = vec3<f32>(0.0);
    for (var b = 0u; b < 4u; b++) {
        let head = start + 2u * ids[b];
        if weights[b] <= 0.0 || joints[head][3].y == 0.0 {
            continue;
        }
        // Au creux d'un angle, sortir d'une surface ne doit pas laisser dans l'autre.
        var push = vec3<f32>(0.0);
        for (var k = 0u; k < 3u; k++) {
            let wall = joints[head + 1u][k];
            let depth = wall.w - dot(wall.xyz, skin + held + push);
            push += wall.xyz * clamp(depth * max(flesh_fade(k, along[b]), joints[head + 1u][3][k]), 0.0, 0.06);
        }
        held += push * min(2.0 * weights[b], 1.0);
    }
    out.position = skin + held;
    if (place & FLESH_STRAIN) != 0u {
        out.strain = length(out.position - skinned);
    }
    if dot(tilt, tilt) > 0.25 {
        out.normal = tilt * length(turned);
    }
    return out;
}
