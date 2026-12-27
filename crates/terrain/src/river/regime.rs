//! Taille d'une rivière d'après son débit : largeur, profondeur, vitesse à pleins bords, et la
//! vitesse à laquelle ses méandres se déplacent.
//!
//! Toutes ces lois sont des mesures publiées sur de vraies rivières, en unités du système
//! international ; aucune n'est réglée pour l'image.

use crate::exact;

/// Rugosité d'un lit naturel sinueux, avec seuils et mouilles : coefficient de Manning
/// (s/m^⅓), valeur normale de Chow, *Open-Channel Hydraulics* (1959), table 5-6.
pub const ROUGHNESS: f32 = 0.040;
/// Pesanteur (m/s²).
pub const GRAVITY: f32 = 9.81;
/// Taille courante des galets du lit (m) quand rien d'autre n'est connu.
pub const PEBBLE: f32 = 0.03;
/// Débit à pleins bords apporté par un km² de bassin (m³/s) : montagne humide. Les courbes
/// régionales de Dunne et Leopold (1978) vont de 0,5 à 3 environ pour un petit bassin.
pub const RUNOFF: f32 = 1.5;

/// Largeur à pleins bords (m) pour un débit `flow` (m³/s) : Hey et Thorne (1986), berges en
/// herbe.
#[must_use]
pub fn width(flow: f32) -> f32 {
    4.33 * flow.max(0.0).sqrt()
}

/// Débit à pleins bords d'un lit de `width` mètres : l'inverse de [`width`].
#[must_use]
pub fn flow_of(width: f32) -> f32 {
    let w = width.max(0.0) / 4.33;
    w * w
}

/// Profondeur moyenne à pleins bords (m) : Hey et Thorne (1986), galets de [`PEBBLE`].
#[must_use]
pub fn depth(flow: f32) -> f32 {
    0.22 * exact::pow(flow.max(1e-4), 0.37) * exact::pow(PEBBLE, -0.11)
}

/// Vitesse moyenne à pleins bords (m/s).
#[must_use]
pub fn speed(flow: f32) -> f32 {
    flow / (width(flow) * depth(flow)).max(1e-6)
}

/// Épaisseur d'eau (m) d'un écoulement régulier de `flow` m³/s sur `width` mètres et une pente
/// `slope` : formule de Manning.
#[must_use]
pub fn steady_depth(flow: f32, width: f32, slope: f32) -> f32 {
    let unit = flow.max(0.0) / width.max(0.1);
    exact::pow(ROUGHNESS * unit / slope.max(1e-5).sqrt(), 0.6)
}

/// Frottement du lit, sans unité, d'après la rugosité et la profondeur.
#[must_use]
pub fn friction(depth: f32) -> f32 {
    GRAVITY * ROUGHNESS * ROUGHNESS / exact::pow(depth.max(0.01), 1.0 / 3.0)
}

/// Pente au-delà de laquelle une rivière se divise en tresses au lieu de serpenter : Leopold et
/// Wolman (1957), `0,0125 Q^-0,44`.
#[must_use]
pub fn braiding_slope(flow: f32) -> f32 {
    0.0125 * exact::pow(flow.max(1e-3), -0.44)
}

/// Déplacement moyen des berges (m par an) d'une rivière drainant `area` km² : Hooke (1980),
/// relevés sur des cours d'eau de tous les pays.
#[must_use]
pub fn wandering(area: f32) -> f32 {
    0.0245 * exact::pow(area.max(1e-3), 0.45)
}

/// Taille (m) du plus gros galet qu'une crue à pleins bords fait encore rouler sur une pente
/// `slope` : seuil de Shields 0,045, pierre 2,65 fois plus lourde que l'eau.
#[must_use]
pub fn pebble(flow: f32, slope: f32) -> f32 {
    (depth(flow) * slope / (1.65 * 0.045)).clamp(0.0005, 0.6)
}
