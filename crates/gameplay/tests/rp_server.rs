//! Validation phase 51 : un serveur RP de démo (headless, 20 Hz) avec police, médecins,
//! téléphone et propriétés tourne avec 200 bots pendant 10 minutes de jeu, uniquement avec
//! les actions `estate.*`, `phone.*`, `dispatch.*`, `police.*`, `medic.*` (les mêmes que
//! l'IA via MCP). L'économie reste exacte (audit) et les appels d'urgence sont traités.
//!
//! `SE_RP_TICKS` (défaut 12 000), `SE_RP_REPORT=fichier.json` (capture d'écran).

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::time::Instant;

use bevy_ecs::world::World;
use se_command::{Command, EntityId};
use se_core::Engine;
use se_gameplay::{
    CriminalRecord, Dispatch, GameplayConfig, GameplayRegistry, Rng, Vitals, audit, call_direct,
    find_entity, install,
};
use serde_json::{Value, json};

const POLICE: usize = 15;
const MEDICS: usize = 15;
const CITIZENS: usize = 170;
const PROPERTIES: usize = 40;

fn data_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/resources")
}

fn create(engine: &mut Engine, components: Value) -> EntityId {
    let Value::Object(map) = components else {
        panic!("objet attendu")
    };
    let (out, _) = Command::CreateEntity {
        id: None,
        components: map.into_iter().collect(),
        scene_order: None,
    }
    .apply(&mut engine.world, &engine.registry)
    .unwrap();
    out.entity.unwrap()
}

fn call(world: &mut World, name: &str, args: Value) -> Result<Value, String> {
    let registry = world.resource::<GameplayRegistry>().0.clone();
    call_direct(world, &registry, name, &args).map_err(|e| e.to_string())
}

#[derive(Default, Debug, Clone, serde::Serialize)]
struct Stats {
    bought: u64,
    resold: u64,
    sms: u64,
    entered: u64,
    refused_entry: u64,
    police_calls: u64,
    medic_calls: u64,
    fines: u64,
    arrests: u64,
    revives: u64,
    closed: u64,
    jailed_blocked: u64,
}

#[derive(bevy_ecs::resource::Resource)]
struct Sim {
    rng: Rng,
    police: Vec<EntityId>,
    medics: Vec<EntityId>,
    citizens: Vec<EntityId>,
    props: Vec<EntityId>,
    stats: Stats,
    curve: Vec<Value>,
    tick: u64,
}

fn pick(rng: &mut Rng, v: &[EntityId]) -> EntityId {
    v[rng.below(v.len() as u64) as usize]
}

fn open_calls(world: &mut World, service: &str) -> Vec<(u64, u64, Option<u64>)> {
    let mut q = world.query::<&Dispatch>();
    q.iter(world)
        .flat_map(|d| d.calls.iter())
        .filter(|c| c.service == service && c.status == "open")
        .map(|c| (c.id, c.caller, c.suspect))
        .collect()
}

fn jailed(world: &mut World, id: EntityId) -> bool {
    let e = find_entity(world, id).unwrap();
    world
        .get::<CriminalRecord>(e)
        .is_some_and(|r| r.jailed_for > 0.0)
}

