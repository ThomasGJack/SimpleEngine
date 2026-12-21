//! Validation de la phase 84 : **un joueur en casque et un joueur PC se voient et
//! échangent un objet sur le même serveur.**
//!
//! Vrai serveur 3D et deux vrais clients UDP (60 ms de latence par sens). Vera joue en VR
//! (casque simulé : tête, deux mains, poignées), Paul joue au clavier. Le serveur seul
//! décide des saisies (autorité) :
//!
//! 1. Vera serre la main droite sur une caisse : elle la tient, la caisse suit sa main ;
//! 2. elle la tend à Paul, qui appuie sur « use » : il la prend et la porte devant lui ;
//! 3. Vera tend la main ouverte puis serrée vers la caisse, Paul appuie sur « use » : il
//!    la lui donne ;
//! 4. Vera desserre la main : la caisse reste là où elle l'a lâchée.
//!
//! Chaque client voit l'autre joueur (avatar, et pour Paul la tête et les mains de Vera)
//! et la caisse passer de main en main.
//!
//! `cargo test -p se_xr --test vr_and_pc_exchange -- --nocapture`

#![allow(clippy::unwrap_used)]

use std::net::SocketAddr;
use std::time::{Duration, Instant};

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::Vec3;
use se_ecs::{ComponentRegistry, Transform3d};
use se_net::{
    ClientOptions, ClientState, LagSettings, NetClient, NetId, NetServer, Replicated,
    ReplicationRegistry, ServerConfig, from_plane,
};
use se_xr::{
    Grabbable, Hand, Held, HoldSlot, SimulatedHeadset, XR_REPLICATED, XrClient, XrDevice, XrEvent,
    XrRig, XrServer, XrSettings, carry_position, register_xr_components, send_use,
};

struct Server {
    net: NetServer,
    xr: XrServer,
    world: World,
    registry: ComponentRegistry,
    accumulator: Duration,
    last: Instant,
    events: Vec<XrEvent>,
}

impl Server {
    fn addr(&self) -> SocketAddr {
        self.net.local_addr().unwrap()
    }

    fn avatar(&mut self, net_id: u32) -> Entity {
        let mut q = self.world.query::<(Entity, &NetId)>();
        q.iter(&self.world)
            .find(|(_, id)| id.0 == net_id)
            .unwrap()
            .0
    }
}

struct Vr {
    net: NetClient,
    xr: XrClient,
    headset: SimulatedHeadset,
}

fn client(addr: SocketAddr, name: &str) -> NetClient {
    let mut options = ClientOptions::new(addr, name);
    options.lag = LagSettings {
        latency: Duration::from_millis(60),
        jitter: Duration::ZERO,
        loss: 0.0,
    };
    NetClient::connect(options).unwrap()
}

fn shown(client: &NetClient, id: u32) -> Option<Vec3> {
    let pose = client.display_pose(id)?;
    Some(from_plane(&Transform3d::IDENTITY, &pose.transform, pose.height).translation)
}

/// Une image (~8 ms) : serveur à 20 Hz (VR au pas fixe), clients à chaque image ; Vera
/// envoie ses poses à chaque tick serveur.
fn frame(s: &mut Server, vera: &mut Vr, paul: &mut NetClient) {
    std::thread::sleep(Duration::from_millis(8));
    let now = Instant::now();
    let dt = now - s.last;
    s.last = now;
    s.net.receive(dt, &mut s.world);
    s.accumulator += dt;
    let step = Duration::from_millis(50);
    let mut ticked = false;
    while s.accumulator >= step {
        s.accumulator -= step;
        s.net.apply_inputs(&mut s.world, step.as_secs_f32());
        s.xr.tick(&mut s.net, &mut s.world);
        s.events.extend(s.xr.drain_events());
        s.net.assign_net_ids(&mut s.world);
        s.net.send(&mut s.world, &s.registry);
        ticked = true;
    }
    let avatar = vera
        .net
        .player()
        .and_then(|id| shown(&vera.net, id))
        .unwrap_or_default();
    let image = vera.headset.poll().unwrap();
    let update = vera
        .xr
        .update(&image, None, avatar, &|_, _| 0.0, dt.as_secs_f32());
    vera.net.update(dt, update.movement);
    if ticked {
        vera.xr.send(&mut vera.net, &update);
    }
    paul.update(dt, se_net::MoveInput::default());
}

