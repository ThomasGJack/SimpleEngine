//! Phase 102 (Élan 5) : cache de bytecode, compilation native, budget et rapport par script.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::time::Duration;

use se_core::Engine;
use se_ecs::Transform;
use se_script::{
    LogLevel, Script, ScriptBudget, ScriptHost, register_script_component, run_scripts,
};

const WALK: &str = r#"--!strict
local SPEED: number = 2

function on_tick(self: number, dt: number)
    local t = entity.get(self, "Transform")
    t.translation[1] += SPEED * dt
    entity.set(self, "Transform", t)
end
"#;

const SLOW: &str = r#"--!strict
function on_tick(self: number, dt: number)
    local s = 0
    for i = 1, 2000000 do
        s += math.sqrt(i)
    end
end
"#;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("se_script_elan_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn engine_with(dir: &Path) -> Engine {
    let mut engine = Engine::new(20.0).unwrap();
    register_script_component(&mut engine.registry).unwrap();
    let host = ScriptHost::new(dir.to_path_buf(), engine.registry.clone()).unwrap();
    engine.world.insert_non_send(host);
    engine.add_fixed_systems(run_scripts);
    engine
}

#[test]
fn report_counts_calls_per_script_and_flags_slow_scripts() {
    let dir = temp_dir("report");
    std::fs::write(dir.join("walk.luau"), WALK).unwrap();
    std::fs::write(dir.join("slow.luau"), SLOW).unwrap();
    let mut engine = engine_with(&dir);
    engine
        .world
        .get_non_send_mut::<ScriptHost>()
        .unwrap()
        .set_script_budget(ScriptBudget {
            per_script: Duration::from_micros(200),
            per_tick: Duration::from_millis(50),
        });
    for i in 0..50 {
        engine
            .world
            .spawn((Transform::from_xy(i as f32, 0.0), Script::new("walk.luau")));
    }
    engine
        .world
        .spawn((Transform::IDENTITY, Script::new("slow.luau")));
    engine.run_ticks(4);
    let host = engine.world.get_non_send::<ScriptHost>().unwrap();
    let report = host.script_report();
    assert_eq!(report.ticks, 4);
    assert_eq!(report.calls, 51);
    let walk = report
        .scripts
        .iter()
        .find(|s| s.script == "walk.luau")
        .unwrap();
    assert_eq!(walk.calls, 50);
    let slow = report
        .scripts
        .iter()
        .find(|s| s.script == "slow.luau")
        .unwrap();
    assert_eq!(slow.calls, 1);
    assert!(slow.over_budget >= 1, "{slow:?}");
    // Le script lent est signalé une fois dans la console, pas à chaque tick.
    let warnings = host
        .logs
        .entries()
        .filter(|l| {
            l.level == LogLevel::Warn && l.file == "slow.luau" && l.message.contains("script lent")
        })
        .count();
    assert_eq!(warnings, 1);
    // Le rapport se sérialise (outil MCP).
    let json = serde_json::to_value(&report).unwrap();
    assert!(json["scripts"].as_array().unwrap().len() == 2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn reload_to_known_source_reuses_bytecode_and_disk_cache_survives_restart() {
    let dir = temp_dir("cache");
    let cache = dir.join(".cache");
    std::fs::write(dir.join("walk.luau"), WALK).unwrap();
    std::fs::write(dir.join("b.luau"), WALK).unwrap();
    let mut engine = engine_with(&dir);
    let mut host = engine.world.get_non_send_mut::<ScriptHost>().unwrap();
    host.set_bytecode_cache_dir(Some(cache.clone()));
    host.reload("walk.luau").unwrap();
    // Même texte dans un autre fichier : bytecode partagé.
    host.reload("b.luau").unwrap();
    std::fs::write(dir.join("walk.luau"), "function on_tick() end\n").unwrap();
    host.reload("walk.luau").unwrap();
    std::fs::write(dir.join("walk.luau"), WALK).unwrap();
    host.reload("walk.luau").unwrap();
    let stats = host.bytecode_stats();
    assert_eq!(stats.compiled, 2, "{stats:?}");
    assert_eq!(stats.memory_hits, 2, "{stats:?}");

    // Redémarrage : le disque évite toute compilation.
    let registry = engine.registry.clone();
    let mut fresh = ScriptHost::new(dir.clone(), registry).unwrap();
    fresh.set_bytecode_cache_dir(Some(cache));
    let (n, errors) = fresh.precompile(["walk.luau", "absent.luau"]);
    assert_eq!(n, 1);
    assert_eq!(errors.len(), 1);
    assert!(errors[0].to_string().contains("absent.luau"));
    assert_eq!(fresh.bytecode_stats().disk_hits, 1);
    assert_eq!(fresh.bytecode_stats().compiled, 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn syntax_errors_still_name_file_and_line() {
    let dir = temp_dir("syntax");
    std::fs::write(dir.join("bad.luau"), "local x = 1\nlocal = 2\n").unwrap();
    let engine = engine_with(&dir);
    let mut host = ScriptHost::new(dir.clone(), engine.registry.clone()).unwrap();
    let err = host.reload("bad.luau").unwrap_err().to_string();
    assert!(err.contains("bad.luau") && err.contains('2'), "{err}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn native_code_is_still_interrupted_and_gives_same_results() {
    let dir = temp_dir("native");
    std::fs::write(
        dir.join("loop.luau"),
        "function on_tick(self: number, dt: number)\n    while true do end\nend\n",
    )
    .unwrap();
    std::fs::write(dir.join("walk.luau"), WALK).unwrap();
    let mut results = Vec::new();
    for native in [true, false] {
        let mut engine = engine_with(&dir);
        {
            let mut host = engine.world.get_non_send_mut::<ScriptHost>().unwrap();
            host.set_native(native);
            host.set_budget(Duration::from_millis(30));
            let cpu = cfg!(any(target_arch = "x86_64", target_arch = "aarch64"));
            assert_eq!(host.native_enabled(), native && cpu);
        }
        let looping = engine
            .world
            .spawn((Transform::IDENTITY, Script::new("loop.luau")))
            .id();
        let walker = engine
            .world
            .spawn((Transform::IDENTITY, Script::new("walk.luau")))
            .id();
        engine.run_ticks(3);
        let host = engine.world.get_non_send::<ScriptHost>().unwrap();
        assert!(
            host.logs
                .entries()
                .any(|l| l.message.contains("temps maximal")),
            "boucle infinie interrompue (natif = {native})"
        );
        let _ = looping;
        results.push(engine.world.get::<Transform>(walker).unwrap().translation);
    }
    assert_eq!(
        results[0], results[1],
        "natif et interprété donnent le même résultat"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
