//! Services de gameplay : une action = une fonction Luau = un outil MCP, même schéma.
//!
//! Chaque service est décrit par un [`ServiceDef`] (espace de noms, fonction, description,
//! paramètres, genre). Exemple : le service `inventory.give` est appelé en Luau par
//! `inventory.give({entity = self, item = "bois", count = 3})` et par l'IA avec l'outil MCP
//! `inventory_give` et les arguments `{"entity": 3, "item": "bois", "count": 3}`.

use std::sync::{Arc, OnceLock};

use se_command::{Command, EntityId};
use se_ecs::ComponentRegistry;
use se_ecs::world::World;
use se_script::{ScriptExtensions, ScriptFn};
use serde_json::{Map, Value, json};

use crate::events::GameEvent;
use crate::inventory::ItemStack;
use crate::tx::Tx;
use crate::{GameResult, GameplayError};

/// Genre de service (permission MCP correspondante).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceKind {
    /// Lecture seule (permission `read`).
    Read,
    /// Modifie l'état de jeu dans l'ECS (permission `scenes`, annulable).
    Write,
    /// Modifie les définitions du jeu (fichiers de données ; permission `scripts`).
    Data,
}

/// Paramètre d'un service.
#[derive(Debug, Clone, Copy)]
pub struct Param {
    /// Nom.
    pub name: &'static str,
    /// Type JSON (`integer`, `number`, `string`, `boolean`, `array`, `object`).
    pub ty: &'static str,
    /// Obligatoire ?
    pub required: bool,
    /// Explication.
    pub doc: &'static str,
}

/// Paramètre obligatoire.
#[must_use]
pub const fn req(name: &'static str, ty: &'static str, doc: &'static str) -> Param {
    Param {
        name,
        ty,
        required: true,
        doc,
    }
}

/// Paramètre facultatif.
#[must_use]
pub const fn opt(name: &'static str, ty: &'static str, doc: &'static str) -> Param {
    Param {
        name,
        ty,
        required: false,
        doc,
    }
}

/// Implémentation d'un service.
pub type ServiceRun = fn(&mut Tx<'_>, &Args<'_>) -> GameResult<Value>;

/// Description d'un service.
#[derive(Debug, Clone, Copy)]
pub struct ServiceDef {
    /// Nom de l'outil MCP (`espace_fonction`).
    pub tool: &'static str,
    /// Table Luau.
    pub namespace: &'static str,
    /// Fonction Luau.
    pub function: &'static str,
    /// Description pour l'IA et les scripteurs.
    pub description: &'static str,
    /// Paramètres.
    pub params: &'static [Param],
    /// Genre.
    pub kind: ServiceKind,
    /// Implémentation.
    pub run: ServiceRun,
}

/// Déclare un [`ServiceDef`] : `service!("inventory", "give", Write, "…", [params], fonction)`.
#[macro_export]
macro_rules! service {
    ($ns:literal, $f:literal, $kind:ident, $desc:expr, [$($p:expr),* $(,)?], $run:expr) => {
        $crate::ServiceDef {
            tool: concat!($ns, "_", $f),
            namespace: $ns,
            function: $f,
            description: $desc,
            params: {
                const PARAMS: &[$crate::Param] = &[$($p),*];
                PARAMS
            },
            kind: $crate::ServiceKind::$kind,
            run: $run,
        }
    };
}

impl ServiceDef {
    /// Nom Luau complet (`inventory.give`).
    #[must_use]
    pub fn luau_name(&self) -> String {
        format!("{}.{}", self.namespace, self.luau_function())
    }