/// Fait tourner jusqu'à ce que `done` soit vrai (5 s au plus).
fn until(
    s: &mut Server,
    vera: &mut Vr,
    paul: &mut NetClient,
    what: &str,
    mut done: impl FnMut(&mut Server, &mut Vr, &mut NetClient) -> bool,
) {
    let start = Instant::now();
    while !done(s, vera, paul) {
        frame(s, vera, paul);
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "jamais arrivé : {what}"
        );
    }
}

fn held(s: &Server, crate_: Entity) -> Option<Held> {
    s.world.get::<Held>(crate_).copied()
}

#[test]
fn vr_player_and_pc_player_see_each_other_and_exchange_an_object() {
    let config = ServerConfig {
        bind: [127, 0, 0, 1].into(),
        port: 0,
        player_model: Some("models/avatar.glb".into()),
        ..ServerConfig::default()
    };
    let mut registry = ComponentRegistry::with_base_components();
    register_xr_components(&mut registry).unwrap();
    let mut replication = ReplicationRegistry::base();
    for name in XR_REPLICATED {
        replication.add(name, &registry).unwrap();
    }
    let mut s = Server {
        net: NetServer::bind(&config, replication).unwrap(),
        xr: XrServer::default(),
        world: World::new(),
        registry,
        accumulator: Duration::ZERO,
        last: Instant::now(),
        events: Vec::new(),
    };
    let crate_ = s
        .world
        .spawn((
            Replicated,
            Transform3d::from_xyz(0.2, 1.15, -0.4),
            Grabbable::default(),
        ))
        .id();
    let mut vera = Vr {
        net: client(s.addr(), "Vera"),
        xr: XrClient::new(XrSettings::default()),
        headset: SimulatedHeadset::standing(1.75),
    };
    let mut paul = client(s.addr(), "Paul");
    until(&mut s, &mut vera, &mut paul, "connexion", |_, v, p| {
        [&v.net, p]
            .iter()
            .all(|c| c.state() == &ClientState::Connected && c.entities().len() >= 3)
    });
    let (id_v, id_p) = (vera.net.player().unwrap(), paul.player().unwrap());
    // Placement : Vera à l'origine, Paul 1,6 m devant elle, tourné vers elle.
    let (av, ap) = (s.avatar(id_v), s.avatar(id_p));
    s.world
        .entity_mut(av)
        .insert(Transform3d::from_xyz(0.0, 0.0, 0.0));
    let mut paul_pose = Transform3d::from_xyz(0.0, 0.0, -1.6);
    paul_pose.rotation.y = 180.0;
    s.world.entity_mut(ap).insert(paul_pose);
    let crate_id = {
        until(
            &mut s,
            &mut vera,
            &mut paul,
            "identifiant de la caisse",
            |s, _, _| s.world.get::<NetId>(crate_).is_some(),
        );
        s.world.get::<NetId>(crate_).unwrap().0
    };

    // Les deux joueurs se voient ; Paul voit la tête et les mains de Vera.
    until(
        &mut s,
        &mut vera,
        &mut paul,
        "les joueurs se voient",
        |_, v, p| {
            let vera_seen = p
                .entities()
                .get(&id_v)
                .is_some_and(|e| e.components.contains_key("XrRig"));
            let paul_seen =
                shown(&v.net, id_p).is_some_and(|q| q.distance(Vec3::new(0.0, 0.0, -1.6)) < 0.1);
            vera_seen && paul_seen && shown(p, id_v).is_some_and(|q| q.length() < 0.1)
        },
    );
    let rig: XrRig =
        serde_json::from_value(paul.entities()[&id_v].components["XrRig"].clone()).unwrap();
    assert!(
        (rig.head.position.y - 1.65).abs() < 0.05,
        "tête de Vera vue par Paul : {:?}",
        rig.head
    );
    println!(
        "Paul voit Vera : tête à {:.2} m, mains {:?}",
        rig.head.position.y,
        rig.hands.map(|h| h.position)
    );

    // 1. Vera serre la main droite sur la caisse.
    vera.headset.hand_mut(Hand::Right).grip = 1.0;
    until(
        &mut s,
        &mut vera,
        &mut paul,
        "Vera prend la caisse",
        |s, _, _| {
            held(s, crate_)
                .is_some_and(|h| h.holder == id_v && h.slot == HoldSlot::Hand(Hand::Right))
        },
    );
    // 2. Elle la tend vers Paul : la caisse suit sa main, chez le serveur et chez Paul.
    vera.headset.hand_mut(Hand::Right).pose.position = Vec3::new(0.15, 1.2, -0.85);
    until(
        &mut s,
        &mut vera,
        &mut paul,
        "la caisse suit la main de Vera",
        |s, _, p| {
            let at = s.world.get::<Transform3d>(crate_).unwrap().translation;
            at.distance(Vec3::new(0.15, 1.2, -0.85)) < 0.01
                && shown(p, crate_id).is_some_and(|q| q.distance(at) < 0.05)
        },
    );
    assert!(send_use(&mut paul, 1));
    until(
        &mut s,
        &mut vera,
        &mut paul,
        "Paul prend la caisse",
        |s, _, _| held(s, crate_).is_some_and(|h| h.holder == id_p && h.slot == HoldSlot::Carry),
    );
    vera.headset.hand_mut(Hand::Right).grip = 0.0;
    let carry = carry_position(Vec3::new(0.0, 0.0, -1.6), 180.0);
    until(
        &mut s,
        &mut vera,
        &mut paul,
        "Vera voit la caisse portée par Paul",
        |s, v, _| {
            let at = s.world.get::<Transform3d>(crate_).unwrap().translation;
            at.distance(carry) < 0.01
                && shown(&v.net, crate_id).is_some_and(|q| q.distance(carry) < 0.05)
        },
    );
    println!("Paul porte la caisse à {carry} (vue par Vera)");

    // 3. Vera serre la main loin de la caisse puis la tend ; Paul la lui donne.
    vera.headset.hand_mut(Hand::Right).pose.position = Vec3::new(0.2, 1.0, -0.2);
    for _ in 0..15 {
        frame(&mut s, &mut vera, &mut paul);
    }
    vera.headset.hand_mut(Hand::Right).grip = 1.0;
    for _ in 0..15 {
        frame(&mut s, &mut vera, &mut paul);
    }
    assert_eq!(
        held(&s, crate_).map(|h| h.holder),
        Some(id_p),
        "main serrée trop loin : rien ne change"
    );
    vera.headset.hand_mut(Hand::Right).pose.position = Vec3::new(0.1, 1.0, -0.35);
    for _ in 0..15 {
        frame(&mut s, &mut vera, &mut paul);
    }
    assert!(send_use(&mut paul, 2));
    until(
        &mut s,
        &mut vera,
        &mut paul,
        "Paul donne la caisse à Vera",
        |s, _, _| {
            held(s, crate_)
                .is_some_and(|h| h.holder == id_v && h.slot == HoldSlot::Hand(Hand::Right))
        },
    );
    until(
        &mut s,
        &mut vera,
        &mut paul,
        "Paul voit la caisse dans la main de Vera",
        |s, _, p| {
            let at = s.world.get::<Transform3d>(crate_).unwrap().translation;
            at.distance(Vec3::new(0.1, 1.0, -0.35)) < 0.01
                && shown(p, crate_id).is_some_and(|q| q.distance(at) < 0.05)
                && p.entities()[&crate_id]
                    .components
                    .get("Held")
                    .is_some_and(|h| h["holder"] == id_v)
        },
    );

    // 4. Vera desserre la main : la caisse reste là.
    vera.headset.hand_mut(Hand::Right).grip = 0.0;
    until(
        &mut s,
        &mut vera,
        &mut paul,
        "Vera lâche la caisse",
        |s, _, _| held(s, crate_).is_none(),
    );
    let dropped = s.world.get::<Transform3d>(crate_).unwrap().translation;
    assert!(dropped.distance(Vec3::new(0.1, 1.0, -0.35)) < 0.01);

    // Journal du serveur : prise, don, don en retour, lâcher ; rien de refusé.
    let summary: Vec<String> = s
        .events
        .iter()
        .map(|e| match e {
            XrEvent::Grabbed {
                holder, slot, from, ..
            } => format!("{holder} prend ({slot:?}) de {from:?}"),
            XrEvent::Released { holder, .. } => format!("{holder} lâche"),
            other => format!("{other:?}"),
        })
        .collect();
    println!("décisions du serveur : {summary:?}");
    let grabs: Vec<(u32, Option<u32>)> = s
        .events
        .iter()
        .filter_map(|e| match e {
            XrEvent::Grabbed { holder, from, .. } => Some((*holder, *from)),
            _ => None,
        })
        .collect();
    assert_eq!(
        grabs,
        vec![(id_v, None), (id_p, Some(id_v)), (id_v, Some(id_p))]
    );
    assert!(
        !s.events
            .iter()
            .any(|e| matches!(e, XrEvent::Rejected { .. })),
        "{summary:?}"
    );
}
