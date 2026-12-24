//! Mémoire du serveur sur une longue partie : la mémoire réellement utilisée ne grandit pas
//! avec les ticks, bots, joueur et scripts compris.
//!
//! Les ticks s'enchaînent sans attendre : une heure de jeu passe en quelques secondes.
//! `SE_TICKS` : ticks mesurés (24 000 par défaut, vingt minutes de jeu) ; `SE_BOTS` : bots (20).
//!
//! Un seul test dans ce fichier : l'allocateur compteur est global au binaire de test.

#![allow(clippy::unwrap_used)]

use std::path::Path;
use std::time::{Duration, Instant};

use bevy_ecs::world::World;
use se_admin::{CheatGuard, GuardSettings, PlayerHistory};
use se_net::{ClientOptions, MoveInput, NetClient, ServerConfig};
use server::{GameServer, ServerSetup};

#[global_allocator]
static GLOBAL: &stats_alloc::StatsAlloc<std::alloc::System> = &stats_alloc::INSTRUMENTED_SYSTEM;

/// Mise en route : réserves et historiques courts se remplissent (ticks).
const WARM_UP: u64 = 6_000;
/// Hausse tolérée par tick (octets). Une seule ressource sortie du monde à chaque tick et jamais
/// oubliée en prend 16 ; les 30 du serveur en prenaient 278. Sans fuite, les réserves des bots
/// finissent de se remplir : jusqu'à 8 au début, plus rien après 45 000 ticks.
const PER_TICK: f64 = 12.0;
/// Morceaux de la mesure : chacun compte par son plus bas niveau, sans les tampons du moment.
/// Une fuite monte dans les deux moitiés ; un tampon qui prend sa taille, une seule fois.
const PARTS: usize = 8;

const RESOURCE: &str = r#"version = 1
name = "longue"
description = "Partie qui dure"
resource_version = "1.0.0"
server_scripts = ["server/main.luau"]
"#;

const SCRIPT: &str = r#"--!strict
function on_player_join(player: EntityId, name: string)
    entity.set(player, "Data", { points = 0 })
end

function on_start()
    timer.every(1, "gagner")
end

function gagner()
    for _, id in world.query("Data") do
        local d = entity.get(id, "Data")
        entity.set(id, "Data", { points = d.points + 1 })
    end
end
"#;

fn live_bytes() -> i64 {
    let s = GLOBAL.stats();
    s.bytes_allocated as i64 - s.bytes_deallocated as i64
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn setting(name: &str, default: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

#[test]
fn memory_in_use_does_not_grow_with_time() {
    let (ticks, bots) = (setting("SE_TICKS", 24_000), setting("SE_BOTS", 20));
    let dir = std::env::temp_dir().join(format!("se-memoire-{}", std::process::id()));
    write(&dir.join("longue/longue.seres"), RESOURCE);
    write(&dir.join("longue/server/main.luau"), SCRIPT);
    let config = ServerConfig {
        port: 0,
        ..ServerConfig::default()
    };
    let setup = ServerSetup {
        resources: Some(&dir),
        ..ServerSetup::default()
    };
    let mut game = GameServer::with_setup(&config, setup).unwrap();
    // Les ticks vont plus vite que l'horloge : chaque pas aurait l'air d'une triche.
    game.admin.guard = CheatGuard::new(GuardSettings {
        enabled: false,
        ..GuardSettings::default()
    });
    // Retours en arrière de l'administration : borné, mais il met 30 minutes à se remplir.
    game.admin.history = PlayerHistory::new(1);
    game.net
        .spawn_bots(&mut game.engine.world, usize::try_from(bots).unwrap());
    let addr = game.net.local_addr().unwrap();
    let mut client = NetClient::connect(ClientOptions::new(addr, "Ana")).unwrap();
    let mut seen = World::new();
    let mut last = Instant::now();
    let mut play = |game: &mut GameServer| {
        game.poll();
        game.tick();
        let now = Instant::now();
        client.update(now - last, MoveInput::default());
        client.sync_world(&mut seen, &game.engine.registry);
        last = now;
    };
    let start = Instant::now();
    while game.net.player_count() == 0 {
        assert!(start.elapsed() < Duration::from_secs(20), "Ana n'entre pas");
        play(&mut game);
        std::thread::sleep(Duration::from_millis(5));
    }
    for _ in 0..WARM_UP {
        play(&mut game);
    }
    let part_ticks = ticks / PARTS as u64;
    let mut lows = Vec::new();
    for part in 1..=PARTS as u64 {
        let mut low = i64::MAX;
        for _ in 0..part_ticks {
            play(&mut game);
            low = low.min(live_bytes());
        }
        lows.push(low);
        println!(
            "{} ticks : {:.2} Mo utilisés, {:.0} s",
            part_ticks * part,
            low as f64 / 1e6,
            start.elapsed().as_secs_f64()
        );
    }
    let measured = part_ticks * (PARTS as u64 / 2 - 1);
    let [first, second] = [&lows[..PARTS / 2], &lows[PARTS / 2..]]
        .map(|half| (half[half.len() - 1] - half[0]) as f64 / measured as f64);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(game.net.player_count(), 1, "Ana est partie pendant l'essai");
    assert!(
        first.min(second) <= PER_TICK,
        "la mémoire utilisée grandit sans arrêt, de {first:.0} puis {second:.0} octets par tick : \
         quelque chose s'accumule"
    );
}
