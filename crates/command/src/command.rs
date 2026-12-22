//! Les commandes : seule façon de modifier le monde depuis l'éditeur, le MCP ou les scripts.

use bevy_ecs::world::World;
use se_core::SceneOrder;
use se_ecs::{
    AttachedTo, ComponentRegistry, KeepWhenParentRemoved, LocalTransform, PARENT, Parent,
    SerializedComponents, check_attach, children_of, descendants_of, ensure_id, find_entity,
    refresh_attachments, world_transform,
};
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
    /// Supprime une entité, tous ses composants et ses enfants (voir `se_ecs::Parent`).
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
            Self::SetComponent { id, name, value } if name != PARENT => {
                let entity = entity_by_id(world, id)?;
                registry.insert(&mut world.entity_mut(entity), &name, value)?;
                if is_transform(&name) {
                    refresh_attachments(world, entity);
                }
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

fn is_transform(name: &str) -> bool {
    name == "Transform" || name == "Transform3d"
}

/// Vérifie le [`Parent`] demandé pour `child` (`None` : entité pas encore créée).
fn check_parent(
    world: &mut World,
    child: Option<bevy_ecs::entity::Entity>,
    value: &Value,
) -> Result<(), CommandError> {
    let parent: Parent =
        serde_json::from_value(value.clone()).map_err(|e| se_ecs::EcsError::InvalidComponent {
            name: PARENT.to_owned(),
            message: e.to_string(),
        })?;
    let Some(target) = find_entity(world, parent.id) else {
        return Err(se_ecs::EcsError::ParentNotFound {
            id: parent.id.0,
            existing: crate::id::format_ids(&crate::existing_ids(world)),
        }
        .into());
    };
    if let Some(child) = child {
        check_attach(world, child, target)?;
    }
    Ok(())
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
    if let Some(parent) = components.get(PARENT) {
        check_parent(world, None, parent)?;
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
    let entity = entity.id();
    refresh_attachments(world, entity);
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
    // Un parent emporte ses enfants : l'inverse les recrée tous, parents d'abord.
    let mut doomed = vec![entity];
    let mut detached = Vec::new();
    let mut next = 0;
    while next < doomed.len() {
        for child in children_of(world, doomed[next]) {
            if world.get::<KeepWhenParentRemoved>(child).is_some() {
                detached.push(child);
            } else {
                doomed.push(child);
            }
        }
        next += 1;
    }
    let mut restore = Vec::with_capacity(doomed.len() + detached.len());
    for e in &doomed {
        // Entité interne du moteur (aucun composant enregistré) : rien à restaurer.
        if *e != entity && !registry.has_any(world, *e) {
            continue;
        }
        let components = registry.serialize_entity(world, *e)?;
        let scene_order = world.get::<SceneOrder>(*e).map(|o| o.0);
        restore.push(Command::CreateEntity {
            id: ensure_id(world, *e),
            components,
            scene_order,
        });
    }
    for e in &detached {
        if let (Some(id), Some(value)) = (ensure_id(world, *e), registry.get(world, *e, PARENT)?) {
            restore.push(Command::SetComponent {
                id,
                name: PARENT.to_owned(),
                value,
            });
        }
    }
    world.despawn(entity);
    let children = doomed.len() - 1;
    let summary = match children {
        0 => format!("entité {id} supprimée"),
        n => format!("entité {id} supprimée avec {n} entité(s) attachée(s)"),
    };
    let inverse = if restore.len() == 1 {
        restore.remove(0)
    } else {
        Command::Batch {
            label: format!("restaurer l'entité {id} et ses enfants"),
            commands: restore,
        }
    };
    Ok((
        CommandOutput {
            entity: Some(id),
            summary,
        },
        inverse,
    ))
}

/// L'entité est attachée et son placement `name` découle de sa position locale. Un
/// `Transform` posé sur un enfant placé en 3D, par exemple, n'en découle pas.
fn follows_parent(world: &World, entity: bevy_ecs::entity::Entity, name: &str) -> bool {
    let (Some(parent), Some(local)) = (
        world.get::<AttachedTo>(entity),
        world.get::<Parent>(entity).and_then(|p| p.local),
    ) else {
        return false;
    };
    match world_transform(world, parent.0).and_then(|p| p.compose(&local)) {
        Some(LocalTransform::D3(_)) => name == "Transform3d",
        Some(LocalTransform::D2(_)) => name == "Transform",
        None => false,
    }
}

/// Ce qui place une entité, dans l'ordre où le remettre : une attache sans position locale se
/// calcule d'après le placement déjà remis.
const PLACEMENT: [&str; 3] = ["Transform3d", "Transform", PARENT];

/// Une entité et ses composants [`PLACEMENT`].
type Placement = (bevy_ecs::entity::Entity, [Option<Value>; 3]);

fn placements(
    world: &World,
    registry: &ComponentRegistry,
    family: &[bevy_ecs::entity::Entity],
) -> Result<Vec<Placement>, CommandError> {
    let mut out = Vec::with_capacity(family.len());
    for e in family {
        let [solid, flat, parent] = PLACEMENT.map(|name| registry.get(world, *e, name));
        out.push((*e, [solid?, flat?, parent?]));
    }
    Ok(out)
}

fn set(
    world: &mut World,
    registry: &ComponentRegistry,
    id: EntityId,
    name: String,
    value: Value,
) -> Result<(CommandOutput, Command), CommandError> {
    let entity = entity_by_id(world, id)?;
    if name == PARENT {
        check_parent(world, Some(entity), &value)?;
    }
    let previous = registry.get(world, entity, &name)?;
    // Placement d'une entité attachée : la position locale fait foi, c'est elle que
    // l'annulation remet (la position monde en découle, au bit près).
    let local = if is_transform(&name) && follows_parent(world, entity, &name) {
        registry.get(world, entity, PARENT)?
    } else {
        None
    };
    // Première attache : l'annulation remet aussi la position d'origine.
    let mut place = None;
    if name == PARENT && previous.is_none() {
        for transform in ["Transform3d", "Transform"] {
            if let Some(value) = registry.get(world, entity, transform)? {
                place = Some(Command::SetComponent {
                    id,
                    name: transform.to_owned(),
                    value,
                });
                break;
            }
        }
    }
    // Premier placement d'une entité : ses enfants la rejoignent. L'annulation remet chacun
    // où il était.
    let moves = name == PARENT || is_transform(&name);
    // Rangée sous un parent sans placement : sa position monde fait foi, pas sa locale.
    let loose = world.get::<Parent>(entity).is_some()
        && !["Transform3d", "Transform"]
            .iter()
            .any(|part| follows_parent(world, entity, part));
    let family = if moves && (loose || world_transform(world, entity).is_none()) {
        let mut family = vec![entity];
        family.extend(descendants_of(world, entity));
        family
    } else {
        Vec::new()
    };
    let before = placements(world, registry, &family)?;
    registry.insert(&mut world.entity_mut(entity), &name, value)?;
    if moves {
        refresh_attachments(world, entity);
    }
    let after = placements(world, registry, &family)?;
    let mut put_back = Vec::new();
    for ((e, old), (_, new)) in before.into_iter().zip(after) {
        if old == new {
            continue;
        }
        let Some(id) = ensure_id(world, e) else {
            continue;
        };
        // Détachée d'abord : son placement revient tel quel, sans repasser par une position
        // locale arrondie.
        let [.., parent] = &new;
        if parent.is_some() {
            put_back.push(Command::RemoveComponent {
                id,
                name: PARENT.to_owned(),
            });
        }
        for ((part, value), current) in PLACEMENT.into_iter().zip(old).zip(new) {
            let name = part.to_owned();
            match value {
                Some(value) if part == PARENT || Some(&value) != current.as_ref() => {
                    put_back.push(Command::SetComponent { id, name, value });
                }
                None if part != PARENT && current.is_some() => {
                    put_back.push(Command::RemoveComponent { id, name });
                }
                _ => {}
            }
        }
    }
    let summary = format!("composant « {name} » de l'entité {id} modifié");
    let inverse = match (previous, local, place) {
        (Some(_), Some(value), _) => Command::SetComponent {
            id,
            name: PARENT.to_owned(),
            value,
        },
        (Some(value), None, _) => Command::SetComponent { id, name, value },
        (None, _, Some(place)) => Command::Batch {
            label: format!("détacher l'entité {id}"),
            commands: vec![Command::RemoveComponent { id, name }, place],
        },
        (None, _, None) => Command::RemoveComponent { id, name },
    };
    let inverse = if put_back.is_empty() {
        inverse
    } else {
        Command::Batch {
            label: format!("replacer l'entité {id} et ses enfants"),
            commands: put_back,
        }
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
    // Placement d'une entité attachée : la position locale part avec lui, sinon la scène
    // rechargée le recréerait. L'annulation la remet, et le placement en découle.
    let link = if is_transform(&name) && follows_parent(world, entity, &name) {
        registry.get(world, entity, PARENT)?
    } else {
        None
    };
    registry.remove(&mut world.entity_mut(entity), &name)?;
    if is_transform(&name) {
        refresh_attachments(world, entity);
    }
    let summary = format!("composant « {name} » retiré de l'entité {id}");
    let inverse = match link {
        Some(value) => Command::SetComponent {
            id,
            name: PARENT.to_owned(),
            value,
        },
        None => Command::SetComponent { id, name, value },
    };
    Ok((
        CommandOutput {
            entity: Some(id),
            summary,
        },
        inverse,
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
    // Enfants emportés par la suppression de leur parent plus tôt dans le lot : un lot qui
    // liste le parent puis l'enfant (« vider la scène ») reste valable.
    let mut cascaded = std::collections::HashSet::new();
    for (index, command) in commands.into_iter().enumerate() {
        if let Command::DeleteEntity { id } = command {
            if cascaded.contains(&id) && find_entity(world, id).is_none() {
                continue;
            }
            if let Some(entity) = find_entity(world, id) {
                let children = descendants_of(world, entity);
                cascaded.extend(children.iter().filter_map(|e| crate::id_of(world, *e)));
            }
        }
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
                let message = format!(
                    "lot « {label} », commande n° {} sur {count} : {e} (lot annulé)",
                    index + 1
                );
                return Err(match e {
                    CommandError::Io(_) => CommandError::Io(message),
                    _ => CommandError::Ecs(message),
                });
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
