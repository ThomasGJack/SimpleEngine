//! Outils MCP de la phase 89 (Greffe 4) : l'IA crée, vérifie, teste, traduit et publie un
//! mod en une conversation, puis le range dans un modpack partageable par code court.
//!
//! Boucle type : `mod_create` → (écrire `patches/`, `assets/`, scripts) → `mod_check` →
//! `mod_test` → `mod_translate` (deux temps : clés manquantes, puis textes traduits par
//! l'IA connectée) → `mod_publish` (signature, dépôt, code court du modpack).
//!
//! Les mods vivent dans `<projet>/mods/<id>/`, le dépôt dans `<projet>/depot/`, la clé de
//! signature de l'auteur dans `<projet>/.simpleengine/cle_mods.txt` (jamais publiée).

use std::path::{Path, PathBuf};
use std::time::Instant;

use se_build::ProjectFile;
use se_i18n::LocaleFile;
use se_mods::{
    GameInfo, LoadPolicy, ModManifest, ModPackage, ModRegistry, ModRuntime, ModRuntimeConfig,
    ModSide, SignatureState, activate, dependency_graph, find_mods, load_order,
};
use serde_json::{Map, Value, json};

use crate::{Permission, ToolContent, ToolDef, ToolHints};

type Out = Result<(Vec<ToolContent>, String), String>;

/// Outils de ce module (groupe « Greffe (mods) » du catalogue).
pub const TOOLS: &[&str] = &[
    "mod_create",
    "mod_check",
    "mod_test",
    "mod_translate",
    "mod_publish",
];

/// Dossier des mods d'un projet.
pub const MODS_DIR: &str = "mods";
/// Dossier du dépôt local.
pub const DEPOT_DIR: &str = "depot";
/// Fichier de la clé de signature de l'auteur.
pub const KEY_FILE: &str = ".simpleengine/cle_mods.txt";

fn object(properties: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": properties, "required": required })
}

/// Définitions des outils.
#[must_use]
pub fn defs() -> Vec<ToolDef> {
    let id = json!({ "type": "string", "description": "Identifiant du mod, forme auteur.nom (minuscules)" });
    vec![
        ToolDef {
            name: "mod_create",
            description: "Crée un mod dans <projet>/mods/<id>/ : mod.toml (compatibilité avec le jeu), README, i18n/fr.json et, selon `kind`, un patch de données (`donnees`, sur le premier fichier moddable), un script Luau serveur (`script`) ou un dossier d'assets (`asset`). Renvoie les fichiers créés et ce que le jeu ouvre aux mods.",
            schema: object(
                json!({
                    "id": id,
                    "name": { "type": "string" },
                    "description": { "type": "string" },
                    "kind": { "type": "string", "enum": ["donnees", "script", "asset"], "description": "défaut donnees" },
                    "tags": { "type": "array", "items": { "type": "string" } }
                }),
                &["id"],
            ),
            permission: Permission::Scripts,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "mod_check",
            description: "Vérifie un mod sans lancer le jeu : manifeste, compatibilité, dépendances (graphe DOT), permissions demandées et accordées, signature, et pose de tous les mods du projet sur les assets du jeu (asset non remplaçable, donnée fermée, conflit). Renvoie `ok` et la liste des problèmes.",
            schema: object(json!({ "id": id }), &["id"]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "mod_test",
            description: "Teste un mod en une fois : il est posé sur le jeu, ses scripts serveur tournent `ticks` pas (défaut 100) sans fenêtre. Renvoie les erreurs (fichier, ligne), l'état (actif, désactivé après plantage), les entités créées et le rapport de perf (ms par pas).",
            schema: object(
                json!({ "id": id, "ticks": { "type": "integer", "minimum": 1, "maximum": 10000 } }),
                &["id"],
            ),
            permission: Permission::Run,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "mod_translate",
            description: "Traduit les textes d'un mod (i18n/<langue>.json). Sans `strings` : renvoie les clés à traduire de `from` (défaut fr) vers `to`, avec le texte source et les {arguments} à garder. Avec `strings` ({clé: texte}) : écrit la traduction faite par l'IA connectée.",
            schema: object(
                json!({
                    "id": id,
                    "from": { "type": "string" },
                    "to": { "type": "string" },
                    "name": { "type": "string", "description": "nom affiché de la langue cible (ex. English)" },
                    "strings": { "type": "object", "additionalProperties": { "type": "string" } }
                }),
                &["id", "to"],
            ),
            permission: Permission::Scripts,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "mod_publish",
            description: "Publie un mod : le signe avec la clé de l'auteur (créée au premier appel, gardée hors du mod), le vérifie (mod_check doit passer) et l'ajoute au dépôt <projet>/depot avec son journal de changements. Avec `pack` (nom), crée un modpack de ce mod et de ses dépendances et renvoie son code court.",
            schema: object(
                json!({
                    "id": id,
                    "changelog": { "type": "string" },
                    "pack": { "type": "string" },
                    "featured": { "type": "boolean", "description": "mis en avant par le créateur du jeu" }
                }),
                &["id"],
            ),
            permission: Permission::Scripts,
            hints: ToolHints::CHANGE,
        },
    ]
}

/// Exécute un outil de ce module (`None` si le nom n'en fait pas partie).
pub fn call(assets_root: &Path, tool: &str, args: &Map<String, Value>) -> Option<Out> {
    let root = assets_root.parent().unwrap_or(Path::new("."));
    Some(match tool {
        "mod_create" => create(root, args),
        "mod_check" => check(root, assets_root, args).map(|(v, s)| (vec![text(&v)], s)),
        "mod_test" => test(root, assets_root, args),
        "mod_translate" => translate(root, args),
        "mod_publish" => publish(root, assets_root, args),
        _ => return None,
    })
}

fn text(value: &Value) -> ToolContent {
    ToolContent::Text(serde_json::to_string_pretty(value).unwrap_or_default())
}

fn str_arg<'a>(args: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    args.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
}

