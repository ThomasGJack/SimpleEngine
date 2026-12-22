//! Monde modifiable sur le serveur (phase 29) : installation de `se_building`, chargement
//! depuis la base au démarrage, sauvegarde par lots (et à l'arrêt) via
//! [`se_persist::WorldSaver`], réplication des constructions et bots bâtisseurs.
//!
//! Les bots bâtisseurs sont des joueurs simulés côté serveur : chacun reçoit une parcelle
//! dont il est propriétaire et y construit une maison (fondations, murs, porte, fenêtres,
//! étage, toit, escalier, meubles), sème, creuse, abat son arbre, verrouille sa porte et
//! donne une clé à son voisin. Chaque action passe par `se_building::apply` : validation
//! du serveur (soutien, permissions) puis `Command`, exactement comme pour un vrai joueur.

use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use bevy_ecs::entity::Entity;
use bevy_ecs::query::{Or, With, Without};
use bevy_ecs::world::World;
use se_building::{Actor, BuildRequest, ObjectData, PieceKind, Rights, WorldObject};
use se_core::Engine;
use se_net::Replicated;
use se_persist::{SaverStats, WorldObjectRecord, WorldSaver};
use serde::Serialize;

/// Fréquence à laquelle les objets modifiés sont confiés au fil de sauvegarde (qui écrit
/// lui-même par lots).
pub const WORLD_QUEUE_INTERVAL: Duration = Duration::from_secs(1);

/// Sauvegarde des objets du monde branchée sur le serveur.
pub struct WorldPersistence {
    saver: WorldSaver,
    backend: String,
    interval: Duration,
    last_queue: Instant,
}

impl WorldPersistence {
    /// Branche `saver` ; `backend` est affiché dans les mesures (`postgres`, `memory`).
    #[must_use]
    pub fn new(saver: WorldSaver, backend: impl Into<String>) -> Self {
        Self {
            saver,
            backend: backend.into(),
            interval: WORLD_QUEUE_INTERVAL,
            last_queue: Instant::now(),
        }
    }

    /// Change la fréquence de mise en file (tests).
    #[must_use]
    pub fn with_interval(mut self, interval: Duration) -> Self {
        self.interval = interval;
        self
    }

    /// Statistiques du fil de sauvegarde.
    #[must_use]
    pub fn stats(&self) -> SaverStats {
        self.saver.stats()
    }

    /// Nom du stockage.
    #[must_use]
    pub fn backend(&self) -> &str {
        &self.backend
    }
}

/// Mesures du monde modifiable (`server_metrics`).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct BuildingMetrics {
    /// Objets du monde modifiable.
    pub objects: usize,
    /// Objets rechargés au démarrage.
    pub loaded: usize,
    /// Bots bâtisseurs.
    pub builders: usize,
    /// Bots qui ont fini leur maison.
    pub builders_done: usize,
    /// Actions des bots acceptées.
    pub accepted: u64,
    /// Actions des bots refusées.
    pub refused: u64,
    /// Dernier refus (lisible).
    pub last_refusal: Option<String>,
    /// Stockage (`postgres`, `memory`) ou `None` sans persistance du monde.
    pub backend: Option<String>,
    /// Objets écrits en base.
    pub records_written: u64,
    /// Objets en attente d'écriture.
    pub pending: usize,
    /// Dernière erreur de la base.
    pub last_error: Option<String>,
}

/// Une étape du plan d'un bot.
#[derive(Debug, Clone)]
enum BotStep {
    /// Requête connue d'avance.
    Do(BuildRequest),
    /// Verrouille la porte posée plus tôt par ce bot.
    LockDoor,
    /// Donne une clé de cette porte à un joueur.
    GiveKey(String),
}

/// Un bot bâtisseur.
#[derive(Debug, Clone)]
pub struct BuilderBot {
    /// Nom (propriétaire de sa parcelle).
    pub name: String,
    /// Actions, dans l'ordre.
    plan: Vec<BotStep>,
    /// Porte posée par le bot (uid connu à l'exécution).
    door: Option<u64>,
    /// Prochaine action.
    step: usize,
    /// Décalage : le bot agit quand `tick % period == phase`.
    phase: u64,
}

impl BuilderBot {
    /// Vrai si toutes les actions ont été faites.
    #[must_use]
    pub fn done(&self) -> bool {
        self.step >= self.plan.len()
    }

    /// Nombre d'actions prévues.
    #[must_use]
    pub fn plan_len(&self) -> usize {
        self.plan.len()
    }
}

