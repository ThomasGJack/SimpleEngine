// Dessin des particules (billboards). Précédé de particles_common.wgsl.

@group(0) @binding(0) var<uniform> draw_emitter: Emitter;
@group(0) @binding(1) var<storage, read> draw_particles: array<Particle>;
@group(1) @binding(0) var<uniform> camera: Camera;

struct ParticleOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
};

@vertex
fn vs_particle(@builtin(vertex_index) vi: u32) -> ParticleOut {
    var out: ParticleOut;
    let p = draw_particles[vi / 6u];
    if p.vel_life.w <= 0.0 {
        out.clip = vec4<f32>(0.0, 0.0, -2.0, 1.0);
        return out;
    }
    let corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, 1.0),
    );
    let c = corners[vi % 6u];
    let t = clamp(p.pos_age.w / p.vel_life.w, 0.0, 1.0);
    let size = mix(draw_emitter.size.x, draw_emitter.size.y, t) * 0.5;
    let world = p.pos_age.xyz + (camera.right.xyz * c.x + camera.up.xyz * c.y) * size;
    out.clip = camera.view_proj * vec4<f32>(world, 1.0);
    out.uv = c;
    // Apparition douce sur les premiers 10 % de la vie.
    let fade_in = smoothstep(0.0, 0.1, t);
    let color = mix(draw_emitter.color_start, draw_emitter.color_end, t);
    out.color = vec4<f32>(color.rgb * draw_emitter.shape.w, color.a * fade_in);
    return out;
}

@fragment
fn fs_particle(in: ParticleOut) -> @location(0) vec4<f32> {
    let d = length(in.uv);
    let a = (1.0 - smoothstep(0.2, 1.0, d)) * in.color.a;
    if a <= 0.001 {
        discard;
    }
    if draw_emitter.size.z > 0.5 {
        return vec4<f32>(in.color.rgb * a, 0.0);
    }
    return vec4<f32>(in.color.rgb, a);
}
