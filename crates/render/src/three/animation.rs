//! Squelettes et clips (phase 18), déplacés dans `se_anim` en phase 31 (CPU pur, utilisables
//! par le serveur sans GPU). Ré-exportés ici pour garder l'API de `se_render`.

pub use se_anim::skeleton::{
    AnimChannel, AnimProperty, AnimationClip, Interpolation, NodeData, Skeleton, SkinData,
    read_skeleton,
};
