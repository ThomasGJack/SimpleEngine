// Phase 123 — particules versées dans Vitrail quand elles se mélangent à du verre ou à un
// volume de fumée. Suit particles_draw.wgsl et vitrail/oit.wgsl.

@fragment
fn fs_particle_oit(in: ParticleOut) -> OitOut {
    var none: OitOut;
    let opaque = textureLoad(oit_depth, vec2<i32>(in.clip.xy), 0).r;
    if in.clip.z > opaque {
        return none;
    }
    let c = particle_shade(in, opaque);
    if c.a <= 0.001 {
        return none;
    }
    let dist = distance(in.world, camera.eye.xyz);
    if draw_emitter.size.z > 0.5 {
        // Lueur : presque rien d'opaque, la couleur porte toute la lumière.
        let a = 1.0 / 255.0;
        return oit_push(in.clip.xy, c.rgb * c.a / a, a, in.clip.z, dist);
    }
    return oit_push(in.clip.xy, c.rgb, c.a, in.clip.z, dist);
}
