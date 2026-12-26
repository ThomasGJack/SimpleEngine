//! Écrans d'options livrés avec le moteur : ce que le joueur y change agit sans un script, et
//! revient à la partie suivante.
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::time::Duration;

use client::game_io::GameIo;
use client::game_ui::{load_flow, on_events, sync_settings};
use client::player_options::{PlayerOptions, set_background};
use se_audio::{AudioEngine, Bus};
use se_ecs::world::World;
use se_input::PhysicalInput;
use se_render::{PostSettings, Quality, TextureFilter};
use se_script::ScriptActions;
use se_ui::{UiFlow, UiValue, templates};

struct Game {
    world: World,
    io: GameIo,
}

impl Game {
    fn start(dir: &Path) -> Self {
        let assets = dir.join("assets");
        let mut world = World::new();
        let mut io = GameIo::load(&mut world, &assets);
        io.set_user_dir(&mut world, dir.join("joueur"));
        io.set_audio(AudioEngine::new_silent().unwrap());
        let (loaded, messages) = load_flow(&mut world, &assets, Some("options.audio"));
        assert!(loaded, "{messages:?}");
        let mut game = Self { world, io };
        game.frame();
        game
    }

    fn frame(&mut self) {
        sync_settings(&mut self.world);
        let events = self.flow().take_events();
        assert_eq!(on_events(&mut self.world, &events), None);
        self.io.before_ticks(&mut self.world, Duration::ZERO);
        self.io.apply_volumes(&self.world);
        sync_settings(&mut self.world);
    }

    fn flow(&mut self) -> se_ecs::change_detection::Mut<'_, UiFlow> {
        self.world.get_non_send_mut::<UiFlow>().unwrap()
    }

    fn set(&mut self, screen: &str, key: &str, value: UiValue) {
        let mut flow = self.flow();
        if flow.current() != Some(screen) {
            flow.reset(screen).unwrap();
        }
        flow.set_value(&format!("{screen}.{key}"), value).unwrap();
        self.frame();
    }

    fn click(&mut self, screen: &str, key: &str) {
        let mut flow = self.flow();
        if flow.current() != Some(screen) {
            flow.reset(screen).unwrap();
        }
        let events = flow.click(&format!("{screen}.{key}")).unwrap();
        flow.take_events();
        assert_eq!(on_events(&mut self.world, &events), None);
        self.frame();
    }

    fn shown(&mut self, key: &str) -> UiValue {
        self.flow().stored(key).unwrap().clone()
    }

    fn volume(&self, bus: Bus) -> f32 {
        self.io.audio().unwrap().volume(bus)
    }

    fn options(&self) -> &PlayerOptions {
        self.world.resource::<PlayerOptions>()
    }
}

