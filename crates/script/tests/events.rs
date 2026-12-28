//! Validation phase 135 : événements, messages et minuteries des scripts, rangés dans l'ECS
//! et conservés quand le script est rechargé.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use glam::Vec3;
use se_command::{EntityId, Signal, Signals, entity_by_id};
use se_core::{Engine, ReplayOptions};
use se_ecs::{Transform, Transform3d};
use se_physics::{BodyKind, Collider, Collider3d, ColliderShape3d, RigidBody, RigidBody3d};
use se_script::{
    Data, GlobalScriptStates, LogLevel, Player, Script, ScriptHost, ScriptState, Zone,
    add_session_hooks, register_script_component, run_scripts,
};
use serde_json::json;

struct Rig {
    engine: Engine,
    dir: PathBuf,
}

impl Rig {
    fn new(name: &str, scripts: &[(&str, &str)]) -> Self {
        let dir = std::env::temp_dir().join(format!("se_events_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (file, source) in scripts {
            std::fs::write(dir.join(file), source).unwrap();
        }
        let mut engine = Engine::new(20.0).unwrap();
        register_script_component(&mut engine.registry).unwrap();
        se_physics::register_physics_components(&mut engine.registry).unwrap();
        se_physics::register_physics3d_components(&mut engine.registry).unwrap();
        let host = ScriptHost::new(&dir, engine.registry.clone()).unwrap();
        engine.world.insert_non_send(host);
        engine.add_fixed_systems(run_scripts);
        se_physics::add_physics_systems(&mut engine, se_physics::PhysicsConfig::default());
        se_physics::add_physics3d_systems(&mut engine, se_physics::Physics3dConfig::default());
        Self { engine, dir }
    }

    fn host<R>(&mut self, f: impl FnOnce(&mut ScriptHost) -> R) -> R {
        f(&mut self.engine.world.get_non_send_mut::<ScriptHost>().unwrap())
    }

    /// Réécrit un script et le recharge, comme le rechargement à chaud.
    fn reload(&mut self, file: &str, source: &str) {
        std::fs::write(self.dir.join(file), source).unwrap();
        self.host(|h| h.reload(file)).unwrap();
    }

    fn ticks(&mut self, n: usize) {
        for _ in 0..n {
            self.engine.tick();
        }
    }

    fn push(&mut self, signal: Signal) {
        self.engine
            .world
            .get_resource_or_insert_with(Signals::default)
            .push(signal);
    }

    /// `Data.seen` d'une entité : ce que les scripts de test y ont noté.
    fn seen(&mut self, id: u64) -> Vec<String> {
        let e = entity_by_id(&mut self.engine.world, EntityId(id)).unwrap();
        let data = self.engine.world.get::<Data>(e).unwrap();
        data.0.get("seen").map_or_else(Vec::new, |v| {
            serde_json::from_value(v.clone()).unwrap_or_default()
        })
    }

    fn state(&mut self, id: u64) -> ScriptState {
        let e = entity_by_id(&mut self.engine.world, EntityId(id)).unwrap();
        self.engine
            .world
            .get::<ScriptState>(e)
            .cloned()
            .unwrap_or_default()
    }

    fn errors(&mut self) -> Vec<String> {
        self.host(|h| {
            h.logs
                .entries()
                .filter(|l| l.level != LogLevel::Info)
                .map(|l| l.message.clone())
                .collect()
        })
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Début commun des scripts de test : `note(self, "texte")` ajoute à `Data.seen`.
const NOTE: &str = r#"
function note(id: number, text: string)
    local d = entity.get(id, "Data") or {}
    local seen = d.seen or {}
    table.insert(seen, text)
    entity.patch(id, "Data", { seen = seen })
end
"#;

fn with_note(source: &str) -> String {
    format!("{NOTE}{source}")
}

fn script_asset(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/scripts")
        .join(name);
    std::fs::read_to_string(path).unwrap()
}

#[test]
fn automatic_door_fits_in_ten_lines_and_survives_a_reload() {
    let door = script_asset("porte_auto.luau");
    let lines = door
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with("--"))
        .count();
    assert!(lines < 10, "{lines} lignes");

    let mut rig = Rig::new("door", &[("porte.luau", &door)]);
    let world = &mut rig.engine.world;
    world.spawn((
        EntityId(1),
        Script::new("porte.luau"),
        Transform3d::from_xyz(0.0, 1.5, 0.0),
        Zone {
            size: [4.0, 3.0, 4.0],
            center: Some([0.0, 1.5, 0.0]),
            ..Zone::default()
        },
        serde_json::from_value::<Data>(json!({ "open": [0, 4.5, 0], "closed": [0, 1.5, 0] }))
            .unwrap(),
    ));
    let hero = world
        .spawn((
            EntityId(2),
            Player::default(),
            Transform3d::from_xyz(9.0, 0.0, 0.0),
        ))
        .id();
    let height = |rig: &mut Rig| {
        let e = entity_by_id(&mut rig.engine.world, EntityId(1)).unwrap();
        rig.engine
            .world
            .get::<Transform3d>(e)
            .unwrap()
            .translation
            .y
    };
    let walk = |rig: &mut Rig, x: f32| {
        rig.engine
            .world
            .get_mut::<Transform3d>(hero)
            .unwrap()
            .translation
            .x = x;
    };
    rig.ticks(5);
    assert_eq!(height(&mut rig), 1.5, "fermée au départ");

    walk(&mut rig, 1.0);
    rig.ticks(1);
    assert_eq!(height(&mut rig), 4.5, "ouverte dès l'entrée");

    // Rechargement pendant que quelqu'un est dans la zone : la sortie est quand même vue.
    rig.reload("porte.luau", &format!("{door}\n-- modifié\n"));
    rig.ticks(3);
    walk(&mut rig, 9.0);
    rig.ticks(1);
    assert_eq!(rig.state(1).timers.len(), 1, "fermeture prévue");

    // Rechargement pendant l'attente : la minuterie continue, là où elle en était.
    rig.ticks(20);
    rig.reload("porte.luau", &format!("{door}\n-- encore modifié\n"));
    rig.ticks(19);
    assert_eq!(height(&mut rig), 4.5, "encore ouverte juste avant 2 s");
    rig.ticks(1);
    assert_eq!(height(&mut rig), 1.5, "refermée à 2 s pile");
    assert!(rig.state(1).timers.is_empty());
    assert_eq!(rig.errors(), Vec::<String>::new());
}

#[test]
fn timers_live_in_the_scene_and_carry_data() {
    let source = with_note(
        r#"
function on_start(self: number)
    timer.after(0.5, "ring", { word = "dring" })
    timer.every(0.2, "beat")
    local id = timer.after(0.1, "ring", { word = "annulé" })
    assert(timer.cancel(id) == 1)
    assert(math.abs(timer.remaining("ring") - 0.5) < 1e-6)
end
function ring(self: number, data) note(self, data.word) end
function beat(self: number) note(self, "tic") end
"#,
    );
    let mut rig = Rig::new("timers", &[("a.luau", &source)]);
    rig.engine
        .world
        .spawn((EntityId(1), Script::new("a.luau"), Data::default()));
    rig.ticks(8);
    assert_eq!(rig.seen(1), ["tic"], "0,2 s après la création");

    // Sauvegarde puis rechargement de la scène : l'attente reprend, `on_start` n'est pas rejoué.
    let e = entity_by_id(&mut rig.engine.world, EntityId(1)).unwrap();
    let saved = rig
        .engine
        .registry
        .serialize_entity(&rig.engine.world, e)
        .unwrap();
    assert!(saved["ScriptState"]["timers"][0]["remaining"].is_number());
    rig.engine.world.despawn(e);
    let registry = rig.engine.registry.clone();
    let mut copy = rig.engine.world.spawn(EntityId(1));
    for (name, value) in saved {
        registry.insert(&mut copy, &name, value).unwrap();
    }
    rig.ticks(3);
    assert_eq!(rig.seen(1), ["tic", "tic", "dring"]);
    rig.ticks(20);
    assert_eq!(rig.seen(1).iter().filter(|s| *s == "dring").count(), 1);
    assert_eq!(rig.errors(), Vec::<String>::new());
}

#[test]
fn messages_reach_one_or_all_subscribers() {
    let lamp = with_note(
        r#"
function on_start(self: number) message.on("lumière", "switch") end
function switch(self: number, data, from: number?)
    note(self, tostring(data.on) .. " de " .. tostring(from))
end
"#,
    );
    let button = r#"
function on_click(self: number, button: string, by: number?)
    if button == "left" then
        message.broadcast("lumière", { on = true })
    else
        message.send(2, "lumière", { on = false })
    end
end
"#;
    let mut rig = Rig::new(
        "messages",
        &[("lampe.luau", &lamp), ("bouton.luau", button)],
    );
    for id in [2, 3] {
        rig.engine
            .world
            .spawn((EntityId(id), Script::new("lampe.luau"), Data::default()));
    }
    rig.engine
        .world
        .spawn((EntityId(4), Script::new("bouton.luau")));
    rig.ticks(1);
    for button in ["left", "right"] {
        rig.push(Signal::Click {
            target: EntityId(4),
            button: button.into(),
            by: None,
        });
        rig.ticks(2);
    }
    assert_eq!(rig.seen(2), ["true de 4", "false de 4"]);
    assert_eq!(rig.seen(3), ["true de 4"]);
    // Rechargé, le script garde ses abonnements.
    rig.reload("lampe.luau", &lamp.replace(" de ", " <- "));
    rig.push(Signal::Click {
        target: EntityId(4),
        button: "left".into(),
        by: None,
    });
    rig.ticks(2);
    assert_eq!(rig.seen(3), ["true de 4", "true <- 4"]);
    assert_eq!(rig.errors(), Vec::<String>::new());
}

#[test]
fn contacts_start_and_end_in_2d_and_3d() {
    let source = with_note(
        r#"
function on_contact(self: number, other: number) note(self, "+" .. other) end
function on_contact_end(self: number, other: number) note(self, "-" .. other) end
"#,
    );
    let mut rig = Rig::new("contacts", &[("c.luau", &source)]);
    let world = &mut rig.engine.world;
    world.spawn((
        EntityId(1),
        Transform::from_xy(0.0, 0.0),
        Collider::cuboid(5.0, 0.5),
    ));
    world.spawn((
        EntityId(2),
        Script::new("c.luau"),
        Data::default(),
        Transform::from_xy(0.0, 1.5),
        RigidBody::dynamic(),
        Collider::circle(0.5),
    ));
    world.spawn((
        EntityId(3),
        Transform3d::from_xyz(0.0, 0.0, 0.0),
        Collider3d::new(ColliderShape3d::Box {
            half_extents: Vec3::new(5.0, 0.5, 5.0),
        }),
    ));
    world.spawn((
        EntityId(4),
        Script::new("c.luau"),
        Data::default(),
        Transform3d::from_xyz(0.0, 1.5, 0.0),
        RigidBody3d::new(BodyKind::Dynamic),
        Collider3d::new(ColliderShape3d::Sphere { radius: 0.5 }),
    ));
    rig.ticks(40);
    assert_eq!(rig.seen(2), ["+1"]);
    assert_eq!(rig.seen(4), ["+3"]);
    // Le sol disparaît : la fin de contact est signalée même si l'entité n'existe plus.
    for id in [1, 3] {
        let e = entity_by_id(&mut rig.engine.world, EntityId(id)).unwrap();
        rig.engine.world.despawn(e);
    }
    rig.ticks(3);
    assert_eq!(rig.seen(2), ["+1", "-1"]);
    assert_eq!(rig.seen(4), ["+3", "-3"]);
}

#[test]
fn global_scripts_get_players_and_keep_their_timers() {
    let source = r#"
function on_start() timer.every(1, "wave") end
function on_player_join(player: number, name: string) log.info("arrivée", player, name) end
function on_player_leave(player: number, name: string) log.info("départ", name) end
function wave() log.info("vague") end
"#;
    let mut rig = Rig::new("global", &[("jeu.luau", source)]);
    rig.host(|h| h.load_global("jeu.luau")).unwrap();
    rig.ticks(10);
    // `on_start` est rejoué à chaque rechargement d'un script global : pas de doublon, et
    // l'attente en cours n'est pas remise à zéro.
    rig.reload("jeu.luau", source);
    for joined in [true, false] {
        rig.push(Signal::Player {
            player: EntityId(9),
            name: "Ana".into(),
            joined,
        });
    }
    rig.ticks(11);
    let states = rig.engine.world.resource::<GlobalScriptStates>();
    assert_eq!(states.0["jeu.luau"].timers.len(), 1);
    let logs: Vec<String> = rig.host(|h| h.logs.entries().map(|l| l.message.clone()).collect());
    assert_eq!(
        logs,
        ["script rechargé", "arrivée 9 Ana", "départ Ana", "vague"]
    );
}

#[test]
fn unknown_functions_are_explained() {
    let source = r#"
local function close() end
function open(self: number) end
function on_start(self: number) timer.after(1, "close") end
"#;
    let mut rig = Rig::new("errors", &[("a.luau", source)]);
    rig.engine.world.spawn((EntityId(1), Script::new("a.luau")));
    rig.ticks(3);
    let errors = rig.errors();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].contains("« close » introuvable"), "{errors:?}");
    assert!(errors[0].contains("on_start, open"), "{errors:?}");
    // Corrigé puis rechargé : `on_start` est rappelé.
    let fixed = source.replace("local function close", "function close");
    rig.reload("a.luau", &fixed);
    rig.ticks(1);
    assert_eq!(rig.state(1).timers.len(), 1);
    // Fonction retirée pendant l'attente : une seule erreur, lisible.
    rig.reload("a.luau", "function on_start(self: number) end");
    rig.ticks(25);
    assert_eq!(rig.errors().len(), 2, "{:?}", rig.errors());
}

