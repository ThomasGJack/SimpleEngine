//! Une voiture lancée casse le décor : murs, clôtures, barrières, poteaux et petite construction,
//! devant plusieurs joueurs qui voient tous la même chose.

#![allow(clippy::unwrap_used)]

#[path = "common/ruins.rs"]
mod ruins;

use ruins::{LIMIT, Screen, Seen, Table, gap, live, seen};
use se_command::EntityId;
use se_net::NetId;
use se_persist::MemoryWorldStore;
use se_vehicle::VehicleState;
use serde_json::{Value, json};

const Z: f32 = -10.0;
const LINE: f64 = Z as f64;

/// Un obstacle, ses éléments, et ce qu'une voiture lancée doit en faire.
struct Lane {
    name: &'static str,
    /// Outil, demande, et place du dessous par rapport au milieu de l'obstacle.
    parts: Vec<(&'static str, Value, [f64; 3])>,
    /// Éléments qui doivent céder.
    falls: Vec<usize>,
    /// Part de vitesse gardée, au moins et au plus, une demi-seconde après le choc.
    kept: (f32, f32),
}

/// Obstacles d'un bord de route, de la vitesse la moins à la plus entamée.
fn lanes() -> Vec<Lane> {
    let s = "structure_object";
    let post = |material: &str, size: [f64; 3]| json!({"kind": "post", "material": material, "size": size});
    let rail = |material: &str, size: [f64; 3]| json!({"kind": "beam", "material": material, "size": size});
    let tube = |mut part: Value, shell: f64| {
        part["shell"] = json!(shell);
        part
    };
    let wall = |size: [f64; 3], yaw: f64| json!({"kind": "wall", "material": "brick", "size": size, "yaw": yaw});
    let stake = || post("pine", [0.1, 1.2, 0.1]);
    let board = || rail("pine", [3.1, 0.12, 0.04]);
    let steel = || tube(post("steel", [0.1, 0.7, 0.1]), 0.005);
    let one = |name, tool, part, kept| Lane {
        name,
        parts: vec![(tool, part, [0.0; 3])],
        falls: vec![0],
        kept,
    };
    vec![
        one(
            "poteau de bois",
            s,
            post("pine", [0.2, 5.0, 0.2]),
            (0.9, 1.2),
        ),
        one(
            "poteau de béton",
            s,
            post("concrete", [0.25, 5.0, 0.25]),
            // 780 kg de béton. Un seul choc dépend de quelques centimètres : de 0,43 à 0,96 sur
            // 80 départs. La limite de 0,7 porte sur leur moyenne, dans l'essai suivant.
            (0.35, 1.2),
        ),
        one(
            "poteau d'acier",
            s,
            tube(post("steel", [0.12, 5.0, 0.12]), 0.004),
            (0.8, 1.2),
        ),
        Lane {
            name: "clôture de bois",
            parts: vec![
                (s, stake(), [-1.5, 0.0, 0.0]),
                (s, stake(), [0.0; 3]),
                (s, stake(), [1.5, 0.0, 0.0]),
                (s, board(), [0.0, 0.4, 0.07]),
                (s, board(), [0.0, 0.9, 0.07]),
            ],
            falls: vec![1, 3, 4],
            kept: (0.9, 1.2),
        },
        Lane {
            name: "glissière d'acier",
            parts: vec![
                (s, steel(), [-1.5, 0.0, 0.0]),
                (s, steel(), [1.5, 0.0, 0.0]),
                (
                    s,
                    tube(rail("steel", [3.1, 0.3, 0.08]), 0.003),
                    [0.0, 0.4, 0.09],
                ),
            ],
            falls: vec![2],
            kept: (0.75, 1.1),
        },
        // 1 900 kg de briques : à peu près la masse de la voiture.
        one(
            "muret de brique",
            "destruction_object",
            json!({"kind": "wall", "size": [4.0, 1.2, 0.22]}),
            // De 0,70 à 1,07 selon la place de la voiture au tick du choc, à 20 cm près : les
            // morceaux du mur ne la freinent pas toujours autant.
            (0.35, 0.9),
        ),
        Lane {
            name: "cabane",
            parts: vec![
                (s, wall([3.0, 2.4, 0.15], 0.0), [0.0, 0.0, 1.5]),
                (s, wall([3.0, 2.4, 0.15], 0.0), [0.0, 0.0, -1.5]),
                (s, wall([2.7, 2.4, 0.15], 90.0), [-1.4, 0.0, 0.0]),
                (s, wall([2.7, 2.4, 0.15], 90.0), [1.4, 0.0, 0.0]),
                (
                    s,
                    json!({"kind": "slab", "material": "concrete", "size": [3.4, 0.12, 3.4]}),
                    [0.0, 2.4, 0.0],
                ),
            ],
            falls: vec![0, 1, 4],
            kept: (0.15, 0.7),
        },
    ]
}

fn id(made: &Value) -> EntityId {
    serde_json::from_value(made["id"].clone()).unwrap()
}

fn state(table: &mut Table, id: EntityId) -> VehicleState {
    let world = &mut table.game.engine.world;
    let entity = se_command::entity_by_id(world, id).unwrap();
    *world.get::<VehicleState>(entity).unwrap()
}

/// Élément du serveur, avec son numéro sur le réseau.
fn part(table: &mut Table, id: EntityId) -> (NetId, Seen) {
    let world = &mut table.game.engine.world;
    let entity = se_command::entity_by_id(world, id).unwrap();
    (*world.get::<NetId>(entity).unwrap(), seen(world, entity))
}

fn down(part: &Seen) -> bool {
    part.fallen || part.rubble.is_some()
}

#[test]
fn une_voiture_lancee_casse_le_decor_devant_tous_les_joueurs() {
    let mut table = Table::on_ground(&MemoryWorldStore::new(), 200.0);
    let port = table.game.net.local_addr().unwrap().port();
    let mut screens: Vec<Screen> = (0..3).map(|i| Screen::new(port, i)).collect();
    let lanes = lanes();
    let mut placed = Vec::new();
    for (i, lane) in lanes.iter().enumerate() {
        // Les joueurs apparaissent autour du centre, entre deux voies.
        let x = 10.0 * i as f64 - 35.0;
        let parts: Vec<EntityId> = lane
            .parts
            .iter()
            .map(|(tool, part, at)| {
                let mut part = part.clone();
                part["position"] = json!([x + at[0], at[1], LINE + at[2]]);
                id(&table.call(tool, part))
            })
            .collect();
        let car = json!({"preset": "berline", "position": [x, 0, 52], "yaw": 0});
        placed.push((parts, id(&table.call("vehicle_spawn", car))));
    }
    live(&mut table, &mut screens, 3.0);
    for (lane, (parts, _)) in lanes.iter().zip(&placed) {
        for p in parts {
            let alone = down(&part(&mut table, *p).1);
            assert!(!alone, "{} : tombe sans voiture", lane.name);
        }
    }
    for (_, car) in &placed {
        table.call("vehicle_drive", json!({"id": car, "throttle": 1}));
    }
    // Vitesse juste avant le choc, puis une demi-seconde après.
    let mut speeds = vec![(0.0_f32, 0_u32, 0.0_f32); lanes.len()];
    let mut peak = 0;
    for _ in 0..200 {
        peak = peak.max(live(&mut table, &mut screens, 0.05));
        for ((_, id), (before, since, after)) in placed.iter().zip(&mut speeds) {
            let car = state(&mut table, *id);
            // Plus loin, le frein à main peut la mettre en travers.
            assert!(
                *since > 12 || car.speed > -0.2,
                "le décor renvoie la voiture : {car:?}"
            );
            // L'avant à 1 m de l'obstacle, cabane comprise.
            if car.position.z > Z + 5.0 {
                *before = car.speed;
            } else {
                *since += 1;
                if *since == 12 {
                    *after = car.speed;
                    // Elle freine.
                    let stop = json!({"id": id, "throttle": 0, "buttons": ["handbrake"]});
                    table.call("vehicle_drive", stop);
                }
            }
        }
    }
    peak = peak.max(live(&mut table, &mut screens, 10.0));
    for ((lane, (parts, _)), (before, _, after)) in lanes.iter().zip(&placed).zip(&speeds) {
        let kept = after / before;
        println!("{} : {before:.1} m/s, puis {after:.1}", lane.name);
        assert!(*before > 17.0, "{} : {before} m/s", lane.name);
        assert!(
            (lane.kept.0..lane.kept.1).contains(&kept),
            "{} : la voiture garde {kept:.2} de sa vitesse",
            lane.name
        );
        for i in &lane.falls {
            assert!(
                down(&part(&mut table, parts[*i]).1),
                "{} : l'élément {i} tient",
                lane.name
            );
        }
        for p in parts {
            let (net, truth) = part(&mut table, *p);
            // Un poteau d'une pièce peut partir sur le capot jusqu'au bout du sol, trop loin
            // des joueurs pour qu'ils le voient encore.
            if truth.place.z < Z - 30.0 {
                assert!(truth.fallen, "{} : {p} parti sans tomber", lane.name);
                continue;
            }
            for (i, s) in screens.iter().enumerate() {
                let name = format!("{}, {p}, joueur {i}", lane.name);
                let Some(mirror) = s.net.mirror_entity(net.0) else {
                    panic!("{name} : absent, le serveur l'a en {}", truth.place);
                };
                let shown = seen(&s.engine.world, mirror);
                // Un éclat encore tremblant, posé sur la voiture arrêtée à 80 m, n'est corrigé
                // qu'au-delà de l'écart visible à cette distance (`stream::TOLERANCE`).
                gap(&name, &truth, &shown);
                for (x, y) in truth.shards.loose.iter().zip(&shown.shards.loose) {
                    let far = x.position.distance(y.position);
                    let unseen = 0.02 + 0.004 * x.position.length();
                    let allowed = if x.resting { 0.15 } else { unseen.max(0.15) };
                    assert!(far < allowed, "{name}, {} : {far} m d'écart", x.shard);
                }
                let far = truth.place.distance(shown.place);
                assert!(far < 0.15, "{name} : {far} m d'écart");
            }
        }
    }
    println!("{:.1} Ko/s au plus par joueur", peak as f32 / 1024.0);
    assert!(peak < LIMIT, "{peak} octets/s");
}

/// Une voiture garde en moyenne au moins 0,7 de sa vitesse contre un poteau de béton : elle en
/// pousse la moitié devant elle.
#[test]
fn un_poteau_de_beton_freine_la_voiture_sans_l_arreter() {
    let lanes = lanes();
    let post = lanes.iter().find(|l| l.name == "poteau de béton").unwrap();
    let (tool, part, _) = &post.parts[0];
    let mut kept = Vec::new();
    for run in 0..2 {
        let mut table = Table::on_ground(&MemoryWorldStore::new(), 200.0);
        let mut cars = Vec::new();
        for i in 0..10 {
            let x = 10.0 * f64::from(i) - 45.0;
            let mut part = part.clone();
            part["position"] = json!([x, 0.0, LINE]);
            table.call(tool, part);
            // Un départ différent pour chacune, de quelques centimètres.
            let at = [
                x + 0.03 * f64::from(run),
                0.0,
                52.0 + 0.1 * f64::from(i) + 0.05 * f64::from(run),
            ];
            let car = json!({"preset": "berline", "position": at, "yaw": 0});
            cars.push(id(&table.call("vehicle_spawn", car)));
        }
        for _ in 0..60 {
            table.game.tick();
        }
        for car in &cars {
            table.call("vehicle_drive", json!({"id": car, "throttle": 1}));
        }
        let mut speeds = vec![(0.0_f32, 0_u32, 0.0_f32); cars.len()];
        for _ in 0..200 {
            table.game.tick();
            for (id, (before, since, after)) in cars.iter().zip(&mut speeds) {
                let car = state(&mut table, *id);
                if car.position.z > Z + 5.0 {
                    *before = car.speed;
                    continue;
                }
                *since += 1;
                if *since == 12 {
                    *after = car.speed;
                    let stop = json!({"id": id, "throttle": 0, "buttons": ["handbrake"]});
                    table.call("vehicle_drive", stop);
                }
            }
        }
        for (before, since, after) in speeds {
            assert!(before > 17.0 && since >= 12, "{before} m/s, {since} ticks");
            kept.push(after / before);
        }
    }
    let mean = kept.iter().sum::<f32>() / kept.len() as f32;
    println!("vitesse gardée : {mean:.2} en moyenne, {kept:.2?}");
    assert!((0.7..1.0).contains(&mean), "{mean:.2} : {kept:.2?}");
}
