//! Phase 170 : un joueur connecté aux commandes d'un vaisseau spatial. Ses touches deviennent
//! des demandes ([`se_space::helm`]) ; le serveur vérifie qu'il est à bord et qu'il pilote.

use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use se_ecs::{EntityId, Transform3d};
use se_net::{ControlHook, ControlState, MoveInput, NetId, Player};
use se_space::helm::{Helm, HelmKeys, PATIENCE, Use, release, take, use_key};
use se_vehicle::Seated;
use se_vehicle::controls::{
    BUTTON_CONFIG, BUTTON_ENGINE, BUTTON_JUMP, BUTTON_SLOW, BUTTON_SPRINT, BUTTON_USE,
    BUTTON_YAW_LEFT, BUTTON_YAW_RIGHT,
};

/// Boutons d'un joueur au tick précédent (jamais enregistré ni envoyé).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Buttons {
    held: u8,
    /// L'appui en cours sur « monter / descendre » a déjà servi.
    used: bool,
    /// Vaisseau que ce joueur pilote.
    ship: Option<Entity>,
}

/// Pilotage des vaisseaux, devant un autre crochet (les véhicules).
#[derive(Debug, Default, Clone, Copy)]
pub struct ShipControlHook<H>(pub H);

impl<H: ControlHook> ControlHook for ShipControlHook<H> {
    fn apply_input(
        &mut self,
        world: &mut World,
        avatar: Entity,
        input: MoveInput,
        dt: f32,
    ) -> bool {
        let before = world.get::<Buttons>(avatar).copied().unwrap_or_default();
        let front = input.buttons & !before.held;
        let mut now = Buttons {
            held: input.buttons,
            used: before.used && input.pressed(BUTTON_USE),
            ship: None,
        };
        let place = world.get::<Transform3d>(avatar).map(|t| t.position());
        let seated = world.get::<Seated>(avatar).is_some();
        let aboard = place.is_some_and(|p| se_space::cabin::bay_around(p).is_some());
        let mut taken = false;
        if aboard && !seated {
            now.ship = piloted(world, avatar);
            if front & BUTTON_USE != 0 {
                now.used = true;
                taken = use_ship(world, avatar, now.ship);
                now.ship = piloted(world, avatar);
            }
            if let Some(ship) = now.ship {
                write_keys(world, avatar, ship, input, front);
                taken = true;
            }
        } else {
            let mut passed = input;
            if now.used {
                // Cet appui l'a fait descendre du vaisseau : il ne monte pas aussi en voiture.
                passed.buttons &= !BUTTON_USE;
            }
            taken = self.0.apply_input(world, avatar, passed, dt);
            if !taken && !seated && front & BUTTON_USE != 0 && use_ship(world, avatar, None) {
                (taken, now.used) = (true, true);
            }
        }
        if now != before {
            world.entity_mut(avatar).insert(now);
        }
        taken
    }

    fn control_state(&mut self, world: &World, avatar: Entity) -> Option<ControlState> {
        // Le client sait ainsi qu'il pilote : ses touches ne font plus marcher son personnage.
        let ship = world.get::<Buttons>(avatar).and_then(|b| b.ship);
        if let Some(ship) = ship
            && let Some(helm) = world.get::<Helm>(ship)
            && Some(&helm.pilot) == world.get::<EntityId>(avatar)
        {
            return Some(ControlState {
                net_id: world.get::<NetId>(ship)?.0,
                data: Vec::new(),
            });
        }
        self.0.control_state(world, avatar)
    }
}

/// Vaisseau que pilote `avatar`, s'il est encore à bord.
fn piloted(world: &mut World, avatar: Entity) -> Option<Entity> {
    let id = *world.get::<EntityId>(avatar)?;
    let (ship, _) = se_space::ship_of(world, avatar)?;
    (world.get::<Helm>(ship)?.pilot == id).then_some(ship)
}

/// Touche « monter / descendre » : `true` si un vaisseau y a répondu.
fn use_ship(world: &mut World, avatar: Entity, piloting: Option<Entity>) -> bool {
    let Some(at) = world.get::<Transform3d>(avatar).map(|t| t.position()) else {
        return false;
    };
    let Some(what) = use_key(world, piloting, at) else {
        return false;
    };
    match what {
        Use::Release(ship) => release(world, ship),
        Use::Take(ship) => return man(world, avatar, ship),
        Use::Leave(_) => return se_space::leave(world, avatar).is_ok(),
        Use::Board(ship) => {
            let Some(id) = world.get::<EntityId>(ship).copied() else {
                return false;
            };
            if se_space::board(world, avatar, id, None).is_err() {
                return false;
            }
            // Déjà piloté : il monte comme passager.
            man(world, avatar, ship);
        }
    }
    true
}

fn man(world: &mut World, avatar: Entity, ship: Entity) -> bool {
    let Some(id) = se_ecs::ensure_id(world, avatar) else {
        return false;
    };
    let name = world.get::<Player>(avatar).map(|p| p.name.clone());
    take(world, id, &name.unwrap_or_default(), ship).is_ok()
}

fn write_keys(world: &mut World, avatar: Entity, ship: Entity, input: MoveInput, front: u8) {
    let held = |button| input.pressed(button);
    let pushed = |button| front & button != 0;
    let before = world.get::<HelmKeys>(ship).cloned().unwrap_or_default();
    let keys = HelmKeys {
        roll: input.x.clamp(-1, 1),
        pitch: input.y.clamp(-1, 1),
        yaw: i8::from(held(BUTTON_YAW_RIGHT)) - i8::from(held(BUTTON_YAW_LEFT)),
        push: held(BUTTON_JUMP),
        back: held(BUTTON_ENGINE),
        // Un appui bref entre deux ticks n'est pas perdu.
        drop: before.drop || pushed(BUTTON_CONFIG),
        orbit: before.orbit || pushed(BUTTON_SPRINT),
        land: before.land || pushed(BUTTON_SLOW),
        left: PATIENCE,
        busy: before.busy,
    };
    if keys != before {
        world.entity_mut(ship).insert(keys);
    }
    // Installé aux commandes par un script ou par le MCP : son nom de joueur.
    let name = world.get::<Player>(avatar).map(|p| p.name.clone());
    if let Some(name) = name
        && let Some(mut helm) = world.get_mut::<Helm>(ship)
        && helm.name != name
    {
        helm.name = name;
    }
}
