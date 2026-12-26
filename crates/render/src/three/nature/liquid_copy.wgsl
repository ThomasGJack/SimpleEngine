// Copie de l'image et de sa profondeur avant de dessiner un liquide (phase 153).

@group(0) @binding(0) var color: texture_2d<f32>;
@group(0) @binding(1) var depth: texture_2d<f32>;
@group(0) @binding(2) var specular: texture_2d<f32>;
@group(0) @binding(3) var indirect: texture_2d<f32>;

struct Copy {
    @location(0) color: vec4<f32>,
    @location(1) depth: f32,
};

@vertex
fn vs_copy(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs_copy(@builtin(position) at: vec4<f32>) -> Copy {
    var out: Copy;
    out.color = textureLoad(color, vec2<i32>(at.xy), 0);
    // Reflet laissé aux rayons (`reflection_left`, pbr.wgsl), ajouté seulement après les liquides :
    // sans lui, les arbres reflétés dans un lac seraient presque noirs.
    let left = textureLoad(specular, vec2<i32>(at.xy), 0);
    let share = clamp((left.a * 255.0 - 1.0) / 254.0, 0.0, 0.998);
    let added = share * share / (1.0 - share * share);
    out.color += vec4<f32>(left.rgb * added, 0.0);
    if out.color.a > 0.99 && out.color.a < 1.01 {
        // Alpha : part de la couleur qui n'est pas un reflet. Sous l'eau, une surface mate ne
        // reflète presque plus le ciel ; un métal, si.
        let inside = max(textureLoad(indirect, vec2<i32>(at.xy), 0).a, 0.0);
        let weights = vec3<f32>(0.2126, 0.7152, 0.0722);
        let reflected = dot(left.rgb, weights) * (inside + added) / max(dot(out.color.rgb, weights), 1e-6);
        let matte = 1.0 - smoothstep(0.4, 0.6, max(left.r, max(left.g, left.b)));
        out.color.a = 1.0 - clamp(reflected, 0.0, 1.0) * matte;
    }
    out.depth = textureLoad(depth, vec2<i32>(at.xy), 0).r;
    return out;
}
