//! Ce que la personne (ou l'IA) change pendant que le jeu tourne : tenu en place sous la souris,
//! puis gardé ou abandonné une fois la partie arrêtée.
//!
//! Stop remet toujours la scène du lancement. Les commandes passées pendant la partie sont
//! rejouées ici sur une copie de cette scène, champ par champ : la caisse poussée de deux mètres
//! garde ces deux mètres, pas la chute que la physique lui a fait faire entre-temps.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use glam::{Vec2, Vec3};
use se_command::{AppliedCommand, Command, EntityId};
use se_core::SceneLoads;
use se_ecs::{ComponentRegistry, LocalTransform, PARENT, SerializedComponents};
use serde_json::{Value, json};

use crate::moving::Place;
use crate::selection::copy_changes;
use crate::state::{EditorState, PlayMode, SavedEntity, Severity};

/// Premier numéro provisoire des objets créés pendant une partie : loin au-dessus de ceux d'une
/// scène, et encore exact dans un nombre JSON.
const FIRST_TEMPORARY: u64 = 1 << 50;

/// Étages d'objets attachés au-delà desquels leur ordre ne compte plus.
const MOST_NESTED: usize = 200;

/// Nature d'un changement fait pendant la partie.
#[derive(Debug, Clone, PartialEq)]
pub enum ChangeKind {
    /// Objet ajouté, avec ses composants.
    Created(SerializedComponents),
    /// Objet supprimé.
    Removed,
    /// Composants changés : nom, valeur au lancement, valeur voulue (`None` : absent).
    Changed(Vec<(String, Option<Value>, Option<Value>)>),
}

/// Un objet changé pendant la partie, en attente d'une décision.
#[derive(Debug, Clone, PartialEq)]
pub struct PlayChange {
    /// Objet de la scène, ou numéro provisoire d'un objet créé pendant la partie.
    pub id: EntityId,
    /// Nom de l'objet.
    pub name: String,
    /// Ce qui change.
    pub kind: ChangeKind,
    /// Changé par une IA seulement : proposé, mais pas coché d'avance.
    pub by_ai: bool,
    /// Coché dans la fenêtre de fin de partie.
    pub keep: bool,
}

impl PlayChange {
    /// Ce qui change, en quelques mots.
    #[must_use]
    pub fn summary(&self) -> String {
        match &self.kind {
            ChangeKind::Created(_) => "ajouté".to_owned(),
            ChangeKind::Removed => "supprimé".to_owned(),
            ChangeKind::Changed(parts) => {
                let names: BTreeSet<String> = parts
                    .iter()
                    .map(|(name, before, after)| match name.as_str() {
                        "Transform" | "Transform3d" | PARENT => place_words(before, after),
                        _ => crate::names::title(name),
                    })
                    .collect();
                names.into_iter().collect::<Vec<_>>().join(", ")
            }
        }
    }
}

/// « déplacé », « tourné », « redimensionné » : ce qui a bougé dans un placement.
fn place_words(before: &Option<Value>, after: &Option<Value>) -> String {
    let part = |value: &Option<Value>, key: &str| {
        let value = value.as_ref()?;
        value.get("local").unwrap_or(value).get(key).cloned()
    };
    let words: Vec<&str> = [
        ("translation", "déplacé"),
        ("rotation", "tourné"),
        ("scale", "redimensionné"),
    ]
    .into_iter()
    .filter(|(key, _)| part(before, key) != part(after, key))
    .map(|(_, word)| word)
    .collect();
    if words.is_empty() {
        "attaché autrement".to_owned()
    } else {
        words.join(" et ")
    }
}

/// Suivi des changements faits pendant la partie.
#[derive(Debug, Default)]
pub struct LiveEdits {
    /// Première commande de la partie.
    since: u64,
    /// Scènes ouvertes par le jeu, déjà suivies.
    opened: u64,
    /// Objet de la scène du lancement correspondant à celui que le jeu a rechargé.
    twins: HashMap<EntityId, EntityId>,
    /// Objets tenus par la souris ou un champ de l'inspecteur : le jeu ne les bouge pas.
    held: Vec<(EntityId, Place)>,
    /// Changements en attente d'une décision.
    pending: Vec<PlayChange>,
    /// Scène pour laquelle ils valent.
    loads: Option<SceneLoads>,
    /// Objets changés que rien ne permet de garder (créés par le jeu, autre scène).
    lost: usize,
    temporary: u64,
}

