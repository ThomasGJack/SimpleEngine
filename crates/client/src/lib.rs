//! `client` — runtime du jeu SimpleEngine (bibliothèque partagée par le binaire et ses tests).
//!
//! Phase 2 : charge une scène `.sescene`, fait tourner la logique à pas fixe et affiche les
//! sprites avec interpolation, ou tourne sans fenêtre (`--headless`).
//! Le réseau (renet2, prédiction) arrivera en phase 8.

pub mod demo;
pub mod view;
