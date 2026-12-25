//! Un effondrement avec tout ce qui vit autour : une voiture qui prend un poteau, un incendie
//! suivi d'une explosion, des joueurs et des PNJ dessous. Tout est créé par MCP, devant de vrais
//! clients qui doivent voir la même chose que le serveur.

#![allow(clippy::unwrap_used)]

#[path = "common/ruins.rs"]
mod ruins;

use ruins::{LIMIT, Screen, Table, gap, live, ruins as ruins_of, seen};
use se_command::EntityId;
use se_ecs::Transform3d;
use se_net::{BUTTON_WALK_CROUCH, MoveInput};
use se_persist::MemoryWorldStore;
use se_vehicle::VehicleState;
use serde_json::{Value, json};

fn start(players: usize) -> (Table, Vec<Screen>) {
    // Un morceau lancé par la voiture glisse à plus de 60 m : il ne doit pas tomber du bord.
    let table = Table::on_ground(&MemoryWorldStore::new(), 200.0);
    let port = table.game.net.local_addr().unwrap().port();
    let screens = (0..players).map(|i| Screen::new(port, i)).collect();
    (table, screens)
}

fn id(made: &Value) -> EntityId {
    serde_json::from_value(made["id"].clone()).unwrap()
}

fn place(table: &mut Table, id: EntityId) -> glam::Vec3 {
    let world = &mut table.game.engine.world;
    let entity = se_command::entity_by_id(world, id).unwrap();
    world.get::<Transform3d>(entity).unwrap().translation
}

/// Où est chaque joueur, pour le serveur. Son propre écran le montre au même endroit.
fn spots(table: &mut Table, screens: &[Screen]) -> Vec<glam::Vec3> {
    let world = &mut table.game.engine.world;
    let mut query = world.query::<(&se_net::NetId, &Transform3d)>();
    let all: std::collections::HashMap<u32, glam::Vec3> = query
        .iter(world)
        .map(|(n, t)| (n.0, t.translation))
        .collect();
    screens
        .iter()
        .map(|s| all[&s.net.player().unwrap()])
        .collect()
}

/// Un abri : quatre poteaux de `material` et une dalle de béton.
fn shelter(
    table: &mut Table,
    material: &str,
    side: f32,
    at: [f32; 2],
) -> (Vec<EntityId>, EntityId) {
    let mut posts = Vec::new();
    for (x, z) in [(-1.8, -1.8), (1.8, -1.8), (-1.8, 1.8), (1.8, 1.8)] {
        let post = table.call(
            "structure_object",
            json!({ "kind": "post", "material": material, "size": [side, 2.8, side],
                    "position": [at[0] + x, 0, at[1] + z] }),
        );
        posts.push(id(&post));
    }
    let slab = table.call(
        "structure_object",
        json!({ "kind": "slab", "material": "concrete", "size": [4, 0.2, 4],
                "position": [at[0], 2.8, at[1]] }),
    );
    (posts, id(&slab))
}

/// L'élément ne tient plus.
fn down(table: &mut Table, id: EntityId) -> bool {
    let all = ruins_of(table);
    all.get(&id)
        .is_none_or(|(_, s)| s.fallen || !s.shards.loose.is_empty() || !s.shards.gone.is_empty())
}

/// Attend que les morceaux se posent : l'écran d'un joueur montre avec un peu de retard ce qui
/// roule encore.
fn settle(table: &mut Table, screens: &mut [Screen]) {
    let mut restless = Vec::new();
    for _ in 0..20 {
        restless = ruins_of(table)
            .into_iter()
            .flat_map(|(id, (_, s))| s.shards.loose.into_iter().map(move |l| (id, l)))
            .filter(|(_, l)| !l.resting && l.velocity.length() > 0.05)
            .map(|(id, l)| {
                format!(
                    "{id}, morceau {} : {} à {}",
                    l.shard, l.velocity, l.position
                )
            })
            .collect();
        live(table, screens, 1.0);
        if restless.is_empty() {
            return;
        }
    }
    panic!("les décombres roulent toujours : {restless:?}");
}

/// Tous les joueurs voient les ruines du serveur.
fn same_for_all(table: &mut Table, screens: &[Screen]) {
    let truth = ruins_of(table);
    for (i, s) in screens.iter().enumerate() {
        for (id, (net, there)) in &truth {
            let Some(entity) = s.net.mirror_entity(net.0) else {
                panic!("joueur {i} : {id} absent");
            };
            let here = seen(&s.engine.world, entity);
            let far = gap(&format!("joueur {i}, {id}"), there, &here);
            assert!(far < 0.15, "joueur {i}, {id} : {far} m");
        }
    }
}

