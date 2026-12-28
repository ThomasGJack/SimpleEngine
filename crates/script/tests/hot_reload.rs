//! Validation phase 4 : un script qui déplace un sprite est modifié pendant l'exécution ;
//! le changement s'applique sans redémarrer et la position actuelle est conservée.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use se_command::{EntityId, entity_by_id};
use se_core::Engine;
use se_ecs::{Sprite, Transform};
use se_script::{LogLevel, Script, ScriptHost, register_script_component, run_scripts};

const MOVE_RIGHT: &str = r#"--!strict
local SPEED: number = 2 -- mètres par seconde

function on_tick(self: number, dt: number)
    local t = entity.get(self, "Transform")
    t.translation[1] += SPEED * dt
    entity.set(self, "Transform", t)
end
"#;

const MOVE_UP: &str = r#"--!strict
local SPEED: number = 4

function on_tick(self: number, dt: number)
    local t = entity.get(self, "Transform")
    t.translation[2] += SPEED * dt
    entity.set(self, "Transform", t)
end
"#;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("se_script_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn engine_with_scripts(dir: &std::path::Path) -> (Engine, EntityId) {
    let mut engine = Engine::new(20.0).unwrap();
    register_script_component(&mut engine.registry).unwrap();
    let mut host = ScriptHost::new(dir.to_path_buf(), engine.registry.clone()).unwrap();
    host.watch().unwrap();
    engine.world.insert_non_send(host);
    engine.add_fixed_systems(run_scripts);
    engine.world.spawn((
        Transform::from_xy(0.0, 0.0),
        Sprite::new("carre.png"),
        Script::new("move.luau"),
    ));
    engine.tick(); // attribue les IDs et charge le script
    let mut q = engine.world.query::<&EntityId>();
    let id = *q.iter(&engine.world).next().unwrap();
    (engine, id)
}

fn position(engine: &mut Engine, id: EntityId) -> (f32, f32) {
    let e = entity_by_id(&mut engine.world, id).unwrap();
    let t = engine.world.get::<Transform>(e).unwrap().translation;
    (t.x, t.y)
}

