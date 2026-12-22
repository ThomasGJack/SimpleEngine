//! Immersion (phase 84, partie 2) : un vrai casque VR, par **OpenXR** (Steam Frame par
//! SteamVR, Quest par Link, Index, Vive, WMR… : tout casque dont le runtime parle OpenXR).
//!
//! - [`OpenXrHeadset::open`] cherche le runtime actif de la machine et ouvre le GPU qu'il
//!   impose ; [`OpenXrHeadset::gpu`] donne ce contexte au moteur de rendu ;
//! - [`OpenXrHeadset::begin_frame`] attend le rythme du casque et rend la tête, les yeux et
//!   les manettes ([`se_xr::XrFrame`], comme le casque simulé) ;
//! - [`OpenXrHeadset::acquire`] donne les images des deux yeux, [`OpenXrHeadset::submit`]
//!   les envoie au casque.
//!
//! Le jeu n'a rien à installer : sans le chargeur OpenXR de Khronos à côté de l'exécutable,
//! le runtime actif est ouvert directement (registre de Windows, fichiers XDG sous Linux).
//!
//! `unsafe` est limité aux modules `vulkan` (interop avec wgpu) et `runtime` (chargement de
//! la bibliothèque du runtime), avec la raison à chaque appel (docs/decisions.md, phase 84).

#[cfg(any(windows, target_os = "linux"))]
mod headset;
#[cfg(any(windows, target_os = "linux"))]
mod input;
#[cfg(any(windows, target_os = "linux"))]
mod runtime;
#[cfg(any(windows, target_os = "linux"))]
mod vulkan;

#[cfg(not(any(windows, target_os = "linux")))]
mod unsupported;

#[cfg(any(windows, target_os = "linux"))]
pub use headset::OpenXrHeadset;
#[cfg(not(any(windows, target_os = "linux")))]
pub use unsupported::OpenXrHeadset;

/// Ce qu'il faut faire de l'image suivante.
#[derive(Debug, Clone, Copy, PartialEq)]
// Une valeur par image, lue aussitôt : pas la peine d'allouer.
#[allow(clippy::large_enum_variant)]
pub enum XrStep {
    /// Dessiner les deux yeux, puis [`OpenXrHeadset::submit`].
    Render(se_xr::XrFrame),
    /// Le jeu tourne mais le casque ne l'affiche pas (menu du système, casque posé) : rien
    /// à dessiner.
    Hidden,
    /// Le joueur ou le système demande la fermeture.
    Exit,
}

/// Casque ouvert, pour l'affichage et les journaux.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeadsetInfo {
    /// Nom du casque.
    pub system: String,
    /// Nom et version du runtime OpenXR.
    pub runtime: String,
    /// Images par œil, en pixels.
    pub eye_size: (u32, u32),
    /// Origine de l'espace de jeu (« sol face au joueur », « pièce » ou « tête »).
    pub space: &'static str,
}
