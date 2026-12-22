//! Chasse aux bugs (phase 107) : aucun appel de l'API Luau, même absurde, ne doit faire
//! paniquer le moteur ni le figer. Chaque fonction connue de l'éditeur est appelée des
//! centaines de fois avec des arguments plausibles mêlés de valeurs extrêmes ; les erreurs
//! Luau sont normales.
//!
//! `SE_LUAU=<module.fonction>` limite à une fonction, `SE_LUAU_VERBEUX=1` écrit chaque appel,
//! `SE_LUAU_GRAINE=N` change les tirages, `SE_LUAU_TICKS=N` leur nombre par fonction.

#![allow(clippy::unwrap_used)]

use std::fmt::Write as _;
use std::path::Path;
use std::time::{Duration, Instant};

use editor::state::EditorState;
use se_script::ApiFunction;
use serde_json::json;

const CALLS_PER_TICK: u32 = 10;
const TICKS: u32 = 6;

/// Un tick de script plus long se voit en jeu ; large pour une machine chargée.
const TOO_SLOW: Duration = Duration::from_secs(3);

/// Valeur Luau plausible pour un type de l'API.
fn plausible(ty: &str) -> &'static str {
    let ty = ty.trim_end_matches('?');
    match ty {
        "EntityId" => "math.random(1, 4)",
        "number" => "math.random(0, 10)",
        "string" => "NAMES[math.random(#NAMES)]",
        "boolean" => "(math.random() < 0.5)",
        "Vec2" => "{ math.random(-5, 5), math.random(-5, 5) }",
        "Vec3" | "Vec2 | Vec3" => "{ math.random(-5, 5), math.random(-5, 5), math.random(-5, 5) }",
        _ => "TABLES[math.random(#TABLES)]()",
    }
}