/// Décision prise sur les changements de la partie.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Kept {
    /// Objets gardés.
    pub kept: usize,
    /// Objets disparus de la scène entre-temps.
    pub gone: usize,
}

impl EditorState {
    /// Une partie commence : les commandes suivantes sont des changements d'essai.
    pub(crate) fn begin_live_edits(&mut self) {
        self.drop_stale_changes();
        let live = &mut self.live;
        live.since = self.history.next_serial();
        live.opened = 0;
        live.twins.clear();
        live.held.clear();
    }

    /// Tient un objet là où il est : jusqu'à la prochaine image, le jeu ne le bouge pas.
    pub fn hold(&mut self, id: EntityId) {
        if self.mode() != PlayMode::Playing {
            return;
        }
        let Some(entity) = self.entity(id) else {
            return;
        };
        if let Some(place) = Place::of(self, entity) {
            self.live.held.retain(|(held, _)| *held != id);
            self.live.held.push((id, place));
        }
    }

    /// Après les ticks : remet les objets tenus à leur place, sans vitesse, et suit les scènes
    /// rechargées par le jeu.
    pub(crate) fn follow_live_edits(&mut self) {
        for (id, place) in std::mem::take(&mut self.live.held) {
            self.put(id, place);
            let Some(entity) = self.entity(id) else {
                continue;
            };
            let world = &mut self.engine.world;
            if let Some(mut body) = world.get_mut::<se_physics::RigidBody3d>(entity) {
                body.velocity = Vec3::ZERO;
                body.angular_velocity = Vec3::ZERO;
            }
            if let Some(mut body) = world.get_mut::<se_physics::RigidBody>(entity) {
                body.velocity = Vec2::ZERO;
                body.angular_velocity = 0.0;
            }
        }
        let turn = se_script_api::scene_turn(&self.engine.world);
        if turn.opened == self.live.opened {
            return;
        }
        self.live.opened = turn.opened;
        // La même scène, rechargée (partie recommencée) : ses objets ont un autre numéro.
        if turn.current != turn.first {
            return;
        }
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        let start = ranked(&snapshot.entities);
        let world = &mut self.engine.world;
        let mut query = world.query::<(&EntityId, &se_core::SceneOrder, Option<&se_ecs::Name>)>();
        for (id, rank, name) in query.iter(world) {
            let twin = usize::try_from(rank.0).ok().and_then(|k| start.get(k));
            if let Some((twin, components)) = twin
                && name.map(|n| n.0.as_str()) == components.get("Name").and_then(Value::as_str)
            {
                self.live.twins.insert(*id, *twin);
            }
        }
    }

    /// Nombre de commandes passées pendant la partie en cours, sans celles annulées.
    #[must_use]
    pub fn live_edit_count(&self) -> usize {
        if !self.snapshot_taken() {
            return 0;
        }
        self.history
            .done_since(self.live.since)
            .filter(editor_or_ai)
            .count()
    }

    /// Changements de la partie en attente d'une décision : une fois arrêtée, ou, pendant
    /// qu'elle tourne, ce qu'elle laisserait si on l'arrêtait maintenant.
    pub fn play_changes(&mut self) -> Vec<PlayChange> {
        if self.snapshot_taken() {
            return self.collect_changes().0;
        }
        self.drop_stale_changes();
        self.live.pending.clone()
    }

    /// Changements en attente, à cocher ou décocher.
    pub(crate) fn pending_changes(&mut self) -> &mut Vec<PlayChange> {
        self.drop_stale_changes();
        &mut self.live.pending
    }

    /// Objets changés pendant la dernière partie qui ne peuvent pas être gardés.
    #[must_use]
    pub fn lost_changes(&self) -> usize {
        self.live.lost
    }

    /// Calcule les changements de la partie, avant que le monde soit remis.
    pub(crate) fn collect_changes(&mut self) -> (Vec<PlayChange>, usize) {
        let Some(snapshot) = self.snapshot.take() else {
            return (Vec::new(), 0);
        };
        let jump = self.first_scene_jump(self.live.since);
        let done: Vec<AppliedCommand> = self
            .history
            .done_since(self.live.since)
            .filter(editor_or_ai)
            .filter(|d| jump.is_none_or(|jump| d.serial < jump))
            .collect();
        let mut fold = Fold {
            start: (snapshot.entities.iter())
                .map(|(id, _, components)| (*id, components))
                .collect(),
            twins: &self.live.twins,
            born: HashMap::new(),
            now: BTreeMap::new(),
            lost: BTreeSet::new(),
            temporary: self.live.temporary,
            later: HashMap::new(),
        };
        for change in &self.live.pending {
            fold.resume(change);
        }
        let later = links_after(&done);
        for (command, later) in done.iter().zip(later) {
            fold.later = later;
            fold.apply(command, &mut self.engine.world, &self.engine.registry);
        }
        let found = fold.changes();
        let (lost, temporary) = (fold.lost.len(), fold.temporary);
        self.live.temporary = temporary;
        self.snapshot = Some(snapshot);
        (found, lost)
    }

