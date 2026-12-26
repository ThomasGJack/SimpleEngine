//! Objets posés depuis un prefab : le lien vivant entre un `.seprefab` et ses copies.
//!
//! Un objet posé est complet dans la scène (le jeu n'a pas besoin du prefab pour le charger) et
//! garde un [`PrefabLink`]. Quand le prefab change, [`change_prefab`] met à jour chaque copie,
//! dans la scène ouverte et dans les autres fichiers du projet, par une fusion à trois : ce que
//! le prefab a changé est repris, ce que la copie avait de différent reste.
//!
//! Seul un prefab à **une racine** (une entité sans parent, tout le reste attaché) se lie : c'est
//! elle qu'on pose, déplace et supprime. Les autres se posent comme avant, sans lien.
//!
//! Dans un [`Parts`], tout est comparable d'une copie à l'autre : pas de nom ni de place dans le
//! monde, un parent désigné par sa partie, et les liens entre entités écrits
//! `"@part:nom"` ([`PART_REF`]).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

use se_core::{
    PART_REF, PREFAB_VERSION, PrefabEntity, PrefabFile, PrefabSetting, ResolvedEntity, load_prefab,
    merge_patch, place, prefab_files, resolve_prefab, resolve_with,
};
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{
    ComponentRegistry, LocalTransform, Name, PARENT, PREFAB_LINK, Parent, PrefabLink,
    SerializedComponents, Transform, Transform3d, assign_ids, children_of, descendants_of,
    parent_of, parents_first, world_transform,
};
use serde_json::{Map, Value, json};

use crate::{Command, EntityId, IdAllocator};

/// Composants propres à chaque copie, jamais comparés au prefab.
const OWN: [&str; 3] = ["Name", PREFAB_LINK, "ScriptState"];
/// Prefab qui ne se lie pas à ses copies.
pub const MANY_ROOTS: &str = "ce prefab a plusieurs entités sans parent : il ne se lie pas à ses \
     copies. Attacher les autres à la première (\"parent\")";
const PLACES: [&str; 2] = ["Transform", "Transform3d"];

/// Contenu d'un prefab ou d'une copie, partie par partie.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Parts {
    /// Partie qui porte l'objet.
    pub root: String,
    /// Composants de chaque partie. `Parent` y vaut `{"part": nom, "local": …}`.
    pub parts: BTreeMap<String, SerializedComponents>,
}

/// Écart entre une copie et son prefab.
#[derive(Debug, Clone, PartialEq)]
pub struct Difference {
    /// Partie concernée.
    pub part: String,
    /// Composant et champ (`PointLight.range`) ; vide : la partie entière.
    pub field: String,
    /// Valeur du prefab ; `None` : absente.
    pub model: Option<Value>,
    /// Valeur de la copie ; `None` : retirée.
    pub mine: Option<Value>,
}

/// Ce qu'entraîne l'écriture d'un prefab.
#[derive(Debug, Default)]
pub struct PrefabChange {
    /// Écriture du fichier et mise à jour des copies, à exécuter en un seul lot.
    pub commands: Vec<Command>,
    /// Copies à jour dans la scène ouverte.
    pub open: usize,
    /// Copies à jour dans les fichiers de scène, par chemin.
    pub scenes: Vec<(String, usize)>,
    /// Scènes laissées telles quelles, avec la raison.
    pub skipped: Vec<String>,
}

fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

// ---------------------------------------------------------------- Liens entre parties

/// Visite les textes et les nombres d'une valeur.
fn walk(value: &mut Value, f: &mut dyn FnMut(&mut Value)) {
    match value {
        Value::Array(items) => items.iter_mut().for_each(|v| walk(v, f)),
        Value::Object(map) => map.values_mut().for_each(|v| walk(v, f)),
        _ => f(value),
    }
}

/// Numéros d'entité d'un composant → `@part:nom`. Un lien vers l'extérieur de l'objet est perdu.
fn ids_to_parts(
    registry: &ComponentRegistry,
    name: &str,
    value: &mut Value,
    parts: &HashMap<u64, &str>,
) {
    /// Au-dessus de tout numéro d'entité, et encore exact en nombre à virgule.
    const MARK: u64 = 1 << 52;
    let Some(links) = registry.entity_links(name) else {
        return;
    };
    let mut seen: Vec<&str> = Vec::new();
    links(value, &mut |id| {
        let part = parts.get(&id)?;
        seen.push(part);
        Some(MARK + seen.len() as u64 - 1)
    });
    if seen.is_empty() {
        return;
    }
    walk(value, &mut |v| {
        let mark = v.as_u64().and_then(|n| n.checked_sub(MARK));
        if let Some(part) = mark.and_then(|n| seen.get(usize::try_from(n).ok()?)) {
            *v = Value::String(format!("{PART_REF}{part}"));
        }
    });
}

/// `@part:nom` → numéro de l'entité (0, « personne », si la partie n'existe pas), dans les
/// composants qui citent des entités.
fn parts_to_ids(
    registry: &ComponentRegistry,
    name: &str,
    value: &mut Value,
    id_of: &dyn Fn(&str) -> Option<EntityId>,
) {
    if registry.entity_links(name).is_none() {
        return;
    }
    walk(value, &mut |v| {
        if let Some(part) = v.as_str().and_then(|s| s.strip_prefix(PART_REF)) {
            *v = json!(id_of(part).map_or(0, |id| id.0));
        }
    });
}

// ---------------------------------------------------------------- Lire une copie, un prefab

/// Copie à laquelle `entity` appartient : son entité racine.
#[must_use]
pub fn instance_root(world: &World, entity: Entity) -> Option<Entity> {
    let mut current = Some(entity);
    while let Some(e) = current {
        match world.get::<PrefabLink>(e) {
            Some(link) if !link.path.is_empty() => return Some(e),
            _ => current = parent_of(world, e),
        }
    }
    None
}

/// Copies du prefab `rel` dans le monde ; toutes les copies si `rel` est vide.
#[must_use]
pub fn instances_of(world: &mut World, rel: &str) -> Vec<Entity> {
    let mut query = world.query::<(Entity, &PrefabLink)>();
    let mut found: Vec<Entity> = query
        .iter(world)
        .filter(|(_, l)| !l.path.is_empty() && (rel.is_empty() || l.path == rel))
        .map(|(e, _)| e)
        .collect();
    found.sort_unstable();
    found
}

