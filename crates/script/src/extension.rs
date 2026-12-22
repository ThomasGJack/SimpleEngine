//! Extensions de l'API Luau : d'autres crates (gameplay, IA…) ajoutent des fonctions aux
//! scripts sans modifier `se_script`.
//!
//! Une extension est une fonction Rust `(monde, registre, arguments JSON) -> résultat JSON`,
//! rangée sous un espace de noms : `inventory.give({entity = self, item = "bois"})` appelle
//! l'extension `give` de l'espace `inventory`. Les arguments et le résultat passent en JSON,
//! ce qui permet de partager exactement le même schéma avec les outils MCP.

use std::sync::Arc;

use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use se_ecs::ComponentRegistry;
use serde_json::Value;

use crate::luatype::TypeList;
use crate::spec::{ApiFunction, ApiSpec};

/// Espaces de noms réservés à l'API de base.
pub const RESERVED_NAMESPACES: &[&str] = &[
    "entity", "world", "log", "input", "audio", "i18n", "timer", "message", "zone",
];

/// Fonction d'extension appelée depuis Luau.
pub type ScriptFn = Arc<
    dyn Fn(&mut World, &ComponentRegistry, Value) -> Result<Value, String> + Send + Sync + 'static,
>;

/// Une fonction ajoutée à l'API.
#[derive(Clone)]
pub struct ScriptExtension {
    /// Table Luau (ex. `inventory`).
    pub namespace: String,
    /// Fonction dans la table (ex. `give`).
    pub function: String,
    /// Implémentation.
    pub call: ScriptFn,
    /// Phase 136 : types, documentation et exemple.
    pub api: Option<ApiFunction>,
    /// Paramètres nommés d'une fonction appelée avec des arguments à la suite
    /// (`camera.follow(id, options)`) ; `None` : un seul argument, une table.
    pub(crate) positional: Option<Arc<TypeList>>,
}

impl std::fmt::Debug for ScriptExtension {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}", self.namespace, self.function)
    }
}

/// Ressource ECS : extensions de l'API Luau, lues à chaque tick de scripts.
#[derive(Resource, Debug, Clone, Default)]
pub struct ScriptExtensions {
    entries: Vec<ScriptExtension>,
}

impl ScriptExtensions {
    /// Ajoute (ou remplace) `namespace.function`.
    ///
    /// # Errors
    /// Espace de noms réservé à l'API de base, ou nom qui n'est pas un identifiant Luau.
    pub fn add(&mut self, namespace: &str, function: &str, call: ScriptFn) -> Result<(), String> {
        if RESERVED_NAMESPACES.contains(&namespace) {
            return Err(format!(
                "espace de noms « {namespace} » réservé ; réservés : {}",
                RESERVED_NAMESPACES.join(", ")
            ));
        }
        for name in [namespace, function] {
            let ok = name
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
            if !ok {
                return Err(format!(
                    "« {name} » n'est pas un identifiant Luau valide (lettres, chiffres, _)"
                ));
            }
        }
        self.entries
            .retain(|e| !(e.namespace == namespace && e.function == function));
        self.entries.push(ScriptExtension {
            namespace: namespace.to_owned(),
            function: function.to_owned(),
            call,
            api: None,
            positional: None,
        });
        Ok(())
    }

    /// Comme [`Self::add`], avec les types, la documentation et l'exemple de la fonction.
    /// `call` reçoit toujours la table passée par le script.
    ///
    /// # Errors
    /// Comme [`Self::add`], ou type illisible.
    pub fn add_described(&mut self, api: ApiFunction, call: ScriptFn) -> Result<(), String> {
        TypeList::params(api.params.as_deref().unwrap_or_default())?;
        TypeList::returns(&api.returns)?;
        self.add(&api.module, &api.name, call)?;
        if let Some(entry) = self.entries.last_mut() {
            entry.api = Some(api);
        }
        Ok(())
    }

    /// Ajoute une fonction appelée avec des arguments à la suite, comme celles du moteur :
    /// `call` les reçoit dans un objet JSON, sous leur nom. Les types sont contrôlés avant
    /// l'appel.
    ///
    /// # Errors
    /// Comme [`Self::add_described`].
    pub fn add_api(&mut self, spec: &ApiSpec, call: ScriptFn) -> Result<(), String> {
        let api = ApiFunction::from(spec);
        let params = TypeList::params(api.params.as_deref().unwrap_or_default())?;
        self.add_described(api, call)?;
        if let Some(entry) = self.entries.last_mut() {
            entry.positional = Some(Arc::new(params));
        }
        Ok(())
    }

    /// Toutes les extensions.
    #[must_use]
    pub fn entries(&self) -> &[ScriptExtension] {
        &self.entries
    }

    /// Noms complets `espace.fonction`, triés.
    #[must_use]
    pub fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .entries
            .iter()
            .map(|e| format!("{}.{}", e.namespace, e.function))
            .collect();
        names.sort();
        names
    }
}
