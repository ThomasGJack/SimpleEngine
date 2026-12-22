//! Combat SimpleEngine (phase 35) : **compensation de lag** et **validation serveur**.
//!
//! Le client ne décide jamais d'une touche (CLAUDE.md §2.3). Il envoie seulement « je tire
//! vers ce point en voyant le monde au tick T » (`ClientMessage::Fire`). Le serveur :
//!
//! 1. vérifie le tireur (vivant, arme, **cadence**, **munitions**), la **portée** et que le
//!    tick annoncé n'est ni dans le futur ni plus ancien que le **plafond de rembobinage** ;
//! 2. **rembobine** les cibles à la position qu'avait le tireur sous les yeux
//!    ([`PositionHistory`], ≈ 1 s de positions par tick, interpolées comme chez le client) ;
//! 3. lance un rayon contre les boîtes des cibles **vivantes** rembobinées, vérifie la
//!    **ligne de vue** contre les obstacles AABB (entités `Collider` immobiles) ;
//!    Dans un monde 3D (phase 114), la balle part des yeux et le monde physique commun
//!    (terrain, murs, véhicules, caisses) l'arrête ;
//! 4. applique les dégâts au composant [`Health`] (état dans l'ECS, répliqué) et renvoie un
//!    `CombatEvent` diffusé au tireur et aux joueurs qui voient la cible.
//!
//! - [`components`] : [`Health`], [`Weapon`] (enregistrés pour scènes / MCP).
//! - [`history`] : [`PositionHistory`].
//! - [`ray`] : rayon contre AABB.
//! - [`melee`] : coups portés par les animations (phase 125) : l'événement `hit` d'un clip
//!   blesse à l'image de l'impact.
//! - [`combat`] : [`Combat`] (`record`, `resolve`, `stats`, `recent_shots`), [`CombatConfig`].

pub mod body;
pub mod combat;
pub mod components;
pub mod history;
pub mod melee;
pub mod ray;

pub use body::{
    BodyAt, HitBody, Zone, body_zones, clip_seconds, ray_body, ray_zones, standing_body,
};
pub use combat::{Combat, CombatConfig, CombatStats, ShotRecord, ShotVerdict, eye_of};
pub use components::{Health, PartDamage, Weapon, register_components};
pub use history::{Position, PositionHistory, Stance};
pub use melee::{HIT_EVENT, MeleeHit, MeleeHits, MeleeRecord, install_melee};
pub use ray::ray_aabb;
