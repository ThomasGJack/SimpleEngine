//! Définitions du jeu (objets, recettes, boutiques…) lues dans des fichiers JSON de ressources.
//!
//! Ce ne sont pas des états de jeu : ce sont des données de conception, rechargées à chaud.
//! Format d'un fichier (toutes les sections sont facultatives) :
//!
//! ```json
//! {
//!   "version": 1,
//!   "items":   [{"id": "bois", "name": "Bois", "max_stack": 50, "value": 2}],
//!   "recipes": [{"id": "planches", "inputs": [{"item": "bois", "count": 1}],
//!                "outputs": [{"item": "planche", "count": 4}]}],
//!   "shops":   [{"id": "bazar", "entries": [{"item": "pain", "stock": 20, "price": 5}]}]
//! }
//! ```
//!
//! Les fichiers `<ressources>/<nom>/data/*.json` sont chargés à l'installation ; les scripts
//! et l'IA en chargent d'autres avec `data.load` / l'outil MCP `data_load`.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use bevy_ecs::resource::Resource;
use serde::{Deserialize, Serialize};

use crate::dialogue::DialogueDef;
use crate::economy::ShopEntry;
use crate::inventory::ItemStack;
use crate::life::{ActivityDef, InteractionDef, MoodletDef};
use crate::mmo::{ClassDef, DungeonDef, MonsterDef};
use crate::npc::{DirectorEventDef, NpcActionDef, NpcBrainDef};
use crate::progression::{JobDef, SkillDef, SkillReq};
use crate::quests::QuestDef;
use crate::survival::{ConsumableDef, CreatureDef, CropDef, ResourceNodeDef};
use crate::{GameResult, GameplayError};

/// Version du format des fichiers de données.
pub const DATA_VERSION: u32 = 1;

fn default_stack() -> u32 {
    99
}
fn one() -> i64 {
    1
}

/// Définition d'un objet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ItemDef {
    /// Identifiant (minuscules, chiffres, `_`).
    pub id: String,
    /// Nom affiché.
    #[serde(default)]
    pub name: String,
    /// Description.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Quantité maximale par case d'inventaire.
    #[serde(default = "default_stack")]
    pub max_stack: u32,
    /// Valeur de référence en pièces (prix de base des boutiques).
    #[serde(default = "one")]
    pub value: i64,
    /// Poids en kg.
    #[serde(default)]
    pub weight: f32,
    /// Étiquettes libres (`nourriture`, `outil`…).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
}

/// Recette de fabrication.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecipeDef {
    /// Identifiant.
    pub id: String,
    /// Objets consommés.
    #[serde(default)]
    pub inputs: Vec<ItemStack>,
    /// Objets produits.
    pub outputs: Vec<ItemStack>,
    /// Durée en secondes (0 = immédiat).
    #[serde(default)]
    pub duration: f32,
    /// Poste de travail nécessaire (composant `CraftingStation` de même `kind`, à 3 m au plus).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub station: Option<String>,
    /// Niveau de compétence nécessaire (phase 49).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill: Option<SkillReq>,
    /// Expérience gagnée dans la compétence de `skill` par exemplaire fabriqué.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub xp: u32,
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_zero(v: &u32) -> bool {
    *v == 0
}

/// Modèle de boutique.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShopDef {
    /// Identifiant.
    pub id: String,
    /// Articles.
    pub entries: Vec<ShopEntry>,
    /// Caisse de départ (pièces).
    #[serde(default)]
    pub coins: i64,
}

/// Un fichier de données.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DataFile {
    /// Version du format ([`DATA_VERSION`]).
    pub version: u32,
    /// Objets.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<ItemDef>,
    /// Recettes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recipes: Vec<RecipeDef>,
    /// Boutiques.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shops: Vec<ShopDef>,
    /// Quêtes (phase 49).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub quests: Vec<QuestDef>,
    /// Dialogues (phase 49).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dialogues: Vec<DialogueDef>,
    /// Compétences (phase 49).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skills: Vec<SkillDef>,
    /// Métiers (phase 49).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub jobs: Vec<JobDef>,
    /// Consommables (phase 50).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub consumables: Vec<ConsumableDef>,
    /// Ressources récoltables (phase 50).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nodes: Vec<ResourceNodeDef>,
    /// Cultures (phase 50).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub crops: Vec<CropDef>,
    /// Créatures (phase 50).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub creatures: Vec<CreatureDef>,
    /// Activités de la life sim (phase 52).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub activities: Vec<ActivityDef>,
    /// Interactions sociales (phase 52).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub interactions: Vec<InteractionDef>,
    /// Humeurs passagères (phase 52).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub moodlets: Vec<MoodletDef>,
    /// Classes (phase 53).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub classes: Vec<ClassDef>,
    /// Monstres de donjon (phase 53).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub monsters: Vec<MonsterDef>,
    /// Donjons instanciés (phase 53).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dungeons: Vec<DungeonDef>,
    /// Cerveaux de PNJ (phase 54).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub npc_brains: Vec<NpcBrainDef>,
    /// Actions de PNJ (phase 54).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub npc_actions: Vec<NpcActionDef>,
    /// Évènements du directeur IA (phase 54).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub director_events: Vec<DirectorEventDef>,
}

