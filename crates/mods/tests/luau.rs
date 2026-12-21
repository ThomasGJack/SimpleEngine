//! Validation phase 87 (Greffe 2) : trois mods qui s'appellent entre eux (exports, bus
//! d'événements, hook du créateur, système) tournent ; une permission refusée bloque le
//! mod ; la bissection retrouve le mod qui plante.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use se_core::Engine;
use se_mods::{
    LoadOrder, ModManifest, ModPackage, ModRuntime, ModRuntimeConfig, ModSide, bisect, load_order,
};
use se_script::register_script_component;
use serde_json::json;

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("se_mods_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn make_mod(root: &Path, id: &str, deps: &[&str], perms: &[&str], script: &str) -> PathBuf {
    let dir = root.join(id);
    std::fs::create_dir_all(dir.join("server")).unwrap();
    let mut m = ModManifest::new(id, id, "demo");
    for d in deps {
        m.dependencies.insert((*d).to_owned(), "^0.1".to_owned());
    }
    m.permissions.requests = perms.iter().map(|p| (*p).to_owned()).collect();
    std::fs::write(dir.join("mod.toml"), m.to_toml()).unwrap();
    std::fs::write(dir.join("server/main.luau"), script).unwrap();
    dir
}

fn open_all(dirs: &[PathBuf], cache: &Path) -> (Vec<ModPackage>, LoadOrder) {
    let packages: Vec<ModPackage> = dirs
        .iter()
        .map(|d| ModPackage::open(d, cache).unwrap())
        .collect();
    let order = load_order(&packages.iter().map(|p| &p.manifest).collect::<Vec<_>>()).unwrap();
    (packages, order)
}

fn new_engine() -> Engine {
    let mut engine = Engine::new(20.0).unwrap();
    register_script_component(&mut engine.registry).unwrap();
    engine
}

fn config() -> ModRuntimeConfig {
    ModRuntimeConfig {
        side: ModSide::Server,
        granted: vec![
            "entities".into(),
            "exports".into(),
            "hooks".into(),
            "audio".into(),
        ],
        hooks: vec!["on_vehicle_spawn".into()],
    }
}

const LIB: &str = r#"
-- Bibliothèque : exporte un menu, écoute le turbo du garage.
export("open_menu", function(name: string): number
    local e = entity.create({ Name = "menu " .. name })
    mod.set(e, "Menu", { title = name })
    return e
end)
events.on("app.garage:turbo_on", function(data)
    local e = entity.create({ Name = "turbo vu par lib" })
    mod.set(e, "Turbo", data.power)
end)
"#;

const GARAGE: &str = r#"
export("cars", function(): number return 3 end)
function on_start()
    local e = exports["lib.ui"].open_menu("garage")
    mod.set(e, "Owner", "garage")
    events.emit("app.garage:turbo_on", { power = 42 })
end
"#;

const RADIO: &str = r#"
systems.add("compte", function(dt)
    local n = exports["app.garage"].cars()
    if n ~= 3 then error("3 voitures attendues") end
end)
hooks.on("on_vehicle_spawn", function(args)
    local e = entity.create({ Name = "radio " .. args.model })
    mod.set(e, "Station", "FM")
end)
"#;

fn names(engine: &mut Engine) -> Vec<String> {
    let mut q = engine.world.query::<&se_ecs::Name>();
    let mut v: Vec<String> = q.iter(&engine.world).map(|n| n.0.clone()).collect();
    v.sort();
    v
}

