// Phase 123 — lumière dans la fumée, sur une grille deux fois plus grossière. Suit sim.wgsl
// (mêmes groupes 0 et 1) et effects/lights.wgsl.
//
// Sortie : rgb = lumière reçue de partout (∫ L dω : flammes du volume, lampes, ciel) ;
// a = part du soleil qui arrive (décor et fumée), dosée à l'affichage selon l'angle.

@group(2) @binding(0) var<uniform> lights: Lights;
@group(2) @binding(1) var shadow_map: texture_depth_2d_array;
@group(2) @binding(2) var point_shadow_map: texture_depth_2d_array;
@group(2) @binding(3) var shadow_sampler: sampler_comparison;
@group(2) @binding(4) var light_out: texture_storage_3d<rgba16float, write>;
@group(2) @binding(5) var<storage, read_write> layers: array<atomic<u32>, 96>;

// Agrandit la tranche du point d'indice `at` pour que l'affichage y passe. La lumière déborde d'une
// cellule grossière tout autour, et le gaz avance de `v` cellules avant le prochain pas.
fn mark_layer(at: vec3<f32>, v: vec3<f32>) {
    let cells = vec3<f32>(P.dims.xyz);
    let size = grid_size();
    let lo = place_of(clamp(min(at, at + v) - 2.0, vec3<f32>(0.0), cells)) / size;
    let hi = place_of(clamp(max(at, at + v) + 2.0, vec3<f32>(0.0), cells)) / size;
    let first = 6u * min(u32(at.y / cells.y * f32(LAYERS)), LAYERS - 1u);
    let from_low = vec3<u32>(ceil((1.0 - lo) * LAYER_UNITS));
    let from_high = vec3<u32>(ceil(hi * LAYER_UNITS));
    for (var a = 0u; a < 3u; a++) {
        atomicMax(&layers[first + a], from_low[a]);
        atomicMax(&layers[first + 3u + a], from_high[a]);
    }
}

// Diffusions multiples (Wrenninge, 2013) : chaque diffusion de plus éclaire comme une
// fumée deux fois plus claire, avec la part que l'albédo laisse passer.
fn scattered(tau: f32) -> vec3<f32> {
    let a = P.look.rgb * 0.5;
    return vec3<f32>(exp(-tau)) + a * exp(-0.5 * tau) + a * a * exp(-0.25 * tau);
}

@compute @workgroup_size(4, 4, 4)
fn cs_light(@builtin(global_invocation_id) gid: vec3<u32>) {
    let dims = P.dims.xyz / 2u;
    if any(gid >= dims) {
        return;
    }
    let size = grid_size();
    let at = (vec3<f32>(gid) + 0.5) * 2.0;
    let p = place_of(at);
    let world = P.mesh.origin_h.xyz + p;
    // Rien à éclairer ni à montrer ici ni autour : une lumière nulle, que l'affichage prend pour
    // de l'air vide (voir `volume_sample`).
    var dense = 0.0;
    var flame = 0.0;
    // Ce que le gaz emporte d'un pas au suivant : la flamme se lit un pas plus tôt.
    let cells = vec3<f32>(P.dims.xyz);
    let v = textureSampleLevel(vel_in, linear_clamp, at / cells, 0.0).xyz * P.time.x / widths(vec3<i32>(at));
    // Les huit cellules fines d'ici, puis leurs voisines.
    for (var k = 0; k < 16; k++) {
        let corner = vec3<f32>(f32(k & 1), f32((k >> 1) & 1), f32((k >> 2) & 1)) - 0.5;
        let q = at + corner * select(1.0, 4.0, k > 7);
        dense = max(dense, extinction_at(clamp(place_of(q), vec3<f32>(0.0), size)));
        flame = max(flame, textureSampleLevel(vel_in, linear_clamp, q / cells, 0.0).w);
        flame = max(flame, textureSampleLevel(vel_in, linear_clamp, (q - v) / cells, 0.0).w);
    }
    if dense < 1e-4 && flame <= 0.0 {
        textureStore(light_out, vec3<i32>(gid), vec4<f32>(0.0, 0.0, 0.0, 1.0));
        return;
    }
    mark_layer(at, v);
    var fluence = vec3<f32>(0.0);
    // Flammes du volume : un paquet = une lampe étendue (dispersion au carré au dénominateur).
    for (var i = 0u; i < CLUSTERS.x * CLUSTERS.y * CLUSTERS.z; i++) {
        let c = clusters[i];
        if c.emission.r <= 0.0 {
            continue;
        }
        let to = c.center.xyz - p;
        let d = length(to);
        let tau = optical_depth(p, to / max(d, 1e-3), d, 5);
        fluence += c.emission.rgb / (d * d + c.center.w) * scattered(tau);
    }
    // Lampes de la scène, sauf celle que ce volume a lui-même allumée.
    let count = i32(lights.shadow.z);
    let reach = length(size);
    for (var i = 0; i < count; i++) {
        let position = lights.points[i].pos_range.xyz;
        if P.look.w > 0.0 && distance(position, P.light.xyz) < 1e-3 {
            continue;
        }
        let e = medium_point(i, world);
        if max(e.r, max(e.g, e.b)) < 1e-5 {
            continue;
        }
        let to = position - world;
        let d = length(to);
        fluence += e * scattered(optical_depth(p, to / max(d, 1e-3), min(d, reach), 6));
    }
    // Ciel et rebonds : uniformes, atténués par la fumée tout autour.
    var open = vec3<f32>(0.0);
    for (var a = 0; a < 6; a++) {
        var d = vec3<f32>(0.0);
        d[a / 2] = select(-1.0, 1.0, (a & 1) == 1);
        open += scattered(optical_depth(p, d, reach * 0.5, 4));
    }
    fluence += lights.ambient.rgb * TAU4 * open / 6.0;
    let to_sun = -normalize(lights.sun_dir.xyz);
    var sun = 0.0;
    if max(lights.sun_color.r, max(lights.sun_color.g, lights.sun_color.b)) > 0.0 {
        // Épaisseur optique vers le soleil : la diffusion multiple se dose à l'affichage.
        sun = exp(-optical_depth(p, to_sun, reach, 10)) * medium_sun(world);
    }
    textureStore(light_out, vec3<i32>(gid), vec4<f32>(max(fluence, vec3<f32>(1e-5)), sun));
}
