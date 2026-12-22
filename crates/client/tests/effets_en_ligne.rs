//! Feu, fumée et particules vivent à l'heure du jeu : en ligne, cette heure suit le tick
//! affiché. Elle restait à zéro, et tous les effets étaient figés chez les joueurs.

#![allow(clippy::unwrap_used)]

use std::time::{Duration, Instant};

use client::net_game::{NetOptions, NetSession};
use se_core::Engine;
use se_ecs::{EffectStart, SmokeFire, Transform3d};
use se_net::{MoveInput, NetServer, Replicated, ReplicationRegistry, ServerConfig};

#[test]
fn effects_live_at_the_time_of_the_game() {
    let mut engine = Engine::new(20.0).unwrap();
    let config = ServerConfig {
        bind: [127, 0, 0, 1].into(),
        port: 0,
        ..ServerConfig::default()
    };
    let mut replication = ReplicationRegistry::base();
    replication.add("SmokeFire", &engine.registry).unwrap();
    engine.world.spawn((Transform3d::default(), Replicated));
    let mut net = NetServer::bind(&config, replication).unwrap();
    let options = NetOptions::parse([
        "--connect".to_owned(),
        net.local_addr().unwrap().to_string(),
        "--headless".to_owned(),
    ]);
    let mut client = NetSession::new(options.unwrap()).unwrap();
    let step = engine.step();
    let (begin, mut last, mut late) = (Instant::now(), Instant::now(), Duration::ZERO);
    let mut lit = None;
    let mut times = Vec::new();
    while begin.elapsed() < Duration::from_secs(5) {
        let dt = last.elapsed();
        last = Instant::now();
        net.receive(dt, &mut engine.world);
        late += dt;
        while late >= step {
            late -= step;
            net.apply_inputs(&mut engine.world, step.as_secs_f32());
            engine.tick();
            net.send(&mut engine.world, &engine.registry);
        }
        net.flush();
        if lit.is_none() && begin.elapsed() > Duration::from_secs(3) {
            // Une explosion au milieu de la partie.
            lit = Some(f64::from(net.tick()) * step.as_secs_f64());
            engine
                .world
                .spawn((Transform3d::default(), SmokeFire::default(), Replicated));
        }
        client.advance(dt, MoveInput::default());
        if begin.elapsed() > Duration::from_secs(2) {
            times.push(f64::from(se_core::effect_time(&client.engine.world)));
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let now = f64::from(net.tick()) * step.as_secs_f64();
    assert!(times.is_sorted(), "l'heure des effets recule");
    let shown = *times.last().unwrap();
    assert!(
        (now - shown).abs() < 0.5,
        "serveur {now} s, joueur {shown} s"
    );
    let world = &mut client.engine.world;
    let start = world.query::<&EffectStart>().single(world).unwrap().start;
    let lit = lit.unwrap();
    assert!(
        (f64::from(start) - lit).abs() < 0.5,
        "allumé à {lit} s, vu commencer à {start} s"
    );
}
