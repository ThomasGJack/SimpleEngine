//! La mer (phase 196) : des vagues qui naissent du vent, ralentissent sur les hauts-fonds et se
//! brisent sur la plage.
//!
//! Tout est une fonction de l'heure, du vent et du fond : le serveur et les joueurs calculent la
//! même surface sans se l'envoyer. Rien ici ne connaît le moteur : [`se_liquid`] s'en sert pour
//! les corps, et le rendu refait le même calcul sur la carte graphique (`sea.wgsl`).
//!
//! - [`spectrum`] : hauteur, période et répartition de l'énergie selon le vent (JONSWAP,
//!   Pierson-Moskowitz) ;
//! - [`waves`] : les vagues une à une et la surface en un point ;
//! - [`coast`] : le trajet des vagues au-dessus d'un vrai fond (réfraction, abri des caps) ;
//! - [`surf`] : leur forme près du bord, le déferlement et la montée sur le sable.
//!
//! Limites : pas de réflexion sur une falaise ou une digue, pas de courant qui freine la houle,
//! pas de vagues levées par le vent à l'intérieur d'une baie abritée.
//!
//! [`se_liquid`]: https://github.com/ThomasGJack/SimpleEngine/tree/main/crates/liquid

pub mod coast;
pub mod spectrum;
pub mod surf;
pub mod waves;

pub use coast::{Coast, CoastPlan, Ground};
pub use spectrum::{Limits, SeaKey, Shape, Train, WindSea, dispersion, wave_speed};
pub use surf::{Breaker, breaker_index, iribarren, run_up, run_up_2, whitecaps};
pub use waves::{ACTIVE, Patch, Point, Row, SeaNow, Spread};

/// Pesanteur (m/s²).
pub const GRAVITY: f32 = 9.81;