/// Toutes les définitions chargées (ressource ECS).
#[derive(Resource, Debug, Clone, Default)]
pub struct GameData {
    /// Dossier racine des fichiers de données (dossier des ressources).
    pub root: PathBuf,
    /// Objets par identifiant (partagés : copier `GameData` ne coûte presque rien).
    pub items: Arc<BTreeMap<String, ItemDef>>,
    /// Recettes par identifiant.
    pub recipes: Arc<BTreeMap<String, RecipeDef>>,
    /// Boutiques par identifiant.
    pub shops: Arc<BTreeMap<String, ShopDef>>,
    /// Quêtes par identifiant.
    pub quests: Arc<BTreeMap<String, QuestDef>>,
    /// Dialogues par identifiant.
    pub dialogues: Arc<BTreeMap<String, DialogueDef>>,
    /// Compétences par identifiant.
    pub skills: Arc<BTreeMap<String, SkillDef>>,
    /// Métiers par identifiant.
    pub jobs: Arc<BTreeMap<String, JobDef>>,
    /// Consommables par objet.
    pub consumables: Arc<BTreeMap<String, ConsumableDef>>,
    /// Ressources récoltables par identifiant.
    pub nodes: Arc<BTreeMap<String, ResourceNodeDef>>,
    /// Cultures par identifiant.
    pub crops: Arc<BTreeMap<String, CropDef>>,
    /// Créatures par identifiant.
    pub creatures: Arc<BTreeMap<String, CreatureDef>>,
    /// Activités par identifiant.
    pub activities: Arc<BTreeMap<String, ActivityDef>>,
    /// Interactions par identifiant.
    pub interactions: Arc<BTreeMap<String, InteractionDef>>,
    /// Humeurs passagères par identifiant.
    pub moodlets: Arc<BTreeMap<String, MoodletDef>>,
    /// Classes par identifiant.
    pub classes: Arc<BTreeMap<String, ClassDef>>,
    /// Monstres par identifiant.
    pub monsters: Arc<BTreeMap<String, MonsterDef>>,
    /// Donjons par identifiant.
    pub dungeons: Arc<BTreeMap<String, DungeonDef>>,
    /// Cerveaux de PNJ par identifiant.
    pub npc_brains: Arc<BTreeMap<String, NpcBrainDef>>,
    /// Actions de PNJ par identifiant.
    pub npc_actions: Arc<BTreeMap<String, NpcActionDef>>,
    /// Évènements du directeur par identifiant.
    pub director_events: Arc<BTreeMap<String, DirectorEventDef>>,
    /// Fichiers chargés (chemins relatifs à `root`).
    pub sources: Vec<String>,
}

/// Cerveau `sentinelle` et ses actions, fournis avec le moteur (phase 138).
const SENTINEL: &str = include_str!("npc/sentinel.json");
const RESIDENT: &str = include_str!("lives/habitant.json");

impl GameData {
    /// Définitions fournies avec le moteur ; celles du projet les remplacent.
    ///
    /// # Errors
    /// JSON embarqué invalide (vérifié par les tests).
    pub fn merge_builtin(&mut self) -> GameResult<()> {
        for (source, text) in [
            ("moteur/sentinelle.json", SENTINEL),
            ("moteur/habitant.json", RESIDENT),
        ] {
            let file: DataFile = serde_json::from_str(text).map_err(|e| GameplayError::Data {
                path: source.to_owned(),
                message: e.to_string(),
            })?;
            self.merge(file, source)?;
        }
        Ok(())
    }

