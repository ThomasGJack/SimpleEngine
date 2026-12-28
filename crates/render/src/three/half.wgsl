// Deux nombres rangés en 16 bits chacun, calculés en entiers : `pack2x16float` manque à certaines
// cartes graphiques simulées (émulateur Android), où tout le shader serait refusé.
// Pour des nombres d'au plus 65 504 en valeur absolue.
fn half_bits(x: f32) -> u32 {
    let bits = bitcast<u32>(x);
    let sign = (bits >> 16u) & 0x8000u;
    let size = bits & 0x7fffffffu;
    // Sous 2⁻¹⁴, le nombre n'a plus d'exposant.
    let small = u32(round(abs(x) * 16777216.0));
    let usual = ((size + 0xfffu + ((size >> 13u) & 1u)) >> 13u) - 0x1c000u;
    return sign | select(min(usual, 0x7bffu), small, size < 0x38800000u);
}

fn half_value(half: u32) -> f32 {
    let size = half & 0x7fffu;
    let usual = bitcast<f32>((size << 13u) + 0x38000000u);
    let value = select(usual, f32(size) / 16777216.0, size < 0x400u);
    return select(value, -value, (half & 0x8000u) != 0u);
}

fn pack_halves(v: vec2<f32>) -> u32 {
    return half_bits(v.x) | (half_bits(v.y) << 16u);
}

fn unpack_halves(halves: u32) -> vec2<f32> {
    return vec2<f32>(half_value(halves & 0xffffu), half_value(halves >> 16u));
}