fn sim_system(world: &mut World) {
    let mut sim = world.remove_resource::<Sim>().unwrap();
    sim.tick += 1;
    let s = &mut sim;
    // Citoyens : quelques actions par tick.
    for _ in 0..4 {
        let me = pick(&mut s.rng, &s.citizens);
        let roll = s.rng.below(100);
        match roll {
            0..=4 => {
                let p = pick(&mut s.rng, &s.props);
                match call(world, "estate.buy", json!({ "buyer": me.0, "estate": p.0 })) {
                    Ok(_) => s.stats.bought += 1,
                    Err(e) if e.contains("prison") => s.stats.jailed_blocked += 1,
                    Err(_) => {}
                }
            }
            5..=6 => {
                // Revente entre joueurs : remettre en vente un bien qu'on possède.
                let mine = call(world, "estate.list", json!({ "owner": me.0 })).unwrap();
                if let Some(p) = mine.as_array().and_then(|a| a.first()) {
                    let price = 500 + s.rng.below(1500);
                    call(
                        world,
                        "estate.sell",
                        json!({ "owner": me.0, "estate": p["estate"], "price": price }),
                    )
                    .unwrap();
                    s.stats.resold += 1;
                }
            }
            7..=40 => {
                let to = pick(&mut s.rng, &s.citizens);
                let number = format!("555-{:04}", to.0);
                if call(
                    world,
                    "phone.sms",
                    json!({ "entity": me.0, "to": number, "text": "On se retrouve au garage ?" }),
                )
                .is_ok()
                {
                    s.stats.sms += 1;
                }
            }
            41..=60 => {
                let p = pick(&mut s.rng, &s.props);
                if s.rng.chance(0.3) {
                    let _ = call(
                        world,
                        "estate.lock",
                        json!({ "entity": me.0, "estate": p.0, "locked": s.rng.chance(0.5) }),
                    );
                }
                match call(
                    world,
                    "estate.enter",
                    json!({ "entity": me.0, "estate": p.0 }),
                ) {
                    Ok(_) => s.stats.entered += 1,
                    Err(_) => s.stats.refused_entry += 1,
                }
            }
            61..=63 => {
                let owner = me;
                let friend = pick(&mut s.rng, &s.citizens);
                if let Some(p) = call(world, "estate.list", json!({ "owner": owner.0 }))
                    .unwrap()
                    .as_array()
                    .and_then(|a| a.first())
                {
                    let _ = call(
                        world,
                        "estate.give_key",
                        json!({ "owner": owner.0, "estate": p["estate"], "to": friend.0 }),
                    );
                }
            }
            // Agression : la victime appelle la police en désignant le suspect.
            64..=66 => {
                let suspect = pick(&mut s.rng, &s.citizens);
                if suspect != me
                    && call(world, "phone.emergency", json!({ "entity": me.0, "service": "police", "suspect": suspect.0, "text": "On m'a volé" })).is_ok()
                {
                    s.stats.police_calls += 1;
                }
            }
            // Accident : la personne tombe inconsciente, un témoin appelle les secours.
            67..=68 => {
                let e = find_entity(world, me).unwrap();
                let mut v = world.get_mut::<Vitals>(e).unwrap();
                if !v.dead {
                    v.dead = true;
                    v.health = 0.0;
                    let witness = pick(&mut s.rng, &s.citizens);
                    if call(world, "phone.emergency", json!({ "entity": witness.0, "service": "medic", "suspect": me.0, "text": "Quelqu'un est à terre" })).is_ok() {
                        s.stats.medic_calls += 1;
                    }
                }
            }
            _ => {}
        }
    }
    // Agents : toutes les secondes, chacun prend un appel ouvert et le traite.
    if sim.tick.is_multiple_of(20) {
        let s = &mut sim;
        for officer in s.police.clone() {
            let Some((call_id, _caller, suspect)) = open_calls(world, "police").first().copied()
            else {
                break;
            };
            call(
                world,
                "dispatch.accept",
                json!({ "responder": officer.0, "call": call_id }),
            )
            .unwrap();
            if let Some(t) = suspect {
                let t = EntityId(t);
                if s.rng.chance(0.3) && !jailed(world, t) {
                    if call(
                        world,
                        "police.arrest",
                        json!({ "officer": officer.0, "target": t.0, "seconds": 60 }),
                    )
                    .is_ok()
                    {
                        s.stats.arrests += 1;
                    }
                } else if call(
                    world,
                    "police.fine",
                    json!({ "officer": officer.0, "target": t.0, "amount": 25, "reason": "vol" }),
                )
                .is_ok()
                {
                    s.stats.fines += 1;
                }
            }
            call(
                world,
                "dispatch.close",
                json!({ "responder": officer.0, "call": call_id }),
            )
            .unwrap();
            s.stats.closed += 1;
        }
        for medic in s.medics.clone() {
            let Some((call_id, _caller, patient)) = open_calls(world, "medic").first().copied()
            else {
                break;
            };
            call(
                world,
                "dispatch.accept",
                json!({ "responder": medic.0, "call": call_id }),
            )
            .unwrap();
            if let Some(p) = patient
                && call(
                    world,
                    "medic.revive",
                    json!({ "medic": medic.0, "target": p }),
                )
                .is_ok()
            {
                s.stats.revives += 1;
            }
            call(
                world,
                "dispatch.close",
                json!({ "responder": medic.0, "call": call_id }),
            )
            .unwrap();
            s.stats.closed += 1;
        }
    }
    if sim.tick.is_multiple_of(1200) {
        let st = sim.stats.clone();
        sim.curve
            .push(json!({ "minute": sim.tick / 1200, "stats": st }));
    }
    world.insert_resource(sim);
}