#[test]
fn modified_script_applies_without_restart_and_keeps_position() {
    let dir = temp_dir("reload");
    std::fs::write(dir.join("move.luau"), MOVE_RIGHT).unwrap();
    let (mut engine, id) = engine_with_scripts(&dir);

    engine.run_ticks(19); // 20 ticks au total = 1 s à 2 m/s
    let (x, y) = position(&mut engine, id);
    assert!((x - 2.0).abs() < 1e-4 && y == 0.0, "({x}, {y})");

    // On modifie le fichier pendant que le moteur tourne.
    std::fs::write(dir.join("move.luau"), MOVE_UP).unwrap();
    let host_reloads = |engine: &Engine| {
        engine
            .world
            .get_non_send::<ScriptHost>()
            .unwrap()
            .reload_count()
    };
    let start = Instant::now();
    while host_reloads(&engine) == 0 {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "pas de rechargement"
        );
        std::thread::sleep(Duration::from_millis(20));
        engine.tick();
    }
    let (x_after, y_after) = position(&mut engine, id);
    // La position acquise est conservée : x n'a pas bougé depuis, seul y avance.
    assert!((x_after - x).abs() < 0.2, "x conservé : {x} → {x_after}");
    let ticks_before = engine.tick_count();
    engine.run_ticks(10);
    let (x2, y2) = position(&mut engine, id);
    assert_eq!(x2, x_after, "le nouveau script ne bouge plus en x");
    assert!(
        (y2 - y_after - 2.0).abs() < 1e-3,
        "10 ticks à 4 m/s = 2 m : {y_after} → {y2} (ticks {ticks_before})"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn errors_give_file_and_line_and_keep_old_version() {
    let dir = temp_dir("errors");
    std::fs::write(dir.join("move.luau"), MOVE_RIGHT).unwrap();
    let (mut engine, id) = engine_with_scripts(&dir);

    // Erreur de syntaxe : l'ancienne version reste active.
    std::fs::write(
        dir.join("move.luau"),
        "function on_tick(self, dt)\n  local x = = 1\nend\n",
    )
    .unwrap();
    let mut host = engine.world.remove_non_send::<ScriptHost>().unwrap();
    assert!(host.reload("move.luau").is_err());
    let log = host.logs.entries().last().unwrap().clone();
    assert_eq!(log.level, LogLevel::Error);
    assert_eq!(log.file, "move.luau");
    assert_eq!(log.line, Some(2), "{log}");
    engine.world.insert_non_send(host);
    let (x0, _) = position(&mut engine, id);
    engine.tick();
    assert!(
        position(&mut engine, id).0 > x0,
        "ancienne version toujours active"
    );

    // Erreur d'exécution : fichier + ligne, une seule fois même si elle se répète.
    std::fs::write(
        dir.join("move.luau"),
        "function on_tick(self, dt)\n  local t = entity.get(self, \"Transform\")\n  entity.set(999, \"Transform\", t)\nend\n",
    )
    .unwrap();
    let mut host = engine.world.remove_non_send::<ScriptHost>().unwrap();
    host.reload("move.luau").unwrap();
    engine.world.insert_non_send(host);
    engine.run_ticks(5);
    let host = engine.world.get_non_send::<ScriptHost>().unwrap();
    let errors: Vec<_> = host
        .logs
        .entries()
        .filter(|l| l.level == LogLevel::Error && l.message.contains("999"))
        .collect();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0].line, Some(3), "{}", errors[0]);
    assert!(
        errors[0].message.contains("IDs existants : 1"),
        "{}",
        errors[0]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn sandbox_blocks_os_files_and_global_state() {
    let dir = temp_dir("sandbox");
    std::fs::write(
        dir.join("move.luau"),
        r#"
counter = 0
function on_tick(self, dt)
    counter += 1
end
"#,
    )
    .unwrap();
    let (mut engine, _) = engine_with_scripts(&dir);
    engine.tick();
    let host = engine.world.get_non_send::<ScriptHost>().unwrap();
    let last = host.logs.entries().last().unwrap();
    assert!(
        last.message.contains("l'état doit vivre dans l'ECS"),
        "{last}"
    );

    let host = ScriptHost::new(dir.clone(), engine.registry.clone()).unwrap();
    for forbidden in [
        "io.open('x')",
        "os.execute('ls')",
        "require('x')",
        "loadstring('x')()",
    ] {
        std::fs::write(dir.join("bad.luau"), forbidden).unwrap();
        let mut h = ScriptHost::new(dir.clone(), engine.registry.clone()).unwrap();
        assert!(h.reload("bad.luau").is_err(), "{forbidden} devrait échouer");
    }
    // Boucle infinie interrompue.
    std::fs::write(dir.join("loop.luau"), "while true do end").unwrap();
    let mut h = ScriptHost::new(dir.clone(), engine.registry.clone()).unwrap();
    h.set_budget(Duration::from_millis(50));
    let err = h.reload("loop.luau").unwrap_err().to_string();
    assert!(err.contains("temps maximal"), "{err}");
    // Le démarrage a plus de temps qu'un tick : une machine occupée ne laisse pas un jeu sans règles.
    std::fs::write(
        dir.join("loop.luau"),
        "function on_start()\n  while true do end\nend\n",
    )
    .unwrap();
    let mut h = ScriptHost::new(dir.clone(), engine.registry.clone()).unwrap();
    h.set_budget(Duration::from_millis(50));
    h.load_global("loop.luau").unwrap();
    let from = std::time::Instant::now();
    h.run_tick(&mut engine.world, 0.05);
    assert!(from.elapsed() >= Duration::from_millis(400));
    let logs: Vec<String> = h.logs.entries().map(ToString::to_string).collect();
    assert!(logs.iter().any(|l| l.contains("temps maximal")), "{logs:?}");
    drop(host);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn api_create_query_delete() {
    let dir = temp_dir("api");
    std::fs::write(
        dir.join("move.luau"),
        r#"
function on_tick(self: number, dt: number)
    if world.tick() == 1 then
        local id = entity.create({ Name = "balle", Transform = { translation = {5, 6} } })
        log.info("créée", id, #world.query("Transform"))
    elseif world.tick() == 2 then
        for _, id in world.query("Name") do
            entity.delete(id)
        end
    end
end
"#,
    )
    .unwrap();
    let (mut engine, _) = engine_with_scripts(&dir);
    engine.tick();
    let host = engine.world.get_non_send::<ScriptHost>().unwrap();
    let info = host.logs.entries().last().unwrap().to_string();
    assert_eq!(info, "[info] move.luau : créée 2 2");
    engine.tick();
    let mut q = engine.world.query::<&se_ecs::Name>();
    assert_eq!(q.iter(&engine.world).count(), 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn runaway_allocation_hits_memory_limit_not_the_process() {
    let dir = temp_dir("memoire");
    let (engine, _) = engine_with_scripts(&dir);
    std::fs::write(
        dir.join("gourmand.luau"),
        "local t = {} for i = 1, 100000000 do t[i] = string.rep('x', 64) .. i end",
    )
    .unwrap();
    let mut h = ScriptHost::new(dir.clone(), engine.registry.clone()).unwrap();
    h.set_budget(Duration::from_secs(30));
    h.set_memory_limit(32 * 1024 * 1024).unwrap();
    let err = h.reload("gourmand.luau").unwrap_err().to_string();
    assert!(err.to_lowercase().contains("memory"), "{err}");
    // La machine reste utilisable après l'erreur.
    std::fs::write(dir.join("sobre.luau"), "local x = 1 + 1").unwrap();
    h.reload("sobre.luau").unwrap();
    assert!(h.used_memory() < 32 * 1024 * 1024);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Une entité supprimée par un autre script pendant le tick n'est plus appelée.
#[test]
fn a_despawned_entity_is_not_called_again() {
    let dir = temp_dir("despawn");
    std::fs::write(
        dir.join("move.luau"),
        "function on_tick(self, dt)\n  for _, id in world.query(\"Transform\") do\n    \
         if id ~= self then entity.delete(id) end\n  end\nend\n",
    )
    .unwrap();
    let (mut engine, _) = engine_with_scripts(&dir);
    engine
        .world
        .spawn((Transform::from_xy(1.0, 0.0), Script::new("move.luau")));
    engine.tick();
    let mut q = engine.world.query::<&EntityId>();
    assert_eq!(q.iter(&engine.world).count(), 1);
    let host = engine.world.non_send::<ScriptHost>();
    let errors: Vec<_> = host
        .logs
        .entries()
        .filter(|l| l.level == LogLevel::Error)
        .collect();
    assert!(errors.is_empty(), "{errors:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Erreurs de débutant : le script se charge mais rien ne se passe, ou l'erreur est obscure.
#[test]
fn beginner_mistakes_are_explained() {
    let dir = temp_dir("debutant");
    std::fs::write(
        dir.join("move.luau"),
        "function on_trigger(self) end\nfunction on_mort(self) end\n\
         function on_start(self) message.on(\"mort\", \"on_mort\") end\n\
         function on_tick(self) score = 1 end\n",
    )
    .unwrap();
    let (mut engine, _) = engine_with_scripts(&dir);
    engine.tick();
    std::fs::write(
        dir.join("table.luau"),
        "return { on_tick = function(self, dt) end }\n",
    )
    .unwrap();
    let mut host = engine.world.non_send_mut::<ScriptHost>();
    host.reload("table.luau").unwrap();
    let said = |level: LogLevel| -> String {
        host.logs
            .entries()
            .filter(|l| l.level == level)
            .map(|l| l.message.clone())
            .collect::<Vec<_>>()
            .join("\n")
    };
    let warnings = said(LogLevel::Warn);
    assert!(warnings.contains("« on_trigger » n'est pas"), "{warnings}");
    assert!(warnings.contains("on_enter"), "{warnings}");
    assert!(!warnings.contains("« on_mort »"), "{warnings}");
    assert!(warnings.contains("rendue par « return »"), "{warnings}");
    let errors = said(LogLevel::Error);
    assert!(errors.contains("entity.set(self, \"Data\""), "{errors}");
}

/// Un débutant se trompe de nom : l'erreur donne la fonction fautive et celles qui existent.
#[test]
fn a_wrong_function_name_is_named_with_the_right_ones() {
    let dir = temp_dir("mauvais_nom");
    std::fs::write(
        dir.join("move.luau"),
        "function on_start(self: number)\n    local t = math.abs(-1) entity.destroy(self)\nend\n",
    )
    .unwrap();
    let (mut engine, _) = engine_with_scripts(&dir);
    engine.tick();
    let host = engine.world.get_non_send::<ScriptHost>().unwrap();
    let logs: Vec<_> = host.logs.entries().map(|l| l.message.clone()).collect();
    assert!(
        logs[0].contains("« entity.destroy » n'existe pas") && logs[0].contains("delete"),
        "{logs:?}"
    );
}
