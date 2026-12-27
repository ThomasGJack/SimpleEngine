//! Phase 193 : ce que la peau, les cheveux et les yeux font de la lumière, sans GPU.
//!
//! Les mêmes lois sont écrites dans `living.wgsl` (temps réel et image de référence) ; ce crate
//! les donne au tableau de fidélité et aux tests, et prépare ce que le shader lit (teinte, forme
//! des mèches, ouverture de la pupille).
//!
//! - [`skin`] : réflectance mesurée par Jensen et coll. (2001), distance de diffusion de Weyrich
//!   et coll. (2006), étalement de Burley (2015), teinte par la mélanine et le sang ;
//! - [`hair`] : les trois reflets d'une fibre de Marschner et coll. (2003), sous la forme qui
//!   garde l'énergie (d'Eon et coll. 2011, Chiang et coll. 2016) ;
//! - [`eye`] : pupille de Watson et Yellott (2012), cornée ;
//! - [`strands`] : mèches posées sur un crâne.

pub mod eye;
pub mod hair;
pub mod skin;
pub mod strands;
