//! Actions instantanées (phase 141) : le joueur voit l'effet de son geste à l'image suivante,
//! le serveur décide.
//!
//! 1. Le client choisit l'objet à portée ([`nearest_target`]), envoie un [`ActionRequest`] et
//!    joue tout de suite le résultat attendu ([`ActionClient`]) : le battant part, l'objet
//!    ramassé disparaît et entre dans l'inventaire affiché, l'objet saisi vient dans les bras,
//!    le tir fait sa lumière et son impact.
//! 2. Le serveur ([`ActionServer`]) vérifie tout (vivant, portée, mur, verrou, place dans
//!    l'inventaire, cadence) avec ses propres positions, applique, puis répond un
//!    [`ActionResult`].
//! 3. Accepté : l'affichage local rejoint celui du serveur sans saut. Refusé : l'affichage
//!    revient en douceur, avec la raison.
//!
//! [`Probe`] mesure le tout : un joueur témoin à latence simulée compte les images entre chaque
//! geste et son effet.
//!
//! Le client ne décide jamais : un dégât, un objet ou une porte ne compte que quand le serveur
//! l'a dit.

pub mod client;
pub mod components;
pub mod probe;
pub mod protocol;
pub mod server;

pub use client::{ActionClient, Outcome, ShotState, ShotView, aim_point, sync_clips};
pub use components::{
    ACTION_REPLICATED, Pickup, Target, TargetKind, chest_of, nearest_target,
    register_action_components, target_distance, targets,
};
pub use probe::{Probe, ProbeEvent, ProbeGesture, ProbeReport, ProbeSettings, ProbeTargets};
pub use protocol::{
    ACTION_KIND, Action, ActionRequest, ActionResult, INVENTORY_KIND, InventoryMessage, RESULT_KIND,
};
pub use server::{ActionConfig, ActionRecord, ActionServer, ActionStats, Suspicion};