/// État du monde modifiable sur le serveur.
pub struct BuildingState {
    /// Sauvegarde, si elle est branchée.
    pub persistence: Option<WorldPersistence>,
    /// Bots bâtisseurs.
    pub builders: Vec<BuilderBot>,
    /// Un bot agit une fois tous les `period` ticks.
    pub period: u64,
    /// Objets rechargés au démarrage.
    pub loaded: usize,
    /// Objets cassables remis comme avant l'arrêt.
    pub ruins: usize,
    ticks: u64,
    accepted: u64,
    refused: u64,
    last_refusal: Option<String>,
}

/// Taille d'une parcelle de bot (cases de 3 m) et pas de la grille des parcelles.
const PARCEL: i32 = 3;
const PARCEL_STEP: i32 = 4;

impl BuildingState {
    /// Installe le monde modifiable dans `engine` et recharge les objets persistés. Avec
    /// une base, elle fait foi : les objets venus d'un instantané (`--restore`) sont
    /// remplacés par ceux de la base.
    ///
    /// # Errors
    /// Composants en conflit, base illisible.
    pub fn start(
        engine: &mut Engine,
        persistence: Option<WorldPersistence>,
        scene: &str,
    ) -> Result<Self> {
        se_building::install_engine(engine).context("installation du monde modifiable")?;
        let (mut loaded, mut ruins) = (0, 0);
        if let Some(p) = &persistence {
            let records = p
                .saver
                .load_all()
                .context("chargement des objets du monde depuis la base")?;
            let (broken, records): (Vec<_>, Vec<_>) = records
                .into_iter()
                .partition(|r| r.kind == se_destruction::persist::KIND);
            // Les ruines d'abord : elles reprennent les identifiants de la scène.
            let report = se_destruction::persist::start(
                &mut engine.world,
                &engine.registry,
                scene,
                broken.into_iter().map(|r| (r.uid, r.data)).collect(),
            );
            for e in &report.errors {
                eprintln!("ruines : {e}");
            }
            ruins = report.loaded;
            if ruins > 0 {
                println!("ruines : {ruins} objet(s) remis comme avant l'arrêt");
            }
            if !records.is_empty() {
                let mut query = engine.world.query_filtered::<Entity, With<WorldObject>>();
                let restored: Vec<Entity> = query.iter(&engine.world).collect();
                for e in restored {
                    engine.world.despawn(e);
                }
                se_building::sync(&mut engine.world);
                let objects: Vec<ObjectData> = records.into_iter().map(object_of).collect();
                let report =
                    se_building::load_objects(&mut engine.world, &engine.registry, objects);
                for e in &report.errors {
                    eprintln!("monde modifiable : objet ignoré au chargement : {e}");
                }
                loaded = report.loaded;
                println!(
                    "monde modifiable : {loaded} objet(s) rechargé(s) depuis {}",
                    p.backend
                );
            }
        }
        mark_replicated(&mut engine.world);
        Ok(Self {
            persistence,
            builders: Vec::new(),
            period: 4,
            loaded,
            ruins,
            ticks: 0,
            accepted: 0,
            refused: 0,
            last_refusal: None,
        })
    }

    /// Ajoute `n` bots bâtisseurs : une parcelle chacun (créée par le serveur), un arbre
    /// dans la parcelle, puis un plan de construction. Renvoie le nombre ajouté.
    ///
    /// # Errors
    /// Parcelle impossible à créer (place prise par une autre propriété…).
    pub fn spawn_builders(&mut self, engine: &mut Engine, n: usize) -> Result<usize> {
        let first = self.builders.len();
        for i in first..first + n {
            let name = format!("batisseur-{i:03}");
            let (gx, gz) = (i as i32 % 16, i as i32 / 16);
            let (bx, bz) = (gx * PARCEL_STEP, gz * PARCEL_STEP);
            let neighbor = format!("batisseur-{:03}", if i == 0 { 1 } else { i - 1 });
            let property = apply(
                engine,
                &Actor::System,
                &BuildRequest::CreateProperty {
                    name: format!("parcelle de {name}"),
                    min: [bx, bz],
                    max: [bx + PARCEL - 1, bz + PARCEL - 1],
                    owner: Some(name.clone()),
                },
            )
            .map_err(anyhow::Error::msg)?;
            let tree = apply(
                engine,
                &Actor::System,
                &BuildRequest::SpawnTree {
                    species: "bouleau".to_owned(),
                    x: center(bx + 2),
                    z: center(bz + 1),
                },
            )
            .map_err(anyhow::Error::msg)?;
            let plan = house_plan(bx, bz, property, tree, &neighbor);
            self.builders.push(BuilderBot {
                name,
                plan,
                door: None,
                step: 0,
                phase: i as u64 % self.period.max(1),
            });
        }
        mark_replicated(&mut engine.world);
        Ok(n)
    }

    /// Vrai si tous les bots ont fini.
    #[must_use]
    pub fn builders_done(&self) -> bool {
        self.builders.iter().all(BuilderBot::done)
    }

