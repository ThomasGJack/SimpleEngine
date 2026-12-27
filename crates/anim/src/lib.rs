//! Animation avancée (phase 31), CPU pur (aucune dépendance GPU) : utilisable par le client,
//! le serveur headless, l'éditeur et les outils MCP.
//!
//! - [`skeleton`] : squelettes et clips glTF (déplacés de `se_render`, ré-exportés là-bas).
//! - [`pose`] : poses locales (TRS par nœud), mélanges, masques par os.
//! - [`blend_tree`] : poids des blend trees 1D et 2D.
//! - [`beast`] : allures des animaux (phase 199) : pas, trot, galop, saut, sabots plantés, tête et
//!   queue vivantes, d'après leur seul déplacement ([`beast::BeastGait`]).
//! - [`getup`] : se relever depuis le dos ou le ventre, sur le vrai sol (phase 127).
//! - [`graph`] : machine à états `.seanimgraph` et composant [`AnimGraph`].
//! - [`ik`] : IK analytique à deux os ; [`foot_ik`] : pieds sur le sol, bassin abaissé,
//!   pieds plantés ([`FootIk`], [`GroundQuery`]).
//! - [`ragdoll`] : physique verlet des os ([`Ragdoll`]).
//! - [`allure`] : motion matching (phase 79) : base de mouvements, recherche de la meilleure
//!   pose, fondus, déplacement par le pied d'appui ([`Allure`]).
//! - [`anatomy`] : masses, amplitudes et forces du corps humain, avec leurs sources (phase 127).
//! - [`active_ragdoll`] : ragdoll actif (phase 33 bis) : se rattrape, protège avec les bras,
//!   tombe puis se relève ([`ActiveRagdoll`]).
//! - [`pantin`] : clips créés dans l'éditeur (`.seclip`, phase 80) : clés, courbes, couches,
//!   IK/FK, miroir, poses, retarget en un clic, export `.glb`, création depuis un texte.
//! - [`retarget`] : correspondance des noms d'os (Mixamo) et correction des proportions.
//! - [`action`] : animation qui agit (phase 125) : événements de la timeline et déplacement
//!   porté par le clip.
//! - [`emote`] : clips ponctuels par-dessus ([`Emote`]).
//! - [`interaction`] : interactions à deux, ex. poignée de main ([`Interaction`]).
//! - [`body`] : mains posées sur les objets, regard et objets tenus (phase 127).
//! - [`fingers`] : doigts articulés, forme de la main relevée sur sa peau (phase 201).
//! - [`sitting`] : corps assis dans un véhicule, qui y monte et qui en descend.
//! - [`gesture`] : grimper, nager, prendre son élan, porter, souffler (phase 202).
//! - [`cohue`] : démarche des foules (phase 81), un « Allure simplifié » : clip et vitesse
//!   de lecture choisis d'après le déplacement, phase du pas gardée ; passants ([`Stroll`]).
//! - [`compress`] et [`clip_store`] (phase 126) : clips compressés à moins d'un millimètre
//!   près, lus au premier usage, rendus au-delà du budget de mémoire.
//! - [`assets`] : cache des squelettes, clips et graphes ([`AnimAssets`]).
//! - [`eval`] : pose finale d'une entité (palette d'os pour le rendu).
//! - [`system`] : installation dans le moteur ([`install_anim`]) et pas fixe.
//!
//! L'état vit dans l'ECS (composants sérialisables) et avance à pas fixe : déterministe.

pub mod action;
pub mod active_ragdoll;
pub mod allure;
pub mod anatomy;
pub mod assets;
pub mod beast;
pub mod blend_tree;
pub mod body;
pub mod clip_store;
pub mod cohue;
pub mod compress;
pub mod emote;
pub mod error;
pub mod eval;
pub mod falls;
pub mod fingers;
pub mod flesh;
pub mod foot_ik;
pub mod gait;
pub mod gale;
pub mod gesture;
pub mod getup;
pub mod glb;
pub mod graph;
pub mod ik;
pub mod interaction;
pub mod joints;
pub mod pantin;
pub mod pose;
pub mod ragdoll;
pub mod retarget;
pub mod sitting;
pub mod skeleton;
mod stoop;
pub mod stride;
pub mod system;

pub use action::{AnimEvent, AnimEvents, ClipEvent, RootKey, RootMotion, RootMotionRule, RootPose};
pub use active_ragdoll::{ActiveRagdoll, Launch, RagdollState};
pub use allure::{
    ALLURE_LOCAL_FIELDS, Allure, AllureTrack, MotionDatabase, MotionDbCache, Playhead,
    predict_allure,
};
pub use anatomy::{BODY_MASS, BodyPart, JointRange, Segment};
pub use assets::AnimAssets;
pub use blend_tree::{weights_1d, weights_2d};
pub use body::{
    BONE_ALIASES, HandPlace, TorsoPlace, anatomy_report, body_report, check_bone, cited_entity,
    hand_place, hands_rest, held_transforms, step_sockets, torso_place,
};
pub use clip_store::{
    ClipKeys, ClipMemory, ClipUsage, DEFAULT_CLIP_BUDGET, clip_budget, clip_memory,
    next_clip_frame, set_clip_budget,
};
pub use cohue::{CrowdGait, Stroll, cohue_step, natural_speed};
pub use emote::{Emote, EmoteClock};
pub use error::AnimError;
pub use eval::{
    PoseResult, advanced_anim_entities, entity_joint_positions, entity_palette, entity_palettes,
    evaluate_entity, has_advanced_anim, has_told_anim, is_authored_clip,
};
pub use falls::{Block, FallScene, REFERENCE_MASS, ReferenceFall, Staging};
pub use fingers::{Bead, Digit, FINGERS, Hand, HandShape, Posture, encode, posed, posture_of};
pub use flesh::{BodySkin, BoneSkin, ImpactSample, ImpactTrace, Impulses};
pub use foot_ik::{FlatGround, FootIk, FootState, GroundProvider, GroundQuery, LegChain};
pub use gait::{GaitProbe, GaitReport, GaitSummary};
pub use gesture::{GestureReport, GestureState, gesture_report};
pub use getup::{Lying, getup_pose};
pub use graph::{
    AnimGraph, AnimGraphAsset, Blending, CondOp, Condition, GRAPH_EXTENSION, GRAPH_VERSION, Motion,
    ParamDef, ParamKind, StateDef, Transition,
};
pub use ik::two_bone_ik;
pub use interaction::{HANDSHAKE, Interaction};
pub use interaction::{step_interactions, sync_interaction_clock};
pub use joints::{JointReading, joint_limits, joint_strength, mass_center, part_of, read_joints};
pub use pantin::{AuthoredClip, CLIP_EXTENSION, CLIP_VERSION, Curve, LayerMode};
pub use pose::{BoneMask, LocalPose, Trs, palette};
pub use ragdoll::Ragdoll;
pub use retarget::{BoneMap, MIXAMO_BONES, normalize_bone_name, retarget_clip, standard_name};
pub use sitting::{SittingReport, sitting_report};
pub use skeleton::{
    AnimChannel, AnimProperty, AnimationClip, Interpolation, NodeData, PoseJob, Skeleton, SkinData,
    load_skeleton_glb, original_curves, sample_poses, skeleton_from_glb_bytes,
};
pub use stride::{Stride, StrideState, stride_for};
pub use system::{
    AnimSettings, advance_local, anim_step, install_anim, predict_local, register_anim_components,
    sync_allure_clock,
};