fn project(root: &Path) -> Result<ProjectFile, String> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(root)
        .map_err(|e| format!("{} : {e}", root.display()))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "seproj"))
        .collect();
    found.sort();
    let Some(path) = found.first() else {
        return Err(format!("aucun .seproj dans « {} »", root.display()));
    };
    ProjectFile::load(path).map_err(|e| e.to_string())
}

fn mod_dir(root: &Path, args: &Map<String, Value>) -> Result<(String, PathBuf), String> {
    let id = str_arg(args, "id").ok_or("`id` manquant (forme auteur.nom)")?;
    if !se_mods::is_valid_id(id) {
        return Err(format!(
            "id « {id} » invalide : forme auteur.nom, minuscules, chiffres, - et _"
        ));
    }
    Ok((id.to_owned(), root.join(MODS_DIR).join(id)))
}

fn existing_mod(root: &Path, args: &Map<String, Value>) -> Result<(String, PathBuf), String> {
    let (id, dir) = mod_dir(root, args)?;
    if !dir.join(se_mods::MOD_MANIFEST).is_file() {
        let known: Vec<String> = find_mods(&root.join(MODS_DIR))
            .iter()
            .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
            .collect();
        return Err(format!(
            "mod « {id} » introuvable dans {MODS_DIR}/ ; mods du projet : {}",
            if known.is_empty() {
                "aucun (créer avec mod_create)".to_owned()
            } else {
                known.join(", ")
            }
        ));
    }
    Ok((id, dir))
}

fn write(path: &Path, content: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{} : {e}", parent.display()))?;
    }
    std::fs::write(path, content).map_err(|e| format!("{} : {e}", path.display()))
}

