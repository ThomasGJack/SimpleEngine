//! Validation phase 136 : chaque fonction de l'API Luau a son type, sa documentation et un
//! exemple qui tourne. Les exemples sont exécutés dans un moteur complet ; les arguments et
//! les valeurs renvoyées sont comparés aux types annoncés.
//!
//! `SE_UPDATE_API=1 cargo test -p client --test api_luau` réécrit la page du wiki et le
//! fichier de définitions ; sans la variable, le test vérifie qu'ils sont à jour.

#![allow(clippy::unwrap_used)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use client::game_io::GameIo;
use mlua::{Function, MultiValue, Table, Value as LuaValue};
use se_command::{Command, EntityId, SenseEvent, Signal, Signals};
use se_core::Engine;
use se_script::{
    API_EVENTS, API_MODULES, API_TYPES, ApiFunction, LogLevel, LuaType, ScriptHost, TypeList,
    api_functions, check_source, definitions, markdown, run_scripts,
};
use serde_json::{Value, json};

/// Présent dans Luau ou gardé pour d'anciens scripts, mais hors de l'API proposée.
const NOT_IN_API: &[(&str, &str)] = &[
    ("__se_dbg", "point d'arrêt du débogueur"),
    ("_G", "table globale, pas une fonction"),
    ("_VERSION", "texte de version"),
    ("collectgarbage", "mémoire gérée par le moteur"),
    ("gcinfo", "mémoire gérée par le moteur"),
    ("getfenv", "déprécié par Luau"),
    ("setfenv", "déprécié par Luau"),
    ("loadstring", "absent de la sandbox"),
    ("newproxy", "usage interne de Luau"),
    ("require", "modules : voir les ressources"),
    ("table.foreach", "déprécié par Luau"),
    ("table.foreachi", "déprécié par Luau"),
    ("table.getn", "déprécié par Luau"),
    ("table.maxn", "déprécié par Luau"),
    ("life.do", "ancien nom de life.start"),
    ("dialogue.end", "ancien nom de dialogue.stop"),
];

const STANDARD_MODULES: [&str; 5] = ["bit32", "math", "string", "table", "utf8"];

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// Ce qu'une fonction a reçu et renvoyé pendant les exemples.
#[derive(Default)]
struct Seen {
    calls: usize,
    returned: bool,
    errors: Vec<String>,
}
type Record = Arc<Mutex<BTreeMap<String, Seen>>>;

/// Projet de test : ressources du moteur (copiées, les exemples écrivent dedans), actions,
/// traductions et scripts d'exemple.
struct Fixture {
    dir: PathBuf,
}

