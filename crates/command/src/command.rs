//! Les commandes : seule façon de modifier le monde depuis l'éditeur, le MCP ou les scripts.

use bevy_ecs::world::World;
use se_core::SceneOrder;
use se_ecs::{ComponentRegistry, SerializedComponents};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::id::present_components;
use crate::{CommandError, EntityId, IdAllocator, entity_by_id};

/// Une modification du monde, sérialisable en JSON (journal IA, MCP).
///
/// ```json
/// {"type": "set_component", "id": 3, "name": "Transform", "value": {"translation": [1, 2]}}
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Command {
    /// Crée une entité avec des composants (noms du registre).
    CreateEntity {
        /// ID imposé (undo d'une suppression, redo) ; absent = nouvel ID.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<EntityId>,
        /// Composants par nom.
        #[serde(default)]
        components: SerializedComponents,
        /// Place dans la scène à restaurer (interne : undo d'une suppression).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scene_order: Option<u64>,
    },
    /// Supprime une entité et tous ses composants.
    DeleteEntity {
        /// Entité visée.
        id: EntityId,
    },
    /// Ajoute ou remplace un composant.
    SetComponent {
        /// Entité visée.
        id: EntityId,
        /// Nom du composant dans le registre.
        name: String,
        /// Valeur JSON complète du composant.
        value: Value,
    },
    /// Retire un composant.
    RemoveComponent {
        /// Entité visée.
        id: EntityId,
        /// Nom du composant.
        name: String,
    },
    /// Écrit (ou supprime) un fichier de données : sprites, animations, images exportées.
    ///
    /// L'inverse restaure le contenu précédent, ou supprime le fichier s'il n'existait pas.
    WriteFile {
        /// Chemin du fichier (déjà résolu et vérifié par l'appelant).
        path: String,
        /// Nouveau contenu ; absent = supprimer le fichier.
        #[serde(default, with = "crate::file_bytes")]
        contents: Option<Vec<u8>>,
    },
    /// Déplace ou renomme un fichier (phase 133). La destination ne doit pas exister ;
    /// l'inverse le remet à sa place. Le contenu n'est ni lu ni gardé en mémoire.
    MoveFile {
        /// Chemin actuel (déjà résolu et vérifié par l'appelant).
        from: String,
        /// Nouveau chemin.
        to: String,
    },
    /// Plusieurs commandes exécutées (et annulées) d'un bloc, tout ou rien.
    Batch {
        /// Description affichée dans l'historique.
        label: String,
        /// Commandes, dans l'ordre d'exécution.
        commands: Vec<Command>,
    },
}

/// Résultat d'une commande réussie.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandOutput {
    /// Entité créée ou modifiée (dernière concernée pour un lot).
    pub entity: Option<EntityId>,
    /// Résumé lisible, ex. « entité 4 créée ».
    pub summary: String,
}

impl Command {
    /// Nom court du type de commande (journal, éditeur).
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Self::CreateEntity { .. } => "create_entity",
            Self::DeleteEntity { .. } => "delete_entity",
            Self::SetComponent { .. } => "set_component",
            Self::RemoveComponent { .. } => "remove_component",
            Self::WriteFile { .. } => "write_file",
            Self::MoveFile { .. } => "move_file",
            Self::Batch { .. } => "batch",
        }
    }

    /// Exécute la commande. Renvoie le résultat et la commande inverse (pour l'annuler).
    ///
    /// En cas d'erreur, le monde est laissé intact.
    ///
    /// # Errors
    /// Voir [`CommandError`] : entité ou composant introuvable, JSON invalide…
    pub fn apply(
        self,
        world: &mut World,
        registry: &ComponentRegistry,
    ) -> Result<(CommandOutput, Command), CommandError> {
        match self {
            Self::CreateEntity {
                id,
                components,
                scene_order,
            } => create(world, registry, id, components, scene_order),
            Self::DeleteEntity { id } => delete(world, registry, id),
            Self::SetComponent { id, name, value } => set(world, registry, id, name, value),
            Self::RemoveComponent { id, name } => remove(world, registry, id, name),
            Self::WriteFile { path, contents } => write_file(path, contents),
            Self::MoveFile { from, to } => move_file(from, to),
            Self::Batch { label, commands } => batch(world, registry, label, commands),
        }
    }

    /// Comme [`Self::apply`], sans préparer la commande inverse quand elle coûte cher
    /// (phase 102). Pour les appelants qui jettent l'inverse, ex. les scripts à chaque tick :
    /// `SetComponent` ne relit plus l'ancienne valeur. Mêmes effets, mêmes erreurs.
    ///
    /// # Errors
    /// Voir [`Self::apply`].
    pub fn apply_forward(
        self,
        world: &mut World,
        registry: &ComponentRegistry,
    ) -> Result<CommandOutput, CommandError> {
        match self {
            Self::SetComponent { id, name, value } => {
                let entity = entity_by_id(world, id)?;
                registry.insert(&mut world.entity_mut(entity), &name, value)?;
                Ok(CommandOutput {
                    entity: Some(id),
                    summary: format!("composant « {name} » de l'entité {id} modifié"),
                })
            }
            other => other.apply(world, registry).map(|(out, _)| out),
        }
    }
}

