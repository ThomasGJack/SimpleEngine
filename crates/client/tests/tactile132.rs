//! Validation de la phase 132 : le Pong et une scène 3D (`examples/arene`) se jouent
//! entièrement au doigt, par le même chemin que les vrais doigts d'un téléphone ; la visée au
//! gyroscope et les réglages du joueur aussi.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::time::Duration;

use client::game_io::GameIo;
use client::touch_view::Pointer;
use glam::{Vec2, Vec3};
use se_core::Engine;
use se_ecs::{Name, Transform, Transform3d};
use se_input::{Motion, TouchShape};
use se_script::{
    Data, LogLevel, Script, ScriptActions, ScriptHost, register_script_component, run_scripts,
};
use serde_json::Value;
use winit::event::TouchPhase;

const TICK: Duration = Duration::from_millis(50);
/// Écran d'un téléphone couché.
const SCREEN: (u32, u32) = (2400, 1080);

fn example(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../examples/{name}/assets"))
}

struct Phone {
    engine: Engine,
    io: GameIo,
}

impl Phone {
    fn play(name: &str) -> Self {
        Self::new(&example(name), Some(&format!("scenes/{name}.sescene")))
    }

    fn new(assets: &Path, scene: Option<&str>) -> Self {
        let mut engine = Engine::new(20.0).unwrap();
        register_script_component(&mut engine.registry).unwrap();
        let host = ScriptHost::new(assets.join("scripts"), engine.registry.clone()).unwrap();
        engine.world.insert_non_send(host);
        engine.add_fixed_systems(run_scripts);
        if let Some(scene) = scene {
            engine.load_scene(assets.join(scene)).unwrap();
        }
        let io = GameIo::load(&mut engine.world, assets);
        assert!(!io.messages.iter().any(|m| m.contains("touch.toml")));
        Self { engine, io }
    }

    /// Un doigt, en parts de l'écran. Aucun ne doit finir en clic de souris.
    fn finger(&mut self, id: u64, phase: TouchPhase, at: [f32; 2]) -> Option<Pointer> {
        let at = Vec2::new(at[0] * SCREEN.0 as f32, at[1] * SCREEN.1 as f32);
        self.io.touch.handle(id, phase, at, SCREEN, false)
    }

    fn down(&mut self, id: u64, at: [f32; 2]) {
        assert_eq!(self.finger(id, TouchPhase::Started, at), None);
    }

    fn slide(&mut self, id: u64, at: [f32; 2]) {
        assert_eq!(self.finger(id, TouchPhase::Moved, at), None);
    }

    fn up(&mut self, id: u64, at: [f32; 2]) {
        assert_eq!(self.finger(id, TouchPhase::Ended, at), None);
    }

    fn tap(&mut self, at: [f32; 2]) {
        self.down(9, at);
        self.tick(2);
        self.up(9, at);
        self.tick(3);
    }

    fn tick(&mut self, ticks: u32) {
        for _ in 0..ticks {
            self.io.before_ticks(&mut self.engine.world, TICK);
            self.engine.run_ticks(1);
        }
        let host = self.engine.world.get_non_send::<ScriptHost>().unwrap();
        if let Some(log) = host.logs.since(0).find(|l| l.level == LogLevel::Error) {
            panic!("{log}");
        }
    }

    fn find(&mut self, name: &str) -> bevy_ecs::entity::Entity {
        let mut query = self
            .engine
            .world
            .query::<(bevy_ecs::entity::Entity, &Name)>();
        query
            .iter(&self.engine.world)
            .find(|(_, n)| n.0 == name)
            .unwrap_or_else(|| panic!("entité « {name} » introuvable"))
            .0
    }

    fn data(&mut self, name: &str, key: &str) -> Value {
        let entity = self.find(name);
        self.engine.world.get::<Data>(entity).unwrap().0[key].clone()
    }

    fn number(&mut self, name: &str, key: &str) -> f32 {
        self.data(name, key).as_f64().unwrap() as f32
    }

    fn place(&mut self, name: &str) -> Vec3 {
        let entity = self.find(name);
        let e = self.engine.world.entity(entity);
        match (e.get::<Transform3d>(), e.get::<Transform>()) {
            (Some(t), _) => t.translation,
            (_, Some(t)) => t.translation.extend(0.0),
            _ => panic!("« {name} » sans place"),
        }
    }

    fn labels(&self) -> Vec<String> {
        self.io
            .touch
            .shapes(SCREEN)
            .into_iter()
            .filter_map(|s| match s {
                TouchShape::Button { label, .. } => Some(label),
                TouchShape::Stick { .. } => None,
            })
            .collect()
    }
}