impl Fixture {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("se_api_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        copy_dir(&repo().join("assets/resources"), &dir.join("resources"));
        std::fs::create_dir_all(dir.join("scripts")).unwrap();
        std::fs::create_dir_all(dir.join("i18n")).unwrap();
        std::fs::create_dir_all(dir.join("scenes")).unwrap();
        std::fs::write(
            dir.join("scenes/niveau1.sescene"),
            r#"{"version": 1, "entities": []}"#,
        )
        .unwrap();
        std::fs::create_dir_all(dir.join("cine")).unwrap();
        std::fs::create_dir_all(dir.join("trails")).unwrap();
        let intro = se_cine::Cinematic::new("intro", 2.0, 24).unwrap();
        std::fs::write(dir.join("cine/intro.secine"), intro.to_json()).unwrap();
        let ronde = se_trail::TrailFile::from_waypoints(
            "ronde",
            se_trail::TrailKind::Npc,
            20.0,
            &[glam::DVec3::ZERO, glam::DVec3::new(4.0, 0.0, 0.0)],
            &[2.0],
        )
        .unwrap();
        std::fs::write(dir.join("trails/ronde.setrail"), ronde.to_json()).unwrap();
        std::fs::write(dir.join("i18n/fr.json"), r#"{"version": 1, "language": "fr", "name": "Français", "strings": {"score": "Score : {points}"}}"#).unwrap();
        let input =
            std::fs::read_to_string(repo().join("examples/quete/assets/input.toml")).unwrap();
        std::fs::write(
            dir.join("input.toml"),
            input + "\n[contexts.menu.actions]\nvalidate = [\"Key:Enter\"]\n",
        )
        .unwrap();
        Self { dir }
    }

    /// Moteur complet avec une entité posée à l'origine, un visiteur dans sa zone et un mur
    /// en face d'elle.
    fn engine(&self) -> (Engine, EntityId) {
        let assets = &self.dir;
        // Le break de la démo, pour les fonctions qui visent un bouton de son modèle.
        se_core::register_asset_root(repo().join("demos/piste-essais/assets"));
        let mut engine = Engine::new(20.0).unwrap();
        se_script::register_script_component(&mut engine.registry).unwrap();
        se_physics::install_physics(&mut engine, se_physics::PhysicsConfig::default()).unwrap();
        se_physics::register_physics3d_components(&mut engine.registry).unwrap();
        se_destruction::register_destruction_components(&mut engine.registry).unwrap();
        se_destruction::install_physics_with_destruction(
            &mut engine,
            se_physics::Physics3dConfig::default(),
        );
        se_space::install_space(&mut engine).unwrap();
        se_liquid::install_liquids(&mut engine);
        se_wind::install_wind(&mut engine);
        se_anim::register_anim_components(&mut engine.registry).unwrap();
        se_creature::register_creature_components(&mut engine.registry).unwrap();
        se_character::register_character_components(&mut engine.registry).unwrap();
        se_nav::install_nav(&mut engine).unwrap();
        se_script_api::install(&mut engine).unwrap();
        let mut player = se_script_api::creator::PlayerData::default();
        player.set_dir(assets.join("parties"));
        engine.world.insert_resource(player);
        // Relevé déjà rendu par le luxmètre, pour `light.read`.
        let mut meter = se_ecs::LightMeter::default();
        let reading = se_ecs::LightReading::default();
        meter.read.insert("table".to_owned(), Ok(reading));
        engine.world.insert_resource(meter);
        engine
            .world
            .insert_resource(se_core::MousePoint(Some([2.0, 1.0])));
        se_script::install_matter(&mut engine.world, assets).unwrap();
        se_brain::install_brains(&mut engine, assets.join("resources")).unwrap();
        se_brain::living::install_living(&mut engine).unwrap();
        se_brain::talk::ecs::install_talk_engine(&mut engine, assets).unwrap();
        let errors = se_gameplay::install(
            &mut engine,
            se_gameplay::GameplayConfig::new(assets.join("resources")),
        )
        .unwrap();
        assert!(errors.is_empty(), "{errors:?}");
        let host = ScriptHost::new(assets.join("scripts"), engine.registry.clone()).unwrap();
        engine.world.insert_non_send(host);
        engine.add_fixed_systems(run_scripts);
        se_anim::install_anim(&mut engine, repo().join("assets"), true).unwrap();
        let io = GameIo::load(&mut engine.world, assets);
        assert!(
            !io.messages.iter().any(|m| m.contains("rreur")),
            "{:?}",
            io.messages
        );
        engine.world.insert_non_send(ui_flow());
        se_script_api::start_scenes(
            &mut engine.world,
            &engine.registry,
            assets,
            Some(&assets.join("scenes/niveau1.sescene")),
            None,
        );

        spawn(
            &mut engine,
            &json!({
                "Name": "Sol", "Transform3d": { "translation": [0, -1, 0] },
                "RigidBody3d": { "kind": "fixed" },
                "Collider3d": { "shape": { "box": { "half_extents": [30, 0.5, 30] } } },
            }),
        );
        spawn(
            &mut engine,
            &json!({
                "Name": "Mur", "Transform3d": { "translation": [0, 1, -6] },
                "RigidBody3d": { "kind": "fixed" },
                "Collider3d": { "shape": { "box": { "half_extents": [2, 2, 0.5] } } },
            }),
        );
        spawn(
            &mut engine,
            &json!({
                "Name": "Joueur", "Transform3d": { "translation": [1, 0, 0] }, "Player": { "name": "Ana" },
            }),
        );
        let hero = spawn(
            &mut engine,
            &json!({
                "Name": "Héros", "Transform3d": { "translation": [0, 0.4, 0] },
                "Model3d": { "model": "models/personnage.glb" },
                // Un visage, pour `face.*`.
                "Character": { "parts": {} },
                "RigidBody3d": {}, "Collider3d": { "shape": { "capsule": { "radius": 0.4, "half_height": 0.5 } } },
                "Zone": { "radius": 3.0 }, "Data": { "vie": 100 },
                "PrefabLink": { "path": "prefabs/heros.seprefab", "part": "héros" },
                "Senses": {},
                "Perception": {
                    "mood": "searching", "search": [1, 0, 2],
                    "percepts": [{ "entity": 3, "position": [1, 0, 0], "notice": 1, "seen": true }],
                },
            }),
        );
        // Sa lampe, partie du même objet posé, pour `entity.part`.
        spawn(
            &mut engine,
            &json!({
                "Name": "Héros/lampe", "Transform3d": {}, "PointLight": {},
                "Parent": { "id": hero, "local": { "translation": [0, 1, 0] } },
                "PrefabLink": { "part": "lampe" },
            }),
        );
        let entity = se_command::entity_by_id(&mut engine.world, hero).unwrap();
        engine.world.entity_mut(entity).insert(se_net::NetId(7));
        // Ce que les exemples de `hands` cherchent, dont une tasse déjà en main.
        for (name, x) in [
            ("Tasse", 0.3),
            ("Ami", -1.0),
            ("Caisse", 0.0),
            ("Vanne", 0.5),
        ] {
            let id = spawn(
                &mut engine,
                &json!({
                    "Name": name, "Transform3d": { "translation": [x, 0.8, -0.8] },
                    "Model3d": { "model": if name == "Ami" { "models/personnage.glb" } else { "@cube" } },
                }),
            );
            if name != "Tasse" {
                continue;
            }
            let hand = json!({ "grip": "small_wrap", "fingers": vec![[0; 4]; 5] });
            let hold = json!({
                "item": id, "grip": "small_wrap", "at": [0, 0, 0], "turn": [0, 0, 0, 1],
                "open": hand, "closed": hand, "touches": [], "length": 0.05, "mass": 0.3, "level": true,
            });
            let hands = serde_json::from_value::<se_hands::Hands>(json!({ "right": hold }));
            engine.world.entity_mut(entity).insert(hands.unwrap());
            let mut events = engine
                .world
                .get_resource_or_insert_with(se_hands::HandEvents::default);
            events.list.push_back(se_hands::HandEvent {
                tick: 1,
                who: hero.0,
                item: id.0,
                hand: se_hands::Side::Right,
                what: se_hands::What::Taken,
                detail: "small_wrap".to_owned(),
            });
        }
        // Loin des autres : quelqu'un debout dans la neige.
        se_grains::install_loose_ground(&mut engine);
        se_creature::install_creatures(&mut engine, assets).unwrap();
        let plan = se_creature::describe("un chien").unwrap().plan;
        spawn(
            &mut engine,
            &json!({
                "Name": "Chien", "Transform3d": { "translation": [-20, 0, 20] },
                "CreatureBody": { "plan": plan },
            }),
        );
        spawn(
            &mut engine,
            &json!({
                "Name": "Neige", "Transform3d": { "translation": [22, -0.5, 22] },
                "LooseGround": { "soil": "snow", "size": [3, 3], "depth": 0.3 },
            }),
        );
        spawn(
            &mut engine,
            &json!({
                "Name": "Marcheuse", "Transform3d": { "translation": [22, -0.2, 22] },
                "CharacterController": {},
            }),
        );
        (engine, hero)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn ui_flow() -> se_ui::UiFlow {
    let font = se_ui::Font::from_file(repo().join("assets/fonts/Manrope.ttf")).unwrap();
    let mut flow =
        se_ui::UiFlow::new(repo().join("assets/ui"), font, se_ui::Theme::forge_doux()).unwrap();
    flow.scan().unwrap();
    flow
}

fn spawn(engine: &mut Engine, components: &Value) -> EntityId {
    Command::CreateEntity {
        id: None,
        components: components
            .as_object()
            .unwrap()
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
        scene_order: None,
    }
    .apply(&mut engine.world, &engine.registry)
    .unwrap()
    .0
    .entity
    .unwrap()
}

/// Script complet d'un exemple : un exemple sans fonction est le contenu de `on_start`.
fn script_of(example: &str) -> String {
    if example.contains("function on_") {
        example.to_owned()
    } else {
        format!("--!strict\nfunction on_start(self: EntityId)\n{example}\nend\n")
    }
}

/// Entoure chaque fonction de l'API d'un contrôle des types annoncés.
fn watch_types(host: &mut ScriptHost, functions: &[ApiFunction], record: &Record) {
    let types: Vec<(ApiFunction, TypeList, TypeList)> = functions
        .iter()
        .filter(|f| f.params.is_some())
        .map(|f| {
            (
                f.clone(),
                TypeList::params(f.params.as_deref().unwrap()).unwrap(),
                TypeList::returns(&f.returns).unwrap(),
            )
        })
        .collect();
    let record = record.clone();
    host.set_env_overlay(Box::new(move |lua, _script, api| {
        let env = lua.create_table()?;
        let standard = lua.create_table()?;
        env.raw_set("standard", standard.clone())?;
        let mut modules: BTreeMap<String, Table> = BTreeMap::new();
        for (f, params, returns) in &types {
            let (module, name) = (f.module.clone(), f.name.clone());
            let full = f.full_name();
            let (params, returns) = (params.clone(), returns.clone());
            let record = record.clone();
            let source = api.clone();
            // La vraie fonction est relue à chaque appel : le moteur la recrée à chaque tick.
            let wrapped = lua.create_function(move |_, args: MultiValue| {
                let table = if module.is_empty() {
                    source.clone()
                } else {
                    source.get::<Table>(module.as_str())?
                };
                let real: Function = table.get(name.as_str())?;
                let given: Vec<LuaValue> = args.iter().cloned().collect();
                let bad = params.check(&given).err();
                let result = real.call::<MultiValue>(args);
                let mut all = record.lock().unwrap();
                let seen = all.entry(full.clone()).or_default();
                seen.calls += 1;
                seen.errors.extend(bad);
                if let Ok(values) = &result {
                    let values: Vec<LuaValue> = values.iter().cloned().collect();
                    seen.returned |= values.iter().any(|v| !v.is_nil());
                    if let Err(e) = returns.check(&values) {
                        seen.errors.push(format!("retour : {e} dans {values:?}"));
                    }
                    if std::env::var_os("SE_API_DUMP").is_some()
                        && let Some(v) = values.first()
                        && let Ok(v) = se_script::lua_to_json(v, 0)
                    {
                        println!("DUMP {full} {v}");
                    }
                }
                result
            })?;
            if f.module.is_empty() {
                standard.raw_set(f.name.as_str(), wrapped)?;
            } else {
                let table = match modules.get(&f.module) {
                    Some(t) => t.clone(),
                    None => {
                        let t = lua.create_table()?;
                        // Constantes de la bibliothèque standard (math.pi).
                        if let Some(standard) = api.get::<Option<Table>>(f.module.as_str())? {
                            let meta = lua.create_table()?;
                            meta.set("__index", standard)?;
                            t.set_metatable(Some(meta))?;
                        }
                        env.raw_set(f.module.as_str(), t.clone())?;
                        standard.raw_set(f.module.as_str(), t.clone())?;
                        modules.insert(f.module.clone(), t.clone());
                        t
                    }
                };
                table.raw_set(f.name.as_str(), wrapped)?;
            }
        }
        let meta = lua.create_table()?;
        meta.set("__index", api.clone())?;
        env.set_metatable(Some(meta))?;
        Ok(Some(env))
    }));
}

/// Lance `example` pendant `ticks` et renvoie ses erreurs.
fn run_example(
    fixture: &Fixture,
    name: &str,
    example: &str,
    functions: &[ApiFunction],
    record: &Record,
    after: impl FnOnce(&mut Engine, EntityId),
) -> Vec<String> {
    let file = format!("{}.luau", name.replace('.', "_"));
    // Luau lie les fonctions standard au chargement, sans passer par l'environnement : la
    // première ligne les remplace par leur version contrôlée.
    let standard: BTreeSet<&str> = STANDARD_MODULES
        .iter()
        .copied()
        .chain(
            functions
                .iter()
                .filter(|f| f.module.is_empty() && f.params.is_some())
                .map(|f| f.name.as_str()),
        )
        .collect();
    let names: Vec<&str> = standard.into_iter().collect();
    let header = format!(
        "local {} = standard.{}",
        names.join(", "),
        names.join(", standard.")
    );
    std::fs::write(
        fixture.dir.join("scripts").join(&file),
        format!("{header}\n{}", script_of(example)),
    )
    .unwrap();
    let (mut engine, hero) = fixture.engine();
    watch_types(
        &mut engine.world.get_non_send_mut::<ScriptHost>().unwrap(),
        functions,
        record,
    );
    // La physique et la zone voient le héros avant le premier `on_start`.
    engine.run_ticks(2);
    Command::SetComponent {
        id: hero,
        name: "Script".into(),
        value: json!({ "path": file }),
    }
    .apply(&mut engine.world, &engine.registry)
    .unwrap();
    engine.run_ticks(2);
    after(&mut engine, hero);
    // Un arbre met du temps à tomber et à se coucher avant d'être débité.
    engine.run_ticks(if name == "trees.saw" { 320 } else { 25 });
    let host = engine.world.get_non_send::<ScriptHost>().unwrap();
    host.logs
        .entries()
        // `log.error` est aussi une fonction à montrer.
        .filter(|l| l.level == LogLevel::Error && name != "log.error")
        .map(|l| l.message.clone())
        .collect()
}

fn functions(fixture: &Fixture) -> Vec<ApiFunction> {
    api_functions(&fixture.engine().0.world)
}

/// Ajoute à `names` les fonctions visibles depuis `table` et ce dont elle hérite.
fn collect_names(table: Table, names: &mut BTreeSet<String>) -> mlua::Result<()> {
    let mut table = Some(table);
    while let Some(t) = table {
        for pair in t.clone().pairs::<LuaValue, LuaValue>() {
            let (LuaValue::String(key), value) = pair? else {
                continue;
            };
            let key = key.to_string_lossy().to_string();
            match value {
                LuaValue::Table(inner) if key != "_G" => {
                    for pair in inner.pairs::<LuaValue, LuaValue>() {
                        if let (LuaValue::String(f), _) = pair? {
                            names.insert(format!("{key}.{}", f.to_string_lossy()));
                        }
                    }
                }
                _ => {
                    names.insert(key);
                }
            }
        }
        table = t
            .metatable()
            .and_then(|m| m.get::<Option<Table>>("__index").ok().flatten());
    }
    Ok(())
}

/// Fonctions vraiment présentes dans un script, relevées pendant un tick.
fn live_names(fixture: &Fixture) -> BTreeSet<String> {
    std::fs::write(
        fixture.dir.join("scripts/live.luau"),
        "function on_start(self)\n    relever()\nend\n",
    )
    .unwrap();
    let (mut engine, hero) = fixture.engine();
    let names: Arc<Mutex<BTreeSet<String>>> = Arc::default();
    let sink = names.clone();
    engine
        .world
        .get_non_send_mut::<ScriptHost>()
        .unwrap()
        .set_env_overlay(Box::new(move |lua, _, api| {
            let (sink, source) = (sink.clone(), api.clone());
            let env = lua.create_table()?;
            env.set(
                "relever",
                lua.create_function(move |lua, ()| {
                    let mut names = sink.lock().unwrap();
                    collect_names(source.clone(), &mut names)?;
                    collect_names(lua.globals(), &mut names)
                })?,
            )?;
            Ok(Some(env))
        }));
    Command::SetComponent {
        id: hero,
        name: "Script".into(),
        value: json!({ "path": "live.luau" }),
    }
    .apply(&mut engine.world, &engine.registry)
    .unwrap();
    engine.run_ticks(2);
    let names = names.lock().unwrap().clone();
    assert!(names.contains("entity.get"), "{names:?}");
    names
}

#[test]
fn every_function_is_described() {
    let fixture = Fixture::new("noms");
    let functions = functions(&fixture);
    let described: BTreeSet<String> = functions.iter().map(ApiFunction::full_name).collect();
    assert_eq!(
        described.len(),
        functions.len(),
        "fonction décrite deux fois"
    );
    let live = live_names(&fixture);
    let excluded: BTreeSet<String> = NOT_IN_API.iter().map(|(n, _)| (*n).to_owned()).collect();
    let missing: Vec<&String> = live
        .iter()
        .filter(|n| !described.contains(*n) && !excluded.contains(*n))
        .collect();
    assert!(missing.is_empty(), "sans description : {missing:?}");
    let gone: Vec<&String> = described.difference(&live).collect();
    assert!(gone.is_empty(), "décrites mais absentes : {gone:?}");

    // `type` n'est réservé qu'en tête d'une déclaration : la fonction s'appelle normalement.
    let reserved: BTreeSet<&str> = se_script::KEYWORDS
        .iter()
        .copied()
        .filter(|k| *k != "type")
        .collect();
    for f in &functions {
        let name = f.full_name();
        assert!(!reserved.contains(f.name.as_str()), "{name} : mot de Luau");
        assert!(f.doc.chars().count() > 8, "{name} : documentation vide");
        assert!(
            f.example.contains(&name)
                || (f.module == "string" && f.example.contains(&format!(":{}(", f.name))),
            "{name} : son exemple ne l'utilise pas"
        );
        assert!(
            API_MODULES.iter().any(|(m, _)| *m == f.module) || f.module.is_empty(),
            "{name} : module sans description dans API_MODULES"
        );
        // Les annotations sont du Luau valide.
        let ty = check_source("type.luau", &format!("type T = {}", f.luau_type())).unwrap();
        assert!(ty.is_none(), "{name} : {} : {ty:?}", f.luau_type());
    }
    for t in API_TYPES {
        LuaType::parse(t.definition).unwrap();
    }
}

/// Exécute la part `index` des exemples (quatre tests en parallèle).
fn run_part(index: usize) {
    let fixture = Fixture::new(&format!("part{index}"));
    let functions = functions(&fixture);
    let record: Record = Arc::default();
    let mut failures = Vec::new();
    for f in functions.iter().skip(index).step_by(4) {
        let name = f.full_name();
        for e in run_example(&fixture, &name, &f.example, &functions, &record, |_, _| {}) {
            failures.push(format!("{name} : {e}"));
        }
        let all = record.lock().unwrap();
        match all.get(&name) {
            _ if f.params.is_none() => {}
            None => failures.push(format!("{name} : jamais appelée par son exemple")),
            Some(seen) if !f.returns.is_empty() && !seen.returned => failures.push(format!(
                "{name} : son exemple ne reçoit que nil ({} appel(s))",
                seen.calls
            )),
            Some(_) => {}
        }
    }
    for (name, seen) in record.lock().unwrap().iter() {
        for e in &seen.errors {
            failures.push(format!("{name} : {e}"));
        }
    }
    failures.dedup();
    assert!(
        failures.is_empty(),
        "{} problème(s) :\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn every_example_runs_1() {
    run_part(0);
}

#[test]
fn every_example_runs_2() {
    run_part(1);
}

#[test]
fn every_example_runs_3() {
    run_part(2);
}

#[test]
fn every_example_runs_4() {
    run_part(3);
}

#[test]
fn every_event_example_runs() {
    let fixture = Fixture::new("evenements");
    let functions = functions(&fixture);
    let record: Record = Arc::default();
    let mut failures = Vec::new();
    for event in API_EVENTS {
        // Trace de l'appel : la dernière ligne de l'exemple écrit dans l'entité.
        let example = format!(
            "{}\nlocal vrai = {name}\nfunction {name}(self, ...)\n    vrai(self, ...)\n    entity.set(self, \"Data\", {{ appele = true, args = {{ ... }} }})\nend\n",
            event.example,
            name = event.name
        );
        let mut called = None;
        let errors = run_example(
            &fixture,
            event.name,
            &example,
            &functions,
            &record,
            |engine, hero| {
                let other = EntityId(3);
                let sense = |event: SenseEvent, kind: &str| Signal::Sense {
                    entity: hero,
                    event,
                    other: Some(other),
                    kind: kind.to_owned(),
                    position: [1.0, 0.0, 2.0],
                };
                let signal = match event.name {
                    "on_start" | "on_tick" => None,
                    "on_contact" => Some(Signal::Contact {
                        a: hero,
                        b: other,
                        started: true,
                    }),
                    "on_contact_end" => Some(Signal::Contact {
                        a: hero,
                        b: other,
                        started: false,
                    }),
                    "on_enter" => Some(Signal::Zone {
                        zone: hero,
                        other,
                        entered: true,
                    }),
                    "on_exit" => Some(Signal::Zone {
                        zone: hero,
                        other,
                        entered: false,
                    }),
                    "on_click" => Some(Signal::Click {
                        target: hero,
                        button: "left".into(),
                        by: Some(other),
                    }),
                    "on_player_join" => Some(Signal::Player {
                        player: other,
                        name: "Ana".into(),
                        joined: true,
                    }),
                    "on_player_leave" => Some(Signal::Player {
                        player: other,
                        name: "Ana".into(),
                        joined: false,
                    }),
                    "on_arrive" => Some(Signal::Arrive {
                        entity: hero,
                        reached: true,
                    }),
                    "on_served" => Some(Signal::Served {
                        queue: hero,
                        entity: other,
                    }),
                    "on_burst" => Some(Signal::Burst {
                        entity: hero,
                        kind: "explosion".into(),
                        position: [0.0, 1.0, 0.0],
                        energy: 1e6,
                    }),
                    "on_anim_event" => Some(Signal::Anim {
                        entity: hero,
                        name: "pas".into(),
                        clip: "marche".into(),
                        data: json!({ "pied": "gauche" }),
                    }),
                    "on_fire" => Some(Signal::Fire {
                        entity: hero,
                        burning: true,
                        position: [0.0; 3],
                        power: 1000.0,
                    }),
                    "on_power" => Some(Signal::Power {
                        entity: hero,
                        on: false,
                        fault: Some(se_ecs::Fault::Burnt),
                    }),
                    "on_see" => Some(sense(SenseEvent::See, "")),
                    "on_lose" => Some(sense(SenseEvent::Lose, "")),
                    "on_hear" => Some(sense(SenseEvent::Hear, "step")),
                    "on_give_up" => Some(sense(SenseEvent::GiveUp, "")),
                    "on_break" => Some(Signal::Break {
                        entity: hero,
                        by: Some(other),
                        pieces: 40,
                        position: [0.0, 1.0, 0.0],
                        energy: 500.0,
                    }),
                    "on_hurt" => Some(Signal::Hurt {
                        target: hero,
                        damage: 25.0,
                        by: Some(other),
                    }),
                    "on_ui_action" => Some(Signal::UiAction {
                        action: "play".into(),
                        screen: "main".into(),
                    }),
                    "on_ui_change" => Some(Signal::UiChange {
                        key: "volume".into(),
                        value: json!(40),
                    }),
                    other => panic!("événement sans essai : {other}"),
                };
                if let Some(signal) = signal {
                    engine.world.get_resource_or_init::<Signals>().push(signal);
                }
                engine.run_ticks(2);
                let entity = se_command::entity_by_id(&mut engine.world, hero).unwrap();
                called = engine.registry.get(&engine.world, entity, "Data").unwrap();
            },
        );
        failures.extend(errors.iter().map(|e| format!("{} : {e}", event.name)));
        let data = called.unwrap();
        if data["appele"] != json!(true) {
            failures.push(format!("{} : jamais appelé", event.name));
            continue;
        }
        // Les arguments reçus ont le type annoncé (sans `self`).
        let lua = mlua::Lua::new();
        for (i, (name, ty)) in event.params.iter().skip(1).enumerate() {
            let value = se_script::json_to_lua(&lua, &data["args"][i]).unwrap();
            if let Err(e) = LuaType::parse(ty).unwrap().check(&value) {
                failures.push(format!("{} : {name} : {e}", event.name));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn reference_files_are_up_to_date() {
    let fixture = Fixture::new("fichiers");
    let functions = functions(&fixture);
    let update = std::env::var_os("SE_UPDATE_API").is_some();
    for (file, text) in [
        ("docs/wiki/API-Luau.md", markdown(&functions)),
        ("assets/types/simpleengine.d.luau", definitions(&functions)),
    ] {
        let path = repo().join(file);
        if update {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, &text).unwrap();
        }
        let current = std::fs::read_to_string(&path)
            .unwrap_or_default()
            .replace("\r\n", "\n");
        assert!(
            current == text,
            "{file} n'est plus à jour : SE_UPDATE_API=1 cargo test -p client --test api_luau"
        );
    }
}
