// Lampes qui peuvent éclairer un endroit (`lamp_grid.rs`). Le fichier qui l'inclut fournit
// `fn lamp_grid_word(i: u32) -> f32`, mots de la grille à partir de son en-tête.

struct LampList {
    // Premier mot de la liste ; 0 : toutes les lampes, dans l'ordre.
    first: u32,
    count: u32,
};

// `every` : nombre total de lampes.
fn lamps_near(p: vec3<f32>, every: u32) -> LampList {
    let low = vec3<f32>(lamp_grid_word(0u), lamp_grid_word(1u), lamp_grid_word(2u));
    let dims = vec3<f32>(lamp_grid_word(4u), lamp_grid_word(5u), lamp_grid_word(6u));
    let at = floor((p - low) / lamp_grid_word(3u));
    // Hors de portée de toutes.
    if any(at < vec3<f32>(0.0)) || any(at >= dims) {
        return LampList(0u, 0u);
    }
    let cells = u32(dims.x * dims.y * dims.z);
    let packed = u32(lamp_grid_word(8u + u32((at.z * dims.y + at.y) * dims.x + at.x)));
    let count = packed % 128u;
    if count == 127u {
        return LampList(0u, every);
    }
    return LampList(8u + cells + packed / 128u, count);
}