#[test]
fn une_voiture_prend_un_poteau_et_l_abri_tombe() {
    let (mut table, mut screens) = start(3);
    let (posts, slab) = shelter(&mut table, "concrete", 0.2, [0.0, -20.0]);
    // Face au poteau avant gauche, à 40 m.
    let car = table.call(
        "vehicle_spawn",
        json!({ "preset": "berline", "position": [-1.8, 0, 22], "yaw": 0 }),
    );
    let car = id(&car);
    live(&mut table, &mut screens, 3.0);
    assert!(!down(&mut table, slab), "l'abri tombe tout seul");
    table.call("vehicle_drive", json!({ "id": car, "throttle": 1 }));
    let speed = |table: &mut Table| {
        let world = &mut table.game.engine.world;
        let entity = se_command::entity_by_id(world, car).unwrap();
        world.get::<VehicleState>(entity).unwrap().speed
    };
    let (mut peak, mut before, mut fast) = (0, 0.0, 0.0_f32);
    for _ in 0..200 {
        before = fast;
        peak = peak.max(live(&mut table, &mut screens, 0.05));
        fast = speed(&mut table);
        if down(&mut table, posts[2]) {
            break;
        }
    }
    // Elle passe, mais le poteau de 300 kg lui prend de l'élan.
    peak = peak.max(live(&mut table, &mut screens, 0.3));
    let after = speed(&mut table);
    println!("{before:.1} m/s avant le choc, {after:.1} après");
    assert!(down(&mut table, posts[2]), "le poteau tient");
    assert!(before > 10.0 && after < 0.95 * before);
    // Elle freine : les morceaux qu'elle emporte s'arrêtent avec elle.
    table.call(
        "vehicle_drive",
        json!({ "id": car, "throttle": 0, "buttons": ["handbrake"] }),
    );
    live(&mut table, &mut screens, 5.0);
    settle(&mut table, &mut screens);
    same_for_all(&mut table, &screens);
    println!("{:.1} Ko/s au plus fort", peak as f32 / 1024.0);
    assert!(peak < LIMIT);
}

#[test]
fn le_feu_puis_l_explosion_devant_des_joueurs_dessous() {
    let (mut table, mut screens) = start(4);
    let (posts, slab) = shelter(&mut table, "pine", 0.1, [0.0, -6.0]);
    let (_, far) = shelter(&mut table, "concrete", 0.2, [30.0, -6.0]);
    // Les joueurs arrivent en (0, 0) et marchent sous l'abri.
    for s in &mut screens {
        s.input = MoveInput::new(0, 1);
    }
    live(&mut table, &mut screens, 1.5);
    for s in &mut screens {
        s.input = MoveInput::default();
    }
    live(&mut table, &mut screens, 1.0);
    for post in &posts {
        table.call("heat_object", json!({ "id": post, "ignite": true }));
    }
    live(&mut table, &mut screens, 5.0);
    table.call("gas_blast", json!({ "position": [0, 1, -12], "tnt": 10 }));
    let mut peak = 0;
    for _ in 0..8 {
        peak = peak.max(live(&mut table, &mut screens, 1.0));
    }
    assert!(down(&mut table, slab), "l'abri de bois tient");
    assert!(!down(&mut table, far), "celui de béton, à 30 m, tombe");
    same_for_all(&mut table, &screens);
    // Chacun peut encore sortir des décombres : debout, sinon en se baissant, car une dalle
    // penchée peut laisser moins que sa hauteur au-dessus de lui.
    let start = spots(&mut table, &screens);
    let mut far = vec![0.0_f32; start.len()];
    for turn in 0..8 {
        if turn == 4 && far.iter().all(|f| *f > 3.0) {
            break;
        }
        let buttons = if turn < 4 { 0 } else { BUTTON_WALK_CROUCH };
        for (i, s) in screens.iter_mut().enumerate() {
            let (x, y) = [(1, 0), (-1, 0), (0, 1), (0, -1)][(i + turn) % 4];
            s.input = MoveInput::new(x, y).with_buttons(buttons);
        }
        for _ in 0..6 {
            live(&mut table, &mut screens, 0.5);
            let now = spots(&mut table, &screens);
            for (f, (a, b)) in far.iter_mut().zip(start.iter().zip(&now)) {
                *f = f.max(a.distance(*b));
            }
        }
    }
    println!("{start:?}\n{far:?} m\n{:.1} Ko/s", peak as f32 / 1024.0);
    for (i, (f, at)) in far.iter().zip(&start).enumerate() {
        assert!(*f > 3.0, "joueur {i} coincé en {at}, {f} m au mieux");
    }
    assert!(peak < LIMIT);
}