#[test]
fn a_new_script_starts_from_a_clean_state() {
    let mut rig = Rig::new(
        "swap",
        &[
            (
                "a.luau",
                "function on_start(self) timer.every(1, \"f\") end function f(self) end",
            ),
            ("b.luau", "function on_start(self) end"),
        ],
    );
    let e = rig
        .engine
        .world
        .spawn((EntityId(1), Script::new("a.luau")))
        .id();
    rig.ticks(1);
    assert_eq!(rig.state(1).timers.len(), 1);
    rig.engine.world.entity_mut(e).insert(Script::new("b.luau"));
    rig.ticks(1);
    assert_eq!(rig.state(1), ScriptState::new("b.luau"));
}

#[test]
fn signals_and_global_timers_are_replayed() {
    let lamp = with_note(
        r#"
function on_start(self: number)
    message.on("allume", "lit")
end
function lit(self: number, data: any)
    note(self, "allume " .. tostring(data.force))
end
"#,
    );
    let global = r#"
function on_start()
    timer.every(0.2, "pulse")
end
function pulse()
    message.broadcast("allume", { force = world.tick() })
end
"#;
    let mut rig = Rig::new(
        "relecture",
        &[("lampe.luau", &lamp), ("rythme.luau", global)],
    );
    add_session_hooks(&mut rig.engine.world);
    rig.engine.world.spawn((
        EntityId(1),
        Transform::default(),
        Data::default(),
        Script::new("lampe.luau"),
    ));
    rig.host(|h| h.load_global("rythme.luau")).unwrap();
    rig.ticks(7);
    rig.engine.start_recording(100, 5).unwrap();
    rig.ticks(9);
    // Un signal venu du dehors (interface, réseau) pendant l'enregistrement.
    rig.push(Signal::Message {
        name: "allume".to_owned(),
        data: json!({ "force": "dehors" }),
        from: None,
        to: None,
    });
    rig.ticks(11);
    let session = rig.engine.stop_recording().unwrap();
    let recorded = rig.seen(1);
    assert!(
        recorded.contains(&"allume dehors".to_owned()),
        "{recorded:?}"
    );
    assert!(recorded.len() > 5, "{recorded:?}");
    let options = ReplayOptions {
        keep: true,
        ..ReplayOptions::default()
    };
    let report = rig.engine.replay_session(&session, options).unwrap();
    assert!(report.identical, "{:?}", report.divergence);
    assert_eq!(report.ticks, 20);
    assert_eq!(rig.seen(1), recorded);
    assert_eq!(rig.errors(), Vec::<String>::new());
}