/// Parties d'une copie, racine d'abord, et objets ajoutés à la main dedans. Une copie d'un
/// autre prefab attachée à celle-ci est un objet ajouté.
#[must_use]
pub fn instance_parts(world: &World, root: Entity) -> (Vec<(String, Entity)>, Vec<Entity>) {
    let name = |e| world.get::<PrefabLink>(e).map(|l| l.part.clone());
    let mut parts = vec![(name(root).unwrap_or_default(), root)];
    let mut added = Vec::new();
    let mut stack = children_of(world, root);
    while let Some(e) = stack.pop() {
        match world.get::<PrefabLink>(e) {
            Some(link) if !link.path.is_empty() => {
                added.push(e);
                continue;
            }
            // Partie dupliquée à la main dans l'objet : la seconde est un ajout.
            Some(link) if !parts.iter().any(|(n, _)| *n == link.part) => {
                parts.push((link.part.clone(), e));
            }
            _ => added.push(e),
        }
        stack.extend(children_of(world, e));
    }
    (parts, added)
}

/// Partie `name` de l'objet auquel `entity` appartient. Hors d'un prefab, l'objet est tout ce qui
/// est attaché au même porteur, et les parties se reconnaissent à leur nom (`porte 1/lampe`).
#[must_use]
pub fn part_of(world: &World, entity: Entity, name: &str) -> Option<Entity> {
    let root = instance_root(world, entity).unwrap_or_else(|| {
        let mut top = entity;
        while let Some(above) = parent_of(world, top) {
            top = above;
        }
        top
    });
    let (parts, _) = instance_parts(world, root);
    let linked = parts.iter().find(|(part, _)| part == name).map(|p| p.1);
    linked.or_else(|| {
        let named = |e: &Entity| {
            let own = world.get::<Name>(*e).map_or("", |n| n.0.as_str());
            own.strip_suffix(name)
                .is_some_and(|before| before.is_empty() || before.ends_with('/'))
        };
        std::iter::once(root)
            .chain(descendants_of(world, root))
            .find(named)
    })
}

/// Lit les parties `parts` (racine d'abord), sous une forme comparable.
///
/// # Errors
/// Composant impossible à écrire en JSON.
pub fn capture(
    world: &World,
    registry: &ComponentRegistry,
    parts: &[(String, Entity)],
) -> Result<Parts, String> {
    let ids: HashMap<u64, &str> = parts
        .iter()
        .filter_map(|(name, e)| Some((world.get::<EntityId>(*e)?.0, name.as_str())))
        .collect();
    let mut out = Parts {
        root: parts.first().map(|p| p.0.clone()).unwrap_or_default(),
        parts: BTreeMap::new(),
    };
    for (i, (name, e)) in parts.iter().enumerate() {
        let mut components = registry.serialize_entity(world, *e).map_err(text)?;
        for own in OWN.iter().chain(&PLACES) {
            components.remove(*own);
        }
        components.remove(PARENT);
        for (component, value) in &mut components {
            ids_to_parts(registry, component, value, &ids);
        }
        if i > 0 {
            let parent = parent_of(world, *e);
            let part = parent.and_then(|p| parts.iter().find(|(_, e)| *e == p));
            let local = world.get::<Parent>(*e).and_then(|p| p.local).or_else(|| {
                let (above, here) = (world_transform(world, parent?), world_transform(world, *e));
                // Sans place, une entité est à l'origine.
                let above = above.or_else(|| here.map(|t| origin(&t)))?;
                above.relative(&here.unwrap_or_else(|| origin(&above)))
            });
            components.insert(
                PARENT.to_owned(),
                json!({ "part": part.map(|p| &p.0), "local": local }),
            );
        }
        out.parts.insert(name.clone(), components);
    }
    Ok(out)
}

/// Place neutre, de la même dimension que `like`.
fn origin(like: &LocalTransform) -> LocalTransform {
    match like {
        LocalTransform::D2(_) => LocalTransform::D2(Transform::IDENTITY),
        LocalTransform::D3(_) => LocalTransform::D3(Transform3d::IDENTITY),
    }
}

/// Seule entité sans parent, s'il n'y en a qu'une.
fn single_root(entities: &[ResolvedEntity]) -> Option<&str> {
    let mut roots = entities.iter().filter(|e| e.parent.is_none());
    match (roots.next(), roots.next()) {
        (Some(root), None) => Some(&root.name),
        _ => None,
    }
}

/// Contenu du prefab `rel` une fois créé. `edited` : prefab déjà en mémoire, pas encore écrit.
/// `None` : plusieurs racines, ce prefab ne se lie pas à ses copies.
///
/// # Errors
/// Prefab introuvable ou invalide.
pub fn prefab_parts(
    assets: &Path,
    registry: &ComponentRegistry,
    rel: &str,
    edited: Option<(&str, &PrefabFile)>,
) -> Result<Option<Parts>, String> {
    let entities = match edited {
        Some(edited) => resolve_with(assets, edited, rel, ""),
        None => resolve_prefab(assets, rel, ""),
    }
    .map_err(text)?;
    let Some(root) = single_root(&entities).map(str::to_owned) else {
        return Ok(None);
    };
    let mut commands = Vec::new();
    let mut next = 0;
    let mut new_id = || {
        next += 1;
        EntityId(next)
    };
    create_commands(
        registry,
        entities,
        (rel, ""),
        None,
        &mut new_id,
        &mut commands,
    )?;
    // Un monde vide suffit : les composants s'y lisent avec toutes leurs valeurs.
    let mut world = World::new();
    let batch = Command::Batch {
        label: rel.to_owned(),
        commands,
    };
    batch.apply(&mut world, registry).map_err(text)?;
    let mut query = world.query::<(Entity, &PrefabLink)>();
    let mut parts: Vec<(String, Entity)> = query
        .iter(&world)
        .map(|(e, l)| (l.part.clone(), e))
        .collect();
    parts.sort_by_key(|(name, _)| *name != root);
    capture(&world, registry, &parts).map(Some)
}

// ---------------------------------------------------------------- Poser

