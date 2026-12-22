//! Phase 163, critère de validation : dans une ville de 1000 PNJ, un vol vu par un témoin est
//! connu du voisinage le lendemain et le marchand volé en parle au joueur avec les bons
//! faits ; un incendie fait fuir les habitants, qui se relogent ; les souvenirs survivent à un
//! redémarrage ; moins de 5 ms par tick.

#![allow(clippy::unwrap_used)]

use std::time::Instant;

use bevy_ecs::world::World;
use glam::Vec3;
use se_brain::talk::ecs::{install_talk_engine, talk_ask};
use se_command::{EntityId, assign_ids};
use se_core::Engine;
use se_ecs::{Name, Transform3d};
use se_gameplay::{
    DayCycle, Doing, GameplayConfig, LifeMemory, LifePlace, PlaceKind, PlaceState, Resident,
    call_direct, find_entity, install,
};
use se_nav::{CrowdSettings, NavConfig, build_nav_world, install_nav};
use se_physics::{Physics3dConfig, install_physics3d};
use se_script::Player;
use serde_json::{Value, json};

fn engine() -> Engine {
    let mut engine = Engine::new(20.0).unwrap();
    se_script::register_script_component(&mut engine.registry).unwrap();
    install_physics3d(&mut engine, Physics3dConfig::default()).unwrap();
    install_nav(&mut engine).unwrap();
    let root = std::env::temp_dir().join("se_lives_none");
    let errors = install(&mut engine, GameplayConfig::new(root)).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    se_senses::install(&mut engine).unwrap();
    let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    install_talk_engine(&mut engine, &assets).unwrap();
    engine
}

fn call(engine: &mut Engine, name: &str, args: Value) -> Value {
    call_direct(&mut engine.world, &engine.registry, name, &args)
        .unwrap_or_else(|e| panic!("{name} : {e}"))
}

fn id(v: &Value) -> EntityId {
    EntityId(v.as_u64().unwrap())
}

fn navmesh(engine: &mut Engine, side: f32) {
    let h = side / 2.0 + 6.0;
    let config = NavConfig {
        min: [-h, -h],
        max: [h, h],
        cell_size: 0.25,
        agent_radius: 0.3,
        ..NavConfig::default()
    };
    build_nav_world(&mut engine.world, config, CrowdSettings::default()).unwrap();
}

fn set_hour(engine: &mut Engine, hour: f32) {
    let mut q = engine.world.query::<&mut DayCycle>();
    let mut c = q.single_mut(&mut engine.world).unwrap();
    c.time = hour / 24.0 * c.day_length;
}

fn clock(engine: &mut Engine) -> (u32, f32) {
    let mut q = engine.world.query::<&DayCycle>();
    let c = q.single(&engine.world).unwrap();
    (c.day, c.hour())
}

fn at(world: &mut World, id: EntityId) -> Vec3 {
    let e = find_entity(world, id).unwrap();
    world.get::<Transform3d>(e).unwrap().translation
}

fn life(world: &mut World, id: EntityId) -> Resident {
    let e = find_entity(world, id).unwrap();
    world.get::<Resident>(e).unwrap().clone()
}

fn player(engine: &mut Engine, at: Vec3, name: &str) -> EntityId {
    let e = engine
        .world
        .spawn((
            Transform3d {
                translation: at,
                ..Transform3d::default()
            },
            Name(name.into()),
            Player { name: name.into() },
        ))
        .id();
    assign_ids(&mut engine.world, &engine.registry);
    *engine.world.get::<EntityId>(e).unwrap()
}

fn before_name(engine: &mut Engine, id: EntityId) -> String {
    let e = find_entity(&mut engine.world, id).unwrap();
    engine.world.get::<Name>(e).unwrap().0.clone()
}