/// Une lampe porte deux scripts : chacun démarre, reçoit les événements et garde ses minuteries,
/// et ils partagent les données de l'objet.
#[test]
fn one_object_runs_several_scripts() {
    let first = with_note(
        r#"
function on_start(self: number)
    note(self, "a")
    timer.every(0.1, "beat")
    message.on("allume", "lit")
end
function beat(self: number)
    note(self, "beat a")
end
function lit(self: number)
    note(self, "lit a")
end
function on_click(self: number)
    note(self, "click a")
end
"#,
    );
    let second = first.replace(" a\"", " b\"").replace("\"a\"", "\"b\"");
    let mut rig = Rig::new("plusieurs", &[("a.luau", &first), ("b.luau", &second)]);
    let mut script = Script::new("a.luau");
    script.more = vec!["b.luau".into(), "a.luau".into(), String::new()];
    let e = rig.engine.world.spawn((EntityId(1), script)).id();
    rig.ticks(3);
    assert_eq!(rig.seen(1), ["a", "b", "beat a", "beat b"]);
    rig.push(Signal::Click {
        target: EntityId(1),
        button: "left".into(),
        by: None,
    });
    rig.push(Signal::Message {
        name: "allume".into(),
        data: serde_json::Value::Null,
        from: None,
        to: None,
    });
    rig.ticks(1);
    let seen = rig.seen(1);
    for wanted in ["click a", "click b", "lit a", "lit b"] {
        assert_eq!(seen.iter().filter(|s| *s == wanted).count(), 1, "{seen:?}");
    }
    let state = rig.state(1);
    assert_eq!(state.of("b.luau").unwrap().timers.len(), 1);
    assert_eq!(state.timers.len(), 1);

    // Le second script seul : l'état du premier disparaît, le sien repart.
    rig.engine.world.entity_mut(e).insert(Script::new("b.luau"));
    rig.ticks(1);
    let state = rig.state(1);
    assert_eq!(state.script, "b.luau");
    assert!(state.others.is_empty(), "{state:?}");
    assert_eq!(rig.errors(), Vec::<String>::new());
}
