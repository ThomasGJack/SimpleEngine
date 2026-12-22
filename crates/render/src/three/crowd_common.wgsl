// Foules (phase 33) : code commun aux passes principale et d'ombre.
//
// Animation sur GPU : les matrices d'os de chaque clip sont pré-calculées image par image
// dans `anim_texture` (3 texels RGBA32F par os : les 3 lignes de la matrice affine). Le
// vertex shader lit les deux images encadrant l'instant voulu et les mélange : aucune pose
// n'est calculée sur le CPU pour les personnages de la foule.

struct CrowdModel {
    // x : largeur de la texture d'animation (texels), y : os par pose,
    // z : colonnes (angles) de l'atlas d'imposteurs, w : lignes (images) de l'atlas.
    dims: vec4<u32>,
    // x : demi-largeur du billboard, y : bas, z : haut (mètres, repère du modèle).
    billboard: vec4<f32>,
    // Phase 81 : luminance d'origine des emplacements peau, haut, bas, cheveux.
    slot_luma: vec4<f32>,
};

struct CrowdMaterial {
    base_color: vec4<f32>,
    // w : couche de texture dans `material_textures` (-1 : aucune).
    emissive: vec4<f32>,
    // x : metallic, y : roughness.
    params: vec4<f32>,
};

@group(1) @binding(0) var<uniform> crowd_model: CrowdModel;
@group(1) @binding(1) var anim_texture: texture_2d<f32>;
@group(1) @binding(2) var<storage, read> crowd_materials: array<CrowdMaterial>;
@group(1) @binding(3) var material_textures: texture_2d_array<f32>;
@group(1) @binding(4) var crowd_sampler: sampler;
@group(1) @binding(5) var impostor_atlas: texture_2d<f32>;
@group(1) @binding(6) var impostor_mask: texture_2d<f32>;

struct CrowdInstance {
    @location(3) model_0: vec4<f32>,
    @location(4) model_1: vec4<f32>,
    @location(5) model_2: vec4<f32>,
    @location(6) model_3: vec4<f32>,
    @location(7) tint: vec4<f32>,
    // x : mélange entre les images A et B, y : fondu maillage → imposteur (0..1).
    @location(8) anim: vec4<f32>,
    // x : ligne de l'image A, y : ligne de l'image B (texture d'animation),
    // z : ligne de l'atlas d'imposteurs.
    @location(9) frames: vec4<u32>,
    // Phase 81 : couleurs RGBA8 (sRGB) des emplacements peau, haut, bas, cheveux ; 0 = modèle.
    @location(13) colors: vec4<u32>,
};

// Couleur d'un emplacement (1 à 4) en linéaire ; w = 0 si l'emplacement garde sa couleur.
fn look_color(colors: vec4<u32>, slot: u32) -> vec4<f32> {
    if slot == 0u || slot > 4u {
        return vec4<f32>(0.0);
    }
    let packed = colors[slot - 1u];
    if (packed >> 24u) == 0u {
        return vec4<f32>(0.0);
    }
    let srgb = vec3<f32>(
        f32(packed & 255u),
        f32((packed >> 8u) & 255u),
        f32((packed >> 16u) & 255u),
    ) / 255.0;
    return vec4<f32>(pow(srgb, vec3<f32>(2.2)), 1.0);
}

struct CrowdVertexIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(10) joints: vec4<u32>,
    @location(11) material: u32,
    @location(12) weights: vec4<f32>,
};

fn instance_matrix(inst: CrowdInstance) -> mat4x4<f32> {
    return mat4x4<f32>(inst.model_0, inst.model_1, inst.model_2, inst.model_3);
}

fn bone_texel(index: u32) -> vec4<f32> {
    let width = crowd_model.dims.x;
    return textureLoad(anim_texture, vec2<u32>(index % width, index / width), 0);
}

// Matrice de l'os `joint` à l'image `row`.
fn bone(row: u32, joint: u32) -> mat4x4<f32> {
    let base = (row * crowd_model.dims.y + joint) * 3u;
    let r0 = bone_texel(base);
    let r1 = bone_texel(base + 1u);
    let r2 = bone_texel(base + 2u);
    return mat4x4<f32>(
        vec4<f32>(r0.x, r1.x, r2.x, 0.0),
        vec4<f32>(r0.y, r1.y, r2.y, 0.0),
        vec4<f32>(r0.z, r1.z, r2.z, 0.0),
        vec4<f32>(r0.w, r1.w, r2.w, 1.0),
    );
}

fn blended_bone(inst: CrowdInstance, joint: u32) -> mat4x4<f32> {
    let a = bone(inst.frames.x, joint);
    let b = bone(inst.frames.y, joint);
    let t = inst.anim.x;
    return mat4x4<f32>(
        mix(a[0], b[0], t), mix(a[1], b[1], t), mix(a[2], b[2], t), mix(a[3], b[3], t),
    );
}

// Matrice de déformation du sommet (skinning linéaire, 4 os).
fn crowd_skin_matrix(v: CrowdVertexIn, inst: CrowdInstance) -> mat4x4<f32> {
    let total = v.weights.x + v.weights.y + v.weights.z + v.weights.w;
    if total < 0.001 {
        return mat4x4<f32>(
            vec4<f32>(1.0, 0.0, 0.0, 0.0), vec4<f32>(0.0, 1.0, 0.0, 0.0),
            vec4<f32>(0.0, 0.0, 1.0, 0.0), vec4<f32>(0.0, 0.0, 0.0, 1.0),
        );
    }
    var m = blended_bone(inst, v.joints.x) * v.weights.x;
    if v.weights.y > 0.0 {
        m += blended_bone(inst, v.joints.y) * v.weights.y;
    }
    if v.weights.z > 0.0 {
        m += blended_bone(inst, v.joints.z) * v.weights.z;
    }
    if v.weights.w > 0.0 {
        m += blended_bone(inst, v.joints.w) * v.weights.w;
    }
    return m;
}

// Bruit de gradient entrelacé : seuil de tramage stable par pixel, dans [0, 1).
fn dither_threshold(pixel: vec2<f32>) -> f32 {
    return fract(52.9829189 * fract(dot(floor(pixel), vec2<f32>(0.06711056, 0.00583715))));
}
