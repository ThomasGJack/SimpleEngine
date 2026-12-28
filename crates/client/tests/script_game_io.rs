//! Actions, audio et traductions accessibles depuis Luau (suite de la phase 7).

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use se_audio::{AudioEngine, Bus};
use se_command::{EntityId, entity_by_id};
use se_core::Engine;
use se_input::PhysicalInput;
use se_script::{
    Data, LogLevel, Script, ScriptHost, ScriptI18n, register_script_component, run_scripts,
};

const SCRIPT: &str = r#"--!strict
function on_tick(self: number, dt: number)
    local d = entity.get(self, "Data")
    if input.just_pressed("jump") then
        d.jumps += 1
        audio.play("effects", "audio/bounce.ogg")
    end
    d.right = input.value("right")
    d.axis = input.axis("left", "right")
    d.greeting = i18n.t("hello", { name = "Ana" })
    if d.jumps >= 2 and i18n.language() ~= "fr" then
        i18n.set_language("fr")
        audio.set_volume("music", 0.25)
        audio.music("audio/bounce.ogg")
    end
    entity.set(self, "Data", d)
end
"#;

fn project(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("se_game_io_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("i18n")).unwrap();
    std::fs::create_dir_all(dir.join("scripts")).unwrap();
    std::fs::create_dir_all(dir.join("audio")).unwrap();
    std::fs::write(
        dir.join("input.toml"),
        "version = 1\n[actions]\njump = [\"Key:Space\", \"Pad:South\"]\nleft = [\"Key:KeyA\"]\nright = [\"Key:KeyD\", \"PadAxis:LeftStickX+\"]\n",
    )
    .unwrap();
    for (lang, name, text) in [
        ("en", "English", "Hello {name}"),
        ("fr", "Français", "Bonjour {name}"),
    ] {
        std::fs::write(
            dir.join(format!("i18n/{lang}.json")),
            format!(r#"{{"version": 1, "language": "{lang}", "name": "{name}", "strings": {{"hello": "{text}"}}}}"#),
        )
        .unwrap();
    }
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    std::fs::copy(
        assets.join("audio/bounce.ogg"),
        dir.join("audio/bounce.ogg"),
    )
    .unwrap();
    std::fs::write(dir.join("scripts/player.luau"), SCRIPT).unwrap();
    dir
}

fn engine_step() -> std::time::Duration {
    std::time::Duration::from_millis(50)
}

fn data(engine: &mut Engine, id: EntityId) -> serde_json::Map<String, serde_json::Value> {
    let e = entity_by_id(&mut engine.world, id).unwrap();
    engine.world.get::<Data>(e).unwrap().0.clone()
}

#[test]
fn scripts_read_actions_play_sounds_and_translate() {
    let dir = project("ok");
    let mut engine = Engine::new(20.0).unwrap();
    register_script_component(&mut engine.registry).unwrap();
    let host = ScriptHost::new(dir.join("scripts"), engine.registry.clone()).unwrap();
    engine.world.insert_non_send(host);
    engine.add_fixed_systems(run_scripts);
    let mut start = serde_json::Map::new();
    start.insert("jumps".into(), 0.into());
    engine
        .world
        .spawn((Script::new("player.luau"), Data(start)));

    let mut io = client::game_io::GameIo::load(&mut engine.world, &dir);
    assert!(io.has_actions(), "{:?}", io.messages);
    io.set_audio(AudioEngine::new_silent().unwrap());

    let frame = |engine: &mut Engine, io: &mut client::game_io::GameIo| {
        io.before_ticks(&mut engine.world, engine_step());
        engine.tick();
        io.after_ticks(&mut engine.world);
    };
    frame(&mut engine, &mut io);
    let id = *engine
        .world
        .query::<&EntityId>()
        .iter(&engine.world)
        .next()
        .unwrap();
    assert_eq!(data(&mut engine, id)["greeting"], "Hello Ana");

    // Appui court entre deux ticks (clavier) : vu une seule fois.
    io.input_mut()
        .unwrap()
        .press(PhysicalInput::Key("Space".into()));
    frame(&mut engine, &mut io);
    io.input_mut()
        .unwrap()
        .release(&PhysicalInput::Key("Space".into()));
    frame(&mut engine, &mut io);
    assert_eq!(data(&mut engine, id)["jumps"], 1);
    assert_eq!(io.audio().unwrap().played_count(Bus::Effects), 1);

    // Manette : bouton A puis stick à droite.
    io.input_mut()
        .unwrap()
        .handle_pad_button(se_input::gilrs::Button::South, true);
    io.input_mut()
        .unwrap()
        .set_axis(se_input::gilrs::Axis::LeftStickX, 1.0);
    frame(&mut engine, &mut io);
    frame(&mut engine, &mut io);
    let d = data(&mut engine, id);
    assert_eq!(d["jumps"], 2);
    assert_eq!(d["right"], 1.0);
    assert_eq!(d["axis"], 1.0);
    // Au 2e saut : langue française, volume musique, musique lancée.
    assert_eq!(d["greeting"], "Bonjour Ana");
    let audio = io.audio().unwrap();
    assert_eq!(audio.volume(Bus::Music), 0.25);
    assert_eq!(audio.played_count(Bus::Music), 1);
    assert_eq!(engine.world.resource::<ScriptI18n>().0.language(), "fr");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn script_errors_name_what_exists() {
    let dir = project("err");
    std::fs::write(
        dir.join("scripts/bad.luau"),
        "function on_tick(self: number, dt: number)\n    input.pressed(\"sauter\")\nend\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("scripts/bad_bus.luau"),
        "function on_tick(self: number, dt: number)\n    audio.play(\"voix\", \"audio/bounce.ogg\")\nend\n",
    )
    .unwrap();
    let mut engine = Engine::new(20.0).unwrap();
    register_script_component(&mut engine.registry).unwrap();
    let host = ScriptHost::new(dir.join("scripts"), engine.registry.clone()).unwrap();
    engine.world.insert_non_send(host);
    engine.add_fixed_systems(run_scripts);
    engine.world.spawn(Script::new("bad.luau"));
    engine.world.spawn(Script::new("bad_bus.luau"));
    let _io = client::game_io::GameIo::load(&mut engine.world, &dir);
    engine.tick();
    let host = engine.world.get_non_send::<ScriptHost>().unwrap();
    let errors: Vec<String> = host
        .logs
        .entries()
        .filter(|l| l.level == LogLevel::Error)
        .map(ToString::to_string)
        .collect();
    let all = errors.join("\n");
    assert!(
        all.contains("« sauter » inconnue") && all.contains("jump, left, right"),
        "{all}"
    );
    assert!(all.contains("bad.luau:2"), "fichier + ligne : {all}");
    assert!(
        all.contains("« voix »") && all.contains("music, effects, ui"),
        "{all}"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

/// Phase 55 : un script passe la musique en combat (`audio.music_state`) puis la relâche.
#[test]
fn script_drives_dynamic_music() {
    let dir = project("music");
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    for f in ["music_exploration.ogg", "music_combat.ogg"] {
        std::fs::copy(assets.join("audio").join(f), dir.join("audio").join(f)).unwrap();
    }
    std::fs::write(
        dir.join("audio/music.toml"),
        "version = 1\ndefault = \"exploration\"\n\n[[states]]\nname = \"exploration\"\ntrack = \"audio/music_exploration.ogg\"\n\n[[states]]\nname = \"combat\"\ntrack = \"audio/music_combat.ogg\"\npriority = 10\nfade_secs = 0.5\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("scripts/combat.luau"),
        r#"--!strict
function on_tick(self: number, dt: number)
    local d = entity.get(self, "Data")
    d.t += 1
    if d.t == 1 then
        audio.music_state("combat")
    elseif d.t == 3 then
        audio.release_music_state("combat")
    end
    entity.set(self, "Data", d)
end
"#,
    )
    .unwrap();
    let mut engine = Engine::new(20.0).unwrap();
    register_script_component(&mut engine.registry).unwrap();
    let host = ScriptHost::new(dir.join("scripts"), engine.registry.clone()).unwrap();
    engine.world.insert_non_send(host);
    engine.add_fixed_systems(run_scripts);
    let mut start = serde_json::Map::new();
    start.insert("t".into(), 0.into());
    engine
        .world
        .spawn((Script::new("combat.luau"), Data(start)));
    let mut io = client::game_io::GameIo::load(&mut engine.world, &dir);
    io.set_audio(AudioEngine::new_silent().unwrap());

    let mut music = Vec::new();
    for _ in 0..4 {
        io.before_ticks(&mut engine.world, engine_step());
        engine.tick();
        io.after_ticks(&mut engine.world);
        let current = io.audio().unwrap().current_music().map(Path::to_path_buf);
        music.push(
            current
                .unwrap()
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned(),
        );
    }
    assert_eq!(
        music,
        [
            "music_combat.ogg",
            "music_combat.ogg",
            "music_exploration.ogg",
            "music_exploration.ogg"
        ],
        "{:?}",
        io.messages
    );
    std::fs::remove_dir_all(dir).unwrap();
}

/// Phase 128 : un script met le jeu en pause et utilise un bus du projet ; la console est
/// relue quand l'IA la modifie.
#[test]
fn script_changes_the_mix_and_uses_a_project_bus() {
    let dir = std::env::temp_dir().join(format!("se_client_mix_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("audio")).unwrap();
    std::fs::create_dir_all(dir.join("scripts")).unwrap();
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/audio");
    std::fs::copy(repo.join("bounce.ogg"), dir.join("audio/bounce.ogg")).unwrap();
    std::fs::write(
        dir.join("audio/mixer.toml"),
        "version = 1\n[[buses]]\nname = \"footsteps\"\nparent = \"effects\"\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("scripts/mix.luau"),
        r#"
function on_tick(self: number, dt: number)
    local d = entity.get(self, "Data")
    d.t += 1
    if d.t == 1 then
        audio.play("footsteps", "audio/bounce.ogg")
        d.buses = #audio.buses()
        local ok, err = pcall(function() audio.set_mix("boss") end)
        d.err = tostring(err)
        audio.set_mix("pause", 0.1)
        d.mix = audio.mix()
    elseif d.t == 2 then
        audio.set_mix(nil)
    end
    entity.set(self, "Data", d)
end
"#,
    )
    .unwrap();
    let mut engine = Engine::new(20.0).unwrap();
    register_script_component(&mut engine.registry).unwrap();
    let host = ScriptHost::new(dir.join("scripts"), engine.registry.clone()).unwrap();
    engine.world.insert_non_send(host);
    engine.add_fixed_systems(run_scripts);
    let mut start = serde_json::Map::new();
    start.insert("t".into(), 0.into());
    let entity = engine
        .world
        .spawn((Script::new("mix.luau"), Data(start)))
        .id();
    let mut io = client::game_io::GameIo::load(&mut engine.world, &dir);
    io.set_audio(AudioEngine::new_silent().unwrap());

    let mut mixes = Vec::new();
    for _ in 0..2 {
        io.before_ticks(&mut engine.world, engine_step());
        engine.tick();
        io.after_ticks(&mut engine.world);
        mixes.push(io.audio().unwrap().mix().to_owned());
    }
    assert_eq!(mixes, ["pause", "game"], "{:?}", io.messages);
    let data = &engine.world.get::<Data>(entity).unwrap().0;
    assert_eq!(data["buses"], 7.0);
    assert_eq!(data["mix"], "pause");
    let err = data["err"].as_str().unwrap();
    assert!(err.contains("game, menu, pause, cinematic"), "{err}");
    let audio = io.audio().unwrap();
    assert_eq!(audio.played_count(audio.bus("footsteps").unwrap()), 1);
    assert!(engine.world.contains_resource::<se_audio::AudioMonitor>());

    // L'IA ajoute un bus pendant le jeu : pris en compte sans redémarrer.
    std::fs::write(
        dir.join("audio/mixer.toml"),
        "version = 1\n[[buses]]\nname = \"rain\"\nparent = \"ambience\"\n",
    )
    .unwrap();
    io.reload(&mut engine.world);
    io.after_ticks(&mut engine.world);
    assert!(io.audio().unwrap().bus("rain").is_ok());
    std::fs::remove_dir_all(dir).unwrap();
}

/// En ligne, la session a son propre moteur audio : les sons des scripts du joueur y passent.
#[test]
fn online_scripts_play_on_the_session_audio() {
    let dir = std::env::temp_dir().join(format!("se_son_en_ligne_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let music = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/audio/music_menu.ogg");
    std::fs::copy(music, dir.join("theme.ogg")).unwrap();
    let mut world = se_ecs::world::World::new();
    let mut io = client::game_io::GameIo::load(&mut world, &dir);
    let mut engine = Some(AudioEngine::new_silent().unwrap());
    let ask = |world: &mut se_ecs::world::World, path: &str| {
        let mut queue = world.resource_mut::<se_script::ScriptAudio>();
        queue.push(se_script::AudioRequest::Music { path: path.into() });
    };
    ask(&mut world, "theme.ogg");
    io.play_scripts(&mut world, &mut engine);
    let playing = engine.as_ref().unwrap().current_music();
    assert!(
        playing.is_some_and(|p| p.ends_with("theme.ogg")),
        "{:?}",
        io.messages
    );
    ask(&mut world, "absent.ogg");
    io.play_scripts(&mut world, &mut engine);
    assert!(
        io.messages.iter().any(|m| m.contains("absent.ogg")),
        "{:?}",
        io.messages
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Retour au menu : les sons de la scène quittée s'éteignent, le clic du bouton finit.
#[test]
fn leaving_a_scene_ends_its_sounds() {
    let dir = std::env::temp_dir().join(format!("se_son_scene_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let long = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/audio/music_menu.ogg");
    std::fs::copy(long, dir.join("long.ogg")).unwrap();
    for (bus, goes_on) in [("effects", false), ("ui", true)] {
        let mut world = se_ecs::world::World::new();
        let mut io = client::game_io::GameIo::load(&mut world, &dir);
        io.set_audio(AudioEngine::new_silent().unwrap());
        world
            .resource_mut::<se_script::ScriptAudio>()
            .push(se_script::AudioRequest::Play {
                bus: bus.into(),
                path: "long.ogg".into(),
            });
        let mut heard = |world: &mut se_ecs::world::World| {
            io.after_ticks(world);
            let audio = io.open_audio(world).unwrap();
            audio.render_silent(200);
            let mut peak = 0.0_f32;
            audio.render_offline(200, |block| {
                peak = block.iter().fold(peak, |p, x| p.max(x.abs()));
            });
            peak
        };
        assert!(heard(&mut world) > 0.001, "{bus}");
        se_core::SceneLoads::bump(&mut world);
        assert_eq!(heard(&mut world) > 0.001, goes_on, "{bus}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Un script vise à la souris : le point du monde arrive tel quel, `nil` tant qu'il n'y en a pas.
#[test]
fn scripts_read_where_the_mouse_points() {
    let dir = std::env::temp_dir().join(format!("se_visee_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("vise.luau"),
        "--!strict\nfunction on_tick(self: number, dt: number)\n    \
         local cible = input.mouse_position()\n    \
         if cible then entity.patch(self, \"Data\", { x = cible[1], y = cible[2] }) end\nend\n",
    )
    .unwrap();
    let mut engine = Engine::new(20.0).unwrap();
    register_script_component(&mut engine.registry).unwrap();
    let host = ScriptHost::new(&dir, engine.registry.clone()).unwrap();
    engine.world.insert_non_send(host);
    engine.add_fixed_systems(run_scripts);
    let entity = engine
        .world
        .spawn((Script::new("vise.luau"), Data::default()))
        .id();
    engine.tick();
    assert!(engine.world.get::<Data>(entity).unwrap().0.is_empty());
    let camera = se_render::Camera2d::new(glam::Vec2::new(2.0, 0.0), 10.0);
    let cursor = Some(glam::Vec2::new(500.0, 125.0));
    client::pick::aim(&mut engine.world, &camera, cursor, Some((1000, 500)));
    engine.tick();
    let data = &engine.world.get::<Data>(entity).unwrap().0;
    assert_eq!(
        (data["x"].as_f64(), data["y"].as_f64()),
        (Some(2.0), Some(2.5))
    );
    std::fs::remove_dir_all(&dir).unwrap();
}
