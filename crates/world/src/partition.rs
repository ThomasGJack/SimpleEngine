//! Découpage d'une grande scène en tuiles (outil `world_partition`).
//!
//! Chaque entité va dans la tuile sous sa position (`Transform3d` X/Z ou `Transform` X/Y) et
//! reçoit un `WorldId` stable (gardé s'il existe déjà). Les entités sans position (réglages,
//! lumière globale, caméra…) ne sont pas streamées : elles vont dans `global.sescene`, à
//! charger comme une scène ordinaire.

use std::collections::BTreeMap;
use std::path::Path;

use se_core::{SCENE_VERSION, SceneEntity, SceneFile, parent_id, set_parent_id};
use se_ecs::{PARENT, parents_first};
use serde_json::Value;

use crate::WorldError;
use crate::components::ground_position_of;
use crate::format::{TileCoord, TileEntry, TileExtent, WORLD_VERSION, WorldFile, tile_scene_text};

/// Plus grand `WorldId` attribué (entier exact en Luau et en JSON).
const MAX_WORLD_ID: u64 = (1 << 53) - 1;

/// Nom du fichier des entités non streamées.
pub const GLOBAL_SCENE_FILE: &str = "global.sescene";

/// Réglages du découpage.
#[derive(Debug, Clone, PartialEq)]
pub struct PartitionOptions {
    /// Nom de la carte (et du fichier `<nom>.seworld`).
    pub name: String,
    /// ID de la carte (≥ 1).
    pub map_id: u32,
    /// Côté d'une tuile (m).
    pub tile_size: f32,
    /// Premier `WorldId` attribué aux entités qui n'en ont pas.
    pub first_id: u64,
}

impl Default for PartitionOptions {
    fn default() -> Self {
        Self {
            name: "monde".to_owned(),
            map_id: 1,
            tile_size: 128.0,
            first_id: 1_000_000,
        }
    }
}

/// Résultat du découpage : la carte et le texte de chaque fichier (rien n'est écrit).
#[derive(Debug, Clone)]
pub struct Partition {
    /// Contenu du `.seworld`.
    pub world: WorldFile,
    /// Fichiers à écrire : chemin relatif au dossier de la carte → texte. Contient le
    /// `.seworld`, chaque tuile et, s'il y a lieu, `global.sescene`.
    pub files: Vec<(String, String)>,
    /// Entités sans position (mises dans `global.sescene`).
    pub global_entities: usize,
}

impl Partition {
    /// Nom du fichier de carte : `<nom>.seworld`.
    #[must_use]
    pub fn world_file_name(&self) -> String {
        format!("{}.{}", self.world.name, crate::WORLD_EXTENSION)
    }

    /// Écrit tous les fichiers sous `dir` (dossiers créés au besoin).
    ///
    /// # Errors
    /// Écriture impossible.
    pub fn write(&self, dir: &Path) -> Result<(), WorldError> {
        for (rel, text) in &self.files {
            let path = dir.join(rel);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(|source| WorldError::Io {
                    action: "de créer le dossier",
                    path: parent.to_owned(),
                    source,
                })?;
            }
            se_core::write_atomic(&path, text).map_err(|source| WorldError::Io {
                action: "d'écrire",
                path: path.clone(),
                source,
            })?;
        }
        Ok(())
    }
}

