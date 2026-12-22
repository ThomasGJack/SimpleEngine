//! Phase 58 : tests Luau (`*.test.luau`), exécutés dans la sandbox avec un monde ECS neuf.
//!
//! ```lua
//! test("une entité créée existe", function()
//!     local id = entity.create({ Name = "pomme" })
//!     expect(entity.exists(id)).to_be(true)
//!     expect(entity.get(id, "Name")).to_equal("pomme")
//! end)
//!
//! test("erreur lisible", function()
//!     expect_error(function() entity.get(999, "Name") end)
//! end)
//! ```
//!
//! `use_script("ball.luau")` charge un script du projet et renvoie ses fonctions, pour
//! appeler `on_tick` sur des entités de test.
//!
//! Chaque fichier a sa propre machine Luau et son propre monde ; chaque test reçoit un monde
//! vidé. Les tests ne touchent jamais au jeu en cours.

use std::path::{Path, PathBuf};

use bevy_ecs::world::World;
use mlua::{Function, Lua, LuaOptions, StdLib, Table};
use se_ecs::ComponentRegistry;
use serde::Serialize;

use crate::api::{ApiContext, with_api};
use crate::log::clean_lua_error;
use crate::{ScriptError, ScriptLogs};

/// Extension des fichiers de tests.
pub const TEST_SUFFIX: &str = ".test.luau";

const PRELUDE: &str = r#"
local __tests = {}
__se_tests = __tests

local function show(v)
    if type(v) == "string" then return string.format("%q", v) end
    if type(v) ~= "table" then return tostring(v) end
    local parts = {}
    for k, x in pairs(v) do
        table.insert(parts, tostring(k) .. " = " .. show(x))
    end
    table.sort(parts)
    return "{" .. table.concat(parts, ", ") .. "}"
end

local function deep_equal(a, b)
    if type(a) == "number" and type(b) == "number" then return a == b end
    if type(a) ~= type(b) then return false end
    if type(a) ~= "table" then return a == b end
    for k, v in pairs(a) do
        if not deep_equal(v, b[k]) then return false end
    end
    for k, _ in pairs(b) do
        if a[k] == nil then return false end
    end
    return true
end

function test(name: string, fn: () -> ())
    if type(name) ~= "string" or type(fn) ~= "function" then
        error("test(nom: string, fn: function) attendu", 2)
    end
    table.insert(__tests, { name = name, fn = fn })
end

function expect(actual: any)
    local e = {}
    function e.to_be(expected: any)
        if actual ~= expected then
            error("attendu " .. show(expected) .. ", reçu " .. show(actual), 2)
        end
    end
    function e.to_equal(expected: any)
        if not deep_equal(actual, expected) then
            error("attendu (égalité profonde) " .. show(expected) .. ", reçu " .. show(actual), 2)
        end
    end
    function e.to_be_truthy()
        if not actual then
            error("valeur vraie attendue, reçu " .. show(actual), 2)
        end
    end
    function e.to_be_near(expected: number, eps: number?)
        local tol = eps or 1e-6
        if type(actual) ~= "number" or math.abs(actual - expected) > tol then
            error("attendu " .. show(expected) .. " ± " .. tostring(tol) .. ", reçu " .. show(actual), 2)
        end
    end
    return e
end

function expect_error(fn: () -> (), contains: string?)
    local ok, err = pcall(fn)
    if ok then
        error("une erreur était attendue, la fonction a réussi", 2)
    end
    if contains and not string.find(tostring(err), contains, 1, true) then
        error("erreur attendue contenant " .. show(contains) .. ", reçu " .. show(tostring(err)), 2)
    end
end
"#;

/// Résultat d'un test.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TestCase {
    /// Fichier (relatif au dossier des scripts).
    pub file: String,
    /// Nom donné à `test(...)`.
    pub name: String,
    /// Réussi ?
    pub passed: bool,
    /// Message d'échec.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// Ligne de l'échec, si connue.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
}

/// Rapport d'une exécution.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct TestReport {
    /// Tests réussis.
    pub passed: usize,
    /// Tests échoués (erreurs de chargement comprises).
    pub failed: usize,
    /// Fichiers exécutés.
    pub files: Vec<String>,
    /// Détail par test.
    pub cases: Vec<TestCase>,
}

impl TestReport {
    /// Résumé en une ligne : « 5 tests : 4 réussis, 1 échoué ».
    #[must_use]
    pub fn summary(&self) -> String {
        format!(
            "{} tests dans {} fichier(s) : {} réussi(s), {} échoué(s)",
            self.passed + self.failed,
            self.files.len(),
            self.passed,
            self.failed
        )
    }
}

