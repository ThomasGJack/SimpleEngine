//! Phase 227 : un avertisseur posé dans le monde s'entend, de moins en moins fort en s'éloignant,
//! et se tait quand on relâche.

#![allow(clippy::unwrap_used)]

use std::path::Path;
use std::sync::Arc;

use glam::{DVec3, Vec3};
use se_audio::{AudioEngine, Horn, HornDrive, Listener, SpatialAudio};
use se_ecs::Transform3d;
use se_ecs::entity::Entity;
use se_ecs::world::World;

struct Stage {
    world: World,
    audio: AudioEngine,
    spatial: SpatialAudio,
}

impl Stage {
    fn new() -> Self {
        let mut spatial = SpatialAudio::new();
        spatial.listen_from(Some(Listener::flat(Vec3::ZERO)));
        Self {
            world: World::new(),
            audio: AudioEngine::new_silent().unwrap(),
            spatial,
        }
    }

    fn at(&mut self, x: f64) -> Entity {
        let place = Transform3d::at(DVec3::new(x, 0.0, 0.0));
        self.world.spawn(place).id()
    }

    /// Niveau moyen des `secs` prochaines secondes.
    fn listen(&mut self, secs: f32) -> f32 {
        let (mut sum, mut count) = (0.0, 0);
        for _ in 0..(secs * 60.0) as u32 {
            let report =
                self.spatial
                    .sync(&mut self.world, &mut self.audio, Path::new("."), 1.0 / 60.0);
            assert!(report.warnings.is_empty(), "{:?}", report.warnings);
            self.audio.render_offline(6, |block| {
                sum += block.iter().map(|v| v * v).sum::<f32>();
                count += block.len();
            });
        }
        (sum / count.max(1) as f32).sqrt()
    }
}

#[test]
fn a_horn_is_heard_while_held_and_carries_far() {
    let mut s = Stage::new();
    let car = s.at(10.0);
    let mut horn = Horn::preset("voiture").unwrap();
    s.world.entity_mut(car).insert(horn.clone());
    assert!(s.listen(0.3) < 1e-5);
    horn.sounding = true;
    s.world.entity_mut(car).insert(horn.clone());
    let near = s.listen(1.0);
    assert!(near > 0.01, "{near}");
    horn.sounding = false;
    s.world.entity_mut(car).insert(horn.clone());
    s.listen(3.0);
    assert!(s.listen(0.3) < 1e-3 * near);
    assert!(!s.spatial.has_voices(), "la voix part après la traîne");

    let far = s.at(200.0);
    horn.sounding = true;
    s.world.entity_mut(far).insert(horn);
    let far = s.listen(1.0);
    assert!(far > 1e-4 && far < 0.3 * near, "{far} contre {near}");
}

#[test]
fn the_driver_holds_the_horn_of_the_vehicle() {
    let mut s = Stage::new();
    let ship = s.at(60.0);
    let design = Arc::new(Horn::preset("paquebot").unwrap());
    let drive = |held| HornDrive {
        design: design.clone(),
        held,
    };
    s.world.entity_mut(ship).insert(drive(false));
    assert!(s.listen(0.2) < 1e-5);
    s.world.entity_mut(ship).insert(drive(true));
    assert!(s.listen(1.0) > 0.01);
    s.world.despawn(ship);
    s.listen(0.3);
    assert!(s.listen(0.2) < 1e-5, "disparu : plus aucun son");
}