    /// Actions des bots pour ce tick (avant la logique du moteur).
    pub fn act(&mut self, engine: &mut Engine) {
        let period = self.period.max(1);
        let slot = self.ticks % period;
        self.ticks += 1;
        let mut changed = false;
        for bot in &mut self.builders {
            if bot.done() || bot.phase != slot {
                continue;
            }
            let actor = Actor::Player(bot.name.clone());
            let step = bot.plan[bot.step].clone();
            bot.step += 1;
            let request = match step {
                BotStep::Do(r) => r,
                BotStep::LockDoor => BuildRequest::LockDoor {
                    uid: bot.door.unwrap_or(0),
                    locked: true,
                },
                BotStep::GiveKey(to) => BuildRequest::GiveKey {
                    door: bot.door.unwrap_or(0),
                    to,
                },
            };
            match apply(engine, &actor, &request) {
                Ok(uid) => {
                    if matches!(
                        request,
                        BuildRequest::Place {
                            kind: PieceKind::Door,
                            ..
                        }
                    ) {
                        bot.door = Some(uid);
                    }
                    self.accepted += 1;
                    changed = true;
                }
                Err(e) => {
                    self.refused += 1;
                    self.last_refusal = Some(format!("{} : {e}", bot.name));
                }
            }
        }
        if changed {
            mark_replicated(&mut engine.world);
        }
    }

    /// Confie les objets modifiés au fil de sauvegarde si l'intervalle est écoulé.
    pub fn queue_due(&mut self, engine: &mut Engine) {
        let due = self
            .persistence
            .as_ref()
            .is_some_and(|p| p.last_queue.elapsed() >= p.interval);
        if due {
            self.queue(engine);
        }
    }

    /// Confie tout de suite les objets modifiés au fil de sauvegarde. Renvoie leur nombre.
    pub fn queue(&mut self, engine: &mut Engine) -> usize {
        let Some(p) = self.persistence.as_mut() else {
            return 0;
        };
        p.last_queue = Instant::now();
        let (upserts, deletes) = se_building::take_changes(&mut engine.world, &engine.registry);
        let ruins = se_destruction::persist::take_changes(&mut engine.world, &engine.registry);
        let n = upserts.len() + deletes.len() + ruins.len();
        for r in ruins {
            match r.data {
                Some(data) => {
                    let kind = se_destruction::persist::KIND;
                    p.saver
                        .queue_upsert(WorldObjectRecord::new(r.uid, kind, data));
                }
                None => p.saver.queue_delete(r.uid),
            }
        }
        for o in upserts {
            p.saver
                .queue_upsert(WorldObjectRecord::new(o.uid, o.kind, o.data));
        }
        for uid in deletes {
            p.saver.queue_delete(uid);
        }
        n
    }

    /// Sauvegarde tout et attend l'écriture (arrêt du serveur). Renvoie le nombre d'objets
    /// confiés au dernier lot.
    ///
    /// # Errors
    /// Base injoignable.
    pub fn save_now(&mut self, engine: &mut Engine) -> Result<usize> {
        let n = self.queue(engine);
        if let Some(p) = &self.persistence {
            p.saver.flush().context("écriture des objets du monde")?;
        }
        Ok(n)
    }

    /// Mesures actuelles.
    #[must_use]
    pub fn metrics(&self, world: &World) -> BuildingMetrics {
        let stats = self.persistence.as_ref().map(WorldPersistence::stats);
        BuildingMetrics {
            objects: world
                .get_resource::<se_building::WorldObjects>()
                .map_or(0, se_building::WorldObjects::len),
            loaded: self.loaded,
            builders: self.builders.len(),
            builders_done: self.builders.iter().filter(|b| b.done()).count(),
            accepted: self.accepted,
            refused: self.refused,
            last_refusal: self.last_refusal.clone(),
            backend: self.persistence.as_ref().map(|p| p.backend.clone()),
            records_written: stats.as_ref().map_or(0, |s| s.records_written),
            pending: stats.as_ref().map_or(0, |s| s.pending),
            last_error: stats.and_then(|s| s.last_error),
        }
    }
}

fn apply(engine: &mut Engine, actor: &Actor, request: &BuildRequest) -> Result<u64, String> {
    se_building::apply(&mut engine.world, &engine.registry, actor, request)
        .map(|o| o.uid.unwrap_or(0))
        .map_err(|e| e.to_string())
}

fn object_of(r: WorldObjectRecord) -> ObjectData {
    ObjectData {
        uid: r.uid,
        kind: r.kind,
        data: r.data,
    }
}

