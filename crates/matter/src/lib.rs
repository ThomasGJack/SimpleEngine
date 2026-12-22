//! Phase 152 : matériaux réels et tableau périodique.
//!
//! Une seule bibliothèque pour la lumière, la physique, le son et la destruction :
//! les 118 éléments et plus de 600 matériaux courants. Chaque [`Quantity`] porte son
//! unité, sa température, sa source et, quand elle est publiée, sa marge. Une valeur
//! jamais mesurée est absente, donc « inconnue » : elle n'est jamais inventée.
//!
//! ```
//! let library = se_matter::Library::builtin()?;
//! let oak = library.material("chêne")?;
//! let physics = library.physics(oak, false);
//! assert!(physics.density.value > 600.0);
//! let on_steel = library.contact(oak, library.material("acier")?, se_matter::Surface::Dry);
//! assert!(on_steel.static_friction.value > 0.0);
//! # Ok::<(), se_matter::MatterError>(())
//! ```
//!
//! ## Interface stable pour la physique
//!
//! - [`Library::physics`] : densité, frottement et rebond d'un seul matériau, pour un
//!   collider qui n'a qu'un coefficient ;
//! - [`Library::contact`] : frottement statique et dynamique, et rebond, d'une **paire** ;
//! - [`impact_restitution`] : rebond de deux métaux calculé à partir de leur dureté.
//!
//! ## Liquides et gaz (phase 153)
//!
//! - [`Library::fluid`] : densité, viscosité et tension de surface d'un liquide ou d'un gaz ;
//! - [`pipe_flow`], [`drag_coefficient`] : écoulement dans un tube et traînée ;
//! - [`fresnel`], [`LiquidOptics`] : reflet à tout angle, couleur selon l'épaisseur traversée.
//!
//! ## Gaz sous pression (phase 156)
//!
//! - [`Library::gas`], [`GasMix::state`] : pression d'un mélange réel et part condensée ;
//! - [`GasMix::burn`] : combustion à volume constant.
//!
//! ## Chaleur et feu (phase 154)
//!
//! - [`Library::conductor`] : résistivité, effet de la température, aimantation ;
//! - [`Library::thermal`] : chaleur massique, conductivité, changements d'état et combustion ;
//! - [`Thermal::strength`] : résistance qui reste à chaud ; [`blackbody`] : couleur du métal rouge.
//!
//! Chaque nombre est un [`Sourced`] : [`Origin`] dit s'il est mesuré, calculé ou choisi
//! par défaut. Un jeu ajoute ses matériaux dans `assets/materials/*.semat`.

mod appearance;
mod authoring;
mod contact;
mod electric;
mod element;
mod error;
mod finish;
mod fluid;
mod fluid_optics;
mod gas;
mod heat;
mod library;
mod material;
mod objects;
mod optics;
mod parse;
mod quantity;
mod sound;

pub use appearance::Appearance;
pub use authoring::{CustomMaterial, describe_element, describe_material};
pub use contact::{
    Contact, FrictionPair, PhysicsProfile, ReboundPair, Surface, impact_restitution,
};
pub use electric::{CONDUCTS, Conductor, electrode};
pub use element::{Element, State};
pub use error::MatterError;
pub use finish::Finish;
pub use fluid::{Fluid, PipeFlow, Regime, drag_coefficient, pipe_flow};
pub use fluid_optics::{LiquidOptics, fresnel, fresnel_absorbing, refracted_cosine};
pub use gas::{AIR_OXYGEN_SHARE, Combustion, GAS_CONSTANT, Gas, GasFuel, GasMix, GasState};
pub use heat::{
    AIR_OXYGEN, CELSIUS, Fuel, HEAT_PER_OXYGEN, STEFAN_BOLTZMANN, Thermal, Weakening,
    air_convection, blackbody, flame_height,
};
pub use library::{Library, Source};
pub use material::{BandAbsorption, Coefficients, Color, Material};
pub use objects::{ObjectPlan, REAL_MATERIAL, plan_object};
pub use optics::{Spectrum, attenuation, reflectance_color, wet_color};
pub use quantity::{Check, Origin, Property, Quantity, Sourced};
pub use sound::{transmission_absorption, transmission_loss_db};
