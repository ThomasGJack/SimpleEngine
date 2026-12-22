//! **Validation phase 80 (Pantin)** : une animation de 10 s créée entièrement avec les outils
//! de l'éditeur (les mêmes que le panneau Pantin) — clés, courbes, couches, IK/FK, miroir,
//! poses, retarget — exportée en `.glb`, puis jouée en jeu (identique à l'aperçu) ; l'IA en
//! crée une autre depuis un texte ; la timeline des cinématiques la place ; tout est
//! annulable.

#![allow(clippy::unwrap_used)]

use se_anim::pantin::{AuthoredClip, bake};
use se_anim::{LocalPose, entity_joint_positions, install_anim, load_skeleton_glb};
use std::sync::atomic::{AtomicU32, Ordering};

use glam::Vec3;
use se_combat::Health;
use se_command::{CommandHistory, EntityId, Signal, Signals, entity_by_id};
use se_core::Engine;
use se_ecs::{Model3d, Transform3d};
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_physics::{Collider3d, ColliderShape3d};
use serde_json::{Value, json};

struct Harness {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    assets: std::path::PathBuf,
}

impl Harness {
    fn new() -> Self {
        // Un dossier par essai : ils tournent en même temps.
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let assets = std::env::temp_dir().join(format!(
            "se_pantin_mcp_{}_{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&assets);
        std::fs::create_dir_all(assets.join("models")).unwrap();
        let models =
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/models");
        for m in ["personnage.glb", "mixamo_demo.glb"] {
            std::fs::copy(models.join(m), assets.join("models").join(m)).unwrap();
        }
        let mut engine = Engine::new(20.0).unwrap();
        install_anim(&mut engine, &assets, true).unwrap();
        Self {
            engine,
            history: CommandHistory::default(),
            run: RunState { paused: true },
            log: McpLog::default(),
            assets,
        }
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Vec<ToolContent>, String> {
        let (request, mut rx) = McpRequest::new("editeur", tool, args);
        let mut ctx = ToolContext {
            engine: &mut self.engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut self.log,
            assets_root: &self.assets,
            screenshot: None,
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        rx.try_recv().unwrap()
    }

    fn ok(&mut self, tool: &str, args: Value) -> Value {
        let out = self
            .call(tool, args.clone())
            .unwrap_or_else(|e| panic!("{tool} {args} : {e}"));
        out.iter()
            .filter_map(|c| match c {
                ToolContent::Text(t) => serde_json::from_str::<Value>(t).ok(),
                ToolContent::Json(v) => Some(v.clone()),
                ToolContent::Png(_) => None,
            })
            .next_back()
            .unwrap_or(Value::Null)
    }

    fn err(&mut self, tool: &str, args: Value) -> String {
        self.call(tool, args.clone())
            .err()
            .unwrap_or_else(|| panic!("{tool} {args} aurait dû échouer"))
    }

    fn clip(&self, rel: &str) -> AuthoredClip {
        let text = std::fs::read_to_string(self.assets.join(rel)).unwrap();
        AuthoredClip::from_json(&text, rel).unwrap()
    }
}

fn joint(joints: &Value, name: &str) -> [f64; 3] {
    let a = joints[name].as_array().unwrap();
    [
        a[0].as_f64().unwrap(),
        a[1].as_f64().unwrap(),
        a[2].as_f64().unwrap(),
    ]
}

fn dist(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

#[test]
#[allow(clippy::too_many_lines)]
fn ten_second_animation_made_in_editor_then_exported_and_played() {
    let mut h = Harness::new();
    let path = "anim/demo.seclip";
    let model = "models/personnage.glb";

    // 1. Clip de 10 s, confirmation avant écrasement.
    let created = h.ok(
        "pantin_create",
        json!({"path": path, "model": model, "duration": 10.0}),
    );
    assert!(
        created["bones"].as_array().unwrap().len() >= 15,
        "{created}"
    );
    assert!(
        h.err(
            "pantin_create",
            json!({"path": path, "model": model, "duration": 10.0})
        )
        .contains("confirm")
    );

    // 2. Clés et courbes : la tête acquiesce, le torse se penche, le bassin descend.
    for (t, x, curve) in [
        (0.0, 0.0, "linear"),
        (1.0, -20.0, "smooth"),
        (2.0, 5.0, "ease_out"),
        (3.0, 0.0, "step"),
    ] {
        h.ok(
            "pantin_set_key",
            json!({"path": path, "bone": "tete", "t": t,
            "rotation": [x, 0.0, 0.0], "model_space": true, "curve": curve}),
        );
    }
    h.ok(
        "pantin_set_key",
        json!({"path": path, "bone": "torse", "t": 4.0, "rotation": [0, 0, 0]}),
    );
    h.ok(
        "pantin_set_key",
        json!({"path": path, "bone": "torse", "t": 6.0, "rotation": [-30, 0, 0],
        "model_space": true, "curve": {"bezier": [0.4, 0.0, 0.2, 1.0]}}),
    );
    h.ok(
        "pantin_set_key",
        json!({"path": path, "bone": "torse", "t": 8.0, "rotation": [0, 0, 0]}),
    );
    h.ok(
        "pantin_set_key",
        json!({"path": path, "bone": "bassin", "t": 0.0, "translation": [0, 0, 0]}),
    );
    h.ok(
        "pantin_set_key",
        json!({"path": path, "bone": "bassin", "t": 5.0, "translation": [0, -0.1, 0]}),
    );
    h.ok(
        "pantin_set_key",
        json!({"path": path, "bone": "bassin", "t": 10.0, "translation": [0, 0, 0]}),
    );
    let err = h.err(
        "pantin_set_key",
        json!({"path": path, "bone": "queue", "t": 1.0}),
    );
    assert!(err.contains("tete") && err.contains("main.D"), "{err}");
    let err = h.err(
        "pantin_set_key",
        json!({"path": path, "bone": "tete", "t": 11.0}),
    );
    assert!(err.contains("10"), "{err}");

    // 3. IK / FK : la main droite monte au-dessus de la tête puis repasse en FK.
    let rest = h.ok("pantin_inspect", json!({"path": path, "t": 0.0}));
    let head0 = joint(&rest["joints"], "tete");
    let shoulder = joint(&rest["joints"], "bras.D");
    let up = [shoulder[0] * 1.5, head0[1] + 0.25, shoulder[2] - 0.05];
    for (t, w) in [(5.0, 0.0), (6.0, 1.0), (8.0, 1.0), (9.0, 0.0)] {
        h.ok(
            "pantin_set_ik",
            json!({"path": path, "end": "main.D", "t": t, "target": up,
            "weight": w, "curve": "smooth", "layer": "bras"}),
        );
    }
    let at7 = h.ok("pantin_inspect", json!({"path": path, "t": 7.0}));
    let hand7 = joint(&at7["joints"], "main.D");
    assert!(dist(hand7, up) < 0.02, "main {hand7:?} cible {up:?}");
    let at95 = h.ok("pantin_inspect", json!({"path": path, "t": 9.5}));
    assert!(
        joint(&at95["joints"], "main.D")[1] < head0[1] - 0.3,
        "FK : la main redescend"
    );
    assert!(
        h.err(
            "pantin_set_ik",
            json!({"path": path, "end": "bassin", "t": 1.0, "target": [0, 0, 0]})
        )
        .contains("deux parents")
    );

    // 4. Couche additive masquée : respiration du torse seulement.
    h.ok(
        "pantin_layer",
        json!({"path": path, "name": "respiration", "mode": "additive",
        "weight": 0.5, "mask": ["torse"]}),
    );
    for (t, x) in [(0.0, 0.0), (2.5, 6.0), (5.0, 0.0), (7.5, 6.0), (10.0, 0.0)] {
        h.ok(
            "pantin_set_key",
            json!({"path": path, "bone": "torse", "t": t, "rotation": [x, 0, 0],
            "layer": "respiration", "curve": "smooth"}),
        );
    }
    // Le masque ignore les os hors du torse.
    h.ok("pantin_set_key", json!({"path": path, "bone": "cuisse.G", "t": 2.0, "rotation": [40, 0, 0], "layer": "respiration"}));
    let masked = h.ok("pantin_inspect", json!({"path": path, "t": 2.0}));
    let unmasked = rest["joints"]["pied.G"].clone();
    assert!(
        dist(
            joint(&masked["joints"], "pied.G"),
            joint(&json!({"p": unmasked}), "p")
        ) < 0.12
    );
    h.ok(
        "pantin_remove_key",
        json!({"path": path, "bone": "cuisse.G", "t": 2.0, "layer": "respiration"}),
    );

    // 5. Poses : enregistrer la pose « main levée » et la reposer à 9,9 s.
    let saved = h.ok(
        "pantin_pose",
        json!({"path": path, "action": "save", "name": "main_levee", "t": 7.0}),
    );
    assert!(saved["keys"].as_u64().unwrap() > 0, "{saved}");
    h.ok("pantin_layer", json!({"path": path, "name": "pose"}));
    h.ok(
        "pantin_pose",
        json!({"path": path, "action": "apply", "name": "main_levee", "t": 9.9, "layer": "pose"}),
    );
    h.ok(
        "pantin_layer",
        json!({"path": path, "name": "pose", "muted": true}),
    );
    let poses = h.ok("pantin_pose", json!({"path": path, "action": "list"}));
    assert!(poses["main_levee"].is_object(), "{poses}");

    // 6. Miroir : même clip, main gauche.
    h.ok(
        "pantin_mirror",
        json!({"path": path, "out": "anim/demo_gauche.seclip"}),
    );
    let mirrored = h.ok(
        "pantin_inspect",
        json!({"path": "anim/demo_gauche.seclip", "t": 7.0}),
    );
    let left7 = joint(&mirrored["joints"], "main.G");
    assert!(
        (left7[0] + hand7[0]).abs() < 0.03 && (left7[1] - hand7[1]).abs() < 0.03,
        "{left7:?} / {hand7:?}"
    );

    // 7. Retarget en un clic vers un squelette Mixamo.
    let moved = h.ok(
        "pantin_retarget",
        json!({"path": path, "model": "models/mixamo_demo.glb", "out": "anim/demo_mixamo.seclip"}),
    );
    assert!(moved["keys"].as_u64().unwrap() > 0, "{moved}");
    assert!((h.clip("anim/demo_mixamo.seclip").duration - 10.0).abs() < 1e-3);

    // 8. Export .glb (clip pré-calculé) : identique à l'aperçu de l'éditeur.
    let exported = h.ok(
        "pantin_export",
        json!({"path": path, "out": "models/personnage_demo.glb", "clip_name": "demo"}),
    );
    assert_eq!(exported["frames"], json!(301), "{exported}");
    let skel = load_skeleton_glb(&h.assets.join("models/personnage_demo.glb")).unwrap();
    assert!(
        skel.clip_names().contains(&"salut"),
        "clips d'origine gardés"
    );
    let glb_clip = &skel.clips[skel.clip_index("demo").unwrap()];
    assert!((glb_clip.duration - 10.0).abs() < 1e-3);
    let authored = h.clip(path);
    let source = load_skeleton_glb(&h.assets.join(model)).unwrap();
    for t in [0.5, 3.3, 7.0, 9.7] {
        let a = LocalPose::sample(&skel, glb_clip, t, false);
        let b = authored.pose_at(&source, t).unwrap();
        for (n, (x, y)) in a.nodes.iter().zip(&b.nodes).enumerate() {
            assert!(
                x.rotation.angle_between(y.rotation) < 0.03,
                "os {n} à {t} s"
            );
        }
    }

    // 9. En jeu : le .seclip joué par un Animator (relu à chaud), puis le .glb exporté.
    let id = h.ok(
        "create_entity",
        json!({"components": {"Model3d": {"model": model},
        "Transform3d": {"translation": [0.0, 0.0, 0.0]}}}),
    )["id"]
        .as_u64()
        .unwrap();
    h.ok(
        "pantin_play",
        json!({"id": id, "path": path, "looping": false}),
    );
    for _ in 0..140 {
        h.engine.tick();
    }
    let e = entity_by_id(&mut h.engine.world, EntityId(id)).unwrap();
    let in_game: Vec<_> = entity_joint_positions(&h.engine.world, e).unwrap();
    let preview = authored.joint_positions(&source, 7.0).unwrap();
    for ((name, a), (_, b)) in in_game.iter().zip(&preview) {
        assert!((*a - *b).length() < 0.01, "{name} : jeu {a} / éditeur {b}");
    }
    let baked = bake(&authored, &source).unwrap();
    assert!(!baked.channels().is_empty());
    let id2 = h.ok("create_entity", json!({"components": {"Model3d": {"model": "models/personnage_demo.glb"},
        "Animator": {"clip": "demo", "looping": false}, "Transform3d": {"translation": [0.0, 0.0, 0.0]}}}))["id"].as_u64().unwrap();
    for _ in 0..140 {
        h.engine.tick();
    }
    let e2 = entity_by_id(&mut h.engine.world, EntityId(id2)).unwrap();
    let exported_in_game = entity_joint_positions(&h.engine.world, e2).unwrap();
    let hand = exported_in_game
        .iter()
        .find(|(n, _)| n == "main.D")
        .unwrap()
        .1;
    assert!(
        hand.y > head0[1] as f32,
        "main du .glb exporté levée à 7 s : {hand}"
    );

    // 10. Timeline unifiée : le clip placé dans une cinématique.
    h.ok(
        "cine_create",
        json!({"path": "cine/scene.secine", "duration": 20.0}),
    );
    h.ok(
        "create_entity",
        json!({"components": {"Name": "heros", "Model3d": {"model": model}}}),
    );
    let placed = h.ok(
        "pantin_to_cine",
        json!({"cine": "cine/scene.secine", "path": path, "target": "heros", "start": 4.0}),
    );
    assert!(placed["tracks"].as_u64().unwrap() >= 3, "{placed}");
    let cine = std::fs::read_to_string(h.assets.join("cine/scene.secine")).unwrap();
    assert!(
        cine.contains("anim/demo.seclip") && cine.contains("Animator"),
        "{cine}"
    );

    // 11. Annulable : undo enlève la dernière modification du fichier.
    h.ok("undo", json!({}));
    let cine = std::fs::read_to_string(h.assets.join("cine/scene.secine")).unwrap();
    assert!(!cine.contains("anim/demo.seclip"));
}

#[test]
fn sword_strike_acts_and_every_change_can_be_undone() {
    let mut h = Harness::new();
    se_physics::install_physics3d(&mut h.engine, se_physics::Physics3dConfig::default()).unwrap();
    h.engine
        .world
        .insert_resource(se_anim::RootMotionRule(se_physics::stop_at_walls));
    h.engine.world.insert_resource(Signals::default());
    se_combat::install_melee(&mut h.engine).unwrap();
    let path = "anim/coup.seclip";
    let model = "models/personnage.glb";
    let made = h.ok(
        "pantin_from_text",
        json!({"path": path, "model": model, "text": "un coup d'épée"}),
    );
    assert_eq!(made["duration"], 1.0, "{made}");
    assert_eq!(made["events"][0]["name"], "hit");
    // Régler le coup, puis annuler et refaire.
    let set = json!({"path": path, "action": "add", "name": "hit", "t": 0.5,
                     "data": {"damage": 40, "reach": 1.6}});
    h.ok("pantin_event", set);
    assert_eq!(h.clip(path).events[0].data["damage"], 40);
    h.ok("undo", json!({}));
    assert_eq!(h.clip(path).events[0].data["damage"], 25);
    h.ok(
        "pantin_event",
        json!({"path": path, "action": "add", "name": "pas", "t": 0.3}),
    );
    let bad = h.err(
        "pantin_event",
        json!({"path": path, "action": "add", "name": "hit", "t": 0.5, "data": {"degats": 3}}),
    );
    assert!(bad.contains("damage, reach, arc, height"), "{bad}");
    let bad = h.err(
        "pantin_event",
        json!({"path": path, "action": "remove", "name": "lancer"}),
    );
    assert!(bad.contains("pas à 0.3 s"), "{bad}");
    h.ok("pantin_root_motion", json!({"path": path, "forward": 2.0}));
    assert_eq!(h.clip(path).root.keys.len(), 2);
    h.ok("undo", json!({}));
    assert!(h.clip(path).root.keys.len() > 2);

    // Dans la scène : une cible à portée, un mur à 0,8 m devant l'attaquant voisin.
    let person = |x: f32, z: f32| {
        (
            Transform3d::from_xyz(x, 0.0, z),
            Model3d::new(model),
            Health::full(100.0),
        )
    };
    let world = &mut h.engine.world;
    world.spawn((EntityId(101), person(0.0, 0.0)));
    world.spawn((EntityId(102), person(0.0, -2.0)));
    world.spawn((EntityId(103), person(10.0, 0.0)));
    world.spawn((EntityId(104), person(10.0, -1.6)));
    world.spawn((
        Transform3d::from_xyz(10.0, 1.0, -0.9),
        Collider3d::new(ColliderShape3d::Box {
            half_extents: Vec3::new(2.0, 1.0, 0.1),
        }),
    ));
    for id in [101, 103] {
        h.ok("anim_play_emote", json!({"id": id, "clip": path}));
    }
    for _ in 0..25 {
        h.engine.tick();
    }
    let mut state = |id: u64| {
        let e = entity_by_id(&mut h.engine.world, EntityId(id)).unwrap();
        let t = h.engine.world.get::<Transform3d>(e).unwrap().translation;
        (h.engine.world.get::<Health>(e).unwrap().current, t.z)
    };
    assert_eq!(state(102).0, 75.0);
    assert!((state(101).1 + 0.9).abs() < 1e-3, "{:?}", state(101));
    // Le mur arrête le pas (rayon du corps : 0,3 m) et protège celui qui est derrière.
    assert!((state(103).1 + 0.5).abs() < 0.01, "{:?}", state(103));
    assert_eq!(state(104).0, 100.0);
    let log = h.ok("anim_events", json!({"name": "hit"}));
    assert_eq!(log["events"].as_array().unwrap().len(), 2, "{log}");
    assert_eq!(log["wounds"].as_array().unwrap().len(), 1, "{log}");
    let pas = h.ok("anim_events", json!({"id": 101, "name": "pas"}));
    assert_eq!(pas["events"].as_array().unwrap().len(), 1, "{pas}");
    // Les scripts reçoivent les mêmes faits.
    let signals = h.engine.world.resource::<Signals>();
    let (signals, _) = signals.since(0);
    let signals: Vec<_> = signals.collect();
    let of = |f: fn(&Signal) -> bool| signals.iter().filter(|s| f(s)).count();
    assert_eq!(of(|s| matches!(s, Signal::Anim { .. })), 4);
    assert_eq!(
        of(|s| matches!(s, Signal::Hurt { damage, .. } if *damage == 25.0)),
        1
    );
}

#[test]
fn ai_creates_an_animation_from_text() {
    let mut h = Harness::new();
    let path = "anim/accueil.seclip";
    let out = h.ok(
        "pantin_from_text",
        json!({"path": path, "model": "models/personnage.glb",
        "text": "Le garde salue de la main, fait une révérence puis applaudit", "duration": 9.0}),
    );
    assert_eq!(
        out["gestures"],
        json!(["salut", "reverence", "applaudit"]),
        "{out}"
    );
    let rest = h.ok("pantin_inspect", json!({"path": path, "t": 0.0}));
    let head = joint(&rest["joints"], "tete");
    // Salut (0-3 s) : la main droite au-dessus de la tête (côté +X, « main.G » de ce modèle).
    let wave = h.ok("pantin_inspect", json!({"path": path, "t": 1.5}));
    assert!(
        joint(&wave["joints"], "main.G")[1] > head[1],
        "{}",
        wave["joints"]
    );
    // Révérence (3-6 s) : la tête passe devant (−Z) et descend.
    let bow = h.ok("pantin_inspect", json!({"path": path, "t": 4.5}));
    let bowed = joint(&bow["joints"], "tete");
    assert!(
        bowed[2] < head[2] - 0.15 && bowed[1] < head[1] - 0.05,
        "{bowed:?} / {head:?}"
    );
    // Applaudissements (6-9 s) : les mains se rejoignent devant la poitrine.
    let clap = h.ok(
        "pantin_inspect",
        json!({"path": path, "t": 6.0 + 3.0 * 0.18}),
    );
    let gap = dist(
        joint(&clap["joints"], "main.D"),
        joint(&clap["joints"], "main.G"),
    );
    assert!(gap < 0.2, "mains à {gap} m");
    // L'IA corrige ensuite une clé (comme un humain dans l'éditeur).
    h.ok("pantin_set_key", json!({"path": path, "bone": "tete", "t": 8.5, "rotation": [10, 0, 0], "model_space": true}));
    let err = h.err(
        "pantin_from_text",
        json!({"path": "anim/x.seclip", "model": "models/personnage.glb", "text": "il vole"}),
    );
    assert!(err.contains("salut") && err.contains("danse"), "{err}");
    // Un clip glTF importé devient modifiable.
    let imported = h.ok(
        "pantin_import",
        json!({"model": "models/personnage.glb", "clip": "salut", "out": "anim/salut.seclip"}),
    );
    assert!(imported["keys"].as_u64().unwrap() > 10, "{imported}");
}

/// Phase 126 : une IA voit ce que pèsent les animations et règle leur budget.
#[test]
fn an_ai_reads_and_sets_the_clip_memory() {
    let mut h = Harness::new();
    let model = "models/personnage.glb";
    let e = h
        .engine
        .world
        .spawn((Model3d::new(model), Transform3d::default(), EntityId(900)))
        .id();
    h.ok("anim_play_emote", json!({"id": 900, "clip": "salut"}));
    h.engine.tick();
    assert!(entity_joint_positions(&h.engine.world, e).is_some());
    let report = h.ok("anim_memory", json!({"model": model, "budget_mb": 32}));
    assert_eq!(report["budget_mb"], 32.0, "{report}");
    let clips = report["model_clips"].as_array().unwrap();
    let hello = clips.iter().find(|c| c["name"] == "salut").unwrap();
    assert_eq!(hello["loaded"], true, "{report}");
    assert!(hello["error_mm"].as_f64().unwrap() < 1.0, "{hello}");
    assert!(hello["bytes"].as_u64().unwrap() * 3 < hello["uncompressed_bytes"].as_u64().unwrap());
    // Les clips que personne ne joue ne sont pas en mémoire.
    assert!(clips.iter().any(|c| c["loaded"] == false), "{report}");
    let refused = h.err("anim_memory", json!({"budget_mb": 0}));
    assert!(
        refused.contains("entre 1 et 4096") || refused.contains("budget_mb"),
        "{refused}"
    );
}