    /// La partie est arrêtée et la scène remise : les changements attendent une décision.
    pub(crate) fn end_live_edits(&mut self, (changes, lost): (Vec<PlayChange>, usize)) {
        self.live.held.clear();
        self.live.twins.clear();
        self.live.pending = changes;
        self.live.lost = lost;
        self.live.loads = self.engine.world.get_resource::<SceneLoads>().copied();
    }

    /// La scène a été remplacée par une autre : ses changements d'essai ne valent plus rien.
    fn drop_stale_changes(&mut self) {
        let loads = self.engine.world.get_resource::<SceneLoads>().copied();
        if !self.snapshot_taken() && self.live.loads != loads {
            self.live.pending.clear();
        }
    }

    /// Abandonne les changements `unwanted` parmi ceux en attente. Rend leur nombre.
    pub fn discard_play_changes(&mut self, unwanted: impl Fn(&PlayChange) -> bool) -> usize {
        let pending = self.pending_changes();
        let before = pending.len();
        pending.retain(|c| !unwanted(c));
        before - pending.len()
    }

    /// Garde les changements `wanted` dans la scène, en une seule commande annulable. Les autres
    /// attendent toujours.
    ///
    /// # Errors
    /// Partie encore en cours, ou commande refusée : rien n'est changé, les changements
    /// attendent toujours.
    pub fn keep_play_changes(
        &mut self,
        wanted: impl Fn(&PlayChange) -> bool,
    ) -> Result<Kept, String> {
        if self.snapshot_taken() {
            return Err(
                "la partie tourne encore : l'arrêter d'abord, ses changements seront gardés ensuite"
                    .to_owned(),
            );
        }
        let chosen: Vec<PlayChange> = self
            .pending_changes()
            .iter()
            .filter(|c| wanted(c))
            .cloned()
            .collect();
        let (commands, outcome) = self.keep_commands(chosen);
        if !commands.is_empty() {
            let command = Command::Batch {
                label: match outcome.kept {
                    1 => "garder le changement de l'essai".to_owned(),
                    n => format!("garder {n} changements de l'essai"),
                },
                commands,
            };
            if self.execute(command).is_none() {
                let reason = self.console.back().map(|line| line.text.clone());
                return Err(reason.unwrap_or_else(|| "changements refusés".to_owned()));
            }
            self.used("changement d'essai gardé");
        }
        self.live.pending.retain(|c| !wanted(c));
        if outcome.gone > 0 {
            self.say(
                Severity::Warn,
                format!(
                    "{} de l'essai n'existent plus dans la scène",
                    se_command::count(outcome.gone, "objet")
                ),
            );
        }
        Ok(outcome)
    }