/// Ajoute à `commands` la création d'un prefab : parents d'abord, placé par `transform`, avec
/// `settings` (réglages du prefab, par nom) et des identifiants pris dans `new_id`. Renvoie les
/// noms donnés, celui de l'objet d'abord.
///
/// L'objet prend le nom `instance` et ses parties `instance/partie`. Sans racine unique, chaque
/// entité s'appelle `instance/entité`.
///
/// # Errors
/// Prefab introuvable ou invalide, transformation ou réglage invalide.
pub fn prefab_commands(
    (assets, registry): (&Path, &ComponentRegistry),
    rel: &str,
    instance: &str,
    transform: Option<&Value>,
    settings: &Map<String, Value>,
    new_id: &mut dyn FnMut() -> EntityId,
    commands: &mut Vec<Command>,
) -> Result<Vec<String>, String> {
    let mut entities = resolve_prefab(assets, rel, "").map_err(text)?;
    if !settings.is_empty() {
        let file = load_prefab(assets, rel).map_err(text)?;
        let known = se_core::prefab_settings(assets, &file).map_err(text)?;
        let root = single_root(&entities)
            .or(entities.first().map(|e| e.name.as_str()))
            .unwrap_or_default()
            .to_owned();
        for (name, value) in settings {
            let setting = find_setting(&known, name)?;
            check_bounds(name, setting, value)?;
            let part = setting.entity.as_deref().unwrap_or(&root);
            let entity = entities
                .iter_mut()
                .find(|e| e.name == part)
                .ok_or_else(|| format!("réglage « {name} » : partie « {part} » introuvable"))?;
            write_field(&mut entity.components, &setting.field, value.clone());
        }
    }
    create_commands(
        registry,
        entities,
        (rel, instance),
        transform,
        new_id,
        commands,
    )
}

fn create_commands(
    registry: &ComponentRegistry,
    mut entities: Vec<ResolvedEntity>,
    (rel, instance): (&str, &str),
    transform: Option<&Value>,
    new_id: &mut dyn FnMut() -> EntityId,
    commands: &mut Vec<Command>,
) -> Result<Vec<String>, String> {
    if let Some(t) = transform {
        let placement = se_core::Placement::from_json(t)?;
        for e in &mut entities {
            place(&mut e.components, &placement)
                .map_err(|err| format!("« {} » : {err}", e.name))?;
        }
    }
    let root = single_root(&entities).map(str::to_owned);
    let named = |part: &str| part_name(instance, part, root.as_deref());
    // Parents d'abord : l'objet a le premier identifiant.
    let ranks: HashMap<String, u64> = (entities.iter().map(|e| e.name.clone())).zip(1..).collect();
    let rank = |name: &str| ranks.get(name).copied();
    let entities = parents_first(entities, |e| {
        (rank(&e.name), e.parent.as_deref().and_then(rank))
    });
    let names: Vec<String> = entities.iter().map(|e| named(&e.name)).collect();
    let ids: BTreeMap<String, EntityId> = entities
        .iter()
        .map(|e| (e.name.clone(), new_id()))
        .collect();
    let id_of = |name: &str| ids.get(name).copied();
    for e in entities {
        let mut components = e.components;
        for (name, value) in &mut components {
            parts_to_ids(registry, name, value, &id_of);
        }
        components.insert("Name".to_owned(), Value::String(named(&e.name)));
        if let Some(id) = e.parent.as_deref().and_then(id_of) {
            let parent = serde_json::to_value(Parent { id, local: e.local }).map_err(text)?;
            components.insert(PARENT.to_owned(), parent);
        }
        if let Some(root) = &root {
            let path = if e.name == *root { rel } else { "" };
            components.insert(PREFAB_LINK.to_owned(), link(path, &e.name));
        }
        commands.push(Command::CreateEntity {
            id: id_of(&e.name),
            components,
            scene_order: None,
        });
    }
    Ok(names)
}

fn part_name(instance: &str, part: &str, root: Option<&str>) -> String {
    match (instance, root) {
        ("", _) => part.to_owned(),
        (instance, Some(root)) if root == part => instance.to_owned(),
        _ => format!("{instance}/{part}"),
    }
}

fn link(path: &str, part: &str) -> Value {
    json!(PrefabLink {
        path: path.to_owned(),
        part: part.to_owned(),
    })
}

// ---------------------------------------------------------------- Comparer et fusionner

/// Même valeur, aux arrondis près : une place locale est recalculée depuis le monde.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            x == y
                || (x.as_f64().zip(y.as_f64()))
                    .is_some_and(|(x, y)| (x - y).abs() <= 1e-4 * x.abs().max(y.abs()).max(1.0))
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(x, y)| same(x, y))
        }
        (Value::Object(x), Value::Object(y)) => {
            // Une place absente vaut la place neutre (prefab sans aucune transformation).
            let neutral = |k: &str, a: &Value, b: &Value| {
                k == "local" && a.is_null() && {
                    let local = serde_json::from_value::<LocalTransform>(b.clone());
                    local.is_ok_and(|t| same(&json!(origin(&t)), b))
                }
            };
            x.len() == y.len()
                && x.iter().all(|(k, x)| {
                    (y.get(k)).is_some_and(|y| same(x, y) || neutral(k, x, y) || neutral(k, y, x))
                })
        }
        _ => a == b,
    }
}

fn same_opt(a: Option<&Value>, b: Option<&Value>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => same(a, b),
        _ => false,
    }
}

/// Fusion à trois : ce que `new` change par rapport à `old`, sauf là où `mine` s'en écartait.
fn merge(old: Option<&Value>, new: Option<&Value>, mine: Option<&Value>) -> Option<Value> {
    if same_opt(mine, old) {
        return new.cloned();
    }
    if same_opt(new, old) {
        return mine.cloned();
    }
    let (Some(Value::Object(n)), Some(Value::Object(m))) = (new, mine) else {
        return mine.cloned();
    };
    let empty = Map::new();
    let o = old.and_then(Value::as_object).unwrap_or(&empty);
    let keys: BTreeSet<&String> = o.keys().chain(n.keys()).chain(m.keys()).collect();
    let merged = keys
        .into_iter()
        .filter_map(|k| Some((k.clone(), merge(o.get(k), n.get(k), m.get(k))?)))
        .collect();
    Some(Value::Object(merged))
}

