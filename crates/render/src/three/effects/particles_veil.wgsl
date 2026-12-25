// Voiles : fumée de pneu, poussière, embruns. Des centaines de bouffées presque transparentes
// au même endroit coûteraient cher une par une, et rempliraient les listes de Vitrail. Elles sont
// réunies dans une couche deux fois plus petite que l'image, posée ensuite d'un seul coup par
// veil.wgsl. Suit particles_draw.wgsl.

struct VeilOut {
    // Couleur pondérée ; w : somme des poids.
    @location(0) accum: vec4<f32>,
    // x : distance à l'œil pondérée ; w : opacité (la cible garde ce qui traverse).
    @location(1) depth: vec4<f32>,
};

@fragment
fn fs_veil(in: ParticleOut) -> VeilOut {
    // Le pixel de l'image que ce demi-pixel représente.
    let last = vec2<i32>(camera.target_size.xy) - 1;
    let pixel = min(vec2<i32>(in.clip.xy) * 2, last);
    let opaque = textureLoad(scene_depth, pixel, 0).r;
    if in.clip.z > opaque {
        discard;
    }
    var full = in;
    full.clip = vec4<f32>(vec2<f32>(pixel) + 0.5, in.clip.zw);
    let c = particle_shade(full, opaque);
    if c.a <= 0.001 {
        discard;
    }
    let dist = distance(in.world, camera.eye.xyz);
    // Le plus proche compte davantage : il cache ce qui est derrière.
    let w = c.a / (0.1 + 0.02 * dist * dist);
    var out: VeilOut;
    out.accum = vec4<f32>(c.rgb * w, w);
    out.depth = vec4<f32>(dist * w, 0.0, 0.0, c.a);
    return out;
}
