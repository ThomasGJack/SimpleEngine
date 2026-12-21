//! Phase 48 : les scripts Luau utilisent les mêmes actions que l'IA (`inventory.give`,
//! `craft.start`, `trade.exchange`…) ; l'état reste dans l'ECS.

#![allow(clippy::unwrap_used)]

use se_command::Command;
use se_core::Engine;
use se_gameplay::{GameplayConfig, Inventory, Wallet, audit, find_entity, install};
use se_script::{ScriptHost, register_script_component, run_scripts};
use serde_json::json;

const SCRIPT: &str = r#"--!strict
-- Bûcheron : récolte du bois, le transforme en planches, vend des planches au voisin.
function on_tick(self: number, dt: number)
    inventory.give({ entity = self, item = "bois", count = 1 })
    if inventory.count({ entity = self, item = "bois" }) >= 2 then
        craft.start({ entity = self, recipe = "planches", times = 2 })
    end
    local voisin = entity.get(self, "Data").voisin
    if inventory.count({ entity = self, item = "planche" }) >= 4 then
        trade.exchange({ a = self, b = voisin, a_items = { { item = "planche", count = 4 } }, b_coins = 3 })
    end
    -- Une action refusée lève une erreur lisible, rattrapable avec pcall.
    local ok, err = pcall(function()
        inventory.take({ entity = self, item = "planche", count = 1000 })
    end)
    if not ok and string.find(tostring(err), "pas assez") == nil then
        log.error("erreur inattendue : " .. tostring(err))
    end
end
"#;

#[test]
fn un_script_luau_fabrique_et_echange() {
    let dir = std::env::temp_dir().join(format!("se_gameplay_luau_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("bois/data")).unwrap();
    std::fs::write(
        dir.join("bois/data/objets.json"),
        json!({ "version": 1,
            "items": [{ "id": "bois" }, { "id": "planche" }],
            "recipes": [{ "id": "planches", "inputs": [{ "item": "bois", "count": 1 }], "outputs": [{ "item": "planche", "count": 2 }] }]
        })
        .to_string(),
    )
    .unwrap();
    std::fs::write(dir.join("bucheron.luau"), SCRIPT).unwrap();

    let mut engine = Engine::new(20.0).unwrap();
    register_script_component(&mut engine.registry).unwrap();
    let errors = install(&mut engine, GameplayConfig::new(&dir)).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    let host = ScriptHost::new(&dir, engine.registry.clone()).unwrap();
    engine.world.insert_non_send(host);
    engine.add_fixed_systems(run_scripts);

    let mut create = |c: serde_json::Value| {
        let serde_json::Value::Object(map) = c else {
            unreachable!()
        };
        Command::CreateEntity {
            id: None,
            components: map.into_iter().collect(),
            scene_order: None,
        }
        .apply(&mut engine.world, &engine.registry)
        .unwrap()
        .0
        .entity
        .unwrap()
    };
    let voisin = create(
        json!({ "Name": "voisin", "Inventory": { "capacity": 10 }, "Wallet": { "coins": 0 } }),
    );
    let bucheron = create(json!({
        "Name": "bucheron",
        "Inventory": { "capacity": 10 }, "Wallet": { "coins": 0 },
        "Script": { "path": "bucheron.luau" },
        "Data": { "voisin": voisin.0 },
    }));
    // Le voisin a de quoi payer (pièces créées par l'action officielle, notées au grand livre).
    let registry = engine.registry.clone();
    se_gameplay::call_direct(
        &mut engine.world,
        &registry,
        "wallet.grant",
        &json!({ "entity": voisin.0, "coins": 100 }),
    )
    .unwrap();

    engine.run_ticks(40);
    let host = engine.world.non_send::<ScriptHost>();
    // « script lent » est un avertissement de budget (2 ms par tick) : en debug sur une
    // machine de CI chargée, un tick dépasse parfois ce budget sans que le script soit faux.
    let errors: Vec<String> = host
        .logs
        .entries()
        .map(|l| l.message.clone())
        .filter(|m| !m.starts_with("script lent"))
        .collect();
    assert!(errors.is_empty(), "messages des scripts : {errors:?}");

    let e = find_entity(&mut engine.world, bucheron).unwrap();
    let coins = engine.world.get::<Wallet>(e).unwrap().coins;
    let v = find_entity(&mut engine.world, voisin).unwrap();
    let planches = engine.world.get::<Inventory>(v).unwrap().count("planche");
    assert!(
        coins > 0 && planches > 0,
        "pièces {coins}, planches du voisin {planches}"
    );
    assert_eq!(planches / 4 * 3, coins as u64);
    assert!(audit(&mut engine.world).is_clean());
    let _ = std::fs::remove_dir_all(dir);
}