fn compare(
    part: &str,
    field: &str,
    model: Option<&Value>,
    mine: Option<&Value>,
    out: &mut Vec<Difference>,
) {
    if same_opt(model, mine) {
        return;
    }
    if let (Some(Value::Object(a)), Some(Value::Object(b))) = (model, mine) {
        let keys: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
        for k in keys {
            compare(part, &format!("{field}.{k}"), a.get(k), b.get(k), out);
        }
        return;
    }
    out.push(Difference {
        part: part.to_owned(),
        field: field.to_owned(),
        model: model.cloned(),
        mine: mine.cloned(),
    });
}

/// Écarts de la copie `mine` par rapport à son prefab `model`.
#[must_use]
pub fn differences(model: &Parts, mine: &Parts) -> Vec<Difference> {
    let mut out = Vec::new();
    let whole = |part: &str, model: Option<Value>, mine: Option<Value>| Difference {
        part: part.to_owned(),
        field: String::new(),
        model,
        mine,
    };
    for (part, a) in &model.parts {
        let key = if *part == model.root {
            &mine.root
        } else {
            part
        };
        let Some(b) = mine.parts.get(key) else {
            out.push(whole(part, Some(json!(a)), None));
            continue;
        };
        let names: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
        for name in names {
            compare(part, name, a.get(name), b.get(name), &mut out);
        }
    }
    for (part, b) in &mine.parts {
        if *part != mine.root && !model.parts.contains_key(part) {
            out.push(whole(part, None, Some(json!(b))));
        }
    }
    out
}

/// Commandes qui font suivre à la copie `root` le passage du prefab de `old` à `new`.
/// `keep` : garde ce que la copie avait de différent ; sinon elle redevient identique à `new`.
///
/// # Errors
/// Composant impossible à lire.
pub fn update_instance(
    world: &World,
    registry: &ComponentRegistry,
    root: Entity,
    (old, new): (&Parts, &Parts),
    keep: bool,
    alloc: &mut IdAllocator,
    commands: &mut Vec<Command>,
) -> Result<(), String> {
    let (found, _) = instance_parts(world, root);
    let mine = capture(world, registry, &found)?;
    let id_of = |e: Entity| world.get::<EntityId>(e).copied();
    let mut ids: BTreeMap<String, EntityId> = BTreeMap::new();
    for (part, e) in &found {
        let part = if *e == root { &new.root } else { part };
        ids.insert(part.clone(), id_of(*e).ok_or("entité sans identifiant")?);
    }
    // Parties à créer : nouvelles dans le prefab, ou effacées de la copie si elle redevient
    // identique. Un parent absent (effacé de la copie) emporte ses enfants.
    let mut missing: Vec<&String> = new
        .parts
        .keys()
        .filter(|p| !ids.contains_key(*p) && (!keep || !old.parts.contains_key(*p)))
        .collect();
    let name = world.get::<Name>(root).map_or("", |n| n.0.as_str());
    let mut worlds: BTreeMap<&String, LocalTransform> = BTreeMap::new();
    let mut births = Vec::new();
    loop {
        let ready = missing.iter().position(|p| {
            let parent = new.parts[*p].get(PARENT).and_then(|v| v["part"].as_str());
            parent.is_some_and(|q| ids.contains_key(q))
        });
        let Some(at) = ready else { break };
        let part = missing.swap_remove(at);
        ids.insert(part.clone(), alloc.allocate());
        births.push(part);
    }
    for part in births {
        let mut components = new.parts[part].clone();
        let to = components.remove(PARENT).unwrap_or_default();
        let parent = to["part"].as_str().unwrap_or_default();
        let local: Option<LocalTransform> =
            serde_json::from_value(to["local"].clone()).unwrap_or_default();
        let around = worlds.get(&parent.to_owned()).copied().or_else(|| {
            let e = found
                .iter()
                .find(|(n, e)| n == parent || (*e == root && parent == new.root))?;
            world_transform(world, e.1)
        });
        if let Some(at) = around.zip(local).and_then(|(p, l)| p.compose(&l)) {
            worlds.insert(part, at);
            let name = match at {
                LocalTransform::D3(_) => "Transform3d",
                LocalTransform::D2(_) => "Transform",
            };
            components.insert(name.to_owned(), json!(at));
        }
        for (name, value) in &mut components {
            parts_to_ids(registry, name, value, &|p| ids.get(p).copied());
        }
        components.insert(
            "Name".to_owned(),
            json!(part_name(name, part, Some(&new.root))),
        );
        components.insert(PREFAB_LINK.to_owned(), link("", part));
        components.insert(PARENT.to_owned(), parent_value(&to, &ids));
        commands.push(Command::CreateEntity {
            id: ids.get(part).copied(),
            components,
            scene_order: None,
        });
    }
    let none = SerializedComponents::new();
    for (part, e) in &found {
        let is_root = *e == root;
        let Some(id) = id_of(*e) else { continue };
        let m = &mine.parts[part];
        let target = if is_root { &new.root } else { part };
        let Some(n) = new.parts.get(target) else {
            continue;
        };
        let before = if is_root { &old.root } else { part };
        let o = old.parts.get(before).unwrap_or(&none);
        if is_root && *part != new.root {
            let path = world.get::<PrefabLink>(root).map_or("", |l| &l.path);
            commands.push(Command::SetComponent {
                id,
                name: PREFAB_LINK.to_owned(),
                value: link(path, &new.root),
            });
        }
        let names: BTreeSet<&String> = o.keys().chain(n.keys()).chain(m.keys()).collect();
        for name in names {
            let (o, n, m) = (o.get(name), n.get(name), m.get(name));
            let wanted = if keep { merge(o, n, m) } else { n.cloned() };
            if same_opt(wanted.as_ref(), m) {
                continue;
            }
            let Some(mut value) = wanted else {
                commands.push(Command::RemoveComponent {
                    id,
                    name: name.clone(),
                });
                continue;
            };
            if name == PARENT {
                value = parent_value(&value, &ids);
            } else {
                parts_to_ids(registry, name, &mut value, &|p| ids.get(p).copied());
            }
            // Deux formes mélangées (boîte d'un côté, sphère de l'autre) ne donnent rien de
            // lisible : la copie garde la sienne.
            if registry.decode(name, &value.to_string()).is_ok() {
                commands.push(Command::SetComponent {
                    id,
                    name: name.clone(),
                    value,
                });
            }
        }
    }
    // Parties retirées du prefab ; un parent emporte ses enfants.
    let doomed: Vec<Entity> = found
        .iter()
        .filter(|(p, e)| *e != root && old.parts.contains_key(p) && !new.parts.contains_key(p))
        .map(|(_, e)| *e)
        .collect();
    for e in &doomed {
        let mut above = parent_of(world, *e);
        while let Some(p) = above {
            if doomed.contains(&p) {
                break;
            }
            above = parent_of(world, p);
        }
        if above.is_none()
            && let Some(id) = id_of(*e)
        {
            commands.push(Command::DeleteEntity { id });
        }
    }
    Ok(())
}