    /// Nom de la fonction dans les scripts. `do` et `end` sont des mots de Luau : `life.do`
    /// serait une erreur de syntaxe.
    #[must_use]
    pub fn luau_function(&self) -> &'static str {
        match self.function {
            "do" => "start",
            "end" => "stop",
            other => other,
        }
    }

    /// Schéma JSON des arguments.
    #[must_use]
    pub fn schema(&self) -> Value {
        let mut props = Map::new();
        let mut required = Vec::new();
        for p in self.params {
            let mut prop = json!({ "description": p.doc });
            if p.ty != "any" {
                prop["type"] = json!(p.ty);
            }
            if p.ty == "integer" && (p.name == "entity" || p.doc.contains("ID")) {
                prop["minimum"] = json!(1);
            }
            props.insert(p.name.to_owned(), prop);
            if p.required {
                required.push(p.name);
            }
        }
        json!({ "type": "object", "properties": props, "required": required })
    }

    /// Description complète (avec le nom Luau), pour l'outil MCP.
    #[must_use]
    pub fn full_description(&self) -> String {
        let kind = match self.kind {
            ServiceKind::Read => "lecture",
            ServiceKind::Write => "annulable",
            ServiceKind::Data => "données",
        };
        format!(
            "{} [Luau : {}({{…}}) ; {kind}]",
            self.description,
            self.luau_name()
        )
    }
}

/// Arguments d'un service (objet JSON), avec des lectures aux erreurs lisibles.
pub struct Args<'a>(pub &'a Map<String, Value>);

