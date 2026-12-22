//! Phase 130 : chocs, frottements et pas du serveur, envoyés aux joueurs qui peuvent les
//! entendre.

use std::collections::BTreeSet;

use bevy_ecs::world::World;
use glam::Vec3;
use se_audio::contact::{WORLD_SOUND_KIND, WorldSoundSender, WorldSounds};
use se_ecs::Transform3d;
use se_net::{NetServer, Player};

/// Hauteur des oreilles au-dessus de la position du joueur (m).
const EAR: Vec3 = Vec3::new(0.0, 1.6, 0.0);

/// Envoie les sons du tick à chaque joueur du monde 3D.
pub fn send(sender: &mut WorldSoundSender, net: &mut NetServer, world: &mut World, dt: f32) {
    if !world.contains_resource::<WorldSounds>() {
        return;
    }
    let mut query = world.query::<(&Player, &Transform3d)>();
    let ears: Vec<(u64, Vec3)> = query
        .iter(world)
        .map(|(p, t)| (p.client_id, t.translation + EAR))
        .collect();
    let Some(sounds) = world.get_resource::<WorldSounds>() else {
        return;
    };
    let tick = net.tick();
    let connected: BTreeSet<u64> = ears.iter().map(|(id, _)| *id).collect();
    sender.keep_only(|id| connected.contains(&id));
    for (client, ear) in ears {
        if let Some(message) = sender.pack(client, ear, tick, sounds, dt) {
            net.send_extension(client, WORLD_SOUND_KIND, message);
        }
    }
}
