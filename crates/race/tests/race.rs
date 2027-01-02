//! Une partie complète dans le moteur, sans fenêtre : la phrase de la roadmap, l'IA au volant.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use se_core::Engine;
use se_race::brief::Brief;
use se_race::project::{SCENE_FILE, build_project};
use se_race::{Phase, RaceGame, RaceProgress, RaceState, race_report, start_race};
use se_script::ScriptActions;
use se_vehicle::VehicleState;

fn engine(sentence: &str, edit: impl FnOnce(&mut Brief)) -> Engine {
    let mut brief = Brief::from_text(sentence);
    edit(&mut brief);
    let project = build_project(&brief).unwrap();
    let mut engine = Engine::new(20.0).unwrap();
    se_race::install(&mut engine).unwrap();
    let scene = project.files.iter().find(|(p, _)| p == SCENE_FILE).unwrap();
    let dir = std::env::temp_dir().join(format!(
        "se_race_{}_{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("c.sescene"), &scene.1).unwrap();
    engine.load_scene(dir.join("c.sescene")).unwrap();
    std::fs::remove_dir_all(dir).unwrap();
    engine
}

fn state(engine: &mut Engine) -> RaceState {
    engine
        .world
        .query::<&RaceState>()
        .iter(&engine.world)
        .next()
        .unwrap()
        .clone()
}

fn autopilot(engine: &mut Engine) {
    for mut s in engine
        .world
        .query::<&mut RaceState>()
        .iter_mut(&mut engine.world)
    {
        s.autopilot = true;
    }
}

fn run_to_end(engine: &mut Engine, seconds: u32) -> RaceState {
    for _ in 0..seconds {
        engine.run_ticks(20);
        if state(engine).phase == Phase::Finished {
            break;
        }
    }
    state(engine)
}

#[test]
fn the_ai_finishes_a_race_of_eight_on_an_island() {
    let mut e = engine(
        "fais-moi un jeu de course avec 8 voitures sur une île",
        |_| {},
    );
    // Au menu, rien ne bouge.
    e.run_ticks(40);
    assert_eq!(state(&mut e).phase, Phase::Menu);
    autopilot(&mut e);
    start_race(&mut e.world).unwrap();
    e.run_ticks(20);
    assert_eq!(state(&mut e).phase, Phase::Countdown);
    let end = run_to_end(&mut e, 400);
    let report = race_report(&mut e.world).unwrap();
    assert_eq!(end.phase, Phase::Finished, "{report:#}");
    let progress: Vec<RaceProgress> = e
        .world
        .query::<&RaceProgress>()
        .iter(&e.world)
        .cloned()
        .collect();
    assert_eq!(progress.len(), 8);
    // Personne n'est resté coincé, et le classement est une permutation de 1 à 8.
    let mut ranks: Vec<u32> = progress.iter().map(|p| p.rank).collect();
    ranks.sort_unstable();
    assert_eq!(ranks, (1..=8).collect::<Vec<_>>());
    for p in &progress {
        assert!(
            p.laps >= 2,
            "une voiture n'a fait que {} tours : {report:#}",
            p.laps
        );
        assert!(p.respawns <= 1, "{report:#}");
    }
}

#[test]
fn the_same_race_gives_the_same_result() {
    let run = || {
        let mut e = engine("course de 6 voitures en forêt, 1 tour", |_| {});
        autopilot(&mut e);
        start_race(&mut e.world).unwrap();
        e.run_ticks(900);
        race_report(&mut e.world).unwrap()
    };
    assert_eq!(run(), run());
}

#[test]
fn a_player_drives_with_the_actions() {
    let mut e = engine("contre la montre dans le désert", |_| {});
    let names = se_race::systems::ACTIONS.map(str::to_owned);
    e.world.insert_resource(ScriptActions::new(names));
    start_race(&mut e.world).unwrap();
    e.run_ticks(70);
    e.world
        .resource_mut::<ScriptActions>()
        .record("race_throttle", true, 1.0);
    e.run_ticks(60);
    let p = e
        .world
        .query::<&RaceProgress>()
        .iter(&e.world)
        .next()
        .unwrap()
        .clone();
    assert!(p.travelled > 15.0 && p.human, "{p:?}");
}

/// Pendant la pause rien ne bouge ; à la reprise la voiture repart à la vitesse qu'elle avait.
#[test]
fn a_pause_keeps_the_speed_of_the_cars() {
    let mut e = engine("course de 4 voitures", |_| {});
    autopilot(&mut e);
    start_race(&mut e.world).unwrap();
    e.run_ticks(160);
    let cars = |e: &mut Engine| -> Vec<(f32, f32)> {
        e.world
            .query::<(&RaceProgress, &VehicleState)>()
            .iter(&e.world)
            .map(|(p, s)| (p.travelled, s.speed))
            .collect()
    };
    let pause = |e: &mut Engine, on: bool| {
        for mut s in e.world.query::<&mut RaceState>().iter_mut(&mut e.world) {
            s.paused = on;
        }
    };
    let before = cars(&mut e);
    assert!(before.iter().any(|c| c.1 > 10.0), "{before:?}");
    pause(&mut e, true);
    e.run_ticks(40);
    for (held, was) in cars(&mut e).iter().zip(&before) {
        assert!(
            (held.0 - was.0).abs() < 1.5 && held.1 == 0.0,
            "{held:?} {was:?}"
        );
    }
    pause(&mut e, false);
    e.run_ticks(2);
    for (now, was) in cars(&mut e).iter().zip(&before) {
        assert!((now.1 - was.1).abs() < 2.0, "{now:?} au lieu de {was:?}");
    }
}

#[test]
fn every_mode_starts_and_ends_as_it_should() {
    for (sentence, ends) in [
        ("contre la montre en montagne, 1 tour", true),
        ("jeu de dérapage en ville, 1 tour", true),
        ("échapper à la police dans la forêt", true),
        ("conduite libre sur une île", false),
    ] {
        let mut e = engine(sentence, |b| b.game.duration = 30.0);
        autopilot(&mut e);
        start_race(&mut e.world).unwrap();
        let end = run_to_end(&mut e, 160);
        let report = race_report(&mut e.world).unwrap();
        assert_eq!(
            end.phase == Phase::Finished,
            ends,
            "{sentence} : {report:#}"
        );
        let game = e
            .world
            .query::<&RaceGame>()
            .iter(&e.world)
            .next()
            .unwrap()
            .clone();
        if game.traffic > 0 {
            assert!(report["standings"][0]["travelled_m"].as_f64().unwrap() > 300.0);
        }
    }
}

#[test]
fn the_grid_leaves_without_a_pile_up() {
    let mut e = engine(
        "fais-moi un jeu de course avec 8 voitures sur une île",
        |_| {},
    );
    e.run_ticks(5);
    autopilot(&mut e);
    start_race(&mut e.world).unwrap();
    // Compte à rebours, puis cinq secondes de course : chacun garde sa file.
    e.run_ticks(60);
    let mut hard = Vec::new();
    for _ in 0..100 {
        e.run_ticks(1);
        let hits = &e.world.resource::<se_vehicle::VehicleHits>().0;
        hard.extend(hits.iter().filter(|h| h.speed > 2.5).map(|h| h.speed));
    }
    assert!(hard.is_empty(), "chocs au départ (m/s) : {hard:?}");
    let slowest = e
        .world
        .query::<(&RaceProgress, &se_vehicle::VehicleState)>()
        .iter(&e.world)
        .map(|(_, s)| s.speed * 3.6)
        .fold(f32::INFINITY, f32::min);
    assert!(slowest > 50.0, "voiture coincée à {slowest:.0} km/h");
}

/// Un joueur qui ne démarre pas (parti prendre un café, image lente) ne retient personne.
#[test]
fn a_player_asleep_on_the_grid_blocks_nobody() {
    for count in [4, 6, 8] {
        let mut e = engine(
            &format!("fais-moi un jeu de course avec {count} voitures sur une île"),
            |_| {},
        );
        e.run_ticks(5);
        start_race(&mut e.world).unwrap();
        e.run_ticks(60 + 20 * 20);
        let report = race_report(&mut e.world).unwrap();
        for car in report["standings"].as_array().unwrap() {
            let done = car["travelled_m"].as_f64().unwrap();
            let asleep = car["player"] == true;
            assert!(asleep || done > 60.0, "bloquée sur la grille : {car}");
        }
    }
}

/// Le sol calculé d'avance par un joueur en ligne est repris tel quel, puis oublié si la scène
/// change.
#[test]
fn a_ground_prepared_elsewhere_is_the_one_used() {
    use se_race::systems::{adopt_world, prepared_world, race_world};
    let brief = Brief::from_text("circuit de 900 m en montagne avec 4 voitures");
    let nodes = build_project(&brief).unwrap().nodes;
    let course = se_race::net::Course::new(brief.game, se_race::RaceCamera::default(), &nodes);
    let (entities, _) = course.build().unwrap();
    let ready = std::thread::spawn({
        let entities = entities.clone();
        move || prepared_world(&entities).unwrap()
    });
    let ready = ready.join().unwrap();

    let mut engine = Engine::new(20.0).unwrap();
    se_race::install(&mut engine).unwrap();
    for components in entities {
        let mut entity = engine.world.spawn_empty();
        for (name, value) in components {
            engine.registry.insert(&mut entity, &name, value).unwrap();
        }
    }
    let expected = ready.ground.clone();
    adopt_world(&mut engine.world, ready);
    let used = race_world(&mut engine.world).unwrap();
    assert!(std::sync::Arc::ptr_eq(&used, &expected), "recalculé");

    let mut games = engine.world.query::<&mut RaceGame>();
    games.iter_mut(&mut engine.world).next().unwrap().banking = 2.0;
    let next = race_world(&mut engine.world).unwrap();
    assert!(!std::sync::Arc::ptr_eq(&next, &expected), "sol périmé");
}

#[test]
fn bikes_and_boats_race_to_the_end() {
    for sentence in [
        "une course de 6 motos en montagne",
        "une course de 5 jet-skis à la plage",
        "une course de bateaux autour d'une île",
        "une moto contre 3 voitures",
    ] {
        let mut e = engine(sentence, |b| b.game.laps = 1);
        autopilot(&mut e);
        start_race(&mut e.world).unwrap();
        let end = run_to_end(&mut e, 240);
        let report = race_report(&mut e.world).unwrap();
        assert_eq!(end.phase, Phase::Finished, "{sentence} : {report:#}");
        for p in e.world.query::<&RaceProgress>().iter(&e.world) {
            assert!(p.travelled > 700.0, "{sentence} : {p:?}");
            assert!(p.respawns <= 3, "{sentence} : {p:?}");
        }
    }
}

#[test]
fn a_boat_on_its_back_is_set_upright() {
    use se_vehicle::VehicleState;
    let mut e = engine("une course de 2 bateaux sur un lac", |_| {});
    start_race(&mut e.world).unwrap();
    e.run_ticks(80);
    let roll = |e: &mut Engine, set: Option<f32>| {
        let mut q = e.world.query::<(&se_race::RaceCar, &mut VehicleState)>();
        let (_, mut s) = q.iter_mut(&mut e.world).find(|(c, _)| c.slot == 0).unwrap();
        if let Some(angle) = set {
            s.roll = angle;
        }
        s.roll
    };
    roll(&mut e, Some(3.1));
    e.run_ticks(10);
    let message = |e: &mut Engine| {
        let mut q = e.world.query::<&se_race::RaceHud>();
        q.iter(&e.world).next().unwrap().message.clone()
    };
    assert_eq!(message(&mut e), "Retourné : remise à flot…");
    e.run_ticks(50);
    assert!(roll(&mut e, None).abs() < 0.3);
    assert_eq!(message(&mut e), "");
}

/// Phase 113 : la même course à 100 km du centre du monde. Les huit voitures suivent la même
/// route, au centimètre près, et l'IA de chacune la finit.
#[test]
fn the_race_is_the_same_a_hundred_kilometres_away() {
    let far = glam::DVec3::new(98_304.0, 0.0, -98_304.0);
    let run = |shift: glam::DVec3| {
        let mut e = engine(
            "fais-moi un jeu de course avec 8 voitures sur une île",
            |b| b.game.laps = 1,
        );
        let mut places = e.world.query::<&mut se_ecs::Transform3d>();
        for mut t in places.iter_mut(&mut e.world) {
            let moved = t.position() + shift;
            t.set_position(moved);
        }
        start_race(&mut e.world).unwrap();
        autopilot(&mut e);
        let mut track = Vec::new();
        for _ in 0..30 {
            e.run_ticks(20);
            let mut cars: Vec<_> = e
                .world
                .query::<(&se_race::RaceCar, &se_vehicle::VehicleState, &RaceProgress)>()
                .iter(&e.world)
                .map(|(c, s, p)| (c.slot, s.exact() - shift, p.travelled))
                .collect();
            cars.sort_by_key(|c| c.0);
            track.push(cars);
        }
        assert_eq!(run_to_end(&mut e, 400).phase, Phase::Finished);
        let mut finish: Vec<(u32, f32)> = e
            .world
            .query::<(&se_race::RaceCar, &RaceProgress)>()
            .iter(&e.world)
            .map(|(c, p)| (c.slot, p.finish))
            .collect();
        finish.sort_by_key(|c| c.0);
        (track, finish)
    };
    let ((near, end), (away, far_end)) = (run(glam::DVec3::ZERO), run(far));
    type Track = Vec<Vec<(u32, glam::DVec3, f32)>>;
    let between = |a: &Track, b: &Track| -> Vec<f64> {
        let gap = |(a, b): (&(u32, glam::DVec3, f32), &(u32, glam::DVec3, f32))| a.1.distance(b.1);
        (a.iter().zip(b))
            .map(|(a, b)| a.iter().zip(b).map(gap).fold(0.0, f64::max))
            .collect()
    };
    let gaps = between(&near, &away);
    println!("écart par seconde (m) : {gaps:.4?}");
    println!("arrivées (s) : {end:?} / {far_end:?}");
    assert!(near[29].iter().all(|c| c.2 > 200.0), "{:?}", near[29]);
    // L'IA tourne à la touche, tout ou rien : passé dix secondes, un arrondi de 0,1 mm décale
    // une touche d'un tick, au centre du monde comme ailleurs.
    assert!(gaps[..10].iter().all(|g| *g < 0.001), "{gaps:.4?}");
    // Deux voitures qui se touchent amplifient cet écart. Mesure de cette sensibilité : la même
    // course au centre, décalée d'un centième de millimètre.
    let (nudged, _) = run(glam::DVec3::new(1e-5, 0.0, 0.0));
    let own = between(&near, &nudged).into_iter().fold(2.0, f64::max);
    assert!(gaps.iter().all(|g| *g < own), "{own} m : {gaps:.4?}");
    for (a, b) in end.iter().zip(&far_end) {
        assert!((a.1 - b.1).abs() < 1.0, "{end:?} / {far_end:?}");
    }
}

#[test]
fn an_emptied_scene_does_not_keep_the_ground_of_the_race() {
    use se_race::systems::race_world;
    use se_vehicle::{Ground, WorldGround};
    let mut engine = engine("course de 4 voitures en montagne", |_| {});
    let ground = race_world(&mut engine.world).unwrap();
    let at = (-40..40)
        .map(|i| i as f32 * 25.0)
        .find(|x| ground.height(*x, 60.0).abs() > 1.0)
        .unwrap();
    let height = |engine: &Engine| WorldGround::new(&engine.world, None).height(at, 60.0);
    assert!(height(&engine).abs() > 1.0);
    let all: Vec<_> = engine
        .world
        .query_filtered::<se_ecs::entity::Entity, se_ecs::query::With<se_command::EntityId>>()
        .iter(&engine.world)
        .collect();
    for entity in all {
        engine.world.despawn(entity);
    }
    assert_eq!(height(&engine), 0.0);
}

/// Chaque voiture a son moteur : au ralenti dans le menu, coups d'accélérateur sur la grille,
/// rapports qui montent en course, silence pendant la pause.
#[test]
fn every_car_has_its_own_engine() {
    use se_audio::EngineDrive;
    use se_vehicle::update_vehicle_sounds;

    let mut e = engine("course de 6 voitures", |_| {});
    let drives = |e: &mut Engine| -> Vec<EngineDrive> {
        update_vehicle_sounds(&mut e.world, 0.05, None);
        e.world
            .query::<(&se_race::RaceCar, &EngineDrive)>()
            .iter(&e.world)
            .filter(|(c, _)| !c.traffic)
            .map(|(_, d)| d.clone())
            .collect()
    };
    e.run_ticks(5);
    let menu = drives(&mut e);
    assert_eq!(menu.len(), 6);
    assert!(menu.iter().all(|d| d.running && d.load < 0.01), "{menu:?}");
    assert!(
        menu.iter().any(|d| d.design != menu[0].design),
        "toutes les voitures ont le même moteur"
    );

    autopilot(&mut e);
    start_race(&mut e.world).unwrap();
    let mut revved = [false; 6];
    while state(&mut e).phase != Phase::Racing {
        e.run_ticks(1);
        for (r, d) in revved.iter_mut().zip(drives(&mut e)) {
            *r |= d.rpm > 1.6 * d.design.idle_rpm;
        }
    }
    assert_eq!(revved, [true; 6], "coups d'accélérateur sur la grille");

    let mut gears = [0; 6];
    for _ in 0..160 {
        e.run_ticks(1);
        for (g, d) in gears.iter_mut().zip(drives(&mut e)) {
            *g = d.gear.max(*g);
            assert!(d.rpm <= d.design.redline_rpm * 1.02, "{d:?}");
        }
    }
    assert!(gears.iter().all(|g| *g >= 3), "{gears:?}");
    for mut s in e.world.query::<&mut RaceState>().iter_mut(&mut e.world) {
        s.paused = true;
    }
    e.run_ticks(1);
    assert!(
        drives(&mut e).is_empty(),
        "moteurs en marche pendant la pause"
    );
}

/// Motos et bateaux de course ont aussi leur moteur, qui monte quand ils avancent.
#[test]
fn bikes_and_boats_are_heard_too() {
    use se_audio::EngineDrive;
    use se_vehicle::update_vehicle_sounds;

    for sentence in ["course de 4 motos", "course de 4 bateaux"] {
        let mut e = engine(sentence, |_| {});
        autopilot(&mut e);
        start_race(&mut e.world).unwrap();
        let mut highest = [0.0_f32; 4];
        for _ in 0..240 {
            e.run_ticks(1);
            update_vehicle_sounds(&mut e.world, 0.05, None);
            let drives: Vec<EngineDrive> = e
                .world
                .query::<&EngineDrive>()
                .iter(&e.world)
                .cloned()
                .collect();
            assert_eq!(drives.len(), 4, "{sentence}");
            for (h, d) in highest.iter_mut().zip(&drives) {
                *h = h.max(d.rpm / d.design.redline_rpm);
            }
        }
        assert!(highest.iter().all(|h| *h > 0.6), "{sentence} : {highest:?}");
    }
}

/// Refaire la route avant d'enregistrer la scène ne lui retire pas celle qu'elle demande encore.
#[test]
fn a_rebuilt_road_keeps_the_one_of_the_saved_scene() {
    use se_race::scene::{MODEL_DIR, Rebuild, read_track, rebuild_commands};
    let root = std::env::temp_dir().join(format!("se_race_saved_{}", std::process::id()));
    let project = build_project(&Brief::from_text("une course de 1 km")).unwrap();
    for (path, bytes) in project.files.iter().chain(&project.scene.files) {
        let full = root.join(path);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, bytes).unwrap();
    }
    let kept_by_hand = root.join(MODEL_DIR).join("circuit_maison.glb");
    std::fs::write(&kept_by_hand, b"glTF").unwrap();
    let mut engine = Engine::new(20.0).unwrap();
    se_race::install(&mut engine).unwrap();
    engine.load_scene(root.join(SCENE_FILE)).unwrap();
    let track = read_track(&mut engine.world).unwrap();
    let mut game = track.game.clone();
    game.seed += 1;
    let mut rebuild = || {
        let (mut erased, mut made) = (Vec::new(), 0);
        for command in rebuild_commands(
            &mut engine.world,
            &game,
            &track.nodes,
            Rebuild::All,
            &|rel| root.join(rel),
        )
        .unwrap()
        {
            if let se_command::Command::WriteFile { path, contents } = command {
                if contents.is_some() {
                    made += 1;
                } else {
                    erased.push(std::path::PathBuf::from(path));
                }
            }
        }
        (erased, made)
    };
    let (erased, made) = rebuild();
    assert_eq!(erased, Vec::<std::path::PathBuf>::new());
    assert!(made >= 2, "{made}");
    // Une fois la scène enregistrée avec la nouvelle route, l'ancienne s'en va.
    std::fs::write(root.join(SCENE_FILE), "{}").unwrap();
    let (erased, _) = rebuild();
    assert_eq!(erased.len(), 2, "{erased:?}");
    assert!(!erased.contains(&kept_by_hand));
    std::fs::remove_dir_all(root).unwrap();
}
