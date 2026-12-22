//! Une partie complète dans le moteur, sans fenêtre : la phrase de la roadmap, l'IA au volant.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use se_core::Engine;
use se_race::brief::Brief;
use se_race::project::{SCENE_FILE, build_project};
use se_race::{Phase, RaceGame, RaceProgress, RaceState, race_report, start_race};
use se_script::ScriptActions;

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
