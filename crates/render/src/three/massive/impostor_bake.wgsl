// Pré-rendu d'un imposteur : le maillage complet vu de côté, en projection orthographique,
// écrit dans une case de l'atlas (couleur non éclairée + normale en repère de vue).

struct Bake {
    view_proj: mat4x4<f32>,
    view: mat4x4<f32>,
};

@group(0) @binding(0) var<uniform> bake: Bake;

struct VertexIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec4<f32>,
};

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) color: vec4<f32>,
};

struct Targets {
    @location(0) color: vec4<f32>,
    @location(1) normal: vec4<f32>,
};

@vertex
fn vs_bake(in: VertexIn) -> VertexOut {
    var out: VertexOut;
    out.clip = bake.view_proj * vec4<f32>(in.position, 1.0);
    out.normal = (bake.view * vec4<f32>(in.normal, 0.0)).xyz;
    out.color = in.color;
    return out;
}

@fragment
fn fs_bake(in: VertexOut, @builtin(front_facing) front: bool) -> Targets {
    var n = normalize(in.normal);
    if !front {
        n = -n;
    }
    var out: Targets;
    out.color = vec4<f32>(in.color.rgb, 1.0);
    out.normal = vec4<f32>(n * 0.5 + 0.5, 1.0);
    return out;
}