/// Découpe `scene` en tuiles.
///
/// # Errors
/// Réglages invalides (taille de tuile, ID de carte, nom), `WorldId` en double.
pub fn partition_scene(
    scene: &SceneFile,
    options: &PartitionOptions,
) -> Result<Partition, WorldError> {
    if !(options.tile_size.is_finite() && options.tile_size >= 1.0) {
        return Err(WorldError::Invalid(format!(
            "taille de tuile {} refusée : ≥ 1 m attendu (ex. 128)",
            options.tile_size
        )));
    }
    if options.map_id == 0 {
        return Err(WorldError::Invalid(
            "ID de carte 0 refusé (réservé à la carte par défaut) : choisir ≥ 1".to_owned(),
        ));
    }
    let name_ok = !options.name.is_empty()
        && options
            .name
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '-');
    if !name_ok {
        return Err(WorldError::Invalid(format!(
            "nom de carte « {} » refusé : lettres, chiffres, « _ » ou « - » uniquement",
            options.name
        )));
    }

    let mut tiles: BTreeMap<TileCoord, Vec<SceneEntity>> = BTreeMap::new();
    let mut global = Vec::new();
    let mut used = std::collections::BTreeSet::new();
    let mut next_id = options.first_id.max(1);
    let mut min_id = u64::MAX;
    let mut max_id = 0;
    // Les IDs déjà présents sont réservés d'abord, pour ne jamais les redistribuer.
    for entity in &scene.entities {
        if let Some(id) = entity.components.get("WorldId").and_then(Value::as_u64)
            && id != 0
            && !used.insert(id)
        {
            return Err(WorldError::Conflict(format!(
                "WorldId {id} présent deux fois dans la scène : chaque entité doit avoir un ID unique"
            )));
        }
    }
    // Objets attachés (phase 110) : une famille reste entière dans la tuile de sa racine.
    // Dans une tuile, un parent est cité par son `WorldId`.
    let by_id: BTreeMap<u64, usize> = scene
        .entities
        .iter()
        .enumerate()
        .filter_map(|(i, e)| Some((e.id?, i)))
        .collect();
    let parent_index =
        |i: usize| parent_id(&scene.entities[i].components).and_then(|p| by_id.get(&p).copied());
    let root = |i: usize| {
        let mut current = i;
        for _ in 0..scene.entities.len() {
            match parent_index(current) {
                Some(p) => current = p,
                None => break,
            }
        }
        current
    };
    let mut world_ids: BTreeMap<usize, u64> = BTreeMap::new();
    let order: Vec<usize> = parents_first((0..scene.entities.len()).collect(), |i| {
        (Some(*i as u64), parent_index(*i).map(|p| p as u64))
    });
    for index in order {
        let entity = &scene.entities[index];
        let Some(pos) = ground_position_of(&scene.entities[root(index)].components) else {
            global.push(entity.clone());
            continue;
        };
        let mut entity = entity.clone();
        let id = match entity.components.get("WorldId").and_then(Value::as_u64) {
            Some(id) if id != 0 => id,
            _ => {
                let free = (next_id..=MAX_WORLD_ID).find(|id| !used.contains(id));
                let Some(id) = free else {
                    return Err(WorldError::Conflict(format!(
                        "plus d'identifiant libre à partir de « first_id » = {} (maximum : {MAX_WORLD_ID})",
                        options.first_id
                    )));
                };
                used.insert(id);
                next_id = id + 1;
                entity
                    .components
                    .insert("WorldId".to_owned(), Value::from(id));
                id
            }
        };
        world_ids.insert(index, id);
        entity.id = None;
        if entity.components.contains_key(PARENT) {
            let parent = parent_index(index).and_then(|p| world_ids.get(&p).copied());
            set_parent_id(&mut entity.components, parent);
        }
        min_id = min_id.min(id);
        max_id = max_id.max(id);
        for name in crate::components::SPACE_COMPONENTS {
            entity.components.remove(name);
        }
        tiles
            .entry(TileCoord::containing(pos, options.tile_size))
            .or_default()
            .push(entity);
    }

    let extent = if tiles.is_empty() {
        TileExtent {
            min: TileCoord::new(0, 0),
            max: TileCoord::new(0, 0),
        }
    } else {
        let mut min = TileCoord::new(i32::MAX, i32::MAX);
        let mut max = TileCoord::new(i32::MIN, i32::MIN);
        for c in tiles.keys() {
            min = TileCoord::new(min.x.min(c.x), min.z.min(c.z));
            max = TileCoord::new(max.x.max(c.x), max.z.max(c.z));
        }
        TileExtent { min, max }
    };

    let mut files = Vec::with_capacity(tiles.len() + 2);
    let mut entries = Vec::with_capacity(tiles.len());
    for (coord, entities) in tiles {
        let file = coord.file_name();
        entries.push(TileEntry {
            coord,
            file: file.clone(),
            entities: u32::try_from(entities.len()).unwrap_or(u32::MAX),
        });
        files.push((
            file,
            tile_scene_text(&SceneFile {
                version: SCENE_VERSION,
                entities,
            }),
        ));
    }
    let global_entities = global.len();
    if !global.is_empty() {
        files.push((
            GLOBAL_SCENE_FILE.to_owned(),
            tile_scene_text(&SceneFile {
                version: SCENE_VERSION,
                entities: global,
            }),
        ));
    }
    let world = WorldFile {
        version: WORLD_VERSION,
        name: options.name.clone(),
        id: options.map_id,
        tile_size: options.tile_size,
        extent,
        id_range: if max_id == 0 {
            [0, 0]
        } else {
            [min_id, max_id]
        },
        load_radius: None,
        tiles: entries,
        interiors: Vec::new(),
        instance_templates: Vec::new(),
    };
    let world_name = format!("{}.{}", world.name, crate::WORLD_EXTENSION);
    files.insert(0, (world_name, world.to_json()));
    Ok(Partition {
        world,
        files,
        global_entities,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn entity(components: Value) -> SceneEntity {
        SceneEntity {
            id: None,
            components: serde_json::from_value(components).unwrap(),
        }
    }

    #[test]
    fn attached_objects_stay_in_the_tile_of_their_root() {
        let mut car =
            entity(json!({"Name": "voiture", "Transform3d": {"translation": [126.0, 0.0, 10.0]}}));
        car.id = Some(1);
        let wheel = entity(json!({"Name": "roue", "Parent": {"id": 1},
            "Transform3d": {"translation": [129.0, 0.0, 10.0]}}));
        let scene = SceneFile {
            version: SCENE_VERSION,
            entities: vec![wheel, car],
        };
        let p = partition_scene(
            &scene,
            &PartitionOptions {
                tile_size: 128.0,
                ..PartitionOptions::default()
            },
        )
        .unwrap();
        assert_eq!(p.world.tiles.len(), 1);
        let (_, text) = p.files.iter().find(|(f, _)| f.contains("0_0")).unwrap();
        let tile = crate::format::parse_tile_scene(text, "t").unwrap();
        assert_eq!(tile.entities[0].components["Name"], "voiture");
        assert_eq!(
            tile.entities[1].components["Parent"]["id"],
            tile.entities[0].components["WorldId"]
        );
    }

    #[test]
    fn splits_by_position_and_assigns_ids() {
        let scene = SceneFile {
            version: 1,
            entities: vec![
                entity(json!({"Name": "a", "Transform3d": {"translation": [10.0, 0.0, 10.0]}})),
                entity(json!({"Name": "b", "Transform3d": {"translation": [140.0, 5.0, 10.0]}})),
                entity(
                    json!({"Name": "c", "Transform": {"translation": [-5.0, 200.0]}, "WorldId": 7}),
                ),
                entity(json!({"Name": "réglages"})),
            ],
        };
        let p = partition_scene(
            &scene,
            &PartitionOptions {
                tile_size: 128.0,
                first_id: 7,
                ..PartitionOptions::default()
            },
        )
        .unwrap();
        assert_eq!(p.world.tiles.len(), 3);
        assert_eq!(p.global_entities, 1);
        assert_eq!(p.world.extent.min, TileCoord::new(-1, 0));
        assert_eq!(p.world.extent.max, TileCoord::new(1, 1));
        // 7 est déjà pris par « c » : a = 8, b = 9.
        assert_eq!(p.world.id_range, [7, 9]);
        let tile0 = &p
            .files
            .iter()
            .find(|(f, _)| f == "tiles/0_0.sescene")
            .unwrap()
            .1;
        assert!(tile0.contains("\"WorldId\":8"), "{tile0}");
        assert_eq!(p.files[0].0, "monde.seworld");
        assert!(p.files.iter().any(|(f, _)| f == GLOBAL_SCENE_FILE));
    }

    #[test]
    fn rejects_bad_options_and_duplicates() {
        let scene = SceneFile {
            version: 1,
            entities: vec![
                entity(json!({"WorldId": 3, "Transform": {"translation": [0.0, 0.0]}})),
                entity(json!({"WorldId": 3, "Transform": {"translation": [1.0, 0.0]}})),
            ],
        };
        let err = partition_scene(&scene, &PartitionOptions::default())
            .unwrap_err()
            .to_string();
        assert!(err.contains("WorldId 3"), "{err}");
        let err = partition_scene(
            &SceneFile {
                version: 1,
                entities: vec![],
            },
            &PartitionOptions {
                tile_size: 0.0,
                ..PartitionOptions::default()
            },
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("taille de tuile"), "{err}");
    }
}