fn create(root: &Path, args: &Map<String, Value>) -> Out {
    let (id, dir) = mod_dir(root, args)?;
    if dir.exists() {
        return Err(format!(
            "le mod « {id} » existe déjà ({}) : choisir un autre id ou modifier ses fichiers",
            dir.display()
        ));
    }
    let project = project(root)?;
    if !project.mods.enabled {
        return Err(format!(
            "les mods sont désactivés pour « {} » : le créateur doit les activer (mod_set_moddable enabled=true)",
            project.name
        ));
    }
    let name = str_arg(args, "name").unwrap_or(&id).to_owned();
    let kind = str_arg(args, "kind").unwrap_or("donnees");
    let mut m = ModManifest::new(&id, &name, &project.game_id());
    m.description = str_arg(args, "description").unwrap_or_default().to_owned();
    m.authors = vec![id.split('.').next().unwrap_or_default().to_owned()];
    m.tags = args
        .get("tags")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let mut files = Vec::new();
    match kind {
        "donnees" => {
            let target = project
                .mods
                .data
                .iter()
                .find(|d| !d.contains('*'))
                .cloned()
                .ok_or("le jeu n'ouvre aucune donnée précise aux mods ([mods] data)")?;
            let patch = format!("patches/{target}.patch");
            write(&dir.join(&patch), "{\n}\n")?;
            files.push(patch);
        }
        "script" => {
            m.permissions.requests = vec!["entities".to_owned()];
            let script = "server/main.luau";
            write(
                &dir.join(script),
                &format!(
                    "--!strict\n-- Script serveur du mod {id}.\n\nfunction on_start(): ()\n    log(i18n.t(\"{id}.nom\"))\nend\n"
                ),
            )?;
            files.push(script.to_owned());
        }
        "asset" => {
            write(
                &dir.join("assets/LISEZMOI.txt"),
                &format!(
                    "Assets du mod. Un fichier au même chemin qu'un asset du jeu le remplace s'il est remplaçable ({}).\n",
                    if project.mods.replaceable.is_empty() {
                        "aucun ne l'est".to_owned()
                    } else {
                        project.mods.replaceable.join(", ")
                    }
                ),
            )?;
            files.push("assets/LISEZMOI.txt".to_owned());
        }
        other => {
            return Err(format!(
                "kind « {other} » inconnu ; valeurs : donnees, script, asset"
            ));
        }
    }
    write(&dir.join(se_mods::MOD_MANIFEST), &m.to_toml())?;
    let mut fr = LocaleFile::new("fr", "Français");
    fr.strings.insert(format!("{id}.nom"), name.clone());
    if !m.description.is_empty() {
        fr.strings
            .insert(format!("{id}.description"), m.description.clone());
    }
    write(&dir.join("i18n/fr.json"), &fr.to_json())?;
    write(
        &dir.join("README.md"),
        &format!(
            "# {name}\n\n{}\n\nMod pour « {} ».\n",
            m.description, project.name
        ),
    )?;
    files.extend(["mod.toml".into(), "i18n/fr.json".into(), "README.md".into()]);
    let value = json!({
        "id": id,
        "dir": format!("{MODS_DIR}/{id}"),
        "files": files,
        "moddable": {
            "components": project.mods.components,
            "prefabs": project.mods.prefabs,
            "data": project.mods.data,
            "replaceable": project.mods.replaceable,
            "hooks": project.mods.hooks,
            "permissions": project.mods.permissions,
        }
    });
    Ok((
        vec![text(&value)],
        format!("mod « {id} » créé ({kind}, {} fichier(s))", files.len()),
    ))
}

fn cache(root: &Path) -> PathBuf {
    root.join(".simpleengine/mods_cache")
}

fn check(root: &Path, assets: &Path, args: &Map<String, Value>) -> Result<(Value, String), String> {
    let (id, dir) = existing_mod(root, args)?;
    let project = project(root)?;
    let game = GameInfo::from_project(&project);
    let mut problems: Vec<String> = Vec::new();
    let pkg = ModPackage::open(&dir, &cache(root)).map_err(|e| e.to_string())?;
    if let Err(e) = pkg.manifest.check_compat(
        &game.game_id,
        &game.game_version,
        se_build::engine_version(),
    ) {
        problems.push(e.to_string());
    }
    let denied = se_mods::denied_tables(&project.mods.permissions);
    for p in &pkg.manifest.permissions.requests {
        if !project.mods.permissions.contains(p) {
            problems.push(format!(
                "permission « {p} » demandée mais non accordée par le jeu (accordées : {})",
                if project.mods.permissions.is_empty() {
                    "aucune".to_owned()
                } else {
                    project.mods.permissions.join(", ")
                }
            ));
        }
    }
    let all: Vec<ModPackage> = find_mods(&root.join(MODS_DIR))
        .iter()
        .filter_map(|p| ModPackage::open(p, &cache(root)).ok())
        .collect();
    let manifests: Vec<&ModManifest> = all.iter().map(|p| &p.manifest).collect();
    if let Err(e) = load_order(&manifests) {
        problems.push(e.to_string());
    }
    let activation = activate(
        assets,
        &game,
        &root.join(MODS_DIR),
        &cache(root),
        LoadPolicy {
            allow_unsigned: true,
        },
    );
    let mut active = false;
    match &activation {
        Ok(a) => {
            active = a.active.iter().any(|l| l.id == id);
            for r in a.refused.iter().filter(|r| r.id == id) {
                problems.push(r.reason.clone());
            }
        }
        Err(e) => problems.push(e.to_string()),
    }
    let signed = matches!(pkg.signature, SignatureState::Signed(_));
    let value = json!({
        "id": id,
        "version": pkg.manifest.mod_version,
        "ok": problems.is_empty(),
        "problems": problems,
        "active": active,
        "signed": signed,
        "files": pkg.files().unwrap_or_default(),
        "permissions": pkg.manifest.permissions.requests,
        "api_tables_closed": denied.keys().collect::<Vec<_>>(),
        "dependency_graph": dependency_graph(&manifests),
    });
    let summary = if problems.is_empty() {
        format!(
            "mod « {id} » valide{}",
            if signed { ", signé" } else { ", non signé" }
        )
    } else {
        format!(
            "mod « {id} » : {} problème(s) : {}",
            problems.len(),
            problems.join(" ; ")
        )
    };
    Ok((value, summary))
}

