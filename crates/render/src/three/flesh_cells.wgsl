// Cellules d'une nappe de chair telles que `FleshBody::pack` les range. Le calcul fait une fois par
// image (`flesh_cache.wgsl`) lit à la place la nappe fine que rend le réseau.
fn flesh_fine(mark: f32) -> u32 {
    return 0u;
}

fn flesh_cell(at: u32, fine: u32, cell: u32) -> vec3<f32> {
    return joints[at + cell / 4u][cell % 4u].xyz;
}
