//! Lois du vol (phase 169) : air, profils, ailes, rotors, propulsion, ballons et parachutes.
//!
//! Que des fonctions pures, en unités réelles, comparées aux formules de la littérature. Rien
//! n'est propre à un appareil : l'assemblage est fait par l'atelier de véhicules.
//!
//! - [`air`] : atmosphère standard (densité, température, vitesse du son selon l'altitude) ;
//! - [`foil`] : portance et traînée d'un profil, avant et après le décrochage, volets, givre ;
//! - [`airframe`] : avion entier mesuré en soufflerie (F-16) ;
//! - [`section`] : profils essayés en soufflerie (NACA 0012, NACA 2412) ;
//! - [`wing`] : aile découpée en bandes, chacune avec sa propre vitesse d'air ;
//! - [`rotor`] : rotor d'hélicoptère ou de drone, stationnaire, translation, autorotation ;
//! - [`thrust`] : hélice et réacteur selon la vitesse et l'altitude ;
//! - [`aerostat`] : parachute et montgolfière.

pub mod aerostat;
pub mod air;
pub mod airframe;
pub mod foil;
pub mod rotor;
pub mod section;
pub mod thrust;
pub mod wing;

pub use aerostat::{Balloon, Parachute};
pub use air::Air;
pub use airframe::{Airframe, Surfaces};
pub use foil::{Foil, FoilCoefficients, FoilSetting};
pub use rotor::{Rotor, RotorAir, RotorLoad, RotorState};
pub use section::Section;
pub use thrust::{Jet, Propeller};
pub use wing::{Wing, WingAir, WingLoad};
