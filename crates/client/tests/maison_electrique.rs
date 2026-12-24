//! La démo `demos/maison-electrique` : le cordon trop court du radiateur, tendu de 18 %,
//! perd ses brins un à un, puis chauffe sans que son
//! disjoncteur ne voie rien, puis un court-circuit coupe le salon et lui seul. Avec un clou à la
//! place du disjoncteur, le rideau prend feu. Sans GPU : seules les mesures comptent.

#![allow(clippy::unwrap_used)]

use std::path::Path;

use bevy_ecs::entity::Entity;
use se_core::Engine;
use se_ecs::{Cable, Device, Electric, Heat, Name, Power};

struct House(Engine);

impl House {
    fn new() -> Self {
        let mut engine = Engine::new(20.0).unwrap();
        se_physics::register_physics_components(&mut engine.registry).unwrap();
        se_physics::register_physics3d_components(&mut engine.registry).unwrap();
        se_heat::install_heat(&mut engine);
        se_electric::install_electricity(&mut engine);
        let scene = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../demos/maison-electrique/assets/scenes/maison.sescene");
        engine.load_scene(&scene).unwrap();
        Self(engine)
    }

    fn named(&mut self, name: &str) -> Entity {
        let world = &mut self.0.world;
        let mut query = world.query::<(Entity, &Name)>();
        query
            .iter(world)
            .find(|(_, n)| n.0 == name)
            .unwrap_or_else(|| panic!("« {name} » absent"))
            .0
    }

    fn power(&mut self, name: &str) -> Power {
        let entity = self.named(name);
        *self.0.world.get::<Power>(entity).unwrap()
    }

    /// Avance jusqu'à ce que la gaine du fil abîmé fonde ; rend la durée (s) et le dernier courant.
    fn until_it_melts(&mut self) -> (f32, f32) {
        let wire = self.named("Cordon trop court");
        let mut amps = 0.0;
        for tick in 0..20 * 600 {
            self.0.run_ticks(1);
            if !self.0.world.get::<Cable>(wire).unwrap().insulated {
                return (tick as f32 / 20.0, amps);
            }
            amps = self.power("Disjoncteur salon").amps;
        }
        panic!(
            "le fil n'a pas fondu : {:?}",
            self.power("Cordon trop court")
        );
    }

    fn curtain_burns(&mut self) -> bool {
        let world = &mut self.0.world;
        let mut query = world.query::<&Heat>();
        query.iter(world).any(Heat::burning)
    }
}

const OTHERS: [&str; 5] = ["entrée", "cuisine", "bain", "chambre", "bureau"];

#[test]
fn the_short_cord_melts_and_only_the_living_room_goes_dark() {
    let mut house = House::new();
    let wire = house.named("Cordon trop court");
    house.0.run_ticks(5);
    assert_eq!(house.0.world.get::<Cable>(wire).unwrap().broken, 5);
    house.0.run_ticks(40);
    assert_eq!(
        house.0.world.get::<Cable>(wire).unwrap().broken,
        25,
        "sur 30"
    );
    let (seconds, amps) = house.until_it_melts();
    println!("gaine fondue après {seconds} s, {amps} A au disjoncteur");
    assert!((60.0..400.0).contains(&seconds), "{seconds} s");
    // Le courant est resté normal : aucun disjoncteur ne pouvait prévenir.
    assert!((10.0..16.0).contains(&amps), "{amps} A");
    house.0.run_ticks(20);
    assert!(house.power("Disjoncteur salon").fault.is_some());
    assert_eq!(house.power("Lampe salon").level, 0.0);
    for room in OTHERS {
        assert_eq!(house.power(&format!("Lampe {room}")).level, 1.0, "{room}");
    }
    house.0.run_ticks(20 * 60);
    assert!(!house.curtain_burns(), "coupé à temps");
}

#[test]
fn a_nail_instead_of_the_breaker_sets_the_curtain_on_fire() {
    let mut house = House::new();
    let breaker = house.named("Disjoncteur salon");
    house.0.world.entity_mut(breaker).insert(Electric {
        device: Device::Fuse { amps: 2000.0 },
        sealed: false,
        burnt: false,
    });
    house.until_it_melts();
    house.0.run_ticks(20 * 5);
    let wire = house.named("Cordon trop court");
    assert!(house.0.world.get::<Cable>(wire).unwrap().cut, "fil fondu");
    assert!(house.curtain_burns(), "le rideau brûle");
    assert_eq!(house.power("Lampe salon").level, 1.0, "rien n'a coupé");
}
