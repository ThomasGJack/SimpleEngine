//! Phase 58 : débogueur Luau. Un point d'arrêt arrête le script (l'entité ne bouge plus),
//! on lit la pile et on évalue une expression, puis `continue` et `step` reprennent.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use se_command::{EntityId, entity_by_id};
use se_core::Engine;
use se_ecs::Transform;
use se_script::{Script, ScriptHost, register_script_component, run_scripts};

const SCRIPT: &str = r#"--!strict
local SPEED: number = 2

local function step_x(t, dt: number)
    t.translation[1] += SPEED * dt
    return t
end

function on_tick(self: number, dt: number)
    local t = entity.get(self, "Transform")
    t = step_x(t, dt)
    entity.set(self, "Transform", t)
end
"#;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("se_debug_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn setup(name: &str) -> (Engine, EntityId) {
    let dir = temp_dir(name);
    std::fs::write(dir.join("move.luau"), SCRIPT).unwrap();
    let mut engine = Engine::new(20.0).unwrap();
    register_script_component(&mut engine.registry).unwrap();
    let host = ScriptHost::new(dir, engine.registry.clone()).unwrap();
    engine.world.insert_non_send(host);
    engine.add_fixed_systems(run_scripts);
    engine
        .world
        .spawn((Transform::from_xy(0.0, 0.0), Script::new("move.luau")));
    engine.tick();
    let mut q = engine.world.query::<&EntityId>();
    let id = *q.iter(&engine.world).next().unwrap();
    (engine, id)
}

fn x(engine: &mut Engine, id: EntityId) -> f32 {
    let e = entity_by_id(&mut engine.world, id).unwrap();
    engine.world.get::<Transform>(e).unwrap().translation.x
}

fn host(engine: &mut Engine) -> bevy_ecs::world::Mut<'_, ScriptHost> {
    engine.world.non_send_mut::<ScriptHost>()
}

#[test]
fn breakpoint_stops_script_then_continue_and_step() {
    let (mut engine, id) = setup("bp");
    let x0 = x(&mut engine, id);
    assert!(x0 > 0.0, "le script tourne avant le point d'arrêt");

    // Ligne 12 = entity.set : on s'arrête avant l'écriture.
    assert_eq!(
        host(&mut engine).set_breakpoint("move.luau", 12).unwrap(),
        12
    );
    engine.tick();
    let pause = host(&mut engine).paused().cloned().expect("script arrêté");
    assert_eq!(pause.file, "move.luau");
    assert_eq!(pause.line, 12);
    assert_eq!(pause.reason, "breakpoint");
    assert_eq!(pause.entity, Some(id));
    assert_eq!(pause.stack[0].function, "on_tick");
    assert_eq!(x(&mut engine, id), x0, "entity.set pas encore exécuté");

    // Pendant l'arrêt, les ticks n'exécutent plus le script.
    for _ in 0..5 {
        engine.tick();
    }
    assert_eq!(x(&mut engine, id), x0);
    assert!(host(&mut engine).is_paused());

    // Évaluation dans l'environnement du script (globales + API, `self` = entité arrêtée).
    let mut h = engine.world.remove_non_send::<ScriptHost>().unwrap();
    // Globales du script (les `local` ne sont pas visibles : limite de Luau).
    let v = h
        .debug_eval(&mut engine.world, None, "type(on_tick)")
        .unwrap();
    assert_eq!(v, serde_json::json!("function"));
    let v = h
        .debug_eval(
            &mut engine.world,
            None,
            "entity.get(self, \"Transform\").translation[1]",
        )
        .unwrap();
    assert!((v.as_f64().unwrap() as f32 - x0).abs() < 1e-5);
    let err = h.debug_eval(&mut engine.world, None, "1 +").unwrap_err();
    assert!(err.to_string().contains("evaluation"), "{err}");
    engine.world.insert_non_send(h);

    // Continue : ce tick se termine (l'écriture se fait), on s'arrête de nouveau au
    // tick suivant.
    assert!(host(&mut engine).debug_continue());
    engine.tick();
    assert!(x(&mut engine, id) > x0);
    assert!(!host(&mut engine).is_paused());
    engine.tick();
    assert_eq!(host(&mut engine).paused().unwrap().line, 12);

    // Pas à pas depuis la ligne 12 : fin de on_tick (le tick se termine), puis le tick
    // suivant s'arrête à la ligne 9 (entrée de on_tick).
    host(&mut engine).debug_step();
    engine.tick();
    assert!(!host(&mut engine).is_paused());
    engine.tick();
    let p = host(&mut engine).paused().cloned().unwrap();
    assert_eq!((p.line, p.reason), (9, "step"));
    host(&mut engine).debug_step();
    engine.tick();
    assert_eq!(host(&mut engine).paused().unwrap().line, 10);
    host(&mut engine).debug_step();
    engine.tick();
    assert_eq!(host(&mut engine).paused().unwrap().line, 11);
    // Entre dans step_x (ligne 4 = en-tête de la fonction locale).
    host(&mut engine).debug_step();
    engine.tick();
    let p = host(&mut engine).paused().cloned().unwrap();
    assert_eq!(p.line, 4);
    assert_eq!(p.stack.len(), 2, "{:?}", p.stack);
    assert_eq!(p.stack[1].line, 11);

    // On retire les points d'arrêt : le script repart normalement.
    assert_eq!(host(&mut engine).clear_breakpoints(None), 1);
    host(&mut engine).debug_continue();
    engine.tick();
    let before = x(&mut engine, id);
    engine.tick();
    assert!(x(&mut engine, id) > before);
    assert!(!host(&mut engine).is_paused());
}

#[test]
fn invalid_line_lists_nearest_breakable_lines() {
    let (mut engine, _) = setup("lines");
    let err = host(&mut engine)
        .set_breakpoint("move.luau", 7)
        .unwrap_err();
    let text = err.to_string();
    assert!(text.contains("ligne 7"), "{text}");
    assert!(text.contains("6, 9"), "{text}");
    assert_eq!(
        host(&mut engine).breakable_lines("move.luau").unwrap(),
        vec![2, 4, 5, 6, 9, 10, 11, 12]
    );
    assert!(host(&mut engine).breakpoints().is_empty());
}