fn project(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("se_options_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("assets/ui")).unwrap();
    let rows = [se_ui::templates::ControlRow {
        action: "sauter".into(),
        label: "Sauter".into(),
        key: "Espace".into(),
        pad: String::new(),
    }];
    for doc in templates::instantiate("options", Some(&rows)).unwrap() {
        std::fs::write(
            dir.join(format!("assets/ui/{}.seui", doc.name)),
            serde_json::to_string(&doc).unwrap(),
        )
        .unwrap();
    }
    std::fs::write(
        dir.join("assets/input.toml"),
        "version = 1\n[settings]\nmouse_sensitivity = 0.2\n[actions]\nsauter = [\"Key:Space\"]\n",
    )
    .unwrap();
    dir
}

#[test]
fn volumes_follow_the_sliders_and_come_back() {
    let dir = project("son");
    let mut game = Game::start(&dir);
    // Avant tout choix : les valeurs écrites dans l'écran du projet.
    assert_eq!(game.io.audio().unwrap().master_volume(), 0.8);
    assert_eq!(game.volume(Bus::Music), 0.55);
    game.set("options.audio", "music", UiValue::Number(20.0));
    game.set("options.audio", "sfx", UiValue::Number(0.0));
    assert_eq!(game.volume(Bus::Music), 0.2);
    assert_eq!(game.volume(Bus::Effects), 0.0);
    assert_eq!(game.volume(Bus::Ambience), 0.0);
    // Une autre fenêtre devant : silence, sauf si le joueur veut entendre.
    set_background(&mut game.world, true);
    game.frame();
    assert_eq!(game.io.audio().unwrap().master_volume(), 0.0);
    game.set("options.audio", "background", UiValue::Bool(true));
    assert_eq!(game.io.audio().unwrap().master_volume(), 0.8);

    let mut game = Game::start(&dir);
    assert_eq!(game.volume(Bus::Music), 0.2);
    assert_eq!(game.shown("options.audio.music"), UiValue::Number(20.0));
    game.click("options.audio", "defaults");
    assert_eq!(game.volume(Bus::Music), 0.55);
    assert_eq!(Game::start(&dir).volume(Bus::Music), 0.55);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn graphics_choices_change_the_picture() {
    let dir = project("image");
    let mut game = Game::start(&dir);
    // Rien de choisi : le jeu garde ses réglages, sa fenêtre et ses images.
    let base = PostSettings::preset(Quality::High);
    let adjusted = |game: &Game| {
        let mut post = base.clone();
        game.options().adjust(&mut post);
        post
    };
    assert_eq!(adjusted(&game), base);
    assert_eq!(game.options().quality(), None);
    assert_eq!(game.options().window(), (None, None));
    assert_eq!(
        (game.options().vsync(), game.options().fps_limit()),
        (None, None)
    );

    game.set("options.graphics", "preset", UiValue::Text("Bas".into()));
    let low = adjusted(&game);
    assert_eq!(game.options().quality(), Some(se_ecs::RenderQuality::Low));
    assert!(!low.shadows.enabled && low.render_scale == 0.7, "{low:?}");
    assert!(low.culling.lod_error_px > base.culling.lod_error_px);
    game.set("options.graphics", "mode", UiValue::Text("Fenêtré".into()));
    game.set(
        "options.graphics",
        "resolution",
        UiValue::Text("1280 × 720".into()),
    );
    game.set("options.graphics", "vsync", UiValue::Bool(false));
    game.set("options.graphics", "fps", UiValue::Text("144".into()));
    game.set(
        "options.graphics",
        "filter",
        UiValue::Text("Lisse (linear)".into()),
    );

    let mut game = Game::start(&dir);
    let options = game.options();
    assert_eq!(options.window(), (Some(false), Some((1280, 720))));
    assert_eq!(
        (options.vsync(), options.fps_limit()),
        (Some(false), Some(144.0))
    );
    assert_eq!(options.filter(), Some(TextureFilter::Linear));
    game.set("options.graphics", "fps", UiValue::Text("Illimitée".into()));
    assert_eq!(game.options().fps_limit(), Some(0.0));
    game.click("options.graphics", "defaults");
    assert_eq!(adjusted(&game), base);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn mouse_and_keys_are_those_of_the_player() {
    let dir = project("touches");
    let mut game = Game::start(&dir);
    let mouse = |game: &Game| game.world.resource::<ScriptActions>().mouse_sensitivity;
    let near = |a: f32, b: f32| assert!((a - b).abs() < 1e-4, "{a} au lieu de {b}");
    near(mouse(&game), 0.2);
    game.set("options.controls", "mouse", UiValue::Number(70.0));
    near(mouse(&game), 0.4);
    game.set("options.controls", "invert", UiValue::Bool(true));
    let inverted = |game: &mut Game| {
        game.io
            .players_mut()
            .unwrap()
            .map()
            .settings()
            .invert_mouse_y
    };
    assert!(inverted(&mut game));

    let key = "options.controls.key.sauter";
    assert_eq!(game.shown(key), UiValue::Text("Espace".into()));
    game.click("options.controls", "key.sauter");
    assert_eq!(game.shown(key), UiValue::Text("…".into()));
    let key_j = PhysicalInput::Key("KeyJ".into());
    game.io.input_mut().unwrap().press(key_j);
    game.frame();
    assert_eq!(game.shown(key), UiValue::Text("J".into()));

    let mut game = Game::start(&dir);
    near(mouse(&game), 0.4);
    assert!(inverted(&mut game));
    game.flow().reset("options.controls").unwrap();
    game.frame();
    assert_eq!(game.shown(key), UiValue::Text("J".into()));
    game.click("options.controls", "defaults");
    near(mouse(&game), 0.2);
    assert_eq!(game.shown(key), UiValue::Text("Espace".into()));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Phase 175 : le bouton « Régler pour mon PC » demande la cadence choisie, puis l'arrêt ;
/// « Rétablir par défaut » oublie aussi ce qui a été trouvé.
#[test]
fn the_tuning_button_asks_for_the_chosen_frame_rate() {
    let dir = project("reglage");
    let mut game = Game::start(&dir);
    game.world
        .get_resource_or_insert_with(se_ecs::AutoTune::default)
        .hosted = true;
    let tune = |game: &Game| game.world.resource::<se_ecs::AutoTune>().clone();
    game.set("options.graphics", "fps", UiValue::Text("144".into()));
    game.click("options.graphics", "tune");
    assert_eq!(tune(&game).wanted.unwrap().fps, 144.0);
    assert!(!tune(&game).stop);
    game.click("options.graphics", "tune");
    assert!(tune(&game).stop);
    assert!(!tune(&game).forget);
    game.click("options.graphics", "defaults");
    assert!(tune(&game).forget);
    std::fs::remove_dir_all(&dir).unwrap();
}