    fn keep_commands(&mut self, chosen: Vec<PlayChange>) -> (Vec<Command>, Kept) {
        let (mut created, mut changed, mut removed) = (Vec::new(), Vec::new(), Vec::new());
        let mut outcome = Kept { kept: 0, gone: 0 };
        for change in chosen {
            match change.kind {
                ChangeKind::Created(components) => created.push((change.id, components)),
                kind if self.entity(change.id).is_none() => {
                    // Déjà supprimé à la main : c'est ce qui était voulu.
                    outcome.gone += usize::from(kind != ChangeKind::Removed);
                }
                ChangeKind::Removed => removed.push(change.id),
                ChangeKind::Changed(parts) => changed.push((change.id, parts)),
            }
        }
        outcome.kept = created.len() + changed.len() + removed.len();
        let fresh: HashMap<u64, u64> = created
            .iter()
            .map(|(id, _)| id.0)
            .zip(self.free_ids(created.len()).iter().map(|id| id.0))
            .collect();
        let registry = self.engine.registry.clone();
        let known = |state: &mut Self, id: u64| {
            fresh.get(&id).copied().or_else(|| {
                let there = id < FIRST_TEMPORARY && state.entity(EntityId(id)).is_some();
                there.then_some(id)
            })
        };
        let created = se_ecs::parents_first(created, |(id, components)| {
            (Some(id.0), se_ecs::parent_id(components))
        });
        let mut commands = Vec::new();
        let mut links: HashMap<u64, Option<u64>> = HashMap::new();
        for (id, mut components) in created {
            for (name, value) in &mut components {
                relink(&registry, name, value, &mut |id| known(self, id));
            }
            if let Some(parent) = se_ecs::parent_id(&components)
                && known(self, parent).is_none()
                && !fresh.values().any(|id| *id == parent)
            {
                se_ecs::set_parent_id(&mut components, None);
            }
            if let Some(id) = fresh.get(&id.0) {
                links.insert(*id, se_ecs::parent_id(&components));
            }
            commands.push(Command::CreateEntity {
                id: fresh.get(&id.0).copied().map(EntityId),
                components,
                scene_order: None,
            });
        }
        // Les parents d'abord : sinon deux objets qui échangent leurs places se contiendraient l'un
        // l'autre un instant, et tout serait refusé.
        for (id, parts) in &changed {
            let new = parts.iter().find(|(name, ..)| name == PARENT);
            let parent = match new {
                Some((_, _, after)) => (after.as_ref())
                    .and_then(|v| v["id"].as_u64())
                    .and_then(|id| known(self, id)),
                None => self.parent_number(*id),
            };
            links.insert(id.0, parent);
        }
        changed.sort_by_cached_key(|(id, _)| {
            let (mut depth, mut at) = (0, id.0);
            while depth <= MOST_NESTED {
                let parent = match links.get(&at) {
                    Some(parent) => *parent,
                    None => self.parent_number(EntityId(at)),
                };
                let Some(parent) = parent else { break };
                (depth, at) = (depth + 1, parent);
            }
            depth
        });
        // Ce qui se détache le fait avant que son parent bouge, et reste donc où il est.
        for (id, parts) in &changed {
            let free = (parts.iter()).any(|(name, _, after)| name == PARENT && after.is_none());
            if free && self.parent_number(*id).is_some() {
                let name = PARENT.to_owned();
                commands.push(Command::RemoveComponent { id: *id, name });
            }
        }
        for (id, parts) in changed {
            for (name, before, after) in parts {
                let current = self
                    .entity(id)
                    .and_then(|e| registry.get(&self.engine.world, e, &name).ok().flatten());
                let value = match (before, after, current) {
                    (_, None, None) => continue,
                    (_, None, _) if name == PARENT => continue,
                    (_, None, Some(_)) => {
                        commands.push(Command::RemoveComponent { id, name });
                        continue;
                    }
                    (Some(before), Some(after), Some(mut current)) => {
                        copy_changes(&mut current, &before, &after);
                        current
                    }
                    (_, Some(after), _) => after,
                };
                let mut value = value;
                relink(&registry, &name, &mut value, &mut |id| known(self, id));
                if name == PARENT
                    && value["id"].as_u64().is_none_or(|p| {
                        known(self, p).is_none() && !fresh.values().any(|id| *id == p)
                    })
                {
                    continue;
                }
                commands.push(Command::SetComponent { id, name, value });
            }
        }
        // Supprimer un objet emporte ceux qu'il contient à ce moment-là, détachements faits.
        let gone: BTreeSet<u64> = removed.iter().map(|id| id.0).collect();
        for id in removed {
            let (mut depth, mut at) = (0, self.parent_number(id));
            while let Some(parent) = at.filter(|p| !gone.contains(p) && depth <= MOST_NESTED) {
                at = match links.get(&parent) {
                    Some(parent) => *parent,
                    None => self.parent_number(EntityId(parent)),
                };
                depth += 1;
            }
            if at.is_none() {
                commands.push(Command::DeleteEntity { id });
            }
        }
        (commands, outcome)
    }

    /// Numéro de l'objet auquel `id` est attaché.
    fn parent_number(&mut self, id: EntityId) -> Option<u64> {
        let entity = self.entity(id)?;
        let parent = self.engine.world.get::<se_ecs::Parent>(entity)?;
        Some(parent.id.0)
    }
}

/// Une commande de la personne (un bouton peut passer par un outil) ou d'une IA, pas du jeu.
fn editor_or_ai(done: &AppliedCommand) -> bool {
    use se_command::CommandSource::{Editor, Mcp};
    matches!(done.source, Editor | Mcp { .. })
}