#[test]
fn serveur_rp_200_bots() {
    let mut engine = Engine::new(20.0).unwrap();
    let errors = install(&mut engine, GameplayConfig::new(data_root())).unwrap();
    assert!(errors.is_empty(), "{errors:?}");

    let mut all = Vec::new();
    for i in 0..(POLICE + MEDICS + CITIZENS) {
        let id = create(&mut engine, json!({ "Name": format!("bot_{i}") }));
        let w = &mut engine.world;
        call(w, "survival.spawn_player", json!({ "entity": id.0 })).unwrap();
        call(w, "wallet.grant", json!({ "entity": id.0, "coins": 3000 })).unwrap();
        call(w, "phone.give", json!({ "entity": id.0 })).unwrap();
        all.push(id);
    }
    let police: Vec<EntityId> = all[..POLICE].to_vec();
    let medics: Vec<EntityId> = all[POLICE..POLICE + MEDICS].to_vec();
    let citizens: Vec<EntityId> = all[POLICE + MEDICS..].to_vec();
    for &p in &police {
        call(
            &mut engine.world,
            "job.join",
            json!({ "entity": p.0, "job": "policier" }),
        )
        .unwrap();
    }
    for &m in &medics {
        let w = &mut engine.world;
        call(
            w,
            "skill.add_xp",
            json!({ "entity": m.0, "skill": "medecine", "xp": 1000 }),
        )
        .unwrap();
        call(w, "job.join", json!({ "entity": m.0, "job": "medecin" })).unwrap();
    }
    // Un citoyen sans métier ne peut ni verbaliser ni réanimer.
    let err = call(
        &mut engine.world,
        "police.fine",
        json!({ "officer": citizens[0].0, "target": citizens[1].0 }),
    )
    .unwrap_err();
    assert!(err.contains("policier"), "{err}");
    let mut props = Vec::new();
    for i in 0..PROPERTIES {
        let id = create(&mut engine, json!({ "Name": format!("maison_{i}") }));
        call(
            &mut engine.world,
            "estate.create",
            json!({ "entity": id.0, "price": 800 + (i as i64) * 50 }),
        )
        .unwrap();
        props.push(id);
    }
    assert!(audit(&mut engine.world).is_clean());

    engine.world.insert_resource(Sim {
        rng: Rng::new(51),
        police,
        medics,
        citizens,
        props,
        stats: Stats::default(),
        curve: Vec::new(),
        tick: 0,
    });
    engine.add_fixed_systems(sim_system);
    let ticks: u64 = std::env::var("SE_RP_TICKS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(12_000);
    let begin = Instant::now();
    engine.run_ticks(ticks);
    let elapsed = begin.elapsed().as_secs_f64();

    let report = audit(&mut engine.world);
    let sim = engine.world.remove_resource::<Sim>().unwrap();
    let s = &sim.stats;
    let open_police = open_calls(&mut engine.world, "police").len();
    let open_medic = open_calls(&mut engine.world, "medic").len();
    let ms_per_tick = elapsed * 1000.0 / ticks as f64;
    println!(
        "{s:?} · ouverts police {open_police}, médecins {open_medic} · {ms_per_tick:.2} ms/tick"
    );
    if let Ok(path) = std::env::var("SE_RP_REPORT") {
        let out = json!({ "stats": s, "curve": sim.curve, "ms_per_tick": ms_per_tick, "audit_clean": report.is_clean() });
        std::fs::write(path, serde_json::to_string_pretty(&out).unwrap()).unwrap();
    }
    assert!(report.is_clean(), "économie faussée : {report:?}");
    assert!(s.bought > 20 && s.resold > 0, "{s:?}");
    assert!(
        s.sms > 1000 && s.entered > 100 && s.refused_entry > 100,
        "{s:?}"
    );
    assert!(s.fines > 50 && s.arrests > 10, "{s:?}");
    assert!(s.revives > 50, "{s:?}");
    assert_eq!(
        s.closed,
        s.police_calls + s.medic_calls - (open_police + open_medic) as u64
    );
    assert!(open_police + open_medic < 10, "appels en souffrance");
}