fn script(functions: &[ApiFunction]) -> String {
    let mut out = String::from(
        r#"
local HOSTILE = {
    function() return nil end,
    function() return 0 end,
    function() return -1 end,
    function() return 0.5 end,
    function() return 0 / 0 end,
    function() return 1 / 0 end,
    function() return -1 / 0 end,
    function() return 1e300 end,
    function() return -1e30 end,
    function() return 1e-300 end,
    function() return 4294967296 end,
    function() return 9007199254740993 end,
    function() return "" end,
    function() return "é\0/../..\\" end,
    function() return string.rep("x", 5000) end,
    function() return true end,
    function() return {} end,
    function() return { 0 / 0, 1 / 0, -1e300 } end,
    function() return { 1e30, 1e30 } end,
    function() return { 0, 0, 0 } end,
    function() return { x = 1e300, [5] = 1 } end,
    function() return { { { {} } } } end,
    function() return function() end end,
    function() local t = {}; t.moi = t; return t end,
}
local NAMES = {
    "Name", "Transform", "Transform3d", "Velocity", "Sprite", "Model3d", "Data", "Parent",
    "cube", "saut", "fr", "pomme", "enter", "on_tick", "marche",
}
local TABLES = {
    function() return { Name = "neuf", Transform = { translation = { 1, 1 } } } end,
    function() return { translation = { 1, 2, 3 } } end,
    function() return { 1, 2, 3 } end,
    function() return { radius = 2, limit = 5 } end,
    function() return "Name" end,
    function() return 1 end,
}
local CALLS = {
"#,
    );
    for f in functions {
        let args: Vec<&str> = f
            .params
            .iter()
            .flatten()
            .map(|p| plausible(&p.ty))
            .collect();
        writeln!(
            out,
            "    {{ \"{0}\", function(...) return {0}(...) end, function() return {{ n = {1}, {2} }} end }},",
            f.full_name(),
            args.len(),
            args.join(", ")
        )
        .unwrap();
    }
    write!(
        out,
        r#"}}
local function describe(t)
    local out = {{}}
    for k, v in t do table.insert(out, tostring(k) .. "=" .. string.sub(tostring(v), 1, 20)) end
    return "{{" .. table.concat(out, ",") .. "}}"
end
function on_tick(id, dt)
    local plan = entity.get(id, "Data")
    local call = CALLS[plan.call]
    math.randomseed(plan.seed)
    log.info("essai lancé")
    for _ = 1, {CALLS_PER_TICK} do
        local args = call[3]()
        for i = 1, args.n do
            if math.random() < 0.35 then args[i] = HOSTILE[math.random(#HOSTILE)]() end
        end
        if plan.verbose then
            local shown = {{}}
            for i = 1, args.n do
                local v = args[i]
                shown[i] = if type(v) == "table" then describe(v) else string.sub(tostring(v), 1, 40)
            end
            log.info("> " .. call[1] .. " " .. table.concat(shown, " ; "))
        end
        pcall(call[2], table.unpack(args, 1, args.n))
    end
end
"#
    )
    .unwrap();
    out
}

fn scene(call: usize, seed: u32, verbose: bool) -> String {
    let place = |x: f64| json!({ "translation": [x, 1.0, 0.0] });
    json!({ "version": se_core::SCENE_VERSION, "entities": [
        { "components": { "Name": "pilote", "Script": { "path": "extremes.luau" },
            "Data": { "call": call, "seed": seed, "verbose": verbose } } },
        { "components": { "Name": "cube", "Transform": { "translation": [0.0, 0.0] },
            "Transform3d": place(0.0), "Model3d": { "model": "@cube" }, "Player": {} } },
        { "components": { "Name": "sol", "Transform3d": place(-1.0),
            "RigidBody3d": { "kind": "fixed" },
            "Collider3d": { "shape": { "box": { "half_extents": [10.0, 0.5, 10.0] } } } } },
        { "components": { "Name": "sprite", "Transform": { "translation": [2.0, 0.0] },
            "Sprite": { "image": "@white" } } },
    ]})
    .to_string()
}

#[test]
fn hostile_luau_calls_never_crash_the_editor() {
    let dir = std::env::temp_dir().join(format!("se_luau_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("assets/scripts")).unwrap();
    std::fs::create_dir_all(dir.join("assets/scenes")).unwrap();
    let file = dir.join("assets/scenes/essai.sescene");
    let open = |dir: &Path| {
        let mut state = EditorState::new(dir.join("assets"), dir.join("mcp.toml")).unwrap();
        state.open_scene(&file);
        state
    };
    std::fs::write(&file, scene(1, 0, false)).unwrap();
    let functions: Vec<ApiFunction> = se_script::api_functions(&open(&dir).engine.world)
        .into_iter()
        .filter(|f| f.params.is_some())
        .collect();
    assert!(functions.len() > 100, "{} fonctions", functions.len());
    std::fs::write(dir.join("assets/scripts/extremes.luau"), script(&functions)).unwrap();

    let only = std::env::var("SE_LUAU").ok();
    let verbose = std::env::var_os("SE_LUAU_VERBEUX").is_some();
    let seed: u32 = std::env::var("SE_LUAU_GRAINE").map_or(0, |s| s.parse().unwrap());
    let ticks: u32 = std::env::var("SE_LUAU_TICKS").map_or(TICKS, |s| s.parse().unwrap());
    let mut failures = Vec::new();
    let mut state = open(&dir);
    for (i, function) in functions.iter().enumerate() {
        let name = function.full_name();
        if only.as_ref().is_some_and(|o| *o != name) {
            continue;
        }
        for tick in 0..ticks {
            // Scène neuve : l'appel précédent a pu supprimer le pilote ou tout déplacer.
            let text = scene(i + 1, seed * 1000 + tick, verbose);
            std::fs::write(&file, text).unwrap();
            let mut run = || {
                state.open_scene(&file);
                let start = Instant::now();
                state.step(3);
                state.update(Duration::ZERO);
                start.elapsed()
            };
            // Un vrai gel se répète ; une machine occupée par d'autres tests, non.
            let mut took = run();
            if took > TOO_SLOW {
                took = took.min(run());
            }
            assert!(
                state.console.iter().any(|l| l.text.contains("essai lancé")),
                "{name} : le script ne tourne pas : {:?}",
                state.console
            );
            if verbose {
                for line in &state.console {
                    eprintln!("{line:?}");
                }
            }
            state.console.clear();
            let faults = state.engine.faults();
            let fault = faults.iter().next().map(ToString::to_string);
            let slow = took > TOO_SLOW;
            if let Some(fault) = fault {
                failures.push(format!("{name} (tirage {tick}) : {fault}"));
            } else if slow {
                failures.push(format!("{name} (tirage {tick}) : {} ms", took.as_millis()));
            } else {
                continue;
            }
            state = open(&dir);
            break;
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        failures.is_empty(),
        "{} fonction(s) en défaut :\n{}",
        failures.len(),
        failures.join("\n")
    );
}