fn tempfile_dir() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("se_lives_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Distance moyenne et maximale à l'endroit où l'on devrait travailler.
fn at_work(engine: &mut Engine) -> String {
    let world = &mut engine.world;
    let mut q = world.query::<(&EntityId, &Resident)>();
    let jobs: Vec<(EntityId, EntityId)> = q
        .iter(world)
        .filter_map(|(id, r)| Some((*id, r.work?)))
        .collect();
    let far = jobs
        .iter()
        .filter(|(me, w)| at(world, *me).distance(at(world, *w)) > 4.0)
        .count();
    format!("{far} loin de leur poste sur {}", jobs.len())
}

/// Avance jusqu'au jour et à l'heure voulus ; rend la durée moyenne d'un tick (ms).
fn until(engine: &mut Engine, day: u32, hour: f32) -> f64 {
    let mut times = Vec::new();
    while {
        let (d, h) = clock(engine);
        d < day || (d == day && h < hour)
    } {
        let start = Instant::now();
        engine.run_ticks(1);
        times.push(start.elapsed().as_secs_f64() * 1000.0);
        assert!(times.len() < 200_000, "l'horloge n'avance pas");
    }
    let mean = times.iter().sum::<f64>() / times.len().max(1) as f64;
    // Les deux premiers ticks chargent la carte (murs relus, régions du navmesh).
    let mut times = times.split_off(times.len().min(2));
    times.sort_by(f64::total_cmp);
    let over = times.iter().filter(|t| **t > 5.0).count();
    if let (Some(slow), Some(max)) = (times.get(times.len() * 99 / 100), times.last()) {
        println!(
            "{} ticks : 99 sur 100 sous {slow:.2} ms, le pire {max:.2} ms, {over} au-dessus de 5 ms",
            times.len()
        );
    }
    mean
}

fn activity(engine: &mut Engine) -> String {
    let o = call(engine, "lives.overview", json!({}));
    format!("{} {}", o["hour"], o["doing"])
}

/// Une seule grande ville à la fois : l'une d'elles mesure la durée d'un tick.
static ONE_TOWN: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Une ville au matin, un vol à la bijouterie vu par un collègue : `(moteur, marchand, voleur,
/// fait, côté de la ville)`.
fn town_with_a_theft(seed: u64) -> (Engine, EntityId, EntityId, Value, f32) {
    // Critère complet (1000 habitants) en optimisé ; 150 en debug, où il durerait 6 minutes.
    // `SE_LIVES=1000` force la version complète.
    let people: u64 = std::env::var("SE_LIVES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(if cfg!(debug_assertions) { 150 } else { 1000 });
    let mut engine = engine();
    let town = call(
        &mut engine,
        "lives.town",
        json!({ "residents": people, "seed": seed }),
    );
    assert_eq!(town["residents"], people);
    navmesh(&mut engine, town["side"].as_f64().unwrap() as f32);
    set_hour(&mut engine, 7.5);
    let ms = until(&mut engine, 0, 10.5);
    println!("matin : {ms:.2} ms par tick ; {}", activity(&mut engine));

    println!("{}", at_work(&mut engine));

    // Le bijoutier est à son poste ; un voleur entre pendant qu'un collègue regarde.
    let world = &mut engine.world;
    let mut q = world.query::<(&EntityId, &LifePlace)>();
    let shop = q
        .iter(world)
        .find(|(_, p)| p.name == "la bijouterie")
        .map(|(id, _)| *id)
        .unwrap();
    let mut q = world.query::<(&EntityId, &Resident)>();
    let staff: Vec<EntityId> = q
        .iter(world)
        .filter(|(_, r)| r.work == Some(shop) && r.doing == Doing::Work)
        .map(|(id, _)| *id)
        .collect();
    let shop_at = at(world, shop);
    let mut staff: Vec<EntityId> = staff
        .into_iter()
        .filter(|s| at(world, *s).distance(shop_at) < 4.0)
        .collect();
    staff.sort_unstable();
    assert!(staff.len() >= 2, "{staff:?}");
    let merchant = staff[0];
    let seen_from = at(world, staff[1]);
    // Dans la boutique, sous les yeux du collègue, dans le dos du marchand.
    let thief = player(&mut engine, shop_at + Vec3::new(0.0, 0.0, 1.0), "Vargas");
    for (who, look) in [(staff[1], 1.0), (merchant, -1.0)] {
        let p = at(&mut engine.world, who);
        let d = (shop_at + Vec3::new(0.0, 0.0, 1.0) - p) * look;
        let e = find_entity(&mut engine.world, who).unwrap();
        engine.world.get_mut::<Transform3d>(e).unwrap().rotation.y =
            (-d.x).atan2(-d.z).to_degrees();
    }
    let theft = call(
        &mut engine,
        "lives.report",
        json!({ "kind": "theft", "who": thief, "victim": merchant, "what": "un collier" }),
    );
    let witnesses: Vec<EntityId> = theft["witnesses"]
        .as_array()
        .unwrap()
        .iter()
        .map(id)
        .collect();
    println!("témoins : {witnesses:?}, collègue en {seen_from}");
    assert!(witnesses.contains(&staff[1]), "{theft}");
    let fact = theft["fact"].clone();
    // Le voleur s'en va loin ; il n'est plus là pour être montré du doigt.
    let e = find_entity(&mut engine.world, thief).unwrap();
    engine.world.get_mut::<Transform3d>(e).unwrap().translation = Vec3::new(900.0, 0.0, 900.0);
    let side = town["side"].as_f64().unwrap() as f32;
    (engine, merchant, thief, fact, side)
}

/// Part des voisins de la bijouterie au courant.
fn neighbours_aware(engine: &mut Engine, fact: &Value) -> f64 {
    let w = call(
        engine,
        "lives.who_knows",
        json!({ "fact": fact, "radius": 40, "limit": 3 }),
    );
    println!("{w}");
    w["neighbours_aware"].as_f64().unwrap() / w["neighbours"].as_f64().unwrap()
}

#[test]
fn news_reaches_the_neighbours_in_other_towns_too() {
    let _alone = ONE_TOWN.lock().unwrap_or_else(|e| e.into_inner());
    for seed in [8, 10] {
        let (mut engine, _, _, fact, _) = town_with_a_theft(seed);
        until(&mut engine, 1, 11.0);
        let share = neighbours_aware(&mut engine, &fact);
        assert!(share >= 0.6, "ville {seed} : {:.0} %", share * 100.0);
    }
}

#[test]
fn a_town_of_a_thousand_lives_one_story() {
    let _alone = ONE_TOWN.lock().unwrap_or_else(|e| e.into_inner());
    let (mut engine, merchant, thief, fact, side) = town_with_a_theft(7);
    let ms = until(&mut engine, 0, 21.0);
    if !cfg!(debug_assertions) {
        assert!(ms < 5.0, "{ms:.2} ms par tick");
    }
    println!("journée : {ms:.2} ms par tick ; {}", activity(&mut engine));
    let ms = until(&mut engine, 1, 11.0);
    println!(
        "nuit et matin : {ms:.2} ms par tick ; {}",
        activity(&mut engine)
    );
    let share = neighbours_aware(&mut engine, &fact);
    assert!(
        share >= 0.6,
        "voisinage au courant à {:.0} %",
        share * 100.0
    );
    let rep = call(&mut engine, "lives.reputation", json!({ "entity": thief }));
    println!("{rep}");
    assert!(rep["average"].as_f64().unwrap() < -10.0);

    // Le marchand en parle à un autre joueur, avec les bons faits.
    let here = at(&mut engine.world, merchant);
    let hero = player(&mut engine, here + Vec3::new(1.0, 0.0, 0.0), "Lou");
    let said = talk_ask(
        &mut engine.world,
        merchant,
        hero,
        "Que s'est-il passé hier ?",
    )
    .unwrap();
    println!("marchand : {}", said.text);
    for word in ["collier", "vargas", "hier"] {
        assert!(
            said.text.to_lowercase().contains(word),
            "« {} » : {word} ?",
            said.text
        );
    }

    // Redémarrage : tout l'état est dans l'ECS, donc dans la scène.
    let dir = tempfile_dir();
    let path = dir.join("ville.sescene");
    engine.save_scene(&path).unwrap();
    let mut again = self::engine();
    again.load_scene(&path).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    navmesh(&mut again, side);
    let same = |e: &mut Engine| {
        // Les numéros changent, l'ordre et les noms restent.
        let name = |w: &mut World, id: Option<EntityId>| {
            id.and_then(|i| find_entity(w, i))
                .and_then(|e| w.get::<Name>(e))
                .map(|n| n.0.clone())
                .unwrap_or_default()
        };
        let mut all = Vec::new();
        for entity in se_core::scene_entities(&mut e.world, &e.registry) {
            let (Some(r), Some(m)) = (
                e.world.get::<Resident>(entity).cloned(),
                e.world.get::<LifeMemory>(entity).cloned(),
            ) else {
                continue;
            };
            let mut who = vec![e.world.get::<Name>(entity).unwrap().0.clone()];
            who.push(name(&mut e.world, r.home));
            who.push(name(&mut e.world, r.work));
            who.extend(r.family.iter().map(|k| name(&mut e.world, Some(k.who))));
            who.extend(r.friends.iter().map(|k| name(&mut e.world, Some(*k))));
            all.push((who, m));
        }
        all
    };
    let (before, after) = (same(&mut engine), same(&mut again));
    assert_eq!(before.len(), after.len());
    for ((a, x), (b, y)) in before.iter().zip(&after) {
        assert_eq!(
            (a, x.known.len(), &x.sightings.len()),
            (b, y.known.len(), &y.sightings.len())
        );
        for (k, l) in x.known.iter().zip(&y.known) {
            assert_eq!((k.fact, &k.via, k.knows_who), (l.fact, &l.via, l.knows_who));
            assert!((k.certainty - l.certainty).abs() < 1e-4 && (k.at - l.at).abs() < 1e-3);
        }
    }
    let merchant_name = before_name(&mut engine, merchant);
    let mut engine = again;
    let world = &mut engine.world;
    let mut q = world.query::<(&EntityId, &Name, &Resident)>();
    let merchant = q
        .iter(world)
        .find(|(_, n, r)| n.0 == merchant_name && r.job == "bijoutier")
        .map(|(id, ..)| *id)
        .unwrap();
    let hero = player(&mut engine, here + Vec3::new(1.0, 0.0, 0.0), "Lou");
    let said = talk_ask(
        &mut engine.world,
        merchant,
        hero,
        "Qui t'a volé le collier ?",
    )
    .unwrap();
    println!("après redémarrage : {}", said.text);
    assert!(said.text.contains("Vargas"), "{}", said.text);

    // Incendie dans un quartier habité, déclenché par le jeu.
    let world = &mut engine.world;
    let mut q = world.query::<(&EntityId, &Resident)>();
    let home = q
        .iter(world)
        .find_map(|(id, r)| (*id == merchant).then_some(r.home).flatten());
    let home = home.unwrap();
    set_hour(&mut engine, 20.0);
    until(&mut engine, 1, 21.5);
    let center = at(&mut engine.world, home);
    let alert = call(
        &mut engine,
        "lives.alert",
        json!({ "kind": "fire", "place": home, "radius": 16 }),
    );
    let world = &mut engine.world;
    let mut q = world.query::<(&EntityId, &Resident, &Transform3d)>();
    let inside: Vec<EntityId> = q
        .iter(world)
        .filter(|(_, r, t)| !r.dead && t.translation.distance(center) <= 16.0)
        .map(|(id, ..)| *id)
        .collect();
    let mut q = world.query::<(&EntityId, &LifePlace)>();
    let burning: Vec<EntityId> = q
        .iter(world)
        .filter(|(_, p)| p.state == PlaceState::Burning && p.kind == PlaceKind::Home)
        .map(|(id, _)| *id)
        .collect();
    let mut q = world.query::<(&EntityId, &Resident)>();
    let victims: Vec<EntityId> = q
        .iter(world)
        .filter(|(_, r)| r.home.is_some_and(|h| burning.contains(&h)))
        .map(|(id, _)| *id)
        .collect();
    assert!(
        inside.len() >= 3 && !victims.is_empty(),
        "{} {}",
        inside.len(),
        victims.len()
    );
    let start = Instant::now();
    engine.run_ticks(20 * 25);
    println!(
        "incendie : {} fuient, {:.2} ms par tick",
        inside.len(),
        start.elapsed().as_secs_f64() * 2.0
    );
    for i in &inside {
        let d = at(&mut engine.world, *i).distance(center);
        let l = life(&mut engine.world, *i);
        assert!(
            d > 16.0,
            "{i:?} est encore à {d:.1} m du feu ({:?})",
            l.doing
        );
    }
    call(
        &mut engine,
        "lives.end_alert",
        json!({ "alert": alert["alert"] }),
    );
    engine.run_ticks(60);
    let mut beds = std::collections::BTreeMap::<EntityId, u32>::new();
    for v in &victims {
        let l = life(&mut engine.world, *v);
        let h = l.home.expect("relogé");
        assert!(!burning.contains(&h));
        assert!(l.lost_home.is_some_and(|h| burning.contains(&h)));
        *beds.entry(h).or_default() += 1;
    }
    println!("{} relogés dans {} maisons", victims.len(), beds.len());

    // Le feu, lui non plus, ne s'oublie pas.
    let told = call(&mut engine, "lives.recall", json!({ "entity": victims[0] }));
    println!("{told}");
    assert!(
        told["memories"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["kind"] == "fire"),
        "{told}"
    );
    let e = find_entity(&mut engine.world, merchant).unwrap();
    assert!(engine.world.get::<LifeMemory>(e).unwrap().known.len() >= 2);
}

/// Phase 154 : un vrai feu près d'une maison fait fuir ses habitants ; une seule chaise brûlée
/// laisse la maison debout, trois objets la détruisent.
#[test]
fn a_simulated_fire_raises_the_alert_and_ends_it() {
    use se_command::{Signal, Signals};
    for (objects, expected) in [(1, PlaceState::Open), (3, PlaceState::Burnt)] {
        let mut h = hamlet();
        let home = h.house;
        let center = at(&mut h.engine.world, home);
        for i in 0..objects {
            h.engine.world.spawn(EntityId(9_000 + i));
        }
        let fire = |h: &mut Hamlet, burning: bool| {
            let mut signals = h.engine.world.get_resource_or_insert_with(Signals::default);
            for i in 0..objects {
                signals.push(Signal::Fire {
                    entity: EntityId(9_000 + i),
                    burning,
                    position: (center + Vec3::X * i as f32).to_array(),
                    power: 1e5,
                });
            }
            h.engine.run_ticks(5);
        };
        let state = |h: &mut Hamlet| {
            let e = find_entity(&mut h.engine.world, home).unwrap();
            h.engine.world.get::<LifePlace>(e).unwrap().state
        };
        h.engine.run_ticks(5);
        fire(&mut h, true);
        assert_eq!(state(&mut h), PlaceState::Burning);
        fire(&mut h, false);
        assert_eq!(state(&mut h), expected);
    }
}

/// Deux maisons, une forge, un refuge et une place : de quoi tout vérifier à la main.
struct Hamlet {
    engine: Engine,
    alma: EntityId,
    bruno: EntityId,
    carl: EntityId,
    house: EntityId,
}

fn hamlet() -> Hamlet {
    let mut engine = engine();
    let mut place = |kind: &str, name: &str, x: f32| {
        id(&call(
            &mut engine,
            "lives.place",
            json!({ "kind": kind, "name": name, "x": x, "z": 0, "job": "forgeron", "covered": kind != "leisure" }),
        )["place"])
    };
    let house = place("home", "chez Alma", 0.0);
    let other = place("home", "chez Carl", 60.0);
    let forge = place("work", "la forge", 20.0);
    place("shelter", "la mairie", 90.0);
    place("leisure", "la place", 40.0);
    let mut person = |name: &str, x: f32, home: EntityId| {
        let e = engine
            .world
            .spawn((Name(name.into()), Transform3d::from_xyz(x, 0.0, 0.0)))
            .id();
        assign_ids(&mut engine.world, &engine.registry);
        let who = *engine.world.get::<EntityId>(e).unwrap();
        call(
            &mut engine,
            "lives.settle",
            json!({ "entity": who, "home": home, "work": forge }),
        );
        who
    };
    let alma = person("Alma", 0.0, house);
    let bruno = person("Bruno", 1.5, house);
    let carl = person("Carl", 60.0, other);
    call(
        &mut engine,
        "lives.tie",
        json!({ "a": alma, "b": bruno, "tie": "conjoint" }),
    );
    set_hour(&mut engine, 12.0);
    Hamlet {
        engine,
        alma,
        bruno,
        carl,
        house,
    }
}

#[test]
fn rain_and_power_cuts_change_the_day() {
    let mut h = hamlet();
    h.engine.run_ticks(200);
    assert_eq!(life(&mut h.engine.world, h.alma).doing, Doing::Work);
    // Panne : la forge ferme, on sort ou on rentre ; le courant revient, on retourne au travail.
    let cut = call(
        &mut h.engine,
        "lives.alert",
        json!({ "kind": "outage", "x": 20, "z": 0, "radius": 5 }),
    );
    h.engine.run_ticks(200);
    assert_ne!(life(&mut h.engine.world, h.alma).doing, Doing::Work);
    // Il pleut : personne ne reste sur la place, qui n'est pas couverte.
    let rain = h
        .engine
        .world
        .spawn(se_ecs::Environment {
            weather: serde_json::from_value(json!("rain")).unwrap(),
            ..se_ecs::Environment::default()
        })
        .id();
    h.engine.run_ticks(800);
    for who in [h.alma, h.carl] {
        assert_eq!(life(&mut h.engine.world, who).doing, Doing::Home);
    }
    h.engine.world.despawn(rain);
    call(
        &mut h.engine,
        "lives.end_alert",
        json!({ "alert": cut["alert"] }),
    );
    h.engine.run_ticks(200);
    assert_eq!(life(&mut h.engine.world, h.alma).doing, Doing::Work);
}

#[test]
fn a_death_is_mourned_by_the_family_only() {
    let mut h = hamlet();
    h.engine.run_ticks(40);
    call(
        &mut h.engine,
        "lives.report",
        json!({ "kind": "death", "victim": h.bruno, "secret": true }),
    );
    let before = at(&mut h.engine.world, h.bruno);
    until(&mut h.engine, 0, 19.0);
    assert!(life(&mut h.engine.world, h.bruno).dead);
    assert_eq!(
        at(&mut h.engine.world, h.bruno),
        before,
        "un mort ne marche pas"
    );
    let s = call(&mut h.engine, "lives.status", json!({ "entity": h.alma }));
    assert_eq!(s["grieving"], true, "{s}");
    assert_eq!(s["doing"], "home", "{s}");
    let s = call(&mut h.engine, "lives.status", json!({ "entity": h.carl }));
    assert_eq!(s["grieving"], false, "{s}");
}

/// Santé, telle que `se_combat` l'enregistre.
#[derive(bevy_ecs::component::Component, Clone, serde::Serialize, serde::Deserialize)]
struct Health {
    current: f32,
    max: f32,
}

#[test]
fn a_death_without_culprit_is_mourned_too() {
    let mut h = hamlet();
    h.engine.registry.register::<Health>("Health").unwrap();
    let bruno = find_entity(&mut h.engine.world, h.bruno).unwrap();
    let healthy = Health {
        current: 100.0,
        max: 100.0,
    };
    h.engine.world.entity_mut(bruno).insert(healthy);
    h.engine.run_ticks(80);
    assert!(!life(&mut h.engine.world, h.bruno).dead);
    // Une chute, un loup, un incendie : personne à accuser.
    let mut health = h.engine.world.get_mut::<Health>(bruno).unwrap();
    health.current = 0.0;
    h.engine.run_ticks(80);
    assert!(life(&mut h.engine.world, h.bruno).dead);
    let f = call(&mut h.engine, "lives.facts", json!({ "kind": "death" }));
    assert_eq!(f["facts"].as_array().unwrap().len(), 1, "{f}");
    until(&mut h.engine, 0, 19.0);
    let s = call(&mut h.engine, "lives.status", json!({ "entity": h.alma }));
    assert_eq!(s["grieving"], true, "{s}");
}

#[test]
fn a_secret_theft_stays_secret_and_kindness_is_known() {
    let mut h = hamlet();
    let hero = player(&mut h.engine, Vec3::new(2.5, 0.0, 0.0), "Lou");
    let theft = call(
        &mut h.engine,
        "lives.report",
        json!({ "kind": "theft", "who": hero, "victim": h.alma, "what": "un marteau", "secret": true }),
    );
    let said = talk_ask(&mut h.engine.world, h.alma, hero, "Quoi de neuf ?").unwrap();
    assert!(
        !said.text.contains("Lou") && !said.text.contains("tu "),
        "{}",
        said.text
    );
    let k = call(
        &mut h.engine,
        "lives.who_knows",
        json!({ "fact": theft["fact"] }),
    );
    assert_eq!(k["known_by"], 1);
    assert_eq!(k["who"][0]["knows_who"], false);
    call(
        &mut h.engine,
        "lives.report",
        json!({ "kind": "help", "who": hero, "victim": h.carl }),
    );
    let r = call(&mut h.engine, "lives.reputation", json!({ "entity": hero }));
    assert!(r["liked_by"].as_u64().unwrap() >= 1, "{r}");
}

#[test]
fn a_blow_becomes_a_memory() {
    let mut h = hamlet();
    let hero = player(&mut h.engine, Vec3::new(1.0, 0.0, 1.0), "Lou");
    for _ in 0..3 {
        h.engine
            .world
            .get_resource_or_insert_with(se_command::Signals::default)
            .push(se_command::Signal::Hurt {
                target: h.alma,
                by: Some(hero),
                damage: 5.0,
            });
        h.engine.run_ticks(5);
    }
    let f = call(&mut h.engine, "lives.facts", json!({ "kind": "assault" }));
    assert_eq!(
        f["facts"].as_array().unwrap().len(),
        1,
        "une seule bagarre : {f}"
    );
    let r = call(&mut h.engine, "lives.reputation", json!({ "entity": hero }));
    assert!(r["distrusted_by"].as_u64().unwrap() >= 1, "{r}");
}

#[test]
fn errors_say_what_to_do() {
    let mut h = hamlet();
    for (tool, args, word) in [
        ("lives.report", json!({ "kind": "vol" }), "theft"),
        (
            "lives.settle",
            json!({ "entity": h.alma, "work": h.house }),
            "home",
        ),
        (
            "lives.tie",
            json!({ "a": h.alma, "b": h.carl, "tie": "voisin" }),
            "conjoint",
        ),
        ("lives.town", json!({ "residents": 9000 }), "5000"),
        ("lives.end_alert", json!({ "alert": 77 }), "alerte"),
    ] {
        let e = call_direct(&mut h.engine.world, &h.engine.registry, tool, &args)
            .unwrap_err()
            .to_string();
        assert!(e.contains(word), "{tool} : {e}");
    }
}

/// Personne à moins de deux kilomètres : la navigation est gelée, la vie continue.
#[test]
fn a_town_far_from_every_player_still_lives() {
    let mut engine = engine();
    let town = call(
        &mut engine,
        "lives.town",
        json!({ "residents": 60, "seed": 2 }),
    );
    navmesh(&mut engine, town["side"].as_f64().unwrap() as f32);
    engine.world.spawn((
        se_core::SimViewer::default(),
        Transform3d::from_xyz(2000.0, 0.0, 0.0),
    ));
    set_hour(&mut engine, 7.0);
    until(&mut engine, 0, 10.5);
    let world = &mut engine.world;
    let mut q = world.query::<(&EntityId, &Resident)>();
    let jobs: Vec<(EntityId, EntityId)> = q
        .iter(world)
        .filter_map(|(id, r)| Some((*id, r.work?)))
        .collect();
    let there = jobs
        .iter()
        .filter(|(me, w)| at(world, *me).distance(at(world, *w)) < 4.0)
        .count();
    assert!(there * 10 >= jobs.len() * 9, "{there} sur {}", jobs.len());
}

/// Un objet en feu qui disparaît (consumé, cassé, retiré par le jeu) ne laisse pas l'alerte en
/// cours pour toujours, y compris après un rechargement qui change les identifiants.
#[test]
fn a_burning_object_that_vanishes_ends_the_alert() {
    use se_command::{Signal, Signals};
    let mut h = hamlet();
    let center = at(&mut h.engine.world, h.house);
    let crate_ = h
        .engine
        .world
        .spawn((Name("caisse".into()), Transform3d::from_xyz(1.0, 0.0, 0.0)))
        .id();
    assign_ids(&mut h.engine.world, &h.engine.registry);
    let burning = *h.engine.world.get::<EntityId>(crate_).unwrap();
    h.engine
        .world
        .get_resource_or_insert_with(Signals::default)
        .push(Signal::Fire {
            entity: burning,
            burning: true,
            position: center.to_array(),
            power: 1e5,
        });
    h.engine.run_ticks(5);

    let scene = se_core::scene_to_string(&mut h.engine.world, &h.engine.registry).unwrap();
    let mut other = engine();
    for i in 0..7 {
        other.world.spawn(Name(format!("déjà là {i}")));
    }
    assign_ids(&mut other.world, &other.registry);
    se_core::load_scene_str(&mut other.world, &other.registry, &scene, "essai").unwrap();
    assign_ids(&mut other.world, &other.registry);
    let mut q = other.world.query::<(&EntityId, &Name)>();
    let moved = q
        .iter(&other.world)
        .find(|(_, n)| n.0 == "caisse")
        .map(|(id, _)| *id)
        .unwrap();
    let alerts = |engine: &mut Engine| {
        call(engine, "lives.overview", json!({}))["alerts"]
            .as_array()
            .unwrap()
            .clone()
    };
    other.run_ticks(25);
    assert_eq!(alerts(&mut other)[0]["burning"], json!([moved]));

    let e = find_entity(&mut other.world, moved).unwrap();
    other.world.despawn(e);
    other.run_ticks(25);
    assert!(alerts(&mut other).is_empty());
}

/// Une rumeur entendue plusieurs fois ne compte qu'une fois, même quand la mémoire est pleine.
#[test]
fn a_rumour_heard_again_does_not_weigh_twice() {
    let mut h = hamlet();
    let hero = player(&mut h.engine, Vec3::new(500.0, 0.0, 0.0), "Lou");
    let mut report = |kind: &str, args: Value| {
        let mut args = args;
        args["kind"] = json!(kind);
        call(&mut h.engine, "lives.report", args)["fact"].clone()
    };
    let theft = report(
        "theft",
        json!({ "who": hero, "victim": h.carl, "secret": true, "x": 500 }),
    );
    for _ in 0..40 {
        report("other", json!({ "what": "il a neigé", "x": 0, "z": 1 }));
    }
    let opinion = |h: &mut Hamlet| {
        let r = call(&mut h.engine, "lives.status", json!({ "entity": h.alma }));
        r["opinions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["id"] == json!(hero))
            .map_or(0.0, |o| o["opinion"].as_f64().unwrap())
    };
    let mut last = None;
    for _ in 0..4 {
        call(
            &mut h.engine,
            "lives.tell",
            json!({ "to": h.alma, "fact": theft }),
        );
        let now = opinion(&mut h);
        assert!(last.is_none_or(|l| l == now), "{last:?} puis {now}");
        last = Some(now);
    }
    // Un mort ne se fait pas tuer deux fois.
    let e = find_entity(&mut h.engine.world, h.bruno).unwrap();
    h.engine.world.get_mut::<Resident>(e).unwrap().dead = true;
    h.engine
        .world
        .get_resource_or_insert_with(se_command::Signals::default)
        .push(se_command::Signal::Hurt {
            target: h.bruno,
            by: Some(hero),
            damage: 5.0,
        });
    h.engine.run_ticks(5);
    let f = call(&mut h.engine, "lives.facts", json!({ "kind": "assault" }));
    assert!(f["facts"].as_array().unwrap().is_empty(), "{f}");
}

/// Défaut vu dans la démo : « Cette nuit » raconté en plein soleil, faute d'une seule horloge.
#[test]
fn the_town_lives_by_the_sun_of_the_scene() {
    let mut h = hamlet();
    let sky = call(&mut h.engine, "survival.time", json!({}));
    assert!(sky["hour"].as_f64().is_some());
    h.engine.world.spawn(se_ecs::Environment {
        time_of_day: 10.6,
        day_length: 0.0,
        ..se_ecs::Environment::default()
    });
    assign_ids(&mut h.engine.world, &h.engine.registry);
    let time = |e: &mut Engine| {
        let t = call(e, "survival.time", json!({}));
        (t["day"].as_u64().unwrap(), t["hour"].as_f64().unwrap())
    };
    // Avant même le premier pas, puis soleil figé : l'heure ne bouge pas, les jours passent.
    assert!((time(&mut h.engine).1 - 10.6).abs() < 1e-3);
    let (first, _) = time(&mut h.engine);
    call(&mut h.engine, "survival.set_time", json!({ "hour": 9 }));
    h.engine.run_ticks(20);
    assert!((time(&mut h.engine).1 - 9.0).abs() < 1e-3);
    let mut q = h.engine.world.query::<&se_ecs::Environment>();
    let sun = q.single(&h.engine.world).unwrap();
    assert!((sun.time_of_day - 9.0).abs() < 1e-3 && sun.day_length == 0.0);
    // Le soleil repart : minuit change de jour, une seule fois.
    call(
        &mut h.engine,
        "survival.set_time",
        json!({ "hour": 23.5, "day_length": 48 }),
    );
    h.engine.run_ticks(60);
    let (day, hour) = time(&mut h.engine);
    assert_eq!(day, first + 1);
    assert!((hour - 1.0).abs() < 0.1, "{hour}");
}