#[test]
fn pong_is_played_with_two_thumbs() {
    let mut phone = Phone::play("pong");
    let rest = [[0.15, 0.5], [0.85, 0.5]];
    phone.down(1, rest[0]);
    phone.down(2, rest[1]);
    let mut returns = [0, 0];
    let mut before = phone.number("balle", "vx");
    // Trente secondes : chaque pouce suit la balle avec son manche.
    for _ in 0..600 {
        let ball = phone.place("balle").y;
        for (i, paddle) in ["raquette_gauche", "raquette_droite"]
            .into_iter()
            .enumerate()
        {
            let gap = ball - phone.place(paddle).y;
            let push = if gap.abs() < 0.4 {
                0.0
            } else {
                -0.1 * gap.signum()
            };
            phone.slide(i as u64 + 1, [rest[i][0], rest[i][1] + push]);
        }
        phone.tick(1);
        let now = phone.number("balle", "vx");
        if now.signum() != before.signum() && phone.place("balle").x.abs() > 1.0 {
            returns[usize::from(now < 0.0)] += 1;
        }
        before = now;
    }
    println!("renvois à gauche et à droite : {returns:?}");
    assert!(returns.iter().all(|n| *n >= 3), "{returns:?}");
    // Les pouces levés, les raquettes s'arrêtent, et la partie se perd.
    phone.up(1, rest[0]);
    phone.up(2, rest[1]);
    phone.tick(1);
    let still = phone.place("raquette_gauche");
    phone.tick(400);
    assert_eq!(phone.place("raquette_gauche"), still);
    let points = phone.number("score", "score_left") + phone.number("score", "score_right");
    assert!(points >= 1.0);
}

/// Angles qu'il reste à tourner (droite, haut) au joueur 1 pour viser `target`.
fn aim_error(phone: &mut Phone, target: &str) -> [f32; 2] {
    let to = phone.place(target) - phone.place("Joueur 1").with_y(1.6);
    let yaw = (-to.x).atan2(-to.z).to_degrees();
    let pitch = to.y.atan2(to.x.hypot(to.z)).to_degrees();
    let turn = phone.number("Joueur 1", "yaw") - yaw;
    [
        (turn + 180.0).rem_euclid(360.0) - 180.0,
        pitch - phone.number("Joueur 1", "pitch"),
    ]
}

#[test]
fn a_3d_shooter_is_played_with_fingers_only() {
    let mut phone = Phone::play("arene");
    phone.tick(1);
    // Les commandes apparaissent au premier toucher.
    assert!(phone.labels().is_empty());
    // Le pouce gauche marche pendant que le droit tourne la tête.
    let start = phone.place("Joueur 1");
    phone.down(1, [0.2, 0.7]);
    phone.slide(1, [0.2, 0.5]);
    assert_eq!(phone.labels(), ["Tir", "Pause"]);
    phone.tick(10);
    let walked = start.distance(phone.place("Joueur 1"));
    assert!((walked - 3.0).abs() < 0.4, "{walked} m en une demi-seconde");
    phone.up(1, [0.2, 0.5]);

    // Viser en glissant, tirer d'un toucher bref du même pouce.
    let aspect = SCREEN.0 as f32 / SCREEN.1 as f32;
    for _ in 0..30 {
        let [right, up] = aim_error(&mut phone, "cible 1");
        let from = [0.7, 0.45];
        // 140° par hauteur d'écran, en plusieurs gestes s'il le faut.
        let step = |degrees: f32| (degrees / 140.0).clamp(-0.4, 0.4);
        phone.down(2, from);
        phone.slide(2, [from[0] + step(right) / aspect, from[1] - step(up)]);
        phone.tick(1);
        phone.up(2, from);
        phone.tick(1);
        if right.hypot(up) < 40.0 {
            phone.tap(from);
        }
        if phone.number("Joueur 1", "score") > 0.0 {
            break;
        }
    }
    assert!(
        phone.number("Joueur 1", "score") > 0.0,
        "aucune cible touchée au doigt"
    );
    let shots = phone.number("Joueur 1", "shots");
    phone.tap([0.88, 0.78]);
    assert!(
        phone.number("Joueur 1", "shots") > shots,
        "bouton de tir sans effet"
    );

    // La pause change les boutons ; ceux du jeu ne répondent plus.
    phone.tap([0.94, 0.12]);
    assert_eq!(phone.labels(), ["Pause", "Plus lent", "Plus vite"]);
    let sensitivity = |phone: &Phone| {
        phone
            .engine
            .world
            .resource::<ScriptActions>()
            .mouse_sensitivity
    };
    let before = sensitivity(&phone);
    phone.tap([0.6, 0.75]);
    assert!(sensitivity(&phone) > before);
    phone.tap([0.94, 0.12]);
    assert_eq!(phone.labels(), ["Tir", "Pause"]);
}

