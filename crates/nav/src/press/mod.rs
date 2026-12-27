//! Foule en mouvement réel (phase 203) : des corps qui prennent de la place, se touchent, se
//! poussent, tombent, s'entraident et cherchent la sortie.
//!
//! L'évitement ([`crate::NavAgent`]) tient les gens à distance les uns des autres ; ici, ils se
//! touchent. Une entité [`NavPress`] marche vers son but ou, quand une [`NavAlarm`] sonne, vers
//! une [`NavExit`]. C'est un outil de jeu : il ne remplace pas une étude de sécurité d'un vrai
//! bâtiment.
//!
//! - `body` : contact entre les corps, `walls` : contact avec les murs ;
//! - `field` : distance de marche jusqu'à une sortie ;
//! - `steer` : allure et direction d'après la place libre ;
//! - `mind` : quelle sortie, quand partir, qui aider ;
//! - `balance` : perdre l'équilibre, tomber, se relever ;
//! - `map` : densité et pression par mètre carré ;
//! - `step` : le système à pas fixe ;
//! - `trial` : l'essai de la porte, comparé à l'expérience.

mod balance;
mod body;
mod field;
mod grid;
mod map;
mod mind;
mod person;
mod place;
mod steer;
mod step;
mod trial;
mod walls;

pub use map::{PressLevel, PressMap, PressSpot, press_walls};
pub use person::{ExitState, NavAlarm, NavExit, NavPress, PressStance, PressState};
pub use place::PressWorld;
pub use step::{nav_step_press, press_overlap};
pub use trial::{PressDoor, press_door};