fn test(root: &Path, assets: &Path, args: &Map<String, Value>) -> Out {
    let (report, _) = check(root, assets, args)?;
    if report["ok"] != Value::Bool(true) {
        return Err(format!(
            "mod_check échoue, corriger d'abord : {}",
            report["problems"]
        ));
    }
    let (id, dir) = existing_mod(root, args)?;
    let ticks = args
        .get("ticks")
        .and_then(Value::as_u64)
        .unwrap_or(100)
        .clamp(1, 10_000);
    let project = project(root)?;
    let pkg = ModPackage::open(&dir, &cache(root)).map_err(|e| e.to_string())?;
    let order = load_order(&[&pkg.manifest]).map_err(|e| e.to_string())?;
    let mut engine = se_core::Engine::new(20.0).map_err(|e| e.to_string())?;
    se_script::register_script_component(&mut engine.registry).map_err(|e| e.to_string())?;
    let mut runtime = ModRuntime::new(
        &cache(root).join("test").join(&id),
        engine.registry.clone(),
        ModRuntimeConfig {
            side: ModSide::Server,
            granted: project.mods.permissions.clone(),
            hooks: project.mods.hooks.clone(),
        },
    )
    .map_err(|e| e.to_string())?;
    let refused: Vec<String> = runtime
        .load(&[pkg], &order)
        .into_iter()
        .map(|r| r.reason)
        .collect();
    let before = engine.world.entities().len();
    let began = Instant::now();
    for _ in 0..ticks {
        runtime.tick(&mut engine.world, 0.05);
    }
    let elapsed = began.elapsed().as_secs_f64() * 1000.0;
    let created = engine.world.entities().len().saturating_sub(before);
    let mut names: Vec<String> = engine
        .world
        .query::<&se_ecs::Name>()
        .iter(&engine.world)
        .map(|n| n.0.clone())
        .collect();
    names.sort();
    let logs: Vec<String> = runtime.logs().entries().map(ToString::to_string).collect();
    let status: Vec<Value> = runtime
        .status()
        .iter()
        .map(|s| json!({ "id": s.id, "enabled": s.disabled.is_none(), "crashes": s.crashes, "reason": s.disabled, "scripts": s.scripts }))
        .collect();
    let crashed = runtime.status().iter().any(|s| s.disabled.is_some());
    let ok = refused.is_empty() && !crashed;
    let per_tick = elapsed / ticks as f64;
    let value = json!({
        "id": id,
        "ok": ok,
        "ticks": ticks,
        "ms_per_tick": per_tick,
        "entities_created": created,
        "named_entities": names,
        "refused": refused,
        "status": status,
        "logs": logs,
    });
    let summary = format!(
        "mod « {id} » testé sur {ticks} pas : {} ({per_tick:.3} ms/pas, {created} entité(s) créée(s))",
        if ok { "OK" } else { "en échec" }
    );
    Ok((vec![text(&value)], summary))
}