/// Oublie les écarts d'arrondi entre deux places : saisir un objet arrondit toute sa place, même
/// les axes que la personne n'a pas bougés.
fn forget_rounding(before: &Value, after: &mut Value) {
    match (before, after) {
        (Value::Object(before), Value::Object(after)) => {
            for (key, after) in after {
                if let Some(before) = before.get(key) {
                    forget_rounding(before, after);
                }
            }
        }
        (Value::Array(before), Value::Array(after)) => {
            for (before, after) in before.iter().zip(after) {
                forget_rounding(before, after);
            }
        }
        // Un nombre entier est un numéro d'objet ou une valeur exacte : deux voisins diffèrent.
        (Value::Number(before), Value::Number(after)) if before.is_f64() || after.is_f64() => {
            let (b, a) = (before.as_f64(), after.as_f64());
            if let (Some(b), Some(a)) = (b, a)
                && (b - a).abs() < (b.abs() * 1e-6).max(1e-4)
            {
                *after = before.clone();
            }
        }
        _ => {}
    }
}

/// Objets dans l'ordre où la scène les enregistre, celui de leur rang une fois rechargés.
fn ranked(entities: &[SavedEntity]) -> Vec<(EntityId, &SerializedComponents)> {
    let mut ranked: Vec<_> = entities
        .iter()
        .map(|(id, rank, components)| (rank.unwrap_or(u64::MAX), *id, components))
        .collect();
    ranked.sort_by_key(|(rank, id, _)| (*rank, *id));
    ranked.into_iter().map(|(_, id, c)| (id, c)).collect()
}

/// Remplace les objets cités par un composant.
fn relink(
    registry: &ComponentRegistry,
    name: &str,
    value: &mut Value,
    to: &mut dyn FnMut(u64) -> Option<u64>,
) {
    if let Some(links) = registry.entity_links(name) {
        links(value, to);
    } else if name == PARENT
        && let Some(id) = value.get("id").and_then(Value::as_u64)
        && let Some(id) = to(id)
    {
        value["id"] = Value::from(id);
    }
}

/// État voulu d'un objet, et qui l'a changé.
struct Edited {
    /// `None` : supprimé.
    components: Option<SerializedComponents>,
    human: bool,
}

/// Rejoue les commandes de la partie sur la scène du lancement.
struct Fold<'a> {
    start: HashMap<EntityId, &'a SerializedComponents>,
    twins: &'a HashMap<EntityId, EntityId>,
    /// Objets créés pendant la partie, et leur numéro provisoire.
    born: HashMap<EntityId, EntityId>,
    now: BTreeMap<EntityId, Edited>,
    lost: BTreeSet<EntityId>,
    temporary: u64,
    /// Liens juste après la commande rejouée ([`links_after`]).
    later: HashMap<EntityId, Option<Value>>,
}

