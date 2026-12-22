//! Validation de la phase 165 : la quête de démonstration (`examples/quete`) se termine d'une
//! seule main, gauche ou droite, au clavier comme à la manette. Le joueur ne connaît que ses
//! objectifs et les touches que le jeu lui montre.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::time::Duration;

use bevy_ecs::entity::Entity;
use client::game_io::GameIo;
use glam::Vec2;
use se_access::PlayerAssist;
use se_core::Engine;
use se_ecs::{Name, Transform};
use se_input::{Binding, Hand, PhysicalInput};
use se_script::{Data, ScriptActions, ScriptHost, register_script_component, run_scripts};

const TICK: Duration = Duration::from_millis(50);

/// Tout ce que la main gauche atteint sans lâcher sa prise ; le reste est à droite.
fn on_the_left(binding: &str) -> bool {
    const KEYS: &str = "KeyQ KeyW KeyE KeyR KeyT KeyA KeyS KeyD KeyF KeyG KeyZ KeyX KeyC KeyV KeyB \
        Tab Escape ShiftLeft ControlLeft Backquote Digit1 Digit2 Digit3 Digit4 Digit5 F1 F2 \
        F3 F4 F5";
    match binding.split_once(':').unwrap() {
        ("Key", key) => KEYS.split_whitespace().any(|k| k == key),
        ("Pad", b) => b.starts_with("DPad") || b.starts_with("Left") || b == "Select",
        ("PadAxis", axis) => axis.starts_with("Left"),
        (kind, _) => panic!("« {kind} » demande la souris : {binding}"),
    }
}

struct Player {
    engine: Engine,
    io: GameIo,
    hand: Hand,
    pad: bool,
}

impl Player {
    fn new(hand: Hand, pad: bool) -> Self {
        let assets: PathBuf =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/quete/assets");
        let mut engine = Engine::new(20.0).unwrap();
        register_script_component(&mut engine.registry).unwrap();
        let host = ScriptHost::new(assets.join("scripts"), engine.registry.clone()).unwrap();
        engine.world.insert_non_send(host);
        engine.add_fixed_systems(run_scripts);
        engine
            .load_scene(assets.join("scenes/quete.sescene"))
            .unwrap();
        let io = GameIo::load(&mut engine.world, &assets);
        // Comme dans l'écran d'options.
        engine
            .world
            .resource_mut::<PlayerAssist>()
            .settings
            .one_hand = hand;
        let mut player = Self {
            engine,
            io,
            hand,
            pad,
        };
        player.tick();
        player
    }

    fn tick(&mut self) {
        self.io.before_ticks(&mut self.engine.world, TICK);
        self.engine.run_ticks(1);
    }

    /// Touche montrée au joueur pour cette action, sur son appareil.
    fn shown(&self, action: &str) -> Binding {
        let actions = self.engine.world.resource::<ScriptActions>();
        let shown = &actions.bindings[action];
        for binding in shown {
            // Au milieu du clavier : les deux pouces l'atteignent.
            if binding == "Key:Space" {
                continue;
            }
            assert_eq!(
                on_the_left(binding),
                self.hand == Hand::Left,
                "{action} : « {binding} » hors de portée de la main {:?}",
                self.hand
            );
        }
        shown
            .iter()
            .find(|b| b.starts_with("Pad") == self.pad)
            .unwrap_or_else(|| panic!("{action} : rien sur cet appareil ({shown:?})"))
            .parse()
            .unwrap()
    }

    fn hold(&mut self, action: &str, down: bool) {
        let binding = self.shown(action);
        let input = self.io.input_mut().unwrap();
        match binding {
            Binding::Key(key) if down => input.press(PhysicalInput::Key(key)),
            Binding::Key(key) => input.release(&PhysicalInput::Key(key)),
            Binding::PadButton(b) if down => input.press(PhysicalInput::PadButton(b)),
            Binding::PadButton(b) => input.release(&PhysicalInput::PadButton(b)),
            Binding::PadAxis { axis, positive } => {
                let value = match (down, positive) {
                    (false, _) => 0.0,
                    (true, true) => 1.0,
                    (true, false) => -1.0,
                };
                input.set_axis(axis, value);
            }
            other => panic!("{action} : {other}"),
        }
    }

    fn entity(&mut self, name: &str) -> Entity {
        let world = &mut self.engine.world;
        world
            .query::<(Entity, &Name)>()
            .iter(world)
            .find(|(_, n)| n.0 == name)
            .unwrap()
            .0
    }

    fn place(&mut self, name: &str) -> Vec2 {
        let e = self.entity(name);
        self.engine.world.get::<Transform>(e).unwrap().translation
    }

    fn stage(&mut self) -> i64 {
        let e = self.entity("quete");
        self.engine.world.get::<Data>(e).unwrap().0["stage"]
            .as_f64()
            .unwrap() as i64
    }

    /// Va vers `target`, un sens à la fois, puis interagit.
    fn go_and_interact(&mut self, target: Vec2) {
        for (axis, less, more) in [(1, "move_down", "move_up"), (0, "move_left", "move_right")] {
            for _ in 0..400 {
                let gap = target[axis] - self.place("joueur")[axis];
                if gap.abs() < 0.3 {
                    break;
                }
                let action = if gap > 0.0 { more } else { less };
                self.hold(action, true);
                self.tick();
                self.hold(action, false);
            }
        }
        self.tick();
        self.hold("interact", true);
        self.tick();
        self.hold("interact", false);
        self.tick();
    }
}

#[test]
fn the_demo_quest_is_finished_with_one_hand() {
    for hand in [Hand::Left, Hand::Right] {
        for pad in [false, true] {
            let mut p = Player::new(hand, pad);
            let key = p.place("cle");
            p.go_and_interact(key);
            assert_eq!(p.stage(), 1, "{hand:?}, manette : {pad} : la clé");
            p.go_and_interact(Vec2::new(2.2, 0.0));
            assert_eq!(p.stage(), 2, "{hand:?}, manette : {pad} : la porte");
            let guard = p.place("gardien");
            p.go_and_interact(guard - Vec2::new(1.0, 0.0));
            assert_eq!(p.stage(), 3, "{hand:?}, manette : {pad} : le gardien");
        }
    }
}

/// Un réglage choisi par le joueur survit à la partie, et le jeu ralentit en solo.
#[test]
fn the_choice_of_the_player_is_kept() {
    let dir = std::env::temp_dir().join(format!("se_une_main_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/quete/assets");
    let mut world = bevy_ecs::world::World::new();
    let mut io = GameIo::load(&mut world, &assets);
    io.set_user_dir(&mut world, dir.clone());
    {
        let mut assist = world.resource_mut::<PlayerAssist>();
        assist.settings.one_hand = Hand::Right;
        assist.settings.game_speed = 0.5;
    }
    io.before_ticks(&mut world, TICK);
    let mut again = bevy_ecs::world::World::new();
    let mut io = GameIo::load(&mut again, &assets);
    io.set_user_dir(&mut again, dir.clone());
    let kept = &again.resource::<PlayerAssist>().settings;
    assert_eq!((kept.one_hand, kept.game_speed), (Hand::Right, 0.5));
    assert_eq!(se_access::game_time(&again, TICK * 2), TICK);
    std::fs::remove_dir_all(&dir).unwrap();
}
