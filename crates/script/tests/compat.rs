//! Phase 157 : une fonction Luau remplacée marche encore, avertit avec la nouvelle écriture,
//! puis explique quoi écrire une fois retirée.

#![allow(clippy::unwrap_used)]

use bevy_ecs::world::World;
use se_compat::{Replacements, Version};
use se_ecs::ComponentRegistry;
use se_script::{LogLevel, ScriptHost, register_script_component};

const TABLE: &str = r#"
[[replaced]]
kind = "luau"
old = "entity.has"
new = "entity.exists"
since = "0.3.0"
removed_in = "0.5.0"
[[replaced]]
kind = "luau"
old = "scene.spawn"
new = "entity.create"
write = "entity.create({ Name = nom })"
adapter = "function(new, name) return new({ Name = name }) end"
since = "0.3.0"
removed_in = "0.5.0"
"#;

fn run(source: &str, engine: Version) -> (Vec<String>, Vec<String>, World) {
    let dir = std::env::temp_dir().join(format!(
        "se-compat-{}-{}-{}",
        std::process::id(),
        engine,
        source.len()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("jeu.luau"), source).unwrap();
    let mut registry = ComponentRegistry::with_base_components();
    register_script_component(&mut registry).unwrap();
    let mut host = ScriptHost::new(&dir, registry).unwrap();
    host.set_replacements(Replacements::from_toml(TABLE, "test").unwrap(), engine);
    host.load_global("jeu.luau").unwrap();
    let mut world = World::new();
    for _ in 0..5 {
        host.run_tick(&mut world, 0.05);
    }
    let of = |level: LogLevel| -> Vec<String> {
        host.logs
            .entries()
            .filter(|e| e.level == level)
            .map(ToString::to_string)
            .collect()
    };
    let out = (of(LogLevel::Warn), of(LogLevel::Error));
    std::fs::remove_dir_all(&dir).unwrap();
    (out.0, out.1, world)
}

const SCRIPT: &str = "function on_start()\n    local id = scene.spawn(\"caisse\")\n    assert(entity.has(id) == true)\nend\nfunction on_tick(dt)\n    assert(entity.has(999) == false)\nend\n";

#[test]
fn a_replaced_function_still_works_and_warns_once_per_line() {
    let (warnings, errors, mut world) = run(SCRIPT, Version::new(0, 4, 0));
    assert!(errors.is_empty(), "{errors:?}");
    // Trois lignes, un avertissement chacune, malgré cinq ticks.
    assert_eq!(warnings.len(), 3, "{warnings:#?}");
    assert!(
        warnings.iter().any(|w| w.contains("jeu.luau:6")
            && w.contains("entity.has")
            && w.contains("0.5.0")
            && w.contains("écrire : entity.exists")),
        "{warnings:#?}"
    );
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("jeu.luau:2") && w.contains("entity.create({ Name = nom })")),
        "{warnings:#?}"
    );
    let names: Vec<String> = world
        .query::<&se_ecs::Name>()
        .iter(&world)
        .map(|n| n.0.clone())
        .collect();
    assert_eq!(names, ["caisse"]);
}

#[test]
fn a_removed_function_says_what_to_write() {
    let (warnings, errors, _) = run(SCRIPT, Version::new(0, 5, 0));
    assert!(warnings.is_empty(), "{warnings:?}");
    assert!(
        errors
            .iter()
            .any(|e| e.contains("n'existe plus depuis la 0.5.0") && e.contains("entity.exists")),
        "{errors:#?}"
    );
}