/// `{"part", "local"}` → composant `Parent`.
fn parent_value(value: &Value, ids: &BTreeMap<String, EntityId>) -> Value {
    let id = value["part"].as_str().and_then(|p| ids.get(p));
    let mut out = json!({ "id": id.map_or(0, |i| i.0) });
    if !value["local"].is_null() {
        out["local"] = value["local"].clone();
    }
    out
}

// ---------------------------------------------------------------- Changer un prefab

/// Prefabs dont le contenu change avec `rel` : lui d'abord, ses variantes, ceux qui le contiennent.
#[must_use]
pub fn prefab_users(assets: &Path, rel: &str) -> Vec<String> {
    let uses: Vec<(String, Vec<String>)> = prefab_files(assets)
        .into_iter()
        .filter_map(|path| {
            let file = load_prefab(assets, &path).ok()?;
            let nested = file.entities.into_iter().filter_map(|e| e.prefab);
            let uses = nested.chain(file.base).collect();
            Some((path, uses))
        })
        .collect();
    let mut out = vec![rel.to_owned()];
    let mut next = 0;
    while next < out.len() {
        for (path, used) in &uses {
            if used.contains(&out[next]) && !out.contains(path) {
                out.push(path.clone());
            }
        }
        next += 1;
    }
    out
}