#[test]
fn three_mods_call_each_other_and_permissions_block() {
    let root = temp("trois");
    let dirs = vec![
        make_mod(&root, "lib.ui", &[], &["entities", "exports"], LIB),
        make_mod(
            &root,
            "app.garage",
            &["lib.ui"],
            &["entities", "exports"],
            GARAGE,
        ),
        make_mod(
            &root,
            "app.radio",
            &["app.garage", "lib.ui"],
            &["entities", "exports", "hooks"],
            RADIO,
        ),
        // Demande « db », que le créateur n'accorde pas : refusé au chargement.
        make_mod(&root, "bad.base", &[], &["db"], "function on_tick(dt) end"),
        // N'a pas demandé « audio » mais s'en sert : coupé au premier appel.
        make_mod(
            &root,
            "bad.son",
            &[],
            &[],
            "function on_tick(dt) audio.play('x.ogg') end",
        ),
    ];
    let (packages, order) = open_all(&dirs, &root.join("cache"));
    let mut engine = new_engine();
    let mut rt = ModRuntime::new(&root.join("staging"), engine.registry.clone(), config()).unwrap();
    let refused = rt.load(&packages, &order);
    assert_eq!(refused.len(), 1, "{refused:?}");
    assert_eq!(refused[0].id, "bad.base");
    assert!(
        refused[0].reason.contains("permission « db » refusée"),
        "{}",
        refused[0].reason
    );

    rt.fire_hook("on_vehicle_spawn", json!({ "model": "taxi" }))
        .unwrap();
    assert!(
        rt.fire_hook("on_item_used", json!({}))
            .unwrap_err()
            .contains("on_vehicle_spawn")
    );
    for _ in 0..5 {
        rt.tick(&mut engine.world, 0.05);
    }
    let seen = names(&mut engine);
    assert!(seen.contains(&"menu garage".to_owned()), "{seen:?}");
    assert!(seen.contains(&"turbo vu par lib".to_owned()), "{seen:?}");
    assert!(seen.contains(&"radio taxi".to_owned()), "{seen:?}");

    // Composants des mods rangés sous leur id dans `Data`.
    let mut q = engine.world.query::<&se_script::Data>();
    let keys: Vec<String> = q
        .iter(&engine.world)
        .flat_map(|d| d.0.keys().cloned().collect::<Vec<_>>())
        .collect();
    for k in [
        "lib.ui:Menu",
        "app.garage:Owner",
        "lib.ui:Turbo",
        "app.radio:Station",
    ] {
        assert!(keys.contains(&k.to_owned()), "{k} absent : {keys:?}");
    }

    let status = rt.status();
    let son = status.iter().find(|s| s.id == "bad.son").unwrap();
    let reason = son.disabled.clone().unwrap();
    assert!(
        reason.contains("permission « audio »") && reason.contains("bad.son/server/main.luau"),
        "{reason}"
    );
    assert_eq!(rt.active(), ["lib.ui", "app.garage", "app.radio"]);
    for s in &status {
        if s.id != "bad.son" {
            assert_eq!(
                s.crashes,
                0,
                "{s:?}\n{:#?}",
                rt.logs().entries().collect::<Vec<_>>()
            );
        }
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn crashes_disable_the_mod_and_bisection_finds_it() {
    let root = temp("bissection");
    let ok = "function on_tick(dt) end";
    let mut dirs = Vec::new();
    for i in 0..6 {
        let id = format!("pack.m{i}");
        let script = if i == 4 {
            // Plante seulement si sa dépendance a bien exporté (vrai plantage de logique).
            "function on_tick(dt) local n = exports['pack.m1'].n(); error('panne ' .. n) end"
        } else if i == 1 {
            "export('n', function() return 7 end)\nfunction on_tick(dt) end"
        } else {
            ok
        };
        let deps: &[&str] = if i == 4 { &["pack.m1"] } else { &[] };
        dirs.push(make_mod(&root, &id, deps, &["exports"], script));
    }
    let (packages, order) = open_all(&dirs, &root.join("cache"));

    // Désactivation automatique au troisième plantage, erreur qui nomme fichier et ligne.
    let mut engine = new_engine();
    let mut rt = ModRuntime::new(&root.join("staging"), engine.registry.clone(), config()).unwrap();
    assert!(rt.load(&packages, &order).is_empty());
    for _ in 0..5 {
        rt.tick(&mut engine.world, 0.05);
    }
    let culprit = rt.status().into_iter().find(|s| s.id == "pack.m4").unwrap();
    assert_eq!(culprit.crashes, 3);
    let reason = culprit.disabled.unwrap();
    assert!(
        reason.contains("3 plantages")
            && reason.contains("pack.m4/server/main.luau:1")
            && reason.contains("panne 7"),
        "{reason}"
    );
    assert_eq!(rt.active().len(), 5);

    // Bissection : chaque essai relance un hôte neuf avec une partie des mods.
    let mut run = 0;
    let (found, runs) = bisect(&order, |subset| {
        run += 1;
        let mut engine = new_engine();
        let mut rt = ModRuntime::new(
            &root.join(format!("essai{run}")),
            engine.registry.clone(),
            config(),
        )
        .unwrap();
        let chosen: Vec<ModPackage> = packages
            .iter()
            .filter(|p| subset.iter().any(|s| s == p.id()))
            .cloned()
            .collect();
        let sub_order =
            load_order(&chosen.iter().map(|p| &p.manifest).collect::<Vec<_>>()).unwrap();
        rt.load(&chosen, &sub_order);
        rt.tick(&mut engine.world, 0.05);
        rt.status().iter().any(|s| s.crashes > 0)
    });
    assert_eq!(found.as_deref(), Some("pack.m4"));
    assert!(runs <= 4, "{runs} lancements");
    let _ = std::fs::remove_dir_all(&root);
}
