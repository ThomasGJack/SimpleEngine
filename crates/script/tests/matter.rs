//! Phase 152 : API Luau `material.*` — un script met un objet en chêne et lit la bibliothèque.

#![allow(clippy::unwrap_used)]

use se_command::{EntityId, entity_by_id};
use se_core::Engine;
use se_ecs::{Material3d, Model3d, RealMaterial, Transform3d};
use se_script::{Script, ScriptHost, install_matter, register_script_component, run_scripts};

const SCRIPT: &str = r#"--!strict
function on_tick(self: number, _dt: number)
    material.apply({entity = self, material = "chêne", finish = "raboté"})
    local oak = material.info({material = "chêne"})
    local iron = material.element({element = "fer"})
    local grip = material.contact({a = "caoutchouc", b = "béton"})
    entity.set(self, "Data", {
        density = oak.properties.density.value,
        unit = oak.properties.density.unit,
        iron = iron.number,
        grip = grip.static_friction.value,
        oaks = #material.list({query = "chêne"}),
    })
end
"#;

#[test]
fn luau_puts_an_object_in_oak() {
    let assets = std::env::temp_dir().join(format!("se_script_matter_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&assets);
    std::fs::create_dir_all(assets.join("scripts")).unwrap();
    std::fs::write(assets.join("scripts/oak.luau"), SCRIPT).unwrap();
    let mut engine = Engine::new(20.0).unwrap();
    register_script_component(&mut engine.registry).unwrap();
    install_matter(&mut engine.world, &assets).unwrap();
    let host = ScriptHost::new(assets.join("scripts"), engine.registry.clone()).unwrap();
    engine.world.insert_non_send(host);
    engine.add_fixed_systems(run_scripts);
    engine.world.spawn((
        Model3d::new("@cube"),
        Transform3d::IDENTITY,
        Script::new("oak.luau"),
    ));
    engine.run_ticks(2);
    let errors: Vec<String> = engine
        .world
        .non_send::<ScriptHost>()
        .logs
        .entries()
        .map(ToString::to_string)
        .collect();
    assert!(errors.is_empty(), "{errors:?}");
    let entity = entity_by_id(&mut engine.world, EntityId(1)).unwrap();
    let matter = engine.world.get::<RealMaterial>(entity).unwrap();
    assert_eq!(matter.material, "wood_oak_white_white");
    assert_eq!(matter.finish, "planed");
    assert!(engine.world.get::<Material3d>(entity).is_some());
    let components = engine
        .registry
        .serialize_entity(&engine.world, entity)
        .unwrap();
    let data = &components["Data"];
    assert_eq!(data["density"], 761.6, "{data}");
    assert_eq!(data["unit"], "kg/m3");
    assert_eq!(data["iron"], 26.0);
    assert!(data["grip"].as_f64().unwrap() > 0.5);
    assert!(data["oaks"].as_f64().unwrap() >= 5.0);
    std::fs::remove_dir_all(&assets).unwrap();
}