fn scene_files(assets: &Path) -> Vec<String> {
    fn list(base: &Path, dir: &Path, out: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                list(base, &path, out);
            } else if path.extension().is_some_and(|e| e == "sescene")
                && let Ok(rel) = path.strip_prefix(base)
            {
                out.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    let mut out = Vec::new();
    list(assets, assets, &mut out);
    out.sort();
    out
}

/// Prépare l'écriture de `file` dans `rel` : le fichier, puis chaque copie de ce prefab, de ses
/// variantes et de ceux qui le contiennent, dans la scène ouverte et dans les scènes du projet.
/// Rien n'est modifié avant l'exécution des commandes.
///
/// # Errors
/// Nouveau contenu invalide, pour ce prefab ou pour un prefab qui en dépend.
pub fn change_prefab(
    assets: &Path,
    world: &mut World,
    registry: &ComponentRegistry,
    rel: &str,
    file: &PrefabFile,
) -> Result<PrefabChange, String> {
    let contents = file.to_json().map_err(text)?;
    // Vérifie le fichier tel qu'il sera écrit.
    let file = PrefabFile::from_json(&contents, rel).map_err(text)?;
    let edited = Some((rel, &file));
    resolve_with(assets, (rel, &file), rel, "").map_err(text)?;
    let path = assets.join(rel);
    let mut change = PrefabChange {
        commands: vec![Command::WriteFile {
            path: path.display().to_string(),
            contents: Some(contents.into_bytes()),
        }],
        ..PrefabChange::default()
    };
    // Un ancien fichier illisible ou à plusieurs racines n'a pas de copie liée.
    if !path.is_file() {
        return Ok(change);
    }
    let mut models: BTreeMap<String, (Parts, Parts)> = BTreeMap::new();
    for user in prefab_users(assets, rel) {
        let old = prefab_parts(assets, registry, &user, None).ok().flatten();
        let new = prefab_parts(assets, registry, &user, edited)
            .map_err(|e| format!("« {user} » utilise ce prefab et ne marcherait plus : {e}"))?;
        if let (Some(old), Some(new)) = (old, new)
            && old != new
        {
            models.insert(user, (old, new));
        }
    }
    if models.is_empty() {
        return Ok(change);
    }
    assign_ids(world, registry);
    change.open = update_all(world, registry, &models, &mut change.commands)?;
    for scene in scene_files(assets) {
        let path = assets.join(&scene);
        let Ok(source) = std::fs::read_to_string(&path) else {
            continue;
        };
        if !source.contains(PREFAB_LINK) || !models.keys().any(|m| source.contains(m.as_str())) {
            continue;
        }
        match update_scene(registry, &source, &scene, &models) {
            Ok((_, 0)) => {}
            Ok((contents, count)) => {
                change.commands.push(Command::WriteFile {
                    path: path.display().to_string(),
                    contents: Some(contents.into_bytes()),
                });
                change.scenes.push((scene, count));
            }
            Err(e) => change.skipped.push(format!("{scene} : {e}")),
        }
    }
    Ok(change)
}

fn update_all(
    world: &mut World,
    registry: &ComponentRegistry,
    models: &BTreeMap<String, (Parts, Parts)>,
    commands: &mut Vec<Command>,
) -> Result<usize, String> {
    let mut alloc = world
        .get_resource::<IdAllocator>()
        .copied()
        .unwrap_or_default();
    let mut count = 0;
    for root in instances_of(world, "") {
        let model = world
            .get::<PrefabLink>(root)
            .and_then(|l| models.get(&l.path));
        let Some((old, new)) = model else { continue };
        update_instance(
            world,
            registry,
            root,
            (old, new),
            true,
            &mut alloc,
            commands,
        )?;
        count += 1;
    }
    Ok(count)
}

fn update_scene(
    registry: &ComponentRegistry,
    source: &str,
    scene: &str,
    models: &BTreeMap<String, (Parts, Parts)>,
) -> Result<(String, usize), String> {
    let mut world = World::new();
    se_core::load_scene_str(&mut world, registry, source, scene).map_err(text)?;
    assign_ids(&mut world, registry);
    let mut commands = Vec::new();
    let count = update_all(&mut world, registry, models, &mut commands)?;
    for command in commands {
        command.apply(&mut world, registry).map_err(text)?;
    }
    let contents = se_core::scene_to_string(&mut world, registry).map_err(text)?;
    Ok((contents, count))
}

// ---------------------------------------------------------------- De la scène au prefab

/// Prefab tiré d'un objet de la scène et de tout ce qui y est attaché. Renvoie aussi la partie
/// que chaque entité devient, pour lier l'objet à son prefab.
///
/// # Errors
/// Composant impossible à écrire en JSON.
pub fn prefab_from_object(
    world: &World,
    registry: &ComponentRegistry,
    root: Entity,
) -> Result<(PrefabFile, Vec<(EntityId, String)>), String> {
    let mut parts: Vec<(String, Entity)> = Vec::new();
    for e in std::iter::once(root).chain(descendants_of(world, root)) {
        parts.push((free_part_name(world, root, e, &parts), e));
    }
    let seen = capture(world, registry, &parts)?;
    let mut entities = Vec::new();
    let mut links = Vec::new();
    for (name, e) in &parts {
        let mut entity = entity_of(name, seen.parts[name].clone());
        if *e == root {
            // L'objet garde sa taille, pas sa place : c'est celle où on le pose.
            match world_transform(world, root) {
                Some(LocalTransform::D3(t)) => {
                    let at = json!({ "translation": [0.0, 0.0, 0.0], "scale": t.scale });
                    entity.components.insert("Transform3d".to_owned(), at);
                }
                Some(LocalTransform::D2(t)) => {
                    let at = json!({ "translation": [0.0, 0.0], "scale": t.scale });
                    entity.components.insert("Transform".to_owned(), at);
                }
                None => {}
            }
        }
        links.extend(world.get::<EntityId>(*e).map(|id| (*id, name.clone())));
        entities.push(entity);
    }
    let file = PrefabFile {
        version: PREFAB_VERSION,
        entities,
        ..PrefabFile::default()
    };
    Ok((file, links))
}

/// Commandes qui lient un objet de la scène au prefab `rel` qu'on vient d'en tirer.
#[must_use]
pub fn link_commands(rel: &str, links: &[(EntityId, String)]) -> Vec<Command> {
    let commands = links.iter().enumerate();
    commands
        .map(|(i, (id, part))| Command::SetComponent {
            id: *id,
            name: PREFAB_LINK.to_owned(),
            value: link(if i == 0 { rel } else { "" }, part),
        })
        .collect()
}

/// Nom de partie : celui de l'entité, sans celui de l'objet devant, et pas encore pris.
fn free_part_name(world: &World, root: Entity, e: Entity, taken: &[(String, Entity)]) -> String {
    let name = |e| world.get::<Name>(e).map_or("", |n: &Name| n.0.as_str());
    let own = name(e);
    let short = own
        .strip_prefix(name(root))
        .and_then(|s| s.strip_prefix('/'))
        .unwrap_or(own);
    let base = match short.replace('/', "_") {
        s if s.is_empty() => "partie".to_owned(),
        s => s,
    };
    let free = |n: &String| !taken.iter().any(|(t, _)| t == n);
    std::iter::once(base.clone())
        .chain((2..).map(|i| format!("{base} {i}")))
        .find(free)
        .unwrap_or(base)
}

fn entity_of(name: &str, mut components: SerializedComponents) -> PrefabEntity {
    let to = components.remove(PARENT).unwrap_or_default();
    PrefabEntity {
        name: name.to_owned(),
        components,
        parent: to["part"].as_str().map(str::to_owned),
        local: serde_json::from_value(to["local"].clone()).unwrap_or_default(),
        ..PrefabEntity::default()
    }
}

/// Reporte dans le prefab `rel` ce que la copie `root` a de différent. Renvoie le nouveau
/// prefab, les liens à poser sur les objets ajoutés à la copie, et ce qui n'a pas pu être repris.
///
/// Les réglages sont faits pour changer d'un objet à l'autre : ceux de la copie ne sont repris
/// que si `settings` est vrai.
///
/// # Errors
/// Prefab introuvable, invalide ou à plusieurs racines.
pub fn prefab_from_instance(
    assets: &Path,
    world: &World,
    registry: &ComponentRegistry,
    rel: &str,
    root: Entity,
    settings: bool,
) -> Result<(PrefabFile, Vec<Command>, Vec<String>), String> {
    let mut file = load_prefab(assets, rel).map_err(text)?;
    let model = prefab_parts(assets, registry, rel, None)?.ok_or(MANY_ROOTS)?;
    let (mut parts, added) = instance_parts(world, root);
    let mut links = Vec::new();
    for e in added {
        let name = free_part_name(world, root, e, &parts);
        // Un nom du prefab effacé de la copie n'est pas libre non plus.
        let name = if model.parts.contains_key(&name) {
            format!("{name} ajouté")
        } else {
            name
        };
        if let Some(id) = world.get::<EntityId>(e) {
            links.push(Command::SetComponent {
                id: *id,
                name: PREFAB_LINK.to_owned(),
                value: link("", &name),
            });
        }
        parts.push((name, e));
    }
    let mut mine = capture(world, registry, &parts)?;
    if !settings {
        let known = se_core::prefab_settings(assets, &file).map_err(text)?;
        copy_settings(&known, &model, &mut mine);
    }
    let mut left = Vec::new();
    let mut gone = Vec::new();
    for (part, a) in &model.parts {
        let key = if *part == model.root {
            &mine.root
        } else {
            part
        };
        let Some(b) = mine.parts.get(key) else {
            gone.push(part.clone());
            continue;
        };
        let names: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
        for name in names {
            let (a, b) = (a.get(name), b.get(name));
            if !same_opt(a, b) && !store(&mut file, part, name, a, b) {
                left.push(format!("{part}.{name}"));
            }
        }
    }
    // Une entité du fichier part avec sa dernière partie ; un prefab imbriqué ou une base dont il
    // reste quelque chose ne peut pas perdre un morceau.
    let of = |e: &PrefabEntity, part: &str| {
        part == e.name || part.starts_with(&format!("{}/", e.name)) && e.prefab.is_some()
    };
    let empty =
        |e: &PrefabEntity| gone.iter().any(|p| of(e, p)) && !mine.parts.keys().any(|p| of(e, p));
    let (removed, kept): (Vec<_>, Vec<_>) = file.entities.drain(..).partition(empty);
    file.entities = kept;
    for part in gone.iter().filter(|p| !removed.iter().any(|e| of(e, p))) {
        left.push(format!("{part} (effacée)"));
    }
    for (part, components) in &mine.parts {
        if *part != mine.root && !model.parts.contains_key(part) {
            file.entities.push(entity_of(part, components.clone()));
        }
    }
    file.version = PREFAB_VERSION;
    Ok((file, links, left))
}

/// Écrit dans `file` que le composant `name` de `part` passe de `old` à `new`. Faux si ce
/// prefab ne peut pas le dire (place d'une partie qui vient d'un autre prefab).
///
/// `old` est la valeur que le prefab donne aujourd'hui ; `Parent` s'écrit `{"part", "local"}`.
pub fn store(
    file: &mut PrefabFile,
    part: &str,
    name: &str,
    old: Option<&Value>,
    new: Option<&Value>,
) -> bool {
    if let Some(e) = file
        .entities
        .iter_mut()
        .find(|e| e.prefab.is_none() && e.name == part)
    {
        if name == PARENT {
            let to = new.cloned().unwrap_or_default();
            e.parent = to["part"].as_str().map(str::to_owned);
            e.local = serde_json::from_value(to["local"].clone()).unwrap_or_default();
        } else if let Some(new) = new {
            e.components.insert(name.to_owned(), new.clone());
        } else {
            e.components.remove(name);
        }
        return true;
    }
    if name == PARENT {
        return false;
    }
    let nested = file.entities.iter_mut().find_map(|e| {
        let rest = part.strip_prefix(&e.name)?.strip_prefix('/')?.to_owned();
        e.prefab.is_some().then_some((&mut e.overrides, rest))
    });
    let (overrides, part) = match nested {
        Some(found) => found,
        None if file.base.is_some() => (&mut file.overrides, part.to_owned()),
        None => return false,
    };
    let patch = Value::Object(Map::from_iter([(name.to_owned(), patch(old, new))]));
    let mut all = Value::Object(overrides.remove(&part).unwrap_or_default());
    add_patch(&mut all, &patch);
    if let Value::Object(all) = all {
        overrides.insert(part, all);
    }
    true
}

/// Ce qu'il faut fusionner dans `old` pour obtenir `new`.
fn patch(old: Option<&Value>, new: Option<&Value>) -> Value {
    match (old, new) {
        (_, None) => Value::Null,
        (Some(Value::Object(a)), Some(Value::Object(b))) => {
            let keys: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
            let changed = keys
                .into_iter()
                .filter(|k| !same_opt(a.get(*k), b.get(*k)))
                .map(|k| (k.clone(), patch(a.get(k), b.get(k))));
            Value::Object(changed.collect())
        }
        (_, Some(new)) => new.clone(),
    }
}

/// Ajoute une modification à une autre ; `null` (« retirer ») est gardé.
fn add_patch(all: &mut Value, more: &Value) {
    match (all, more) {
        (Value::Object(all), Value::Object(more)) => {
            for (k, v) in more {
                add_patch(all.entry(k.clone()).or_insert(Value::Null), v);
            }
        }
        (all, more) => *all = more.clone(),
    }
}

// ---------------------------------------------------------------- Réglages

fn find_setting<'a>(
    known: &'a BTreeMap<String, PrefabSetting>,
    name: &str,
) -> Result<&'a PrefabSetting, String> {
    known.get(name).ok_or_else(|| {
        let names: Vec<&str> = known.keys().map(String::as_str).collect();
        format!(
            "réglage « {name} » inconnu ; réglages de ce prefab : {}",
            if names.is_empty() {
                "aucun".to_owned()
            } else {
                names.join(", ")
            }
        )
    })
}