/// Les objets affichables (avec un modèle) sont répliqués vers les clients, comme ceux qui
/// sont attachés à une entité répliquée.
pub fn mark_replicated(world: &mut World) {
    let mut query = world.query_filtered::<Entity, (
        With<WorldObject>,
        // Une pièce brisée n'a plus de modèle : ses morceaux s'affichent.
        Or<(With<se_ecs::Model3d>, With<se_destruction::Rubble>)>,
        Without<Replicated>,
    )>();
    let new: Vec<Entity> = query.iter(world).collect();
    for e in new {
        world.entity_mut(e).insert(Replicated);
    }
    // Phase 127 : un objet attaché à ce que voient les joueurs (épée en main, lampe posée sur
    // une voiture…) est vu lui aussi, même créé en cours de partie.
    let mut query = world.query_filtered::<Entity, (
        With<se_ecs::Parent>,
        With<se_ecs::Model3d>,
        Without<Replicated>,
    )>();
    let attached: Vec<Entity> = query.iter(world).collect();
    for e in attached {
        let mut above = se_ecs::parent_of(world, e);
        // Chaîne d'attaches courte ; bornée au cas où une scène en ferait une boucle.
        for _ in 0..16 {
            let Some(p) = above else { break };
            if world.get::<Replicated>(p).is_some() {
                world.entity_mut(e).insert(Replicated);
                break;
            }
            above = se_ecs::parent_of(world, p);
        }
    }
}

fn center(cell: i32) -> f32 {
    cell as f32 * se_building::CELL_SIZE + se_building::CELL_SIZE * 0.5
}

fn place(kind: PieceKind, cell: [i32; 3], rotation: u8) -> BuildRequest {
    BuildRequest::Place {
        kind,
        cell,
        rotation,
    }
}

/// Plan d'un bot : maison de 2 × 2 cases à deux niveaux dans sa parcelle 3 × 3.
fn house_plan(bx: i32, bz: i32, property: u64, tree: u64, neighbor: &str) -> Vec<BotStep> {
    use PieceKind::{Door, Floor, Foundation, Roof, Stairs, Wall, Window};
    let mut plan = Vec::new();
    let cells = [(0, 0), (1, 0), (0, 1), (1, 1)];
    for (dx, dz) in cells {
        plan.push(place(Foundation, [bx + dx, 0, bz + dz], 0));
    }
    // Bords extérieurs : (case, côté) ; côté 0 = +Z, 1 = +X, 2 = −Z, 3 = −X.
    let perimeter = [
        ((0, 0), 2),
        ((0, 0), 3),
        ((1, 0), 2),
        ((1, 0), 1),
        ((0, 1), 0),
        ((0, 1), 3),
        ((1, 1), 0),
        ((1, 1), 1),
    ];
    for level in 0..2 {
        for (i, ((dx, dz), side)) in perimeter.iter().enumerate() {
            let kind = match (level, i) {
                (0, 0) => Door,
                (_, 2 | 7) => Window,
                (1, 4) => Window,
                _ => Wall,
            };
            plan.push(place(kind, [bx + dx, level, bz + dz], *side));
        }
        if level == 0 {
            for (dx, dz) in cells {
                plan.push(place(Floor, [bx + dx, 1, bz + dz], 0));
            }
        }
    }
    for (dx, dz) in cells {
        plan.push(place(Roof, [bx + dx, 2, bz + dz], 0));
    }
    plan.push(place(Stairs, [bx, 0, bz + 1], 0));
    let furniture =
        |kind: &str, cell: (i32, i32), level: i32, rotation: f32| BuildRequest::PlaceFurniture {
            kind: kind.to_owned(),
            position: [
                center(bx + cell.0),
                se_building::surface_height(level),
                center(bz + cell.1),
            ],
            rotation,
            snap: true,
        };
    plan.push(furniture("bed", (1, 1), 0, 0.0));
    plan.push(furniture("table", (1, 0), 0, 0.0));
    plan.push(furniture("chest", (0, 0), 0, 90.0));
    plan.push(furniture("sofa", (0, 0), 1, 0.0));
    plan.push(BuildRequest::Plant {
        species: "carotte".to_owned(),
        x: center(bx + 2),
        z: center(bz),
    });
    plan.push(BuildRequest::Dig {
        x: center(bx + 2),
        z: center(bz + 2),
        radius: 1.0,
        depth: 0.5,
    });
    plan.push(BuildRequest::Chop { uid: tree });
    plan.push(BuildRequest::Chop { uid: tree });
    plan.push(BuildRequest::AddRoommate {
        property,
        name: neighbor.to_owned(),
        rights: Rights {
            build: false,
            furnish: true,
            open: true,
        },
    });
    let mut steps: Vec<BotStep> = plan.into_iter().map(BotStep::Do).collect();
    steps.push(BotStep::LockDoor);
    steps.push(BotStep::GiveKey(neighbor.to_owned()));
    steps
}