impl Fold<'_> {
    /// Changement d'une partie précédente, encore en attente.
    fn resume(&mut self, change: &PlayChange) {
        let mut components = self.start.get(&change.id).map(|c| (*c).clone());
        match &change.kind {
            ChangeKind::Created(created) => components = Some(created.clone()),
            ChangeKind::Removed => components = None,
            ChangeKind::Changed(parts) => {
                let Some(components) = &mut components else {
                    return;
                };
                for (name, before, after) in parts {
                    write(components, name, before.as_ref(), after.clone());
                }
            }
        }
        let human = !change.by_ai;
        self.now.insert(change.id, Edited { components, human });
    }

    /// Objet de la scène du lancement (ou créé depuis) visé par une commande.
    fn target(&self, id: EntityId) -> Option<EntityId> {
        self.born
            .get(&id)
            .or_else(|| self.twins.get(&id))
            .copied()
            .or_else(|| self.start.contains_key(&id).then_some(id))
    }

    /// Place dans le monde d'un objet attaché, suivie de parent en parent dans la scène voulue.
    fn world_place(&self, id: EntityId, depth: usize) -> Option<LocalTransform> {
        let components = match self.now.get(&id) {
            Some(edited) => edited.components.as_ref()?,
            None => *self.start.get(&id)?,
        };
        let read = |value: &Value| serde_json::from_value::<LocalTransform>(value.clone()).ok();
        let link = components.get(PARENT);
        let local = link.and_then(|link| read(link.get("local")?));
        match (link.and_then(|link| link["id"].as_u64()), local) {
            (Some(parent), Some(local)) if depth < MOST_NESTED => self
                .world_place(EntityId(parent), depth + 1)?
                .compose(&local),
            _ => read(
                components
                    .get("Transform3d")
                    .or(components.get("Transform"))?,
            ),
        }
    }

    /// Lien `link` d'un objet attaché, avec sa place dans ce parent : celle qu'il y a encore, ou, s'il
    /// l'a quitté depuis, celle que donne `at` (place dans le monde ; la sienne à défaut).
    fn link_to(
        &self,
        link: &Value,
        id: EntityId,
        at: Option<&Value>,
        world: &mut se_ecs::world::World,
        registry: &ComponentRegistry,
    ) -> Value {
        if link.get("local").is_some_and(|l| !l.is_null()) {
            return link.clone();
        }
        let live = match self.later.get(&id) {
            Some(link) => link.clone(),
            None => live_link(world, registry, id),
        };
        if let Some(live) = live
            && live["id"] == link["id"]
        {
            return live;
        }
        let place = |id: EntityId| self.target(id).and_then(|id| self.world_place(id, 0));
        let parent = link["id"].as_u64().and_then(|id| place(EntityId(id)));
        let own = match at {
            Some(at) => serde_json::from_value(at.clone()).ok(),
            None => place(id),
        };
        let local = parent.zip(own).and_then(|(p, own)| p.relative(&own));
        let mut link = link.clone();
        if let Some(local) = local.and_then(|l| serde_json::to_value(l).ok()) {
            link["local"] = local;
        }
        link
    }

    fn edit(&mut self, id: EntityId, human: bool) -> Option<&mut Edited> {
        let Some(target) = self.target(id) else {
            self.lost.insert(id);
            return None;
        };
        let start = &self.start;
        let edited = self.now.entry(target).or_insert_with(|| Edited {
            components: start.get(&target).map(|c| (*c).clone()),
            human: false,
        });
        edited.human |= human;
        Some(edited)
    }

    fn apply(
        &mut self,
        done: &AppliedCommand,
        world: &mut se_ecs::world::World,
        registry: &ComponentRegistry,
    ) {
        let human = !done.source.is_ai();
        let mut undone = Undone::default();
        undone.read(&done.inverse);
        let mut commands = Vec::new();
        flatten(&done.command, &mut commands);
        // L'inverse défait dans l'autre sens : ses suppressions sont les créations, à l'envers.
        let mut creations = undone.deleted.clone().into_iter().rev();
        for command in commands {
            match command {
                Command::CreateEntity { id, components, .. } => {
                    let inverse = creations.next();
                    let Some(id) = id.or(inverse) else { continue };
                    self.create(id, components, world, registry, human);
                }
                Command::DeleteEntity { id } => {
                    let gone = std::iter::once(*id).chain(undone.created.iter().copied());
                    for id in gone.collect::<BTreeSet<_>>() {
                        if let Some(edited) = self.edit(id, human) {
                            edited.components = None;
                        }
                    }
                }
                Command::RemoveComponent { id, name } => {
                    // Détaché, il reste où il est : là où ses parents l'ont mené.
                    let place = (name == PARENT)
                        .then(|| self.target(*id).and_then(|id| self.world_place(id, 0)))
                        .flatten();
                    if let Some(components) =
                        self.edit(*id, human).and_then(|e| e.components.as_mut())
                    {
                        components.remove(name);
                        let place = match place {
                            Some(LocalTransform::D3(t)) => {
                                serde_json::to_value(t).map(|t| ("Transform3d", t)).ok()
                            }
                            Some(LocalTransform::D2(t)) => {
                                serde_json::to_value(t).map(|t| ("Transform", t)).ok()
                            }
                            None => None,
                        };
                        if let Some((name, place)) = place {
                            components.insert(name.to_owned(), place);
                        }
                    }
                    undone.now(*id, name, None);
                }
                Command::SetComponent { id, name, value } => {
                    let old = |name: &str| undone.values.get(&(*id, name.to_owned())).cloned();
                    let (before, link) = (old(name), old(PARENT));
                    let attached = name != PARENT && link.is_some();
                    if before.is_some() || !attached {
                        // Attaché : sa place dans le parent, calculée par le moteur.
                        let value = if name == PARENT {
                            self.link_to(value, *id, None, world, registry)
                        } else {
                            value.clone()
                        };
                        let before = before.clone().flatten();
                        self.set(*id, name, before, value.clone(), registry, human);
                        undone.now(*id, name, Some(value));
                    }
                    if attached {
                        let link = link.flatten();
                        let moved = (before.flatten().zip(link.clone()))
                            .and_then(|(before, link)| moved_link(&before, link, value));
                        let moved = moved.or_else(|| {
                            let bare = json!({ "id": link.as_ref()?["id"] });
                            Some(self.link_to(&bare, *id, Some(value), world, registry))
                        });
                        if let Some(moved) = moved {
                            self.set(*id, PARENT, link, moved.clone(), registry, human);
                            undone.now(*id, PARENT, Some(moved));
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn create(
        &mut self,
        id: EntityId,
        components: &SerializedComponents,
        world: &mut se_ecs::world::World,
        registry: &ComponentRegistry,
        human: bool,
    ) {
        // Un objet de la scène supprimé puis remis garde son numéro.
        let target = self.target(id).unwrap_or_else(|| {
            let target = EntityId(FIRST_TEMPORARY + self.temporary);
            self.temporary += 1;
            self.born.insert(id, target);
            target
        });
        let mut components = components.clone();
        // Ajouté sur un objet déplacé pendant la partie : sa place compte dans cet objet, pas dans
        // le monde, où l'objet sera remis ailleurs.
        let place = (components
            .get("Transform3d")
            .or(components.get("Transform")))
        .cloned();
        let (link, place) = (components.get(PARENT), place.as_ref());
        if let Some(link) = link.map(|link| self.link_to(link, id, place, world, registry)) {
            components.insert(PARENT.to_owned(), link);
        }
        for (name, value) in &mut components {
            self.translate(registry, name, value);
        }
        let components = Some(components);
        self.now.insert(target, Edited { components, human });
    }

    fn set(
        &mut self,
        id: EntityId,
        name: &str,
        mut before: Option<Value>,
        mut after: Value,
        registry: &ComponentRegistry,
        human: bool,
    ) {
        self.translate(registry, name, &mut after);
        if let Some(before) = &mut before {
            self.translate(registry, name, before);
            if matches!(name, "Transform" | "Transform3d" | PARENT) {
                forget_rounding(before, &mut after);
            }
        }
        if let Some(components) = self.edit(id, human).and_then(|e| e.components.as_mut()) {
            write(components, name, before.as_ref(), Some(after));
        }
    }

    fn translate(&self, registry: &ComponentRegistry, name: &str, value: &mut Value) {
        relink(registry, name, value, &mut |id| {
            Some(self.target(EntityId(id)).map_or(id, |id| id.0))
        });
    }

    /// Ce qui diffère de la scène du lancement.
    fn changes(&self) -> Vec<PlayChange> {
        let mut changes = Vec::new();
        for (id, edited) in &self.now {
            let start = self.start.get(id).copied();
            let kind = match (start, &edited.components) {
                (None, Some(components)) => ChangeKind::Created(components.clone()),
                (Some(_), None) => ChangeKind::Removed,
                (Some(start), Some(now)) => {
                    let names: BTreeSet<&String> = start.keys().chain(now.keys()).collect();
                    // Attaché, sa place dans son parent dit tout ; l'autre date d'avant.
                    let placed = now
                        .get(PARENT)
                        .is_some_and(|link| link["local"].is_object());
                    let parts: Vec<_> = names
                        .into_iter()
                        .filter(|n| !placed || !matches!(n.as_str(), "Transform" | "Transform3d"))
                        .filter(|name| start.get(*name) != now.get(*name))
                        .map(|n| (n.clone(), start.get(n).cloned(), now.get(n).cloned()))
                        .collect();
                    if parts.is_empty() {
                        continue;
                    }
                    ChangeKind::Changed(parts)
                }
                (None, None) => continue,
            };
            let name = |c: &SerializedComponents| Some(c.get("Name")?.as_str()?.to_owned());
            let name = (edited.components.as_ref().and_then(name))
                .or_else(|| start.and_then(name))
                .unwrap_or_else(|| match start {
                    Some(_) => format!("Objet {id}"),
                    None => "Nouvel objet".to_owned(),
                });
            changes.push(PlayChange {
                id: *id,
                name,
                kind,
                by_ai: !edited.human,
                keep: edited.human,
            });
        }
        changes
    }
}

/// Écrit un composant : seulement les champs qui diffèrent entre `before` et `after`.
fn write(
    components: &mut SerializedComponents,
    name: &str,
    before: Option<&Value>,
    after: Option<Value>,
) {
    match (components.get_mut(name), before, after) {
        (_, _, None) => {
            components.remove(name);
        }
        (Some(target), Some(before), Some(after)) => copy_changes(target, before, &after),
        (_, _, Some(after)) => {
            components.insert(name.to_owned(), after);
        }
    }
}

/// Lien d'un objet attaché que l'on amène en `after`, place dans le monde. Son parent est retrouvé
/// par les deux places qu'il avait juste avant : `before` dans le monde, et celle du lien.
fn moved_link(before: &Value, mut link: Value, after: &Value) -> Option<Value> {
    let read = |value: &Value| serde_json::from_value::<LocalTransform>(value.clone()).ok();
    let (world, local) = (read(before)?, read(link.get("local")?)?);
    let parent = world.parent_of(&local)?;
    link["local"] = serde_json::to_value(parent.relative(&read(after)?)?).ok()?;
    Some(link)
}

/// Pour chaque commande, le lien qu'avaient juste après elle les objets dont le lien a encore changé
/// depuis : celui que la commande suivante remettrait. Les autres ont toujours le leur.
fn links_after(done: &[AppliedCommand]) -> Vec<HashMap<EntityId, Option<Value>>> {
    let mut next: HashMap<EntityId, Option<Value>> = HashMap::new();
    let mut after: Vec<_> = (done.iter().rev())
        .map(|done| {
            let mut undone = Undone::default();
            undone.read(&done.inverse);
            let mut commands = Vec::new();
            flatten(&done.command, &mut commands);
            let touched = commands.into_iter().filter_map(|c| match c {
                Command::SetComponent { id, .. } => Some(id),
                _ => None,
            });
            let touched = touched.chain(&undone.deleted);
            let links = touched.filter_map(|id| Some((*id, next.get(id)?.clone())));
            let links = links.collect();
            let old = undone.values.into_iter();
            next.extend(old.filter_map(|((id, name), v)| (name == PARENT).then_some((id, v))));
            links
        })
        .collect();
    after.reverse();
    after
}

/// Lien actuel d'un objet attaché.
fn live_link(
    world: &mut se_ecs::world::World,
    registry: &ComponentRegistry,
    id: EntityId,
) -> Option<Value> {
    let entity = se_command::entity_by_id(world, id).ok()?;
    registry.get(world, entity, PARENT).ok().flatten()
}

fn flatten<'a>(command: &'a Command, into: &mut Vec<&'a Command>) {
    match command {
        Command::Batch { commands, .. } => commands.iter().for_each(|c| flatten(c, into)),
        command => into.push(command),
    }
}

/// Ce qu'une annulation remettrait.
#[derive(Default)]
struct Undone {
    /// Valeur d'avant de chaque composant changé.
    values: HashMap<(EntityId, String), Option<Value>>,
    /// Places dans le monde de `values`, prises au milieu du lot.
    midway: Vec<(EntityId, String)>,
    created: Vec<EntityId>,
    deleted: Vec<EntityId>,
}

impl Undone {
    /// La suite du même lot part de cette valeur, pas de celle d'avant le lot.
    fn now(&mut self, id: EntityId, name: &str, value: Option<Value>) {
        if name == PARENT {
            // Sa place dans le monde d'avant ne va plus avec ce lien.
            for name in ["Transform", "Transform3d"] {
                self.values.remove(&(id, name.to_owned()));
            }
        }
        self.values.insert((id, name.to_owned()), value);
    }

    /// Une commande d'avant a aussi déplacé quelque chose : ces places ne sont pas celles d'avant
    /// le lot.
    fn forget_midway(&mut self) {
        for key in self.midway.drain(..) {
            self.values.remove(&key);
        }
    }

    fn read(&mut self, inverse: &Command) {
        if let Command::SetComponent { name, .. } | Command::RemoveComponent { name, .. } = inverse
            && matches!(name.as_str(), PARENT | "Transform" | "Transform3d")
        {
            self.forget_midway();
        }
        // La dernière valeur remise est celle d'avant la première modification.
        match inverse {
            Command::Batch { commands, .. } => commands.iter().for_each(|c| self.read(c)),
            Command::SetComponent { id, name, value } => {
                self.values.insert((*id, name.clone()), Some(value.clone()));
            }
            Command::RemoveComponent { id, name } => {
                self.values.insert((*id, name.clone()), None);
            }
            Command::RestorePlacement { places, .. } => {
                self.forget_midway();
                for place in places {
                    for (name, value) in [
                        (PARENT, &place.parent),
                        ("Transform3d", &place.transform3d),
                        ("Transform", &place.transform),
                    ] {
                        if value.is_some() {
                            if name != PARENT {
                                self.midway.push((place.id, name.to_owned()));
                            }
                            self.values
                                .insert((place.id, name.to_owned()), value.clone());
                        }
                    }
                }
            }
            Command::CreateEntity { id, .. } => self.created.extend(*id),
            Command::DeleteEntity { id } => self.deleted.push(*id),
            _ => {}
        }
    }
}