fn find_tests(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            find_tests(&path, out);
        } else if path
            .file_name()
            .is_some_and(|n| n.to_string_lossy().ends_with(TEST_SUFFIX))
        {
            out.push(path);
        }
    }
}

/// Fichiers `*.test.luau` sous `root`, relatifs, triés.
#[must_use]
pub fn list_test_files(root: &Path) -> Vec<String> {
    let mut paths = Vec::new();
    find_tests(root, &mut paths);
    paths
        .iter()
        .filter_map(|p| p.strip_prefix(root).ok())
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .collect()
}

/// `fichier.luau:12: message` → (12, message).
fn split_line(message: &str, file: &str) -> (Option<u32>, String) {
    if let Some(pos) = message.find(&format!("{file}:")) {
        let rest = &message[pos + file.len() + 1..];
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        if let Ok(line) = digits.parse() {
            let text = rest[digits.len()..].trim_start_matches(':').trim();
            return (Some(line), text.to_owned());
        }
    }
    (None, message.to_owned())
}

fn new_lua() -> Result<(Lua, Table), ScriptError> {
    let libs = StdLib::MATH | StdLib::STRING | StdLib::TABLE | StdLib::UTF8 | StdLib::BIT;
    let lua = Lua::new_with(libs, LuaOptions::default())?;
    lua.sandbox(true)?;
    lua.set_memory_limit(crate::host::memory_limit_from_env())?;
    let api = lua.create_table()?;
    let meta = lua.create_table()?;
    meta.set("__index", lua.globals())?;
    api.set_metatable(Some(meta))?;
    Ok((lua, api))
}

/// `use_script("ball.luau")` : charge un script du projet dans un environnement neuf et
/// renvoie ses fonctions (ex. `ball.on_tick(id, 0.05)`), pour tester sa logique.
fn use_script_fn(lua: &Lua, root: &Path, api: &Table) -> mlua::Result<Function> {
    let root = root.to_path_buf();
    let api = api.clone();
    lua.create_function(move |lua, rel: String| {
        let path = Path::new(&rel);
        let safe = path
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)))
            && path.extension().is_some_and(|e| e == "luau");
        if !safe {
            return Err(mlua::Error::runtime(format!(
                "use_script(« {rel} ») refusé : chemin relatif au dossier des scripts, sans « .. », en .luau"
            )));
        }
        let source = std::fs::read_to_string(root.join(path)).map_err(|e| {
            mlua::Error::runtime(format!("use_script : « {rel} » illisible : {e}"))
        })?;
        let env = lua.create_table()?;
        let meta = lua.create_table()?;
        meta.set("__index", api.clone())?;
        env.set_metatable(Some(meta))?;
        lua.load(&source)
            .set_name(format!("={rel}"))
            .set_environment(env.clone())
            .exec()?;
        Ok(env)
    })
}

