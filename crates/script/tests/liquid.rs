//! Phase 153 : API Luau `liquid.*` — un script remplit une cuve, la vide et lit les liquides.

#![allow(clippy::unwrap_used)]

use se_core::Engine;
use se_ecs::{LiquidTank, Transform3d};
use se_script::{Script, ScriptHost, install_matter, register_script_component, run_scripts};

const SCRIPT: &str = r#"--!strict
function on_start(self: number)
    local cuve = liquid.tank({
        size = {1, 1, 1},
        contents = {{liquid = "huile de tournesol", liters = 100}, {liquid = "eau", liters = 400}},
        outlet = {diameter = 0.02, length = 0.1},
    })
    entity.set(self, "Data", {cuve = cuve})
end

function on_tick(self: number, _dt: number)
    local data = entity.get(self, "Data")
    local state = liquid.state({id = data.cuve})
    if state.tanks[1].flow then
        data.debit = state.tanks[1].flow.liters_per_minute
        liquid.tank({id = data.cuve, outlet = {open = false}})
    end
    data.reflet = liquid.optics({liquid = "eau", angles = {0}}).reflectance_by_angle["0"]
    entity.set(self, "Data", data)
end
"#;

#[test]
fn luau_fills_and_closes_a_tank() {
    let assets = std::env::temp_dir().join(format!("se_script_liquid_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&assets);
    std::fs::create_dir_all(assets.join("scripts")).unwrap();
    std::fs::write(assets.join("scripts/cuve.luau"), SCRIPT).unwrap();
    let mut engine = Engine::new(20.0).unwrap();
    register_script_component(&mut engine.registry).unwrap();
    se_physics::register_physics3d_components(&mut engine.registry).unwrap();
    install_matter(&mut engine.world, &assets).unwrap();
    let host = ScriptHost::new(assets.join("scripts"), engine.registry.clone()).unwrap();
    engine.world.insert_non_send(host);
    engine.add_fixed_systems(run_scripts);
    se_liquid::install_liquids(&mut engine);
    let entity = engine
        .world
        .spawn((Transform3d::IDENTITY, Script::new("cuve.luau")))
        .id();
    engine.run_ticks(10);
    let errors: Vec<String> = engine
        .world
        .non_send::<ScriptHost>()
        .logs
        .entries()
        .map(ToString::to_string)
        .collect();
    assert!(errors.is_empty(), "{errors:?}");
    let components = engine
        .registry
        .serialize_entity(&engine.world, entity)
        .unwrap();
    let data = &components["Data"];
    assert!(data["debit"].as_f64().unwrap() > 1.0, "{data}");
    assert!((data["reflet"].as_f64().unwrap() - 0.0204).abs() < 1e-3);
    let mut tanks = engine.world.query::<&LiquidTank>();
    let tank = tanks.iter(&engine.world).next().unwrap();
    assert_eq!(tank.layers[0].liquid, "water");
    assert!(!tank.outlet.unwrap().open);
}