#[test]
fn turning_the_phone_aims_while_a_thumb_is_on_the_screen() {
    let mut phone = Phone::play("arene");
    // Un quart de degré par milliseconde vers la droite, téléphone penché de 45°.
    phone.io.motion = Some(Box::new(|_| {
        let turn = (-12.5_f32 * std::f32::consts::FRAC_1_SQRT_2).to_radians();
        Some(Motion {
            turned: [0.0, turn, turn],
            up: [0.0, 6.9, 6.9],
        })
    }));
    let yaw = |p: &mut Phone| p.number("Joueur 1", "yaw");
    phone.tick(1);
    let start = yaw(&mut phone);
    phone.tick(5);
    assert_eq!(yaw(&mut phone), start, "personne ne vise");
    phone.down(1, [0.7, 0.5]);
    phone.tick(4);
    let turned = (start - yaw(&mut phone)).rem_euclid(360.0);
    assert!((turned - 50.0).abs() < 0.1, "{turned}° au lieu de 50");
    assert!(phone.engine.world.resource::<ScriptActions>().touch.gyro);
}

/// Le jeu quitté pour une autre application n'écoute plus le gyroscope : au retour, la vue n'a
/// pas bougé.
#[test]
fn moving_the_phone_while_away_does_not_turn_the_view() {
    let mut phone = Phone::play("arene");
    let asked = std::rc::Rc::new(std::cell::Cell::new(false));
    let seen = std::rc::Rc::clone(&asked);
    phone.io.motion = Some(Box::new(move |wanted| {
        seen.set(wanted);
        Some(Motion::default())
    }));
    phone.tick(1);
    assert!(asked.get(), "la visée au gyroscope est réglée dans ce jeu");
    phone.io.set_suspended(true);
    assert!(!asked.get(), "le capteur s'éteint");
    phone.io.set_suspended(false);
    phone.tick(1);
    assert!(asked.get());
}

/// Script d'un écran de réglages : exécute l'ordre écrit dans son `Data`.
const SETTINGS_SCRIPT: &str = r#"
function on_tick(self: number, dt: number)
    local d = entity.get(self, "Data")
    if d.order == "régler" then
        input.set_touch_settings({ scale = 1.5, left_handed = true, gyro = "off" })
        local ok, err = pcall(input.set_touch_settings, { taille = 2 })
        d.refused = if ok then "accepté" else tostring(err)
    elseif d.order == "déplacer" then
        input.edit_touch(true)
    elseif d.order == "terminé" then
        input.edit_touch(false)
    end
    d.order = ""
    d.scale = input.touch_settings().scale
    d.fingers = #input.touches()
    entity.set(self, "Data", d)
end
"#;

#[test]
fn player_choices_are_changed_by_script_and_kept() {
    let dir = std::env::temp_dir().join(format!("se_tactile_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (assets, user) = (dir.join("assets"), dir.join("joueur"));
    std::fs::create_dir_all(assets.join("scripts")).unwrap();
    for file in ["input.toml", "touch.toml"] {
        std::fs::copy(example("arene").join(file), assets.join(file)).unwrap();
    }
    std::fs::write(assets.join("scripts/reglages.luau"), SETTINGS_SCRIPT).unwrap();
    let launch = || {
        let mut phone = Phone::new(&assets, None);
        phone.io.set_user_dir(&mut phone.engine.world, user.clone());
        phone.engine.world.spawn((
            Name("menu".to_owned()),
            Script::new("reglages.luau"),
            Data(serde_json::from_str(r#"{"order": ""}"#).unwrap()),
        ));
        phone.tick(1);
        phone
    };
    let order = |phone: &mut Phone, text: &str| {
        let menu = phone.find("menu");
        let mut data = phone.engine.world.get_mut::<Data>(menu).unwrap();
        data.0.insert("order".to_owned(), text.into());
        phone.tick(2);
    };
    let mut phone = launch();
    order(&mut phone, "régler");
    let refused = phone.data("menu", "refused").to_string();
    assert!(
        refused.contains("taille") && refused.contains("scale"),
        "{refused}"
    );
    // Le joueur déplace le bouton de tir : le réglage gaucher l'a mis à gauche.
    order(&mut phone, "déplacer");
    phone.down(1, [0.12, 0.78]);
    phone.tick(1);
    assert_eq!(phone.data("menu", "fingers"), 1);
    phone.slide(1, [0.3, 0.6]);
    phone.up(1, [0.3, 0.6]);
    order(&mut phone, "terminé");

    let mut again = launch();
    again.tick(1);
    assert_eq!(again.data("menu", "scale").as_f64(), Some(1.5));
    let settings = &again
        .engine
        .world
        .resource::<ScriptActions>()
        .touch
        .settings;
    assert_eq!(settings["gyro"], "off");
    again.down(1, [0.8, 0.7]);
    let fire = again
        .io
        .touch
        .shapes(SCREEN)
        .into_iter()
        .find_map(|s| match s {
            TouchShape::Button {
                at, size, label, ..
            } if label == "Tir" => Some((at, size)),
            _ => None,
        })
        .unwrap();
    assert!((fire.0[0] - 0.3).abs() < 0.01 && (fire.1 - 0.3).abs() < 0.01);
    std::fs::remove_dir_all(dir).unwrap();
}