/// Exécute un fichier de tests `rel` (relatif à `root`). `filter` : ne garde que les tests
/// dont le nom contient ce texte.
fn run_file(
    root: &Path,
    rel: &str,
    registry: &ComponentRegistry,
    filter: Option<&str>,
    report: &mut TestReport,
) -> Result<(), ScriptError> {
    let path = root.join(rel);
    let source = std::fs::read_to_string(&path).map_err(|e| ScriptError::Io {
        path: path.display().to_string(),
        message: e.to_string(),
    })?;
    let (lua, api) = new_lua()?;
    let env = lua.create_table()?;
    let meta = lua.create_table()?;
    meta.set("__index", api.clone())?;
    env.set_metatable(Some(meta))?;
    report.files.push(rel.to_owned());

    let mut world = World::new();
    let mut logs = ScriptLogs::default();
    let compat = crate::compat_api::Compat::default();
    let load = (|| -> mlua::Result<Vec<(String, Function)>> {
        env.raw_set("use_script", use_script_fn(&lua, root, &api)?)?;
        lua.load(PRELUDE)
            .set_name("=prelude")
            .set_environment(env.clone())
            .exec()?;
        let ctx = ApiContext {
            world: std::cell::RefCell::new(&mut world),
            registry,
            logs: std::cell::RefCell::new(&mut logs),
            current: std::cell::RefCell::new(rel.to_owned()),
            entity: std::cell::Cell::new(None),
            has_function: &|_, _| Ok(()),
            compat: &compat,
        };
        with_api(&lua, &api, &ctx, || {
            lua.load(&source)
                .set_name(format!("={rel}"))
                .set_environment(env.clone())
                .exec()
        })??;
        let tests: Table = env.raw_get("__se_tests")?;
        let mut out = Vec::new();
        for pair in tests.sequence_values::<Table>() {
            let t = pair?;
            out.push((t.get("name")?, t.get("fn")?));
        }
        Ok(out)
    })();
    let tests = match load {
        Ok(t) => t,
        Err(e) => {
            let (line, message) = split_line(&clean_lua_error(&e), rel);
            report.failed += 1;
            report.cases.push(TestCase {
                file: rel.to_owned(),
                name: "<chargement>".to_owned(),
                passed: false,
                message: Some(message),
                line,
            });
            return Ok(());
        }
    };
    if tests.is_empty() {
        report.cases.push(TestCase {
            file: rel.to_owned(),
            name: "<aucun test>".to_owned(),
            passed: false,
            message: Some("aucun test(...) déclaré dans ce fichier".to_owned()),
            line: None,
        });
        report.failed += 1;
        return Ok(());
    }
    for (name, f) in tests {
        if filter.is_some_and(|needle| !name.contains(needle)) {
            continue;
        }
        let mut world = World::new();
        let ctx = ApiContext {
            world: std::cell::RefCell::new(&mut world),
            registry,
            logs: std::cell::RefCell::new(&mut logs),
            current: std::cell::RefCell::new(rel.to_owned()),
            entity: std::cell::Cell::new(None),
            has_function: &|_, _| Ok(()),
            compat: &compat,
        };
        let result = with_api(&lua, &api, &ctx, || f.call::<()>(())).and_then(|r| r);
        let case = match result {
            Ok(()) => {
                report.passed += 1;
                TestCase {
                    file: rel.to_owned(),
                    name,
                    passed: true,
                    message: None,
                    line: None,
                }
            }
            Err(e) => {
                report.failed += 1;
                let (line, message) = split_line(&clean_lua_error(&e), rel);
                TestCase {
                    file: rel.to_owned(),
                    name,
                    passed: false,
                    message: Some(message),
                    line,
                }
            }
        };
        report.cases.push(case);
    }
    Ok(())
}

/// Erreur de syntaxe d'un source Luau (compilé sans être exécuté), avec ligne.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SyntaxError {
    /// Ligne (base 1), si connue.
    pub line: Option<u32>,
    /// Message.
    pub message: String,
}

/// Compile `source` (nommé `name`) sans l'exécuter. `Ok(None)` si la syntaxe est correcte.
/// Fonctionne sans [`crate::ScriptHost`] (éditeur de code, outil MCP `check_script`).
///
/// # Errors
/// [`ScriptError::Lua`] si la machine Luau ne peut pas être créée.
pub fn check_source(name: &str, source: &str) -> Result<Option<SyntaxError>, ScriptError> {
    let lua = Lua::new_with(StdLib::NONE, LuaOptions::default())?;
    match lua
        .load(source)
        .set_name(format!("={name}"))
        .into_function()
    {
        Ok(_) => Ok(None),
        Err(e) => {
            let (line, message) = split_line(&clean_lua_error(&e), name);
            Ok(Some(SyntaxError { line, message }))
        }
    }
}

/// Exécute les tests Luau sous `root` : tous les `*.test.luau`, ou seulement `file`.
///
/// # Errors
/// [`ScriptError::TestFileNotFound`] si `file` n'existe pas (avec la liste des fichiers de
/// tests), [`ScriptError::Io`] / [`ScriptError::Lua`] si la machine ne démarre pas.
pub fn run_tests(
    root: &Path,
    registry: &ComponentRegistry,
    file: Option<&str>,
    filter: Option<&str>,
) -> Result<TestReport, ScriptError> {
    let all = list_test_files(root);
    let files: Vec<String> = match file {
        Some(f) => {
            if !all.iter().any(|a| a == f) {
                return Err(ScriptError::TestFileNotFound {
                    name: f.to_owned(),
                    available: if all.is_empty() {
                        format!("aucun fichier *{TEST_SUFFIX} sous {}", root.display())
                    } else {
                        all.join(", ")
                    },
                });
            }
            vec![f.to_owned()]
        }
        None => all,
    };
    let mut report = TestReport::default();
    for rel in &files {
        run_file(root, rel, registry, filter, &mut report)?;
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn syntax_check() {
        assert_eq!(check_source("a.luau", "local x = 1\n").unwrap(), None);
        let err = check_source("a.luau", "local x = 1\nif x then\n")
            .unwrap()
            .unwrap();
        assert_eq!(err.line, Some(3), "{err:?}");
    }

    #[test]
    fn split_line_parses_location() {
        assert_eq!(
            split_line("a.test.luau:12: attendu 1", "a.test.luau"),
            (Some(12), "attendu 1".to_owned())
        );
        assert_eq!(split_line("boom", "a.test.luau"), (None, "boom".to_owned()));
    }
}