impl Args<'_> {
    /// Valeur brute.
    #[must_use]
    pub fn value(&self, name: &str) -> Option<&Value> {
        self.0.get(name).filter(|v| !v.is_null())
    }

    /// ID d'entité obligatoire.
    ///
    /// # Errors
    /// Argument manquant ou pas un entier ≥ 1.
    pub fn id(&self, name: &str) -> GameResult<EntityId> {
        self.opt_id(name)?
            .ok_or_else(|| GameplayError::arg(name, "ID d'entité (entier ≥ 1)"))
    }

    /// ID d'entité facultatif.
    ///
    /// # Errors
    /// Valeur présente mais invalide.
    pub fn opt_id(&self, name: &str) -> GameResult<Option<EntityId>> {
        match self.value(name) {
            None => Ok(None),
            Some(v) => as_u64(v)
                .filter(|n| *n >= 1)
                .map(|n| Some(EntityId(n)))
                .ok_or_else(|| GameplayError::arg(name, "ID d'entité (entier ≥ 1)")),
        }
    }

    /// Texte obligatoire.
    ///
    /// # Errors
    /// Argument manquant ou pas un texte.
    pub fn str(&self, name: &str) -> GameResult<&str> {
        self.opt_str(name)?
            .ok_or_else(|| GameplayError::arg(name, "texte"))
    }

    /// Texte facultatif.
    ///
    /// # Errors
    /// Valeur présente mais pas un texte.
    pub fn opt_str(&self, name: &str) -> GameResult<Option<&str>> {
        match self.value(name) {
            None => Ok(None),
            Some(Value::String(s)) => Ok(Some(s.as_str())),
            Some(_) => Err(GameplayError::arg(name, "texte")),
        }
    }

    /// Entier positif, avec valeur par défaut.
    ///
    /// # Errors
    /// Valeur présente mais pas un entier ≥ 0.
    pub fn u64_or(&self, name: &str, default: u64) -> GameResult<u64> {
        match self.value(name) {
            None => Ok(default),
            Some(v) => as_u64(v).ok_or_else(|| GameplayError::arg(name, "entier ≥ 0")),
        }
    }

    /// Quantité (entier ≥ 1, défaut 1).
    ///
    /// # Errors
    /// Valeur présente mais pas un entier ≥ 1.
    pub fn count(&self, name: &str) -> GameResult<u32> {
        let n = self.u64_or(name, 1)?;
        u32::try_from(n)
            .ok()
            .filter(|n| *n >= 1)
            .ok_or_else(|| GameplayError::arg(name, "entier entre 1 et 4294967295"))
    }

    /// Entier signé, avec valeur par défaut.
    ///
    /// # Errors
    /// Valeur présente mais pas un entier.
    pub fn i64_or(&self, name: &str, default: i64) -> GameResult<i64> {
        match self.value(name) {
            None => Ok(default),
            Some(Value::Number(n)) => n
                .as_i64()
                .or_else(|| {
                    n.as_f64()
                        .filter(|f| f.fract() == 0.0 && f.abs() < i64::MAX as f64)
                        .map(|f| f as i64)
                })
                .ok_or_else(|| GameplayError::arg(name, "entier")),
            Some(_) => Err(GameplayError::arg(name, "entier")),
        }
    }

    /// Réel, avec valeur par défaut.
    ///
    /// # Errors
    /// Valeur présente mais pas un nombre.
    pub fn f64_or(&self, name: &str, default: f64) -> GameResult<f64> {
        match self.value(name) {
            None => Ok(default),
            Some(Value::Number(n)) => n.as_f64().ok_or_else(|| GameplayError::arg(name, "nombre")),
            Some(_) => Err(GameplayError::arg(name, "nombre")),
        }
    }

    /// Booléen, avec valeur par défaut.
    ///
    /// # Errors
    /// Valeur présente mais pas un booléen.
    pub fn bool_or(&self, name: &str, default: bool) -> GameResult<bool> {
        match self.value(name) {
            None => Ok(default),
            Some(Value::Bool(b)) => Ok(*b),
            Some(_) => Err(GameplayError::arg(name, "booléen")),
        }
    }

    /// Liste d'objets `[{"item": "bois", "count": 2}]` (vide si absente).
    ///
    /// # Errors
    /// Format invalide.
    pub fn stacks(&self, name: &str) -> GameResult<Vec<ItemStack>> {
        match self.value(name) {
            None => Ok(Vec::new()),
            Some(Value::Object(m)) if m.is_empty() => Ok(Vec::new()),
            Some(v) => serde_json::from_value::<Vec<ItemStack>>(v.clone())
                .map(|list| list.into_iter().filter(|s| s.count > 0).collect())
                .map_err(|_| {
                    GameplayError::arg(
                        name,
                        "liste d'objets, ex. [{\"item\": \"bois\", \"count\": 2}]",
                    )
                }),
        }
    }

    /// Désérialise un argument JSON.
    ///
    /// # Errors
    /// Argument manquant ou de mauvaise forme.
    pub fn parse<T: serde::de::DeserializeOwned>(
        &self,
        name: &str,
        expected: &str,
    ) -> GameResult<T> {
        let v = self
            .value(name)
            .ok_or_else(|| GameplayError::arg(name, expected))?;
        serde_json::from_value(v.clone())
            .map_err(|e| GameplayError::arg(name, &format!("{expected} ({e})")))
    }
}

fn as_u64(v: &Value) -> Option<u64> {
    match v {
        Value::Number(n) => n.as_u64().or_else(|| {
            n.as_f64()
                .filter(|f| (0.0..u64::MAX as f64).contains(f) && f.fract() == 0.0)
                .map(|f| f as u64)
        }),
        _ => None,
    }
}

fn all_services() -> &'static [ServiceDef] {
    static ALL: OnceLock<Vec<ServiceDef>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut all = Vec::new();
        all.extend(crate::data_services::services());
        all.extend(crate::inventory::services());
        all.extend(crate::economy::services());
        all.extend(crate::craft::services());
        all.extend(crate::progression::services());
        all.extend(crate::quests::services());
        all.extend(crate::dialogue::services());
        all.extend(crate::survival::services());
        all.extend(crate::rp::services());
        all.extend(crate::life::services());
        all.extend(crate::mmo::services());
        all.extend(crate::npc::services());
        all.extend(crate::lives::services());
        all.extend(crate::crowd::services());
        all.extend(crate::evacuation::services());
        all.extend(crate::seasons::services());
        all.extend(crate::trees::services());
        all
    })
}

