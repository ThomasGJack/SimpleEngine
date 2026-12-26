//! `se_gen` — phase 46 : génération de contenu.
//!
//! - Texte ou image → 3D ([`ModelProvider`], générateur intégré [`BuiltinGenerator`]),
//!   puis chaîne [`generate_model_files`] : retopologie, dépliage UV, squelette automatique
//!   des personnages, niveaux de détail, écriture `.glb` ([`write_glb`]) et manifeste
//!   `generated.json`.
//! - Textures procédurales ([`generate_texture`]), bruitages ([`generate_sound`]), musique
//!   ([`generate_music`]), voix « babillage » ([`generate_babble`]), en PNG / WAV.
//! - Cohérence : [`StyleGuide`] (`style.toml` : palette par rôle de matériau, rugosité,
//!   budget de triangles, références) ; [`StyleGuide::score`] vérifie un modèle,
//!   [`apply_style`] impose la palette à un modèle importé.
//!
//! - Blender ([`BlenderProvider`]) : modèle construit par un script Python Blender sans
//!   fenêtre (ou finition du modèle intégré), relu par [`read_glb`].
//!
//! Aucun service payant n'est appelé : un fournisseur externe s'ajoute en implémentant
//! [`ModelProvider`], [`TextureProvider`] ou [`AudioProvider`], avec l'accord de Thomas.

mod asset;
mod audio;
mod blender;
mod error;
mod generate;
mod glb;
mod mesh;
mod pipeline;
mod provider;
mod rng;
mod style;
mod texture;

pub use asset::{
    GENERATED_MANIFEST_VERSION, GeneratedFile, GeneratedManifest, GeneratedModel, LodFile,
    MANIFEST_FILE, ModelRequest, PhotoOrigin, check_name, generate_model_files, generate_model_from_image,
    save_generated_file,
};
pub use audio::{
    Mood, SAMPLE_RATE, SoundKind, check_wav, encode_wav, generate_babble, generate_music,
    generate_sound,
};
pub use blender::{
    BLENDER_INSTALL_HINT, BLENDER_PROVIDER, BLENDER_TIMEOUT, BlenderProvider, BlenderRunner,
    find_blender,
};
pub use error::GenError;
pub use generate::{Generated, apply_style, image_to_model, known_objects, text_to_model};
pub use glb::{read_glb, write_glb};
pub use mesh::{Bone, Material, Mesh, Model, Part, Skeleton, shapes};
pub use pipeline::{
    Lod, LodSettings, auto_rig_humanoid, decimate, generate_lods, retopologize, unwrap_uvs,
};
pub use provider::{
    AudioProvider, BuiltinGenerator, ModelProvider, ProvidedModel, TextureProvider,
};
pub use rng::{Rng, fbm, value_noise};
pub use style::{
    MATERIAL_ROLES, STYLE_VERSION, StyleGuide, StyleScore, linear_to_srgb, parse_hex,
    srgb_to_linear, to_hex,
};
pub use texture::{TextureKind, generate_texture};