fn check_bounds(name: &str, setting: &PrefabSetting, value: &Value) -> Result<(), String> {
    let Some(v) = value.as_f64() else {
        return Ok(());
    };
    let (min, max) = (setting.min, setting.max);
    if min.is_some_and(|min| v < min) || max.is_some_and(|max| v > max) {
        let side = |b: Option<f64>| b.map_or("libre".to_owned(), |b| b.to_string());
        return Err(format!(
            "réglage « {name} » : {v} hors limites (de {} à {})",
            side(min),
            side(max)
        ));
    }
    Ok(())
}

/// Écrit `value` au champ `Composant.champ.sous_champ`, créé au besoin.
fn write_field(components: &mut SerializedComponents, field: &str, value: Value) {
    let mut path = field.split('.');
    let component = path.next().unwrap_or_default().to_owned();
    let mut patch = value;
    let keys: Vec<&str> = path.collect();
    // Un rang dans une liste (`PointLight.color.0`) s'écrit sur place.
    let mut target = components.entry(component).or_insert_with(|| json!({}));
    let mut rest = keys.as_slice();
    while let [key, tail @ ..] = rest {
        let next = match target {
            Value::Array(items) => key.parse::<usize>().ok().and_then(|i| items.get_mut(i)),
            Value::Object(map) => Some(map.entry((*key).to_owned()).or_insert_with(|| json!({}))),
            _ => None,
        };
        let Some(next) = next else { return };
        target = next;
        rest = tail;
    }
    if target.is_object() && patch.is_object() {
        merge_patch(target, &patch);
    } else {
        *target = std::mem::take(&mut patch);
    }
}

/// Valeur d'un réglage dans un prefab ou une copie.
#[must_use]
pub fn setting_value<'a>(parts: &'a Parts, setting: &PrefabSetting) -> Option<&'a Value> {
    let part = match &setting.entity {
        Some(part) if parts.parts.contains_key(part) => part,
        Some(_) => return None,
        None => &parts.root,
    };
    let mut path = setting.field.split('.');
    let mut value = parts.parts.get(part)?.get(path.next()?)?;
    for key in path {
        value = match value {
            Value::Array(items) => items.get(key.parse::<usize>().ok()?)?,
            other => other.get(key)?,
        };
    }
    Some(value)
}

