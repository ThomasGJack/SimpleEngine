//! Validation de la phase 141 (actions instantanées) : deux vrais clients UDP à **150 ms
//! d'aller-retour** (75 ms dans chaque sens) ouvrent une porte, ramassent un objet et en
//! portent un autre.
//!
//! Critères : le geste se voit **dès l'image suivante** ; le serveur confirme ; un refus
//! ramène l'affichage sans saut ; un objet n'est jamais pris deux fois ; les gestes
//! impossibles sont signalés à l'anti-triche.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use client::net_game::{NetOptions, NetSession};
use glam::Vec3;
use se_action::{Action, Outcome, Pickup, ShotState};
use se_combat::{Health, Weapon};
use se_ecs::entity::Entity;
use se_ecs::{Model3d, Transform3d};
use se_gameplay::{GameData, Inventory, ItemDef};
use se_nav::NavDoor;
use se_net::{BodyPart, MoveInput, NetId, Replicated, ServerConfig};
use se_xr::{Grabbable, Held};
use server::GameServer;

/// Un joueur : la session du vrai client (réseau, monde affiché, actions), sans fenêtre.
struct Gamer {
    session: NetSession,
    last: Instant,
}

impl Gamer {
    fn join(game: &GameServer, name: &str) -> Self {
        let server = game.net.local_addr().unwrap().to_string();
        let cache = std::env::temp_dir().join(format!("se_actions_{}_{name}", std::process::id()));
        let args = [
            "--connect",
            &server,
            "--name",
            name,
            "--latency-ms",
            "75",
            "--jitter-ms",
            "5",
            "--headless",
            "--resource-cache",
            cache.to_str().unwrap(),
        ];
        let options = NetOptions::parse(args.map(str::to_owned)).unwrap();
        Self {
            session: NetSession::new(options).unwrap(),
            last: Instant::now(),
        }
    }

    fn frame(&mut self, input: MoveInput) {
        let now = Instant::now();
        self.session.advance(now - self.last, input);
        self.last = now;
    }

    fn transform(&self, id: u32) -> Option<Transform3d> {
        let entity = self.session.net.mirror_entity(id)?;
        self.session
            .engine
            .world
            .get::<Transform3d>(entity)
            .copied()
    }

    fn id(&self) -> u32 {
        self.session.net.player().unwrap()
    }

    fn inventory(&self, item: &str) -> u64 {
        self.session
            .actions
            .inventory()
            .map_or(0, |i| i.count(item))
    }

    fn outcomes(&self) -> Vec<Outcome> {
        self.session.actions.outcomes().cloned().collect()
    }

    fn perform(&mut self, action: Action) {
        let s = &mut self.session;
        assert!(s.actions.perform(&mut s.net, &mut s.engine.world, action));
    }

    fn interact(&mut self) -> Option<Action> {
        let s = &mut self.session;
        s.actions.interact(&mut s.net, &mut s.engine.world)
    }
}

struct Stage {
    game: GameServer,
    players: Vec<Gamer>,
}

impl Stage {
    fn new(names: &[&str]) -> Self {
        let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let mut config = ServerConfig::load(assets.join("immersion.seserver")).unwrap();
        config.bind = [127, 0, 0, 1].into();
        config.port = 0;
        config.scene = None;
        let mut game = GameServer::new(&config).unwrap();
        // Sans scène, le serveur cherche les modèles dans `./assets`.
        game.engine
            .world
            .insert_resource(se_anim::AnimAssets::new(&assets));
        let bread: ItemDef =
            serde_json::from_value(serde_json::json!({"id": "pain", "name": "Pain"})).unwrap();
        let mut data = game
            .engine
            .world
            .get_resource_or_insert_with(GameData::default);
        std::sync::Arc::make_mut(&mut data.items).insert("pain".to_owned(), bread);
        let players = names.iter().map(|n| Gamer::join(&game, n)).collect();
        let mut stage = Self { game, players };
        let begin = Instant::now();
        while stage.players.iter().any(|p| {
            let net = &p.session.net;
            net.player()
                .is_none_or(|id| net.mirror_entity(id).is_none())
        }) {
            assert!(begin.elapsed() < Duration::from_secs(10), "connexion");
            stage.run(0.05, MoveInput::default());
        }
        stage.run(0.5, MoveInput::default());
        stage
    }