/// Donne un ID à chaque création qui n'en a pas (y compris dans un lot), pris dans
/// l'[`IdAllocator`] du monde : la commande devient rejouable telle quelle sur un autre
/// monde (édition à plusieurs, phase 58).
pub fn resolve_ids(command: &mut Command, world: &mut World) {
    match command {
        Command::CreateEntity { id, .. } if id.is_none() => {
            *id = Some(
                world
                    .get_resource_or_insert_with(IdAllocator::default)
                    .allocate(),
            );
        }
        Command::Batch { commands, .. } => {
            for c in commands {
                resolve_ids(c, world);
            }
        }
        _ => {}
    }
}

fn create(
    world: &mut World,
    registry: &ComponentRegistry,
    id: Option<EntityId>,
    components: SerializedComponents,
    scene_order: Option<u64>,
) -> Result<(CommandOutput, Command), CommandError> {
    // Vérifie tout avant de toucher au monde.
    for name in components.keys() {
        if !registry.contains(name) {
            return Err(se_ecs::EcsError::UnknownComponent {
                name: name.clone(),
                known: registry.names().join(", "),
            }
            .into());
        }
    }
    let id = match id {
        Some(id) => {
            if entity_by_id(world, id).is_ok() {
                return Err(CommandError::IdAlreadyUsed(id.0));
            }
            id
        }
        None => world
            .get_resource_or_insert_with(IdAllocator::default)
            .allocate(),
    };
    world
        .get_resource_or_insert_with(IdAllocator::default)
        .reserve(id);
    let mut entity = world.spawn(id);
    if let Some(order) = scene_order {
        entity.insert(SceneOrder(order));
    }
    for (name, value) in components {
        if let Err(e) = registry.insert(&mut entity, &name, value) {
            entity.despawn();
            return Err(e.into());
        }
    }
    Ok((
        CommandOutput {
            entity: Some(id),
            summary: format!("entité {id} créée"),
        },
        Command::DeleteEntity { id },
    ))
}

fn delete(
    world: &mut World,
    registry: &ComponentRegistry,
    id: EntityId,
) -> Result<(CommandOutput, Command), CommandError> {
    let entity = entity_by_id(world, id)?;
    let components = registry.serialize_entity(world, entity)?;
    let scene_order = world.get::<SceneOrder>(entity).map(|o| o.0);
    world.despawn(entity);
    Ok((
        CommandOutput {
            entity: Some(id),
            summary: format!("entité {id} supprimée"),
        },
        Command::CreateEntity {
            id: Some(id),
            components,
            scene_order,
        },
    ))
}

fn set(
    world: &mut World,
    registry: &ComponentRegistry,
    id: EntityId,
    name: String,
    value: Value,
) -> Result<(CommandOutput, Command), CommandError> {
    let entity = entity_by_id(world, id)?;
    let previous = registry.get(world, entity, &name)?;
    registry.insert(&mut world.entity_mut(entity), &name, value)?;
    let summary = format!("composant « {name} » de l'entité {id} modifié");
    let inverse = match previous {
        Some(value) => Command::SetComponent { id, name, value },
        None => Command::RemoveComponent { id, name },
    };
    Ok((
        CommandOutput {
            entity: Some(id),
            summary,
        },
        inverse,
    ))
}

fn remove(
    world: &mut World,
    registry: &ComponentRegistry,
    id: EntityId,
    name: String,
) -> Result<(CommandOutput, Command), CommandError> {
    let entity = entity_by_id(world, id)?;
    let Some(value) = registry.get(world, entity, &name)? else {
        return Err(CommandError::ComponentMissing {
            id: id.0,
            present: present_components(world, registry, entity),
            name,
        });
    };
    registry.remove(&mut world.entity_mut(entity), &name)?;
    Ok((
        CommandOutput {
            entity: Some(id),
            summary: format!("composant « {name} » retiré de l'entité {id}"),
        },
        Command::SetComponent { id, name, value },
    ))
}

fn write_file(
    path: String,
    contents: Option<Vec<u8>>,
) -> Result<(CommandOutput, Command), CommandError> {
    let file = std::path::Path::new(&path);
    let previous = match std::fs::read(file) {
        Ok(bytes) => Some(bytes),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(CommandError::Io(format!("lecture de « {path} » : {e}"))),
    };
    let summary = match &contents {
        Some(bytes) => {
            if let Some(dir) = file.parent()
                && !dir.as_os_str().is_empty()
            {
                std::fs::create_dir_all(dir).map_err(|e| {
                    CommandError::Io(format!("dossier « {} » : {e}", dir.display()))
                })?;
            }
            se_core::write_atomic(file, bytes)
                .map_err(|e| CommandError::Io(format!("écriture de « {path} » : {e}")))?;
            format!("fichier « {path} » écrit ({} octets)", bytes.len())
        }
        None => {
            if previous.is_some() {
                std::fs::remove_file(file)
                    .map_err(|e| CommandError::Io(format!("suppression de « {path} » : {e}")))?;
            }
            format!("fichier « {path} » supprimé")
        }
    };
    Ok((
        CommandOutput {
            entity: None,
            summary,
        },
        Command::WriteFile {
            path,
            contents: previous,
        },
    ))
}