#[test]
fn les_pnj_contournent_ce_qui_vient_de_tomber() {
    let (mut table, mut screens) = start(2);
    let (posts, slab) = shelter(&mut table, "concrete", 0.2, [0.0, -14.0]);
    table.call(
        "nav_build",
        json!({ "min": [-20, -40], "max": [20, 10], "cell_size": 0.25 }),
    );
    let mut walkers = Vec::new();
    for i in 0..6 {
        let x = -1.0 + 0.4 * i as f32;
        let made = table.call(
            "create_entity",
            json!({ "components": { "Name": format!("PNJ {i}"),
                "Transform3d": { "translation": [x, 0, -14] },
                "NavAgent": { "destination": null } } }),
        );
        walkers.push(id(&made));
    }
    live(&mut table, &mut screens, 1.0);
    for post in &posts {
        table.call("delete_entity", json!({ "id": post, "confirm": true }));
    }
    live(&mut table, &mut screens, 5.0);
    assert!(down(&mut table, slab));
    for (i, w) in walkers.iter().enumerate() {
        let z = if i % 2 == 0 { -32.0 } else { 4.0 };
        table.call(
            "set_component",
            json!({ "id": w, "name": "NavAgent", "value": { "destination": [0.5 * i as f32, 0, z] } }),
        );
    }
    for _ in 0..25 {
        live(&mut table, &mut screens, 1.0);
    }
    for (i, w) in walkers.iter().enumerate() {
        let at = place(&mut table, *w);
        println!("PNJ {i} : {at}");
        let z = if i % 2 == 0 { -32.0 } else { 4.0 };
        assert!(
            (at.z - z).abs() < 1.5 && at.y.abs() < 0.3,
            "PNJ {i} coincé en {at}"
        );
    }
    same_for_all(&mut table, &screens);
}

/// La dalle tombe avec un joueur dessus et une voiture garée dessous : le joueur descend avec
/// elle et peut repartir, la voiture ne s'enfonce pas dans le sol et sort du tas.
#[test]
fn un_joueur_sur_le_toit_et_une_voiture_dessous() {
    let (mut table, mut screens) = start(2);
    // Les joueurs arrivent en (0, 0), sur la dalle qui se construit sous leurs pieds.
    live(&mut table, &mut screens, 1.0);
    let (posts, slab) = shelter(&mut table, "concrete", 0.2, [0.0, -8.0]);
    let car = table.call(
        "vehicle_spawn",
        json!({ "preset": "berline", "position": [0, 0, -8], "yaw": 0 }),
    );
    let car = id(&car);
    let on_top: Vec<u32> = screens.iter().map(|s| s.net.player().unwrap()).collect();
    let world = &mut table.game.engine.world;
    let mut query = world.query::<(&EntityId, &se_net::NetId)>();
    let rider = query
        .iter(world)
        .find(|(_, n)| n.0 == on_top[0])
        .map(|(e, _)| *e)
        .unwrap();
    table.call(
        "set_component",
        json!({ "id": rider, "name": "Transform3d", "value": { "translation": [0.5, 3.1, -8] } }),
    );
    live(&mut table, &mut screens, 2.0);
    let high = spots(&mut table, &screens)[0];
    println!("sur le toit : {high}");
    assert!(high.y > 2.9, "le joueur n'est pas sur la dalle : {high}");
    for post in &posts {
        table.call("delete_entity", json!({ "id": post, "confirm": true }));
    }
    let mut lowest = f32::MAX;
    let mut peak = 0;
    for _ in 0..80 {
        peak = peak.max(live(&mut table, &mut screens, 0.1));
        lowest = lowest.min(spots(&mut table, &screens)[0].y);
    }
    let rest = spots(&mut table, &screens)[0];
    let parked = place(&mut table, car);
    println!("après : joueur {rest}, au plus bas {lowest}, voiture {parked}");
    assert!(down(&mut table, slab), "la dalle tient sans poteaux");
    assert!(lowest > -0.2, "le joueur passe sous le sol : {lowest}");
    assert!(rest.y < high.y - 0.5, "le joueur flotte en {rest}");
    assert!(parked.y.abs() < 0.8, "voiture en {parked}");
    screens[0].input = MoveInput::new(1, 0);
    table.call("vehicle_drive", json!({ "id": car, "throttle": 1 }));
    peak = peak.max(live(&mut table, &mut screens, 5.0));
    let gone = spots(&mut table, &screens)[0];
    let driven = place(&mut table, car);
    println!(
        "puis : joueur {gone}, voiture {driven}, {:.1} Ko/s",
        peak as f32 / 1024.0
    );
    assert!(gone.distance(rest) > 3.0, "joueur coincé en {gone}");
    assert!(driven.distance(parked) > 3.0, "voiture coincée en {driven}");
    assert!(peak < LIMIT);
}
