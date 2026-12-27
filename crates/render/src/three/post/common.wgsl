// Commun à toutes les passes de post-traitement (phase 19) : uniformes, triangle plein écran,
// reconstruction des positions depuis la profondeur.
//
// Liaisons partagées par toutes les passes (une seule disposition de groupe) :
//   0 uniformes, 1 échantillonneur linéaire, 2 échantillonneur au plus proche,
//   3 profondeur (non filtrable), 4 normales + rugosité, 5 source, 6..8 auxiliaires,
//   9 lumière indirecte, 10 reflet. Après l'éclairage écran, 11 porte l'état de l'appareil photo
//   (`camera_state.wgsl`) et 12 la lumière des zones de l'image.

struct Post {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    // Point de l'écran (NDC) de cette image → le même point à l'image précédente.
    reproject: mat4x4<f32>,
    proj: mat4x4<f32>,
    inv_proj: mat4x4<f32>,
    view: mat4x4<f32>,
    // Résolution interne : l, h, 1/l, 1/h.
    size: vec4<f32>,
    // Résolution de sortie : l, h, 1/l, 1/h.
    out_size: vec4<f32>,
    // x : temps (s), y : dt (s), z : numéro d'image, w : 1 = historique à réinitialiser.
    frame: vec4<f32>,
    // xy : gigue TAA courante, en UV ; phase 124 — z : marge HDR (1 = écran ordinaire),
    // w : la même encodée sRGB.
    jitter: vec4<f32>,
    // x : auto (0/1), y : compensation EV, z : EV min, w : EV max.
    exposure: vec4<f32>,
    // x : vitesse d'adaptation, négative pour celle d'un œil ; phase 96 — y : SSR à part (aux2), z : AO en demi-résolution.
    exposure2: vec4<f32>,
    // x : intensité, y : seuil, z : rayon, w : actif.
    bloom: vec4<f32>,
    // x : contraste, y : saturation, z : température, w : teinte.
    grading: vec4<f32>,
    // x : étalonnage actif, y : LUT active, z : force de la LUT, w : tone mapping (0..3).
    grading2: vec4<f32>,
    // Phase 124 — rgb : teinte des ombres, tons moyens, hautes lumières (−1..1) ;
    // w : vibrance, rotation de teinte (rad), blanc de la scène (phase 186 : `Frame3d::drawn_light`).
    grading_shadows: vec4<f32>,
    grading_midtones: vec4<f32>,
    grading_highlights: vec4<f32>,
    // x : vignette (0 = coupée), y : douceur, z : grain, w : aberration chromatique.
    fx: vec4<f32>,
    // x : distance nette, y : profondeur nette, z : flou max (px), w : actif.
    dof: vec4<f32>,
    // x : intensité, y : échantillons, z : actif, w : plus long flou (part de la largeur).
    motion: vec4<f32>,
    // x : rayon, y : intensité, z : échantillons, w : actif.
    ssao: vec4<f32>,
    // x : intensité, y : distance max, z : pas, w : actif.
    ssr: vec4<f32>,
    // x : netteté, y : cible sRGB (0/1), z : mode d'AA, w : taille de la LUT.
    misc: vec4<f32>,
    // Phase 20 — xyz : direction de la lumière (espace vue), w : ombres de contact (0/1).
    light: vec4<f32>,
    // Phase 20 — x : longueur des ombres de contact (m), y : force GI, z, w : libres.
    extra: vec4<f32>,
    // Phase 96 — taille de sortie du post-traitement : l, h, 1/l, 1/h (sortie de la TAAU).
    post_size: vec4<f32>,
    // Phase 144 — filtre de couleur du joueur (daltonisme) : lignes de la matrice, en RGB
    // linéaire ; vision_r.w : actif (0/1).
    vision_r: vec4<f32>,
    vision_g: vec4<f32>,
    vision_b: vec4<f32>,
    // Phase 210 — appareil photo réel (`lens.rs`, `PhysicalCamera::uniform`) :
    // x : 0 coupé, 1 exposition ordinaire, 2 exposition de l'appareil ; y : largeur du capteur (m),
    // z : focale (m), w : cellule d'un appareil (1) ou œil (0).
    camera0: vec4<f32>,
    // Ouverture, pose (s), ISO (0 = automatique) ; w : correction (EV).
    camera1: vec4<f32>,
    // x : distance nette (m, 0 = autofocus), yz : point visé, w : cd/m² par unité de lumière.
    camera2: vec4<f32>,
    // x : flou de profondeur, y : flou de mouvement, z : rayon le plus grand (px), w : bruit.
    camera3: vec4<f32>,
    // x : lamelles, y : largeur du flou, z : œil de chat, w : taps.
    camera4: vec4<f32>,
    // x : distorsion, y : respiration, z : coins sombres, w : franges.
    camera5: vec4<f32>,
    // x : reflets internes, y : traînée, z : zones sombres éclaircies, w : lumière rendue en gris
    // moyen par la courbe de l'image.
    camera6: vec4<f32>,
};

