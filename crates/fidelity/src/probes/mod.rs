//! Sondes livrées avec le tableau : celles qui n'ont pas besoin de carte graphique.

mod cloth;
mod craft;
mod crash;
mod detail;
mod engine;
mod faces;
mod gait;
mod gestures;
mod grains;
mod hands;
mod lab;
mod liquid;
mod machine;
mod people;
mod physics;
mod press;
mod rain;
mod river;
mod rock;
mod rope;
mod scene;
mod sea;
mod snapshot;
mod sound;
mod trials;
mod tyre;
mod vehicle;
mod wear;

use std::time::Instant;

pub use cloth::Cloths;
pub use craft::Crafts;
pub use crash::Crashes;
pub use detail::SoftDetail;
pub use engine::Engines;
pub use faces::Faces;
pub use gait::Gait;
pub use gestures::BodyGestures;
pub use grains::Grains;
pub use hands::HandGrasps;
pub use lab::Lab;
pub use liquid::Liquids;
pub use machine::Gears;
pub use people::People;
pub use physics::Physics;
pub use press::Press;
pub use rain::Rain;
pub use river::Rivers;
pub use rock::Rocks;
pub use rope::Ropes;
pub use scene::{Install, Scenes};
pub use sea::Sea;
pub use snapshot::PhotoObject;
pub use sound::Sounds;
pub use trials::Trials;
pub use tyre::Tyres;
pub use vehicle::Vehicles;
pub use wear::Wear;

use crate::file::Tolerance;
use crate::probe::Probe;

/// Nom de la sonde des scènes jouées sans code.
pub const SCENE: &str = "scene";

/// Toutes ces sondes.
#[must_use]
pub fn all() -> Vec<Box<dyn Probe>> {
    vec![
        Box::new(Physics),
        Box::new(Lab),
        Box::new(Trials),
        Box::new(SoftDetail),
        Box::new(Vehicles),
        Box::new(Engines),
        Box::new(Crashes),
        Box::new(Liquids),
        Box::new(Grains),
        Box::new(Gears),
        Box::new(Ropes),
        Box::new(BodyGestures),
        Box::new(HandGrasps),
        Box::new(Cloths),
        Box::new(Sounds),
        Box::new(Rain),
        Box::new(Rivers),
        Box::new(Rocks),
        Box::new(Wear),
        Box::new(Sea),
        Box::new(Crafts),
        Box::new(Tyres),
        Box::new(Gait),
        Box::new(Press),
        Box::new(PhotoObject),
        Box::new(People),
        Box::new(Faces),
        Box::new(Scenes::default()),
    ]
}

/// Lance `work` et rend sa durée (ms). Un essai très court est refait : le plus rapide de cinq
/// passages varie bien moins qu'un seul.
fn timed<T>(mut work: impl FnMut() -> T) -> (T, f64) {
    let mut once = || {
        let start = Instant::now();
        let out = work();
        (out, start.elapsed().as_secs_f64() * 1000.0)
    };
    let (mut out, mut best) = once();
    if best < 20.0 {
        for _ in 0..4 {
            let (again, ms) = once();
            if ms < best {
                (out, best) = (again, ms);
            }
        }
    }
    (out, best)
}

/// Tolérance d'un banc, dans l'unité qu'il emploie.
fn tolerance(value: f64, unit: &str, of: &str) -> Tolerance {
    if unit == "%" && of != "%" {
        Tolerance::Percent(value)
    } else {
        Tolerance::Absolute(value)
    }
}