/// Chaque valeur simple de `Data` des parties `names` devient un réglage, si aucun ne la
/// donne déjà.
pub fn data_settings(file: &mut PrefabFile, parts: &Parts, names: &[String]) {
    for part in names {
        let entity = (*part != parts.root).then(|| part.clone());
        let data = parts.parts.get(part).and_then(|c| c.get("Data"));
        for (key, value) in data.and_then(Value::as_object).into_iter().flatten() {
            let field = format!("Data.{key}");
            let known = file
                .settings
                .values()
                .any(|s| s.field == field && s.entity == entity);
            if known
                || value.is_object()
                || value.is_array()
                || value.is_null()
                || key.contains('.')
            {
                continue;
            }
            let mut name = key.clone();
            if file.settings.contains_key(&name) {
                name = format!("{part} {key}");
            }
            file.settings.entry(name).or_insert(PrefabSetting {
                entity: entity.clone(),
                field,
                ..PrefabSetting::default()
            });
        }
    }
}

/// Donne aux réglages de `to` leur valeur dans `from`.
fn copy_settings(known: &BTreeMap<String, PrefabSetting>, from: &Parts, to: &mut Parts) {
    for setting in known.values() {
        let Some(value) = setting_value(from, setting).cloned() else {
            continue;
        };
        let part = match &setting.entity {
            Some(part) if *part != from.root => part.clone(),
            _ => to.root.clone(),
        };
        // Un composant retiré de la copie n'y revient pas par un réglage.
        let component = setting.field.split('.').next().unwrap_or_default();
        if let Some(components) = to.parts.get_mut(&part)
            && components.contains_key(component)
        {
            write_field(components, &setting.field, value);
        }
    }
}

// ---------------------------------------------------------------- D'une copie au prefab

/// Prefab d'où vient la copie `root`.
///
/// # Errors
/// `root` n'est pas un objet posé depuis un prefab.
pub fn prefab_of(world: &World, root: Entity) -> Result<String, String> {
    world
        .get::<PrefabLink>(root)
        .filter(|l| !l.path.is_empty())
        .map(|l| l.path.clone())
        .ok_or_else(|| "cet objet n'est pas lié à un prefab".to_owned())
}

/// Prépare le report de la copie `root` dans son prefab, et la mise à jour des autres copies.
/// Renvoie aussi ce qui n'a pas pu être repris. Voir [`prefab_from_instance`].
///
/// # Errors
/// Objet non lié, prefab introuvable ou à plusieurs racines.
pub fn apply_instance(
    assets: &Path,
    world: &mut World,
    registry: &ComponentRegistry,
    root: Entity,
    settings: bool,
) -> Result<(PrefabChange, Vec<String>), String> {
    let rel = prefab_of(world, root)?;
    let (file, links, left) = prefab_from_instance(assets, world, registry, &rel, root, settings)?;
    // Les ajouts de la copie comptent déjà comme des parties : la mise à jour ne les crée pas
    // une seconde fois.
    let batch = Command::Batch {
        label: rel.clone(),
        commands: links.clone(),
    };
    let (_, undo) = batch.apply(world, registry).map_err(text)?;
    let change = change_prefab(assets, world, registry, &rel, &file);
    undo.apply(world, registry).map_err(text)?;
    let mut change = change?;
    change.commands.splice(0..0, links);
    Ok((change, left))
}

/// Commandes qui rendent la copie `root` identique à son prefab. Elle garde ses réglages, sauf
/// si `settings` est vrai, et les objets ajoutés dedans.
///
/// # Errors
/// Objet non lié, prefab introuvable ou à plusieurs racines.
pub fn revert_instance(
    assets: &Path,
    world: &World,
    registry: &ComponentRegistry,
    root: Entity,
    settings: bool,
) -> Result<Vec<Command>, String> {
    let rel = prefab_of(world, root)?;
    let mut model = prefab_parts(assets, registry, &rel, None)?.ok_or(MANY_ROOTS)?;
    if !settings {
        let file = load_prefab(assets, &rel).map_err(text)?;
        let known = se_core::prefab_settings(assets, &file).map_err(text)?;
        let (parts, _) = instance_parts(world, root);
        let mine = capture(world, registry, &parts)?;
        copy_settings(&known, &mine, &mut model);
    }
    let mut alloc = (world.get_resource::<IdAllocator>().copied()).unwrap_or_default();
    let mut commands = Vec::new();
    update_instance(
        world,
        registry,
        root,
        (&model, &model),
        false,
        &mut alloc,
        &mut commands,
    )?;
    Ok(commands)
}

/// Commandes qui détachent la copie `root` de son prefab : elle reste telle quelle dans la scène
/// et ne suit plus rien.
#[must_use]
pub fn detach_commands(world: &World, root: Entity) -> Vec<Command> {
    let (parts, _) = instance_parts(world, root);
    parts
        .iter()
        .filter_map(|(_, e)| world.get::<EntityId>(*e))
        .map(|id| Command::RemoveComponent {
            id: *id,
            name: PREFAB_LINK.to_owned(),
        })
        .collect()
}

/// Commande qui change le réglage `name` de la copie `root`.
///
/// # Errors
/// Réglage inconnu, hors limites, ou partie effacée de la copie.
pub fn setting_command(
    world: &World,
    registry: &ComponentRegistry,
    root: Entity,
    known: &BTreeMap<String, PrefabSetting>,
    name: &str,
    value: &Value,
) -> Result<Command, String> {
    let setting = find_setting(known, name)?;
    check_bounds(name, setting, value)?;
    let (parts, _) = instance_parts(world, root);
    let entity = match &setting.entity {
        Some(part) => parts
            .iter()
            .find(|(n, _)| n == part)
            .map(|(_, e)| *e)
            .ok_or_else(|| {
                format!("réglage « {name} » : la partie « {part} » a été effacée de cet objet")
            })?,
        None => root,
    };
    let component = setting.field.split('.').next().unwrap_or_default();
    let mut components = SerializedComponents::new();
    if let Some(now) = registry.get(world, entity, component).map_err(text)? {
        components.insert(component.to_owned(), now);
    }
    write_field(&mut components, &setting.field, value.clone());
    let value = components.remove(component).unwrap_or_default();
    registry
        .decode(component, &value.to_string())
        .map_err(|e| format!("réglage « {name} » : {e}"))?;
    Ok(Command::SetComponent {
        id: *world
            .get::<EntityId>(entity)
            .ok_or("entité sans identifiant")?,
        name: component.to_owned(),
        value,
    })
}
