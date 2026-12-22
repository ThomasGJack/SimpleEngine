// Sprites 2D instanciés. Repère monde : Y vers le haut, 1 unité = 1 mètre.

struct Camera {
    view_proj: mat4x4<f32>,
    // Filtre de couleur d'accessibilité (daltonisme…), identité par défaut.
    color_matrix: mat3x3<f32>,
};

@group(0) @binding(0) var<uniform> camera: Camera;
@group(1) @binding(0) var sprite_texture: texture_2d<f32>;
@group(1) @binding(1) var sprite_sampler: sampler;

struct VertexInput {
    // Coin du quad unité, dans [0, 1]² ((0, 0) = bas gauche).
    @location(0) corner: vec2<f32>,
    // Données d'instance (une par sprite).
    @location(1) position: vec2<f32>,
    @location(2) size: vec2<f32>,
    @location(3) color: vec4<f32>,
    // (cos, sin) de la rotation autour du centre.
    @location(4) rotation: vec2<f32>,
    // Rectangle UV affiché (u0, v0, u1, v1), v = 0 en haut.
    @location(5) uv_rect: vec4<f32>,
    // xy : (cos, sin) de la rotation de l'image dans son cadre ; z : rayon des coins (m) ;
    // w : épaisseur d'un arc (m), dont uv_rect.xy donne le départ et l'ouverture ; 0 : pas d'arc.
    @location(6) shape: vec4<f32>,
};

struct VertexOutput {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    // xy : position depuis le centre (m) ; zw : demi-taille (m).
    @location(2) frame: vec4<f32>,
    @location(3) @interpolate(flat) radius: f32,
    // Arc : milieu, demi-ouverture (radians), épaisseur (m).
    @location(4) @interpolate(flat) arc: vec3<f32>,
};

@vertex
fn vs_main(in: VertexInput) -> VertexOutput {
    // Pivot au centre du sprite, rotation anti-horaire.
    let local = (in.corner - vec2<f32>(0.5, 0.5)) * in.size;
    let c = in.rotation.x;
    let s = in.rotation.y;
    let world = in.position + vec2<f32>(local.x * c - local.y * s, local.x * s + local.y * c);
    var out: VertexOutput;
    out.clip = camera.view_proj * vec4<f32>(world, 0.0, 1.0);
    // Les images sont stockées ligne du haut en premier : v = 0 en haut.
    let t = vec2<f32>(in.corner.x, 1.0 - in.corner.y);
    // L'image tourne autour du centre de sa zone affichée ; v va vers le bas.
    let extent = in.uv_rect.zw - in.uv_rect.xy;
    let p = (t - vec2<f32>(0.5)) * extent;
    let turned = vec2<f32>(p.x * in.shape.x - p.y * in.shape.y, p.x * in.shape.y + p.y * in.shape.x);
    out.uv = in.uv_rect.xy + extent * 0.5 + turned;
    out.frame = vec4<f32>(local, abs(in.size) * 0.5);
    out.radius = min(in.shape.z, min(out.frame.z, out.frame.w));
    out.arc = vec3<f32>(in.uv_rect.x + in.uv_rect.y * 0.5, abs(in.uv_rect.y) * 0.5, in.shape.w);
    out.color = in.color;
    return out;
}

const TAU: f32 = 6.283185307;

// Distance signée à un arc : couronne coupée net par deux rayons.
fn arc_edge(p: vec2<f32>, outer: f32, arc: vec3<f32>) -> f32 {
    let r = length(p);
    let ring = abs(r - outer + arc.z * 0.5) - arc.z * 0.5;
    // Écart au milieu de l'arc, de 0 à π ; 0 en haut, sens horaire.
    let turn = atan2(p.x, p.y) - arc.x;
    let past = abs(turn - TAU * round(turn / TAU)) - arc.y;
    // Tour complet : pas de coupure.
    if arc.y >= TAU * 0.4999 {
        return ring;
    }
    return max(ring, r * sin(clamp(past, -TAU * 0.25, TAU * 0.25)));
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let c = textureSample(sprite_texture, sprite_sampler, in.uv) * in.color;
    var a = c.a;
    // Distance signée au bord arrondi, adoucie sur un pixel.
    let q = abs(in.frame.xy) - in.frame.zw + in.radius;
    let edge = length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - in.radius;
    let pixel = max(fwidth(in.frame.x) + fwidth(in.frame.y), 1e-6) * 0.5;
    if in.arc.z > 0.0 {
        let outer = min(in.frame.z, in.frame.w);
        a *= clamp(0.5 - arc_edge(in.frame.xy, outer, in.arc) / pixel, 0.0, 1.0);
    } else if in.radius > 0.0 {
        a *= clamp(0.5 - edge / pixel, 0.0, 1.0);
    }
    return vec4<f32>(camera.color_matrix * c.rgb, a);
}
