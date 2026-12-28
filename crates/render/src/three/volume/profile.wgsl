// Phase 191 — relevé d'un feu, couche par couche et pas par pas : ce qu'un laboratoire mesure avec
// des thermocouples sur l'axe et une caméra. Suit sim.wgsl.

// Une ligne de couches par pas — x : température sur l'axe (K), y : vitesse verticale sur l'axe
// (m/s), z : lumière émise par mètre de hauteur, w : chaleur dégagée par mètre (W/m).
@group(2) @binding(0) var<storage, read_write> trace: array<vec4<f32>>;

@compute @workgroup_size(1)
fn cs_profile(@builtin(global_invocation_id) gid: vec3<u32>) {
    let y = i32(gid.y);
    let step = u32(P.glow.y);
    let at = step * P.dims.y + gid.y;
    if gid.y >= P.dims.y || at >= arrayLength(&trace) {
        return;
    }
    let axis = vec3<f32>(P.source.x, place_of(vec3<f32>(0.0, f32(y) + 0.5, 0.0)).y, P.source.z);
    var light = 0.0;
    var heat = 0.0;
    for (var z = 0; z < i32(P.dims.z); z++) {
        for (var x = 0; x < i32(P.dims.x); x++) {
            let c = vec3<i32>(x, y, z);
            if is_solid(c) {
                continue;
            }
            let w = widths(c);
            let e = emission_of(medium(scal(c), P.look.rgb), textureLoad(vel_in, c, 0).w);
            light += dot(e, vec3<f32>(0.2126, 0.7152, 0.0722)) * w.x * w.z;
            heat += cells[cell_index(c)].z * w.x * w.z;
        }
    }
    trace[at] = vec4<f32>(
        T0 + temperature_excess(scalars_at(axis).x),
        velocity_at(axis).y,
        light,
        heat,
    );
}