fn translate(root: &Path, args: &Map<String, Value>) -> Out {
    let (id, dir) = existing_mod(root, args)?;
    let from = str_arg(args, "from").unwrap_or("fr");
    let to = str_arg(args, "to").ok_or("`to` manquant (code de langue, ex. en)")?;
    let read = |lang: &str| -> Result<Option<LocaleFile>, String> {
        let path = dir.join(format!("i18n/{lang}.json"));
        if !path.is_file() {
            return Ok(None);
        }
        let text =
            std::fs::read_to_string(&path).map_err(|e| format!("{} : {e}", path.display()))?;
        LocaleFile::from_json(&text, &path)
            .map(Some)
            .map_err(|e| e.to_string())
    };
    let source = read(from)?.ok_or_else(|| format!("i18n/{from}.json absent du mod « {id} »"))?;
    let mut target =
        read(to)?.unwrap_or_else(|| LocaleFile::new(to, str_arg(args, "name").unwrap_or(to)));
    if let Some(name) = str_arg(args, "name") {
        target.name = name.to_owned();
    }
    if let Some(strings) = args.get("strings").and_then(Value::as_object) {
        let mut written = 0;
        for (key, value) in strings {
            let Some(src) = source.strings.get(key) else {
                return Err(format!(
                    "clé « {key} » absente de i18n/{from}.json ; clés : {}",
                    source
                        .strings
                        .keys()
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
            };
            let text = value
                .as_str()
                .ok_or_else(|| format!("« {key} » : texte attendu"))?;
            for arg in placeholders(src) {
                if !text.contains(&arg) {
                    return Err(format!(
                        "« {key} » : l'argument {arg} du texte source doit rester dans la traduction"
                    ));
                }
            }
            target.strings.insert(key.clone(), text.to_owned());
            written += 1;
        }
        write(&dir.join(format!("i18n/{to}.json")), &target.to_json())?;
        let missing = source
            .strings
            .keys()
            .filter(|k| !target.strings.contains_key(*k))
            .count();
        return Ok((
            vec![text(&json!({ "written": written, "missing": missing }))],
            format!("{written} texte(s) traduit(s) en {to}, {missing} restant(s)"),
        ));
    }
    let missing: Vec<Value> = source
        .strings
        .iter()
        .filter(|(k, _)| !target.strings.contains_key(*k))
        .map(|(k, v)| json!({ "key": k, "source": v, "keep": placeholders(v), "context": source.context.get(k) }))
        .collect();
    let n = missing.len();
    Ok((
        vec![text(&json!({ "from": from, "to": to, "missing": missing }))],
        format!("{n} texte(s) à traduire de {from} vers {to} : renvoyer `strings`"),
    ))
}

fn placeholders(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find('{') {
        let Some(end) = rest[start..].find('}') else {
            break;
        };
        out.push(rest[start..start + end + 1].to_owned());
        rest = &rest[start + end + 1..];
    }
    out
}

/// Clé secrète de l'auteur (créée au premier appel, hors du mod et du dépôt).
fn author_key(root: &Path) -> Result<String, String> {
    let path = root.join(KEY_FILE);
    if let Ok(secret) = std::fs::read_to_string(&path) {
        return Ok(secret.trim().to_owned());
    }
    let (secret, _public) = se_mods::generate_key().map_err(|e| e.to_string())?;
    write(&path, &secret)?;
    Ok(secret)
}

fn publish(root: &Path, assets: &Path, args: &Map<String, Value>) -> Out {
    let (id, dir) = existing_mod(root, args)?;
    let secret = author_key(root)?;
    se_mods::sign_mod(&dir, &secret).map_err(|e| e.to_string())?;
    let (report, _) = check(root, assets, args)?;
    if report["ok"] != Value::Bool(true) {
        return Err(format!("mod_check échoue : {}", report["problems"]));
    }
    let mut depot = ModRegistry::open(&root.join(DEPOT_DIR)).map_err(|e| e.to_string())?;
    let changelog = str_arg(args, "changelog").unwrap_or("première version");
    let version = depot
        .publish(&dir, &cache(root), changelog)
        .map_err(|e| e.to_string())?;
    if let Some(featured) = args.get("featured").and_then(Value::as_bool) {
        depot
            .set_featured(&id, featured)
            .map_err(|e| e.to_string())?;
    }
    let mut value = json!({
        "id": id,
        "version": version.version,
        "archive": version.archive,
        "size": version.size,
        "depot": DEPOT_DIR,
    });
    let mut summary = format!("mod « {id} » {} publié dans {DEPOT_DIR}/", version.version);
    if let Some(name) = str_arg(args, "pack") {
        let pkg = ModPackage::open(&dir, &cache(root)).map_err(|e| e.to_string())?;
        let mut ids: Vec<String> = pkg.manifest.dependencies.keys().cloned().collect();
        ids.push(id.clone());
        let project = project(root)?;
        let (code, _) = depot
            .publish_pack(name, &project.game_id(), &ids)
            .map_err(|e| e.to_string())?;
        value["pack_code"] = json!(code);
        summary.push_str(&format!(", modpack « {name} » : code {code}"));
    }
    Ok((vec![text(&value)], summary))
}

#[cfg(test)]
mod tests {
    use super::placeholders;

    #[test]
    fn placeholders_are_found() {
        assert_eq!(placeholders("Bonjour {nom}, {n} pièces"), ["{nom}", "{n}"]);
    }
}