@group(0) @binding(0) var<uniform> post: Post;
@group(0) @binding(1) var lin_sampler: sampler;
@group(0) @binding(2) var point_sampler: sampler;
@group(0) @binding(3) var depth_tex: texture_2d<f32>;
@group(0) @binding(4) var normal_tex: texture_2d<f32>;
@group(0) @binding(5) var src_tex: texture_2d<f32>;
@group(0) @binding(6) var aux1_tex: texture_2d<f32>;
@group(0) @binding(7) var aux2_tex: texture_2d<f32>;
@group(0) @binding(8) var aux3_tex: texture_2d<f32>;
// Phase 121 — lumière indirecte comprise dans l'image (rgb) et luminance de son reflet (a) ;
// part réfléchie par la surface (rgb).
@group(0) @binding(9) var indirect_tex: texture_2d<f32>;
@group(0) @binding(10) var specular_tex: texture_2d<f32>;
// Reflets ray tracés des surfaces lisses, à pleine résolution (le reste est à mi-résolution).
@group(0) @binding(11) var smooth_tex: texture_2d<f32>;
// Lumière des rebonds ray tracée (rgb ; a : connue) et lumière des sondes que contient l'image à sa
// place.
@group(0) @binding(12) var bounce_tex: texture_2d<f32>;
@group(0) @binding(13) var probes_tex: texture_2d<f32>;

struct FsIn {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_full(@builtin(vertex_index) index: u32) -> FsIn {
    let uv = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    var out: FsIn;
    out.pos = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    out.uv = uv;
    return out;
}

fn luma(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

// Profondeur NDC (0..1) au point `uv` (lecture sans filtrage).
fn depth_at(uv: vec2<f32>) -> f32 {
    let dims = vec2<i32>(textureDimensions(depth_tex));
    let p = clamp(vec2<i32>(uv * vec2<f32>(dims)), vec2<i32>(0), dims - vec2<i32>(1));
    return textureLoad(depth_tex, p, 0).r;
}

// Rugosité rangée par les liquides (`liquid.wgsl`) : au-dessus, le pixel n'est que de l'eau, qui a
// déjà son reflet et à laquelle ces effets n'ajoutent rien.
const WATER: f32 = 1.99;

// Normale monde (xyz) et rugosité (w).
fn normal_at(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(normal_tex, point_sampler, uv, 0.0);
}

fn ndc_of(uv: vec2<f32>, depth: f32) -> vec4<f32> {
    return vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, depth, 1.0);
}

// Position dans l'espace caméra (Z négatif devant la caméra).
fn view_pos(uv: vec2<f32>, depth: f32) -> vec3<f32> {
    let v = post.inv_proj * ndc_of(uv, depth);
    return v.xyz / v.w;
}

// Phase 96 : Z caméra d'une profondeur NDC, sans multiplication de matrice (perspective :
// z = -P32 / (ndc + P22) ; projection orthographique : repli sur `view_pos`).
fn view_z(uv: vec2<f32>, depth: f32) -> f32 {
    if abs(post.proj[2][3]) > 0.5 {
        return -post.proj[3][2] / (depth + post.proj[2][2]);
    }
    return view_pos(uv, depth).z;
}

// Espace caméra → (uv, profondeur NDC).
fn project_view(p: vec3<f32>) -> vec3<f32> {
    let c = post.proj * vec4<f32>(p, 1.0);
    let ndc = c.xyz / c.w;
    return vec3<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5, ndc.z);
}

// UV du même point à l'image précédente (reprojection par la caméra).
fn previous_uv(uv: vec2<f32>, depth: f32) -> vec2<f32> {
    let c = post.reproject * ndc_of(uv, min(depth, 0.999999));
    let ndc = c.xy / c.w;
    return vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
}

// Bruit de gradient entrelacé (Jimenez) : rotation pseudo-aléatoire par pixel.
fn ign(pixel: vec2<f32>) -> f32 {
    return fract(52.9829189 * fract(dot(pixel, vec2<f32>(0.06711056, 0.00583715))));
}

fn hash12(p: vec2<f32>) -> f32 {
    var p3 = fract(vec3<f32>(p.xyx) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

fn linear_to_srgb(c: vec3<f32>) -> vec3<f32> {
    let lo = c * 12.92;
    let hi = 1.055 * pow(max(c, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(hi, lo, c <= vec3<f32>(0.0031308));
}

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow((max(c, vec3<f32>(0.0)) + 0.055) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

// Phase 144 : filtre de couleur du joueur sur une couleur finale encodée sRGB.
fn for_player(c: vec3<f32>) -> vec3<f32> {
    if post.vision_r.w < 0.5 {
        return c;
    }
    let lin = srgb_to_linear(c);
    let seen = vec3<f32>(dot(post.vision_r.xyz, lin), dot(post.vision_g.xyz, lin), dot(post.vision_b.xyz, lin));
    return clamp(linear_to_srgb(max(seen, vec3<f32>(0.0))), vec3<f32>(0.0), vec3<f32>(post.jitter.w));
}

// Phase 96 : conversion vers le format de la cible, pour les passes fusionnées avec la
// passe finale (décodage gamma si la cible est sRGB : le matériel réencode).
fn encode_out(c: vec4<f32>) -> vec4<f32> {
    var rgb = for_player(c.rgb);
    if post.misc.y > 0.5 {
        rgb = srgb_to_linear(rgb);
    }
    return vec4<f32>(rgb, select(1.0, c.a, post.misc.z > 0.5));
}

const PI: f32 = 3.14159265;
// Luminance moyenne visée par l'exposition auto (scène de jour bien exposée).
const EXPOSURE_KEY: f32 = 0.45;