    /// Données vides, fichiers cherchés sous `root`.
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            ..Self::default()
        }
    }

    /// Définition d'un objet.
    ///
    /// # Errors
    /// Objet inconnu (avec la liste des objets).
    pub fn item(&self, id: &str) -> GameResult<&ItemDef> {
        self.items
            .get(id)
            .ok_or_else(|| GameplayError::unknown("objet", id, self.items.keys()))
    }

    /// Définition d'une recette.
    ///
    /// # Errors
    /// Recette inconnue.
    pub fn recipe(&self, id: &str) -> GameResult<&RecipeDef> {
        self.recipes
            .get(id)
            .ok_or_else(|| GameplayError::unknown("recette", id, self.recipes.keys()))
    }

    /// Définition d'une quête.
    ///
    /// # Errors
    /// Quête inconnue.
    pub fn quest(&self, id: &str) -> GameResult<&QuestDef> {
        self.quests
            .get(id)
            .ok_or_else(|| GameplayError::unknown("quête", id, self.quests.keys()))
    }

    /// Définition d'un dialogue.
    ///
    /// # Errors
    /// Dialogue inconnu.
    pub fn dialogue(&self, id: &str) -> GameResult<&DialogueDef> {
        self.dialogues
            .get(id)
            .ok_or_else(|| GameplayError::unknown("dialogue", id, self.dialogues.keys()))
    }

    /// Définition d'une compétence.
    ///
    /// # Errors
    /// Compétence inconnue.
    pub fn skill(&self, id: &str) -> GameResult<&SkillDef> {
        self.skills
            .get(id)
            .ok_or_else(|| GameplayError::unknown("compétence", id, self.skills.keys()))
    }

    /// Définition d'un métier.
    ///
    /// # Errors
    /// Métier inconnu.
    pub fn job(&self, id: &str) -> GameResult<&JobDef> {
        self.jobs
            .get(id)
            .ok_or_else(|| GameplayError::unknown("métier", id, self.jobs.keys()))
    }

    /// Taille maximale d'une pile de `id` (99 pour un objet inconnu).
    #[must_use]
    pub fn max_stack(&self, id: &str) -> u32 {
        self.items.get(id).map_or(99, |d| d.max_stack.max(1))
    }

    /// Ajoute (ou remplace) les définitions d'un fichier déjà lu.
    ///
    /// # Errors
    /// Version inconnue, identifiant invalide.
    pub fn merge(&mut self, file: DataFile, source: &str) -> GameResult<()> {
        if file.version != DATA_VERSION {
            return Err(GameplayError::Data {
                path: source.to_owned(),
                message: format!(
                    "version {} non gérée (version attendue : {DATA_VERSION})",
                    file.version
                ),
            });
        }
        let check = |id: &str| -> GameResult<()> {
            if is_valid_id(id) {
                Ok(())
            } else {
                Err(GameplayError::Data {
                    path: source.to_owned(),
                    message: format!(
                        "identifiant « {id} » invalide (minuscules, chiffres, _ ou -)"
                    ),
                })
            }
        };
        for i in &file.items {
            check(&i.id)?;
        }
        for r in &file.recipes {
            check(&r.id)?;
        }
        let ids = file
            .shops
            .iter()
            .map(|x| x.id.as_str())
            .chain(file.quests.iter().map(|x| x.id.as_str()))
            .chain(file.dialogues.iter().map(|x| x.id.as_str()))
            .chain(file.skills.iter().map(|x| x.id.as_str()))
            .chain(file.jobs.iter().map(|x| x.id.as_str()))
            .chain(file.nodes.iter().map(|x| x.id.as_str()))
            .chain(file.crops.iter().map(|x| x.id.as_str()))
            .chain(file.creatures.iter().map(|x| x.id.as_str()))
            .chain(file.activities.iter().map(|x| x.id.as_str()))
            .chain(file.interactions.iter().map(|x| x.id.as_str()))
            .chain(file.moodlets.iter().map(|x| x.id.as_str()))
            .chain(file.classes.iter().map(|x| x.id.as_str()))
            .chain(file.monsters.iter().map(|x| x.id.as_str()))
            .chain(file.dungeons.iter().map(|x| x.id.as_str()))
            .chain(file.npc_brains.iter().map(|x| x.id.as_str()))
            .chain(file.npc_actions.iter().map(|x| x.id.as_str()))
            .chain(file.director_events.iter().map(|x| x.id.as_str()));
        for id in ids {
            check(id)?;
        }
        for d in &file.dialogues {
            d.validate().map_err(|message| GameplayError::Data {
                path: source.to_owned(),
                message,
            })?;
        }
        for mut i in file.items {
            if i.name.is_empty() {
                i.name.clone_from(&i.id);
            }
            Arc::make_mut(&mut self.items).insert(i.id.clone(), i);
        }
        for r in file.recipes {
            Arc::make_mut(&mut self.recipes).insert(r.id.clone(), r);
        }
        for s in file.shops {
            Arc::make_mut(&mut self.shops).insert(s.id.clone(), s);
        }
        for q in file.quests {
            Arc::make_mut(&mut self.quests).insert(q.id.clone(), q);
        }
        for d in file.dialogues {
            Arc::make_mut(&mut self.dialogues).insert(d.id.clone(), d);
        }
        for k in file.skills {
            Arc::make_mut(&mut self.skills).insert(k.id.clone(), k);
        }
        for j in file.jobs {
            Arc::make_mut(&mut self.jobs).insert(j.id.clone(), j);
        }
        for c in file.consumables {
            Arc::make_mut(&mut self.consumables).insert(c.item.clone(), c);
        }
        for n in file.nodes {
            Arc::make_mut(&mut self.nodes).insert(n.id.clone(), n);
        }
        for c in file.crops {
            Arc::make_mut(&mut self.crops).insert(c.id.clone(), c);
        }
        for c in file.creatures {
            Arc::make_mut(&mut self.creatures).insert(c.id.clone(), c);
        }
        for a in file.activities {
            Arc::make_mut(&mut self.activities).insert(a.id.clone(), a);
        }
        for i in file.interactions {
            Arc::make_mut(&mut self.interactions).insert(i.id.clone(), i);
        }
        for m in file.moodlets {
            Arc::make_mut(&mut self.moodlets).insert(m.id.clone(), m);
        }
        for c in file.classes {
            Arc::make_mut(&mut self.classes).insert(c.id.clone(), c);
        }
        for m in file.monsters {
            Arc::make_mut(&mut self.monsters).insert(m.id.clone(), m);
        }
        for d in file.dungeons {
            Arc::make_mut(&mut self.dungeons).insert(d.id.clone(), d);
        }
        for b in file.npc_brains {
            Arc::make_mut(&mut self.npc_brains).insert(b.id.clone(), b);
        }
        for a in file.npc_actions {
            Arc::make_mut(&mut self.npc_actions).insert(a.id.clone(), a);
        }
        for e in file.director_events {
            Arc::make_mut(&mut self.director_events).insert(e.id.clone(), e);
        }
        if !self.sources.iter().any(|s| s == source) {
            self.sources.push(source.to_owned());
        }
        Ok(())
    }

    /// Charge un fichier relatif à `root`.
    ///
    /// # Errors
    /// Chemin refusé, fichier illisible, JSON invalide.
    pub fn load_file(&mut self, rel: &str) -> GameResult<()> {
        let path = safe_data_path(&self.root, rel)?;
        let text = std::fs::read_to_string(&path).map_err(|e| GameplayError::Data {
            path: rel.to_owned(),
            message: format!("lecture impossible ({e}) dans « {} »", self.root.display()),
        })?;
        let text = text.trim_start_matches('\u{feff}');
        let file: DataFile = serde_json::from_str(text).map_err(|e| GameplayError::Data {
            path: rel.to_owned(),
            message: format!(
                "JSON invalide : {e} (sections connues : version, items, recipes, shops, quests, dialogues, skills, jobs, consumables, nodes, crops, creatures, activities, interactions, moodlets, classes, monsters, dungeons, npc_brains, npc_actions, director_events)"
            ),
        })?;
        self.merge(file, rel)
    }

    /// Charge tous les `<root>/<ressource>/data/*.json`, par ordre alphabétique.
    /// Renvoie les erreurs (fichier par fichier) sans s'arrêter.
    pub fn load_all(&mut self) -> Vec<GameplayError> {
        let mut files: Vec<String> = Vec::new();
        if let Ok(dirs) = std::fs::read_dir(&self.root) {
            for dir in dirs.flatten() {
                let data = dir.path().join("data");
                let Ok(entries) = std::fs::read_dir(&data) else {
                    continue;
                };
                for f in entries.flatten() {
                    let p = f.path();
                    if p.extension().is_some_and(|e| e == "json")
                        && let Ok(rel) = p.strip_prefix(&self.root)
                    {
                        files.push(rel.to_string_lossy().replace('\\', "/"));
                    }
                }
            }
        }
        files.sort();
        files
            .iter()
            .filter_map(|f| self.load_file(f).err())
            .collect()
    }
}

/// Identifiant valide : minuscules ASCII, chiffres, `_` ou `-`, non vide.
#[must_use]
pub fn is_valid_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

/// Chemin `.json` sûr sous `root` (ni `..` ni racine).
///
/// # Errors
/// Chemin refusé.
pub fn safe_data_path(root: &Path, rel: &str) -> GameResult<PathBuf> {
    let p = Path::new(rel);
    let ok = !rel.is_empty()
        && p.components().all(|c| matches!(c, Component::Normal(_)))
        && p.extension().is_some_and(|e| e == "json");
    if ok {
        Ok(root.join(p))
    } else {
        Err(GameplayError::Data {
            path: rel.to_owned(),
            message: format!(
                "chemin refusé : fichier .json relatif à « {} », sans « .. » (ex. inventaire/data/objets.json)",
                root.display()
            ),
        })
    }
}