    /// Fait tourner serveur et clients (≈ 60 images par seconde).
    fn run(&mut self, seconds: f32, input: MoveInput) {
        let end = Instant::now() + Duration::from_secs_f32(seconds);
        let mut next = Instant::now();
        while Instant::now() < end {
            self.game.poll();
            if Instant::now() >= next {
                next += Duration::from_millis(16);
                for p in &mut self.players {
                    p.frame(input);
                }
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Pose une entité répliquée ; renvoie son identifiant réseau.
    fn place(&mut self, bundle: impl se_ecs::bundle::Bundle) -> (Entity, u32) {
        let entity = self.game.engine.world.spawn((bundle, Replicated)).id();
        self.run(0.6, MoveInput::default());
        let id = self.game.engine.world.get::<NetId>(entity).unwrap().0;
        for p in &self.players {
            assert!(
                p.session.net.mirror_entity(id).is_some(),
                "entité {id} non reçue"
            );
        }
        (entity, id)
    }

    /// Position au serveur du joueur `i`.
    fn stand(&self, i: usize) -> Vec3 {
        let id = self.players[i].id();
        let entity = self.game.net.entity_of(id).unwrap();
        let world = &self.game.engine.world;
        world.get::<Transform3d>(entity).unwrap().translation
    }

    fn door(&self, entity: Entity) -> NavDoor {
        *self.game.engine.world.get::<NavDoor>(entity).unwrap()
    }
}

fn model(at: Vec3) -> (Model3d, Transform3d) {
    (
        Model3d::new("@cube"),
        Transform3d::from_xyz(at.x, at.y, at.z),
    )
}

#[test]
fn door_moves_on_the_next_frame_and_the_server_confirms() {
    let mut s = Stage::new(&["Ana"]);
    let front = s.stand(0) + Vec3::new(0.0, 1.05, -1.5);
    let (door, id) = s.place((model(front), NavDoor::default()));
    let closed = s.players[0].transform(id).unwrap().translation;

    // La porte part à l'image suivante, bien avant que le serveur soit au courant.
    assert_eq!(
        s.players[0].interact(),
        Some(Action::Door {
            target: id,
            open: true
        })
    );
    std::thread::sleep(Duration::from_millis(16));
    s.players[0].frame(MoveInput::default());
    let moved = s.players[0].transform(id).unwrap().translation;
    assert!(moved.distance(closed) > 0.01, "image suivante : {moved}");
    assert_eq!(s.door(door).open, 0.0, "le serveur ne sait encore rien");

    // Elle avance sans jamais reculer, jusqu'au bout, et y reste.
    let mut before = moved.distance(closed);
    let begin = Instant::now();
    while begin.elapsed() < Duration::from_millis(2500) {
        s.run(0.016, MoveInput::default());
        let now = s.players[0].transform(id).unwrap().translation;
        let now = now.distance(closed);
        assert!(now >= before - 0.02, "la porte recule : {before} → {now}");
        before = now;
    }
    assert_eq!(s.door(door).open, 1.0);
    assert!((before - 0.95).abs() < 0.01, "{before}");
    let outcomes = s.players[0].outcomes();
    let [
        Outcome {
            after,
            reason: None,
            ..
        },
    ] = outcomes.as_slice()
    else {
        panic!("{outcomes:?}");
    };
    println!("porte confirmée après {:.0} ms", after * 1000.0);
    assert!((0.12..0.5).contains(after), "{after}");

    // Refermée par le joueur, sans attendre la minuterie des PNJ.
    assert_eq!(
        s.players[0].interact(),
        Some(Action::Door {
            target: id,
            open: false
        })
    );
    s.run(1.5, MoveInput::default());
    assert_eq!(s.door(door).open, 0.0);
    assert!(
        s.players[0]
            .transform(id)
            .unwrap()
            .translation
            .distance(closed)
            < 0.01
    );

    // Verrouillée au dernier moment : le geste part, puis la porte revient doucement.
    s.players[0].perform(Action::Door {
        target: id,
        open: true,
    });
    s.game.engine.world.get_mut::<NavDoor>(door).unwrap().locked = true;
    let mut path = Vec::new();
    for _ in 0..60 {
        s.run(0.016, MoveInput::default());
        let p = s.players[0].transform(id).unwrap().translation;
        path.push(p.distance(closed));
    }
    let top = path.iter().copied().fold(0.0, f32::max);
    assert!(top > 0.1, "la porte devait partir : {top}");
    assert!(
        path.last().unwrap() < &0.01,
        "elle devait revenir : {path:?}"
    );
    let jump = path
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0, f32::max);
    assert!(jump < 0.12, "saut de {jump} m");
    let last = s.players[0].outcomes().pop().unwrap();
    assert!(last.refused("verrouillée"), "{last:?}");
}

#[test]
fn one_object_two_hands_and_no_copy() {
    let mut s = Stage::new(&["Ana", "Bob"]);
    let between = (s.stand(0) + s.stand(1)) * 0.5 + Vec3::Y * 0.8;
    let bread = Pickup {
        item: "pain".to_owned(),
        count: 2,
        reach: 10.0,
    };
    let (_, id) = s.place((model(between), bread));

    // Les deux joueurs le prennent dans la même image : chacun le voit disparaître tout de suite.
    for p in &mut s.players {
        assert_eq!(p.interact(), Some(Action::Take { target: id }));
        p.frame(MoveInput::default());
        assert_eq!(p.transform(id).unwrap().scale, Vec3::ZERO);
        assert_eq!(p.inventory("pain"), 2);
        assert_eq!(p.interact(), None, "déjà pris");
    }
    s.run(1.0, MoveInput::default());

    // Un seul l'a vraiment.
    let shown: Vec<u64> = s.players.iter().map(|p| p.inventory("pain")).collect();
    assert_eq!(shown.iter().sum::<u64>(), 2, "{shown:?}");
    let world = &mut s.game.engine.world;
    let owned: u64 = world
        .query::<&Inventory>()
        .iter(world)
        .map(|i| i.count("pain"))
        .sum();
    assert_eq!(owned, 2);
    let refused = s
        .players
        .iter()
        .flat_map(Gamer::outcomes)
        .filter(|o| o.refused("introuvable"))
        .count();
    assert_eq!(refused, 1);
    assert!(
        s.players
            .iter()
            .all(|p| p.session.net.mirror_entity(id).is_none())
    );
}

/// Une caisse à la fois saisissable et ramassable, dans les bras d'Ana : Bob ne peut pas la
/// mettre dans son sac. Ana, si.
#[test]
fn an_object_in_someone_s_arms_cannot_be_pocketed_by_another() {
    let mut s = Stage::new(&["Ana", "Bob"]);
    let between = (s.stand(0) + s.stand(1)) * 0.5 + Vec3::Y * 0.8;
    let bread = Pickup {
        item: "pain".to_owned(),
        count: 1,
        reach: 10.0,
    };
    let grab = Grabbable { reach: 10.0 };
    let (crate_, id) = s.place((model(between), bread, grab));
    s.players[0].perform(Action::Grab { target: id });
    s.run(1.0, MoveInput::default());
    assert!(s.game.engine.world.get::<Held>(crate_).is_some());

    // Le jeu ne le propose pas ; un client modifié qui insiste est refusé.
    assert_eq!(s.players[1].interact(), None);
    s.players[1].perform(Action::Take { target: id });
    s.run(1.0, MoveInput::default());
    assert!(
        s.players[1]
            .outcomes()
            .iter()
            .any(|o| o.refused("déjà porté"))
    );
    assert_eq!(s.players[1].inventory("pain"), 0);
    assert!(s.game.engine.world.get::<Held>(crate_).is_some());

    s.players[0].perform(Action::Take { target: id });
    s.run(1.0, MoveInput::default());
    assert_eq!(s.players[0].inventory("pain"), 1);
    // Ses bras sont libres.
    let ana = s.players[0].id();
    assert!(se_xr::XrServer::carried(&mut s.game.engine.world, ana).is_none());
    assert_eq!(s.players[0].interact(), None);
}

/// Un objet lourd porté quelques secondes puis lâché tombe de la hauteur des bras, sans
/// l'élan d'une chute qu'il n'a pas faite. Celui d'un mort tombe aussi, et un autre peut le
/// prendre.
#[test]
fn a_heavy_object_falls_gently_and_leaves_dead_hands() {
    use se_physics::{Collider3d, ColliderShape3d, RigidBody3d};
    let mut s = Stage::new(&["Ana", "Bob"]);
    let half = Vec3::splat(0.2);
    let collider = Collider3d::new(ColliderShape3d::Box { half_extents: half });
    let ground = Vec3::new(s.stand(0).x, s.stand(0).y - 0.5, s.stand(0).z);
    let slab = Collider3d::new(ColliderShape3d::Box {
        half_extents: Vec3::new(20.0, 0.5, 20.0),
    });
    s.place((
        model(ground),
        RigidBody3d::new(se_physics::BodyKind::Fixed),
        slab,
    ));
    let grab = Grabbable { reach: 10.0 };
    let front = s.stand(0) + Vec3::new(0.0, 0.5, -1.0);
    let body = RigidBody3d::new(se_physics::BodyKind::Dynamic);
    let (crate_, id) = s.place((model(front), grab, body, collider));
    let height = |s: &Stage| {
        let t = s.game.engine.world.get::<Transform3d>(crate_).unwrap();
        t.translation.y
    };
    s.players[0].perform(Action::Grab { target: id });
    s.run(4.0, MoveInput::default());
    assert!(s.game.engine.world.get::<Held>(crate_).is_some());
    let floor = s.stand(0).y;
    let from = height(&s);
    s.players[0].perform(Action::Drop {});
    let (mut last, mut last_at) = (from, Instant::now());
    let mut fastest = 0.0_f32;
    for _ in 0..40 {
        s.run(0.05, MoveInput::default());
        let now = height(&s);
        if now < last {
            fastest = fastest.max((last - now) / last_at.elapsed().as_secs_f32());
            (last, last_at) = (now, Instant::now());
        }
    }
    println!("lâché à {from:.2} m, posé à {last:.2} m, sol {floor:.2} m, {fastest:.1} m/s");
    assert!(last > floor, "passé à travers le sol : {last}");
    assert!(fastest < 9.0, "tombe trop vite : {fastest} m/s");

    s.players[0].perform(Action::Grab { target: id });
    s.run(0.6, MoveInput::default());
    let ana = s.game.net.entity_of(s.players[0].id()).unwrap();
    let world = &mut s.game.engine.world;
    assert!(world.get::<Held>(crate_).is_some());
    world.entity_mut(ana).insert(Health {
        current: 0.0,
        max: 100.0,
    });
    s.run(0.6, MoveInput::default());
    assert!(
        s.game.engine.world.get::<Held>(crate_).is_none(),
        "resté dans les bras d'un mort"
    );
    s.players[1].perform(Action::Grab { target: id });
    s.run(0.6, MoveInput::default());
    let held = s.game.engine.world.get::<Held>(crate_).unwrap();
    assert_eq!(held.holder, s.players[1].id());
}

#[test]
fn carried_object_follows_without_delay_and_stays_where_it_is_dropped() {
    let mut s = Stage::new(&["Ana"]);
    let front = s.stand(0) + Vec3::new(0.3, 0.5, -1.0);
    let (crate_, id) = s.place((model(front), Grabbable::default()));
    assert_eq!(s.players[0].interact(), Some(Action::Grab { target: id }));
    s.players[0].frame(MoveInput::default());

    // Dans les bras dès l'image suivante, puis à chaque pas.
    let walk = MoveInput::new(1, 0);
    for _ in 0..80 {
        s.run(0.016, walk);
        let p = &s.players[0];
        let me = p.transform(p.id()).unwrap();
        let at = p.transform(id).unwrap().translation;
        let expected = se_xr::carry_position(me.translation, me.rotation.y);
        assert!(at.distance(expected) < 1e-3, "{at} / {expected}");
    }
    assert!(s.game.engine.world.get::<Held>(crate_).is_some());

    // Lâché en marchant : il ne saute pas quand le serveur répond.
    assert_eq!(s.players[0].interact(), Some(Action::Drop {}));
    let mut before = s.players[0].transform(id).unwrap().translation;
    for _ in 0..60 {
        s.run(0.016, MoveInput::default());
        let now = s.players[0].transform(id).unwrap().translation;
        assert!(now.distance(before) < 0.12, "{before} → {now}");
        before = now;
    }
    let world = &s.game.engine.world;
    assert!(world.get::<Held>(crate_).is_none());
    let real = world.get::<Transform3d>(crate_).unwrap().translation;
    assert!(real.distance(before) < 0.05, "{real} / {before}");
}

/// L'accord du serveur part tout de suite, le composant `Held` seulement à la comparaison
/// suivante : quel que soit l'instant du geste, l'objet ne retourne pas au sol entre les deux.
#[test]
fn an_object_never_leaves_the_arms_while_the_server_catches_up() {
    let mut s = Stage::new(&["Ana"]);
    let front = s.stand(0) + Vec3::new(0.3, 0.5, -1.0);
    let (_, id) = s.place((model(front), Grabbable::default()));
    for round in 0..12 {
        s.players[0].perform(Action::Grab { target: id });
        for image in 0..50 {
            s.run(0.016, MoveInput::default());
            let p = &s.players[0];
            let me = p.transform(p.id()).unwrap();
            let at = p.transform(id).unwrap().translation;
            let expected = se_xr::carry_position(me.translation, me.rotation.y);
            assert!(
                at.distance(expected) < 1e-3,
                "prise {round}, image {image} : {at} / {expected}"
            );
        }
        s.players[0].perform(Action::Drop {});
        // Décale la prise suivante par rapport aux ticks du serveur.
        s.run(0.61 + 0.05 * (round % 4) as f32, MoveInput::default());
    }
}

#[test]
fn impossible_gestures_are_refused_and_reported() {
    let mut s = Stage::new(&["Tricheur", "Ana"]);
    let far = s.stand(0) + Vec3::new(30.0, 1.05, 0.0);
    let (door, id) = s.place((model(far), NavDoor::default()));
    // L'honnête joueur n'a rien à portée : rien ne part.
    assert_eq!(s.players[1].interact(), None);
    for _ in 0..7 {
        s.players[0].perform(Action::Door {
            target: id,
            open: true,
        });
        s.run(0.15, MoveInput::default());
    }
    s.run(0.5, MoveInput::default());
    assert_eq!(s.door(door).open, 0.0);
    let outcomes = s.players[0].outcomes();
    assert!(
        outcomes.iter().all(|o| o.refused("hors de portée")),
        "{outcomes:?}"
    );
    let guard = &s.game.admin.guard;
    let found = guard.detections(Some("Tricheur"));
    assert_eq!(found[0].kind.name(), "impossible_action", "{found:?}");
    assert!(guard.detections(Some("Ana")).is_empty());
}

/// Ana, armée, vise une partie du corps de Bob telle qu'elle la voit et tire à chaque fois que
/// son arme est prête. Renvoie les tirs jugés : partie affichée tout de suite, puis décision.
fn shoot(s: &mut Stage, seconds: f32, part: BodyPart, walk: bool) -> Vec<se_action::ShotView> {
    let bob = s.players[1].id();
    let begin = Instant::now();
    let mut shots: std::collections::BTreeMap<u32, se_action::ShotView> = Default::default();
    while begin.elapsed().as_secs_f32() < seconds {
        s.game.poll();
        let t = begin.elapsed().as_secs_f32();
        let step = if ((t / 0.8) as u32).is_multiple_of(2) {
            1
        } else {
            -1
        };
        let input = MoveInput::new(if walk { step } else { 0 }, 0);
        s.players[0].frame(MoveInput::default());
        s.players[1].frame(input);
        let ana = &mut s.players[0].session;
        let target = ana.net.mirror_entity(bob).unwrap();
        let world = &mut ana.engine.world;
        let shown = *world.get::<Transform3d>(target).unwrap();
        let at = se_combat::BodyAt {
            position: shown.translation,
            yaw: shown.rotation.y,
            clip: None,
            back: 0.0,
        };
        let zone = se_combat::body_zones(world, target, &at)
            .into_iter()
            .rfind(|z| z.part == part)
            .unwrap();
        let before = world.query::<&se_ecs::PointLight>().iter(world).count();
        if t < seconds - 0.6
            && ana
                .actions
                .fire(&mut ana.net, world, (zone.a + zone.b) * 0.5)
                .is_ok()
        {
            // La lumière du tir est dans le monde affiché avant même l'image suivante.
            assert!(world.query::<&se_ecs::PointLight>().iter(world).count() > before);
        }
        for shot in ana.actions.shots().filter(|s| s.age < t) {
            shots.insert(shot.seq, shot.clone());
        }
        std::thread::sleep(Duration::from_millis(6));
    }
    shots.into_values().collect()
}

#[test]
fn shots_hit_the_body_part_the_shooter_saw() {
    let mut s = Stage::new(&["Ana", "Bob"]);
    let (ana, bob) = (s.players[0].id(), s.players[1].id());
    let (ana, bob) = (
        s.game.net.entity_of(ana).unwrap(),
        s.game.net.entity_of(bob).unwrap(),
    );
    let world = &mut s.game.engine.world;
    world.entity_mut(ana).insert(Weapon::default());
    world.entity_mut(bob).insert(Health::full(1.0e6));
    // Bob à 10 m, face à Ana.
    let start = world.get::<Transform3d>(ana).unwrap().translation;
    world.get_mut::<Transform3d>(bob).unwrap().translation = start + Vec3::new(0.0, 0.0, -10.0);
    s.game.admin.guard.displace("Bob", (0.0, 10.0));
    s.run(1.0, MoveInput::default());

    for walk in [false, true] {
        for part in BodyPart::ALL {
            let shots = shoot(&mut s, 2.2, part, walk);
            assert!(shots.len() >= 5, "{} tirs", shots.len());
            let judged = shots.iter().filter(|s| s.event.is_some()).count();
            assert_eq!(judged, shots.len(), "tous jugés");
            let same = shots
                .iter()
                .filter(|s| {
                    let e = s.event.as_ref().unwrap();
                    s.state == ShotState::Hit
                        && s.predicted.map(|p| p.1) == e.part
                        && s.predicted.map(|p| p.0) == e.target
                })
                .count();
            let wait = shots
                .iter()
                .filter_map(|s| s.confirmed_after)
                .fold(0.0, f32::max);
            println!(
                "{part:?}, marche {walk} : {same}/{} identiques, réponse en {:.0} ms au plus",
                shots.len(),
                wait * 1000.0
            );
            let mut gaps = Vec::new();
            for s in &shots {
                let e = s.event.as_ref().unwrap();
                let Some(point) = e.point else {
                    panic!(
                        "{part:?} : tir refusé, {e:?}, réponse {:?} s",
                        s.confirmed_after
                    );
                };
                let gap = s.to - Vec3::from(point);
                gaps.push(gap.truncate().length());
                if s.predicted.map(|p| p.1) != e.part {
                    println!(
                        "  prévu {:?}, jugé {:?} ({:?}), écart {gap}",
                        s.predicted, e.part, e.reason
                    );
                }
            }
            gaps.sort_by(f32::total_cmp);
            println!(
                "  écart médian {:.3} m, max {:.3} m",
                gaps[gaps.len() / 2],
                gaps[gaps.len() - 1]
            );
            // Le serveur juge sur le corps que la joueuse a vu : même partie, même point.
            assert_eq!(same, shots.len(), "{part:?}");
            assert!(gaps.iter().all(|g| *g < 0.01), "{part:?} : {gaps:?}");
        }
    }
    let weapon = *s.game.engine.world.get::<Weapon>(ana).unwrap();
    let shown = {
        let p = &s.players[0].session;
        p.actions.weapon(&p.net, &p.engine.world).unwrap()
    };
    assert_eq!(shown.ammo, weapon.ammo);
    assert!(s.game.admin.guard.detections(None).is_empty());
}

#[test]
fn a_forged_shot_is_refused_and_reported() {
    let mut s = Stage::new(&["Tricheur", "Ana"]);
    let id = s.players[0].id();
    let shooter = s.game.net.entity_of(id).unwrap();
    s.game
        .engine
        .world
        .entity_mut(shooter)
        .insert(Weapon::default());
    // Un tir « vu » dans le futur : aucun client honnête ne l'envoie.
    for _ in 0..7 {
        let future = f64::from(s.game.net.tick()) + 40.0;
        s.players[0]
            .session
            .net
            .fire_at_tick(glam::Vec2::new(0.0, 5.0), future);
        s.run(0.3, MoveInput::default());
    }
    s.run(0.5, MoveInput::default());
    assert_eq!(s.game.combat.stats().hits, 0);
    let guard = &s.game.admin.guard;
    let found = guard.detections(Some("Tricheur"));
    assert_eq!(found[0].kind.name(), "impossible_action", "{found:?}");
    assert!(guard.detections(Some("Ana")).is_empty());
}

/// Phase 190 : à 150 ms d'aller-retour, Ana voit Bob marcher puis s'arrêter sur ses pieds, sans
/// qu'ils glissent, et lui aussi se voit bien marcher.
#[test]
fn feet_of_other_players_do_not_slide() {
    const IMAGE: Duration = Duration::from_millis(16);
    let mut s = Stage::new(&["Ana", "Bob"]);
    let bob = s.players[1].id();
    let mut films = [None, None];
    let begin = Instant::now();
    let mut next = begin;
    while begin.elapsed().as_secs_f32() < 5.0 {
        s.game.poll();
        std::thread::sleep(Duration::from_millis(1));
        if Instant::now() < next {
            continue;
        }
        next += IMAGE;
        let forward = i8::from(begin.elapsed().as_secs_f32() < 3.0);
        s.players[0].frame(MoveInput::default());
        s.players[1].frame(MoveInput::new(forward, 0));
        for (p, film) in s.players.iter().zip(&mut films) {
            let world = &p.session.engine.world;
            let e = p.session.net.mirror_entity(bob).unwrap();
            assert!(world.get::<se_anim::Stride>(e).is_some(), "foulée reçue");
            let pose = se_anim::evaluate_entity(world, e, 0.0, None).unwrap();
            let recorder = film.get_or_insert_with(|| {
                let sole = world
                    .resource::<se_anim::AnimAssets>()
                    .sole(&world.get::<Model3d>(e).unwrap().model);
                se_anim::gait::GaitRecorder::new(pose.skeleton.clone(), sole, IMAGE.as_secs_f32())
                    .unwrap()
            });
            let level = pose.root.w_axis.y;
            recorder.push(&pose.globals, pose.root, pose.origin, &|_| level);
        }
    }
    for (film, who) in films.into_iter().zip(["Ana", "Bob"]) {
        let r = film.unwrap().report().unwrap();
        println!("vu par {who} : {r:?}");
        assert!(r.footfalls.len() >= 4, "{who} : {r:?}");
        assert!(r.climb_m.abs() < 0.1, "{who} : debout à la fin");
        assert!(r.worst_slip_cm <= 1.0, "{who} : {r:?}");
    }
}