fn move_file(from: String, to: String) -> Result<(CommandOutput, Command), CommandError> {
    let (src, dst) = (std::path::Path::new(&from), std::path::Path::new(&to));
    if !src.is_file() {
        return Err(CommandError::Io(format!(
            "fichier à déplacer « {from} » introuvable"
        )));
    }
    if dst.exists() {
        return Err(CommandError::Io(format!(
            "déplacement de « {from} » : « {to} » existe déjà"
        )));
    }
    if let Some(dir) = dst.parent()
        && !dir.as_os_str().is_empty()
    {
        std::fs::create_dir_all(dir)
            .map_err(|e| CommandError::Io(format!("dossier « {} » : {e}", dir.display())))?;
    }
    std::fs::rename(src, dst)
        .map_err(|e| CommandError::Io(format!("déplacement de « {from} » vers « {to} » : {e}")))?;
    Ok((
        CommandOutput {
            entity: None,
            summary: format!("fichier « {from} » déplacé vers « {to} »"),
        },
        Command::MoveFile { from: to, to: from },
    ))
}

fn batch(
    world: &mut World,
    registry: &ComponentRegistry,
    label: String,
    commands: Vec<Command>,
) -> Result<(CommandOutput, Command), CommandError> {
    let count = commands.len();
    let mut inverses = Vec::with_capacity(count);
    let mut last = None;
    for (index, command) in commands.into_iter().enumerate() {
        match command.apply(world, registry) {
            Ok((output, inverse)) => {
                last = output.entity.or(last);
                inverses.push(inverse);
            }
            Err(e) => {
                // Tout ou rien : on défait ce qui a déjà été fait.
                for inverse in inverses.into_iter().rev() {
                    let _ = inverse.apply(world, registry);
                }
                return Err(CommandError::Ecs(format!(
                    "lot « {label} », commande n° {} sur {count} : {e} (lot annulé)",
                    index + 1
                )));
            }
        }
    }
    inverses.reverse();
    Ok((
        CommandOutput {
            entity: last,
            summary: format!("lot « {label} » : {count} commande(s)"),
        },
        Command::Batch {
            label,
            commands: inverses,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_file_is_undoable_and_serializable() {
        let dir = std::env::temp_dir().join(format!("se_cmd_wf_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("a/b.txt").to_string_lossy().into_owned();
        let mut world = World::new();
        let registry = ComponentRegistry::with_base_components();
        let cmd = Command::WriteFile {
            path: path.clone(),
            contents: Some(b"un".to_vec()),
        };
        let json = serde_json::to_string(&cmd).unwrap();
        assert!(json.contains(r#""text":"un""#), "{json}");
        assert_eq!(serde_json::from_str::<Command>(&json).unwrap(), cmd);
        let png = Command::WriteFile {
            path: path.clone(),
            contents: Some(vec![0x89, 0xff, 0x00]),
        };
        let json = serde_json::to_string(&png).unwrap();
        assert!(json.contains("base64"), "{json}");
        assert_eq!(serde_json::from_str::<Command>(&json).unwrap(), png);

        let (_, undo_create) = cmd.apply(&mut world, &registry).unwrap();
        let (_, undo_second) = Command::WriteFile {
            path: path.clone(),
            contents: Some(b"deux".to_vec()),
        }
        .apply(&mut world, &registry)
        .unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"deux");
        undo_second.apply(&mut world, &registry).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"un");
        undo_create.apply(&mut world, &registry).unwrap();
        assert!(!std::path::Path::new(&path).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn move_file_undoes_and_never_overwrites() {
        let dir = std::env::temp_dir().join(format!("se_move_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = |n: &str| dir.join(n).to_string_lossy().into_owned();
        std::fs::write(p("a"), "a").unwrap();
        std::fs::write(p("b"), "b").unwrap();
        let mut world = World::new();
        let registry = ComponentRegistry::with_base_components();
        let mv = |from: &str, to: &str| Command::MoveFile {
            from: p(from),
            to: p(to),
        };
        let e = mv("a", "b").apply(&mut world, &registry).unwrap_err();
        assert!(e.to_string().contains("existe déjà"), "{e}");
        assert!(mv("z", "c").apply(&mut world, &registry).is_err());
        let (_, undo) = mv("a", "x/y").apply(&mut world, &registry).unwrap();
        assert_eq!(std::fs::read(p("x/y")).unwrap(), b"a");
        undo.apply(&mut world, &registry).unwrap();
        assert_eq!(std::fs::read(p("a")).unwrap(), b"a");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