/// Tous les services de gameplay, dans l'ordre d'affichage.
#[must_use]
pub fn services() -> Vec<ServiceDef> {
    all_services().to_vec()
}

/// Service par nom d'outil (`inventory_give`) ou nom Luau (`inventory.give`).
#[must_use]
pub fn find_service(name: &str) -> Option<ServiceDef> {
    all_services().iter().copied().find(|s| {
        s.tool == name
            || name.split_once('.').is_some_and(|(ns, f)| {
                ns == s.namespace && (f == s.function || f == s.luau_function())
            })
    })
}

fn object_args(args: &Value) -> GameResult<Map<String, Value>> {
    match args {
        Value::Object(m) => Ok(m.clone()),
        Value::Null => Ok(Map::new()),
        Value::Array(a) if a.is_empty() => Ok(Map::new()),
        _ => Err(GameplayError::arg(
            "arguments",
            "une table d'arguments nommés, ex. {entity = 3, item = \"bois\"}",
        )),
    }
}

/// Exécute un service et applique directement son résultat (scripts, systèmes, tests).
///
/// # Errors
/// Erreur du service : le monde n'est pas modifié.
pub fn call_direct(
    world: &mut World,
    registry: &ComponentRegistry,
    name: &str,
    args: &Value,
) -> GameResult<Value> {
    let def = find_service(name).ok_or_else(|| {
        let names: Vec<String> = services().iter().map(ServiceDef::luau_name).collect();
        GameplayError::unknown("service", name, names.iter())
    })?;
    run_direct(world, registry, &def, args)
}

/// Comme [`call_direct`] pour un service déjà trouvé.
///
/// # Errors
/// Erreur du service : le monde n'est pas modifié.
pub fn run_direct(
    world: &mut World,
    registry: &ComponentRegistry,
    def: &ServiceDef,
    args: &Value,
) -> GameResult<Value> {
    let map = object_args(args)?;
    let mut tx = Tx::new(world, def.luau_name());
    let value = (def.run)(&mut tx, &Args(&map))?;
    tx.finish().apply(world, registry)?;
    Ok(value)
}

/// Exécute un service sans rien appliquer : résultat, commande annulable équivalente
/// (`None` si rien ne change) et évènements à publier après la commande.
///
/// # Errors
/// Erreur du service.
pub fn run_for_command(
    world: &mut World,
    def: &ServiceDef,
    args: &Value,
) -> GameResult<(Value, Option<Command>, Vec<GameEvent>)> {
    let map = object_args(args)?;
    let mut tx = Tx::new(world, format!("{} ({})", def.luau_name(), "IA"));
    let value = (def.run)(&mut tx, &Args(&map))?;
    let (command, events) = tx.finish().into_command();
    // Une lecture peut préparer un registre par défaut (heure, centrale) : l'IA qui regarde la
    // scène ne la change pas.
    let command = command.filter(|_| def.kind != ServiceKind::Read);
    Ok((value, command, events))
}

/// Ajoute tous les services à l'API Luau ([`ScriptExtensions`]).
pub fn install_script_services(world: &mut World) {
    let mut ext = world
        .remove_resource::<ScriptExtensions>()
        .unwrap_or_default();
    for def in services() {
        let call: ScriptFn = Arc::new(
            move |world: &mut World, registry: &ComponentRegistry, args: Value| {
                run_direct(world, registry, &def, &args).map_err(|e| e.to_string())
            },
        );
        // Les noms sont des identifiants valides et jamais réservés.
        if def.function != def.luau_function() {
            // Anciens scripts : `life["do"]`, `dialogue["end"]`.
            let _ = ext.add(def.namespace, def.function, call.clone());
        }
        let _ = match crate::api_docs::describe(&def) {
            Some(api) => ext.add_described(api, call),
            None => ext.add(def.namespace, def.luau_function(), call),
        };
    }
    world.insert_resource(ext);
}
