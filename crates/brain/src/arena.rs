//! Terrains d'entraînement headless : cartes générées (obstacles, buts, joueurs qui se
//! promènent), épisodes accélérés sur le vrai moteur (mêmes sens, mêmes actions, même
//! navmesh qu'en jeu), récompense par défaut ou écrite en Luau.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;

use bevy_ecs::entity::Entity;
use glam::{Vec2, Vec3};
use mlua::{Function, Lua, LuaOptions, StdLib, Table};
use se_command::EntityId;
use se_core::Engine;
use se_ecs::{Name, Transform3d};
use se_nav::{
    CrowdSettings, FlowField, NavAgent, NavConfig, NavObstacle, NavWorld, ObstacleShape,
    build_nav_world, install_nav,
};

use crate::component::{Brain, BrainFocus, BrainMotor, BrainVars};
use crate::file::LoadedBrain;
use crate::library::BrainLibrary;
use crate::math::{BrainRng, sin_turn};
use crate::net::Network;
use crate::spec::{Action, BrainSpec, Target, TrainingSpec};
use crate::system::{Decision, apply_decisions, decide_now, install_brains, redecode};

/// Chemin virtuel du cerveau candidat dans la bibliothèque d'un terrain.
pub const TRAIN_PATH: &str = "entrainement://candidat";
/// Variable `BrainVars` qui donne au cerveau l'index du but courant.
pub const GOAL_VAR: &str = "but";
/// Graine des cartes d'évaluation (jamais vues à l'entraînement).
pub const EVAL_SEED_OFFSET: u64 = 1_000_000;

/// État du PNJ à un tick, donné à la récompense.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct StepState {
    /// Position x.
    pub x: f32,
    /// Position z.
    pub z: f32,
    /// Index du but courant.
    pub goal: u32,
    /// Nombre de buts.
    pub goals: u32,
    /// Distance au but courant (m).
    pub dist: f32,
    /// But atteint pendant ce tick.
    pub reached: bool,
    /// Ticks bloqués cumulés (murs, joueurs).
    pub blocked: u32,
    /// Tick de l'épisode.
    pub tick: u32,
    /// Tous les buts atteints.
    pub done: bool,
}

/// Résultat d'un épisode.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Episode {
    /// Récompense totale.
    pub reward: f32,
    /// Tous les buts atteints à temps.
    pub success: bool,
    /// Buts atteints.
    pub goals_reached: u32,
    /// Ticks joués.
    pub ticks: u32,
    /// Ticks bloqués.
    pub blocked: u32,
    /// Trajet (x, z) à chaque décision.
    pub path: Vec<[f32; 2]>,
    /// Récompense reçue après chaque décision (PPO).
    pub decision_rewards: Vec<f32>,
}

/// Récompense écrite en Luau : `function reward(before, after) return ... end`, sandbox
/// sans fichiers ni réseau. `before` / `after` : `x`, `z`, `goal`, `goals`, `dist`,
/// `reached`, `blocked`, `tick`, `done`.
pub struct LuauReward {
    lua: Lua,
    func: Function,
}

impl LuauReward {
    /// Charge le script.
    ///
    /// # Errors
    /// Erreur de syntaxe ou fonction `reward` absente, avec le nom du fichier.
    pub fn load(source: &str, name: &str) -> Result<Self, String> {
        let libs = StdLib::MATH | StdLib::STRING | StdLib::TABLE;
        let lua = Lua::new_with(libs, LuaOptions::default()).map_err(|e| e.to_string())?;
        lua.sandbox(true).map_err(|e| e.to_string())?;
        lua.set_memory_limit(se_script::memory_limit_from_env())
            .map_err(|e| e.to_string())?;
        lua.load(source)
            .set_name(format!("@{name}"))
            .exec()
            .map_err(|e| format!("récompense « {name} » : {e}"))?;
        let func: Function = lua.globals().get("reward").map_err(|_| {
            format!("récompense « {name} » : il manque « function reward(before, after) … end » qui renvoie un nombre")
        })?;
        Ok(Self { lua, func })
    }

    fn table(&self, s: &StepState) -> mlua::Result<Table> {
        let t = self.lua.create_table()?;
        t.set("x", s.x)?;
        t.set("z", s.z)?;
        t.set("goal", s.goal)?;
        t.set("goals", s.goals)?;
        t.set("dist", s.dist)?;
        t.set("reached", s.reached)?;
        t.set("blocked", s.blocked)?;
        t.set("tick", s.tick)?;
        t.set("done", s.done)?;
        Ok(t)
    }

    /// Récompense d'un tick.
    ///
    /// # Errors
    /// Erreur Luau (fichier + ligne) ou valeur non numérique.
    pub fn call(&self, before: &StepState, after: &StepState) -> Result<f32, String> {
        let (b, a) = (
            self.table(before).map_err(|e| e.to_string())?,
            self.table(after).map_err(|e| e.to_string())?,
        );
        self.func
            .call::<f32>((b, a))
            .map_err(|e| format!("récompense : {e}"))
    }
}

/// Récompense par défaut : progrès vers le but, +5 par but atteint, +10 à la fin,
/// −0,05 par tick bloqué, −0,002 par tick.
#[must_use]
pub fn default_reward(before: &StepState, after: &StepState) -> f32 {
    let mut r = -0.002;
    if after.goal == before.goal {
        r += before.dist - after.dist;
    }
    if after.reached {
        r += 5.0;
    }
    if after.done {
        r += 10.0;
    }
    if after.blocked > before.blocked {
        r -= 0.05;
    }
    r
}

/// Carte vue de dessus d'un terrain : cases marchables du navmesh, ligne par ligne (z).
#[derive(Debug, Clone, PartialEq)]
pub struct WalkMap {
    /// Coin (x, z) de la première case.
    pub origin: [f32; 2],
    /// Côté d'une case (m).
    pub cell: f32,
    /// Cases en x.
    pub width: usize,
    /// Cases en z.
    pub depth: usize,
    /// Marchable ? (`z * width + x`).
    pub walkable: Vec<bool>,
}

/// Un terrain : un moteur headless, une carte, un PNJ entraîné.
pub struct Arena {
    engine: Engine,
    npc: Entity,
    npc_id: EntityId,
    goals: Vec<Vec3>,
    spawns: Vec<Vec3>,
    players: Vec<(Entity, Vec2)>,
    /// Départ de chaque joueur (position, vitesse) : remis à chaque épisode.
    players_start: Vec<(Vec2, Vec2)>,
    training: TrainingSpec,
    spec: Arc<BrainSpec>,
    reward: Option<LuauReward>,
    interval: u32,
    uses_nav_agent: bool,
}

fn free_point(nav: &se_nav::NavMesh, rng: &mut BrainRng, half: Vec2, margin: f32) -> Option<Vec2> {
    for _ in 0..200 {
        let p = Vec2::new(
            rng.signed() * (half.x - margin),
            rng.signed() * (half.y - margin),
        );
        // Un peu de place autour du point.
        let clear = [Vec2::ZERO, Vec2::X, -Vec2::X, Vec2::Y, -Vec2::Y]
            .iter()
            .all(|d| nav.is_walkable(p + *d * 0.8));
        if clear {
            return Some(p);
        }
    }
    None
}

impl Arena {
    /// Terrain de la carte `map_seed` pour le cerveau `spec` (sa section `[training]`).
    ///
    /// # Errors
    /// Pas de section `[training]`, aucun but, carte impossible à générer, script de
    /// récompense invalide.
    pub fn new(spec: &BrainSpec, root: &Path, map_seed: u64) -> Result<Self, String> {
        let training = spec.training.clone().ok_or_else(|| {
            format!("cerveau « {} » sans section [training] : réglez le terrain d'entraînement (brain_train ou brain_set_reward)", spec.name)
        })?;
        if training.goals.is_empty() {
            return Err(
                "[training] goals vide : donnez au moins un but (nom d'entité ou point [x, y, z])"
                    .to_owned(),
            );
        }
        if training
            .goals
            .iter()
            .any(|g| matches!(g, Target::Step { .. }))
        {
            return Err("[training] goals : seulement des noms d'entité ou des points [x, y, z] (une cible { var, of } sert aux sens)".to_owned());
        }
        let reward = if training.reward.is_empty() {
            None
        } else {
            let path = root.join(&training.reward);
            let src = std::fs::read_to_string(&path)
                .map_err(|e| format!("récompense « {} » illisible : {e}", training.reward))?;
            Some(LuauReward::load(&src, &training.reward)?)
        };
        let mut engine = Engine::new(20.0).map_err(|e| e.to_string())?;
        install_nav(&mut engine).map_err(|e| e.to_string())?;
        install_brains(&mut engine, root.to_path_buf()).map_err(|e| e.to_string())?;
        let half = Vec2::new(training.area[0], training.area[1]) * 0.5;
        let mut rng = BrainRng::new(
            map_seed
                .wrapping_mul(0x9E37_79B9)
                .wrapping_add(training.seed),
        );
        for attempt in 0..20u64 {
            if attempt > 0 {
                engine = Engine::new(20.0).map_err(|e| e.to_string())?;
                install_nav(&mut engine).map_err(|e| e.to_string())?;
                install_brains(&mut engine, root.to_path_buf()).map_err(|e| e.to_string())?;
            }
            let (lo, hi) = (
                training.obstacles[0],
                training.obstacles[1].max(training.obstacles[0]),
            );
            let count = lo + (rng.next_u64() % u64::from(hi - lo + 1)) as u32;
            for _ in 0..count {
                let c = Vec2::new(rng.signed() * (half.x - 3.0), rng.signed() * (half.y - 3.0));
                let (smin, smax) = (
                    training.obstacle_size[0],
                    training.obstacle_size[1].max(training.obstacle_size[0]),
                );
                let size = |r: &mut BrainRng| smin + (smax - smin) * (r.signed() * 0.5 + 0.5);
                let shape = if rng.next_u64().is_multiple_of(2) {
                    ObstacleShape::Box {
                        half_extents: [size(&mut rng), size(&mut rng)],
                    }
                } else {
                    ObstacleShape::Circle {
                        radius: size(&mut rng),
                    }
                };
                engine.world.spawn((
                    NavObstacle { shape, height: 0.0 },
                    Transform3d {
                        translation: Vec3::new(c.x, 0.0, c.y),
                        ..Default::default()
                    },
                ));
            }
            se_command::assign_ids(&mut engine.world, &engine.registry);
            let config = NavConfig {
                min: [-half.x, -half.y],
                max: [half.x, half.y],
                cell_size: 0.5,
                // Champs de directions à la finesse du navmesh : aucun passage fermé ne
                // paraît ouvert (la grille grossière est optimiste).
                flow_factor: 1,
                ..NavConfig::default()
            };
            build_nav_world(&mut engine.world, config, CrowdSettings::default())
                .map_err(|e| e.to_string())?;
            let Some(navw) = engine.world.remove_resource::<NavWorld>() else {
                continue;
            };
            let nav = &navw.mesh;
            // Buts : placés au hasard, assez loin les uns des autres, reliés entre eux.
            let mut goals = Vec::new();
            let mut ok = true;
            for t in &training.goals {
                let p = match t {
                    Target::Point(p) => Some(Vec2::new(p[0], p[2])),
                    Target::Named(_) => (0..30).find_map(|_| {
                        let p = free_point(nav, &mut rng, half, 3.0)?;
                        let far = goals
                            .iter()
                            .all(|g: &Vec2| g.distance(p) > half.min_element() * 0.6);
                        far.then_some(p)
                    }),
                    Target::Step { .. } => None,
                };
                match p {
                    Some(p) => goals.push(p),
                    None => ok = false,
                }
            }
            if !ok {
                continue;
            }
            let fields: Vec<Option<FlowField>> = goals
                .iter()
                .map(|g| FlowField::build(nav, *g).ok())
                .collect();
            let linked = goals.windows(2).enumerate().all(|(i, w)| {
                fields[i + 1]
                    .as_ref()
                    .and_then(|f| f.distance(w[0]))
                    .is_some()
            });
            if !linked {
                continue;
            }
            let mut spawns = Vec::new();
            for _ in 0..40 {
                if spawns.len() >= 8 {
                    break;
                }
                if let Some(p) = free_point(nav, &mut rng, half, 2.0) {
                    let reach = fields[0].as_ref().and_then(|f| f.distance(p));
                    if reach.is_some_and(|d| d > 8.0) {
                        spawns.push(Vec3::new(p.x, 0.0, p.y));
                    }
                }
            }
            if spawns.is_empty() {
                continue;
            }
            for (t, g) in training.goals.iter().zip(&goals) {
                if let Target::Named(n) = t {
                    engine.world.spawn((
                        Name(n.clone()),
                        Transform3d {
                            translation: Vec3::new(g.x, 0.0, g.y),
                            ..Default::default()
                        },
                    ));
                }
            }
            let mut players = Vec::new();
            let mut players_start = Vec::new();
            for _ in 0..training.players {
                if let Some(p) = free_point(nav, &mut rng, half, 2.0) {
                    let a = rng.signed() * 0.5 + 0.5;
                    let v = Vec2::new(sin_turn(a + 0.25), sin_turn(a)) * 1.2;
                    let e = engine
                        .world
                        .spawn((
                            BrainFocus,
                            Transform3d {
                                translation: Vec3::new(p.x, 0.0, p.y),
                                ..Default::default()
                            },
                        ))
                        .id();
                    players.push((e, v));
                    players_start.push((p, v));
                }
            }
            engine.world.insert_resource(navw);
            let uses_nav_agent = spec
                .actions
                .iter()
                .any(|a| matches!(a, Action::MoveTo { .. } | Action::Speed { .. }));
            let mut npc = engine.world.spawn((
                Name("pnj_entrainement".into()),
                Transform3d {
                    translation: spawns[0],
                    ..Default::default()
                },
                Brain {
                    brain: TRAIN_PATH.into(),
                    enabled: false,
                    ..Brain::default()
                },
                BrainVars::default(),
                BrainMotor::default(),
            ));
            if uses_nav_agent {
                npc.insert(NavAgent::default());
            }
            let npc = npc.id();
            se_command::assign_ids(&mut engine.world, &engine.registry);
            let npc_id = *engine
                .world
                .get::<EntityId>(npc)
                .ok_or("PNJ sans identifiant")?;
            let interval = ((20.0 / spec.rate_hz).round() as u32).max(1);
            return Ok(Self {
                engine,
                npc,
                npc_id,
                goals: goals
                    .into_iter()
                    .map(|g| Vec3::new(g.x, 0.0, g.y))
                    .collect(),
                spawns,
                players,
                players_start,
                training,
                spec: Arc::new(spec.clone()),
                reward,
                interval,
                uses_nav_agent,
            });
        }
        Err(format!(
            "carte {map_seed} impossible à générer en 20 essais (trop d'obstacles pour la zone {:?} ?)",
            training.area
        ))
    }

    /// Buts de la carte (positions).
    #[must_use]
    pub fn goals(&self) -> &[Vec3] {
        &self.goals
    }

    /// Carte vue de dessus (cases marchables du navmesh), pour dessiner un essai.
    #[must_use]
    pub fn walk_map(&self) -> Option<WalkMap> {
        let mesh = &self.engine.world.get_resource::<NavWorld>()?.mesh;
        let (width, depth) = mesh.grid_size();
        let walkable = (0..depth)
            .flat_map(|z| (0..width).map(move |x| (x, z)))
            .map(|(x, z)| mesh.cell_walkable(x, z))
            .collect();
        Some(WalkMap {
            origin: mesh.origin().to_array(),
            cell: mesh.config().cell_size,
            width,
            depth,
            walkable,
        })
    }

    /// Positions de départ des joueurs qui se promènent (x, z).
    #[must_use]
    pub fn players_start(&self) -> Vec<[f32; 2]> {
        self.players_start
            .iter()
            .map(|(p, _)| p.to_array())
            .collect()
    }

    fn state(&self, goal: usize, tick: u32) -> StepState {
        let pos = self
            .engine
            .world
            .get::<Transform3d>(self.npc)
            .map_or(Vec3::ZERO, |t| t.translation);
        let blocked = self
            .engine
            .world
            .get::<BrainMotor>(self.npc)
            .map_or(0, |m| m.blocked);
        let g = self.goals.get(goal).copied().unwrap_or(pos);
        StepState {
            x: pos.x,
            z: pos.z,
            goal: goal as u32,
            goals: self.goals.len() as u32,
            dist: Vec2::new(pos.x - g.x, pos.z - g.z).length(),
            reached: false,
            blocked,
            tick,
            done: goal >= self.goals.len(),
        }
    }

    fn move_players(&mut self) {
        let Some(navw) = self.engine.world.remove_resource::<NavWorld>() else {
            return;
        };
        let nav = &navw.mesh;
        for (e, v) in &mut self.players {
            if let Some(mut t) = self.engine.world.get_mut::<Transform3d>(*e) {
                let p = Vec2::new(t.translation.x, t.translation.z);
                let next = p + *v * 0.05;
                if nav.is_walkable(next) {
                    t.translation = Vec3::new(next.x, 0.0, next.y);
                } else {
                    *v = Vec2::new(-v.y, v.x);
                }
            }
        }
        self.engine.world.insert_resource(navw);
    }

    /// Joue un épisode avec `net`. `hook` peut lire et modifier chaque décision avant
    /// qu'elle soit appliquée (PPO, démonstrations). `record` garde le trajet.
    ///
    /// # Errors
    /// Erreur du script de récompense.
    pub fn run_episode(
        &mut self,
        net: &Network,
        episode_seed: u64,
        record: bool,
        mut hook: Option<&mut dyn FnMut(&mut Decision)>,
    ) -> Result<Episode, String> {
        let spawn = self.spawns[(episode_seed % self.spawns.len() as u64) as usize];
        {
            let w = &mut self.engine.world;
            let mut e = w.entity_mut(self.npc);
            if let Some(mut t) = e.get_mut::<Transform3d>() {
                t.translation = spawn;
            }
            if let Some(mut b) = e.get_mut::<Brain>() {
                b.memory.clear();
            }
            if let Some(mut m) = e.get_mut::<BrainMotor>() {
                *m = BrainMotor::default();
            }
            if let Some(mut v) = e.get_mut::<BrainVars>() {
                v.values.insert(GOAL_VAR.into(), 0.0);
            }
            if let Some(mut a) = e.get_mut::<NavAgent>() {
                a.destination = None;
            }
        }
        for ((e, v), (p, v0)) in self.players.iter_mut().zip(&self.players_start) {
            *v = *v0;
            if let Some(mut t) = self.engine.world.get_mut::<Transform3d>(*e) {
                t.translation = Vec3::new(p.x, 0.0, p.y);
            }
        }
        let brain = Arc::new(LoadedBrain {
            path: TRAIN_PATH.into(),
            spec: (*self.spec).clone(),
            net: net.clone(),
        });
        self.engine
            .world
            .resource_mut::<BrainLibrary>()
            .insert(TRAIN_PATH, brain);
        let ticks = (self.training.episode_s * 20.0).round() as u32;
        let only: BTreeSet<EntityId> = std::iter::once(self.npc_id).collect();
        let mut ep = Episode::default();
        let mut goal = 0usize;
        let mut before = self.state(goal, 0);
        for tick in 0..ticks {
            if tick % self.interval == 0 {
                let mut decisions = decide_now(&mut self.engine.world, Some(&only));
                if let (Some(h), Some(d)) = (hook.as_mut(), decisions.first_mut()) {
                    h(d);
                    redecode(&mut self.engine.world, d);
                }
                apply_decisions(&mut self.engine.world, decisions);
                if record {
                    ep.path.push([before.x, before.z]);
                }
                ep.decision_rewards.push(0.0);
            }
            self.move_players();
            self.engine.tick();
            let mut after = self.state(goal, tick + 1);
            if after.dist <= self.training.goal_radius {
                after.reached = true;
                goal += 1;
                ep.goals_reached += 1;
                after.done = goal >= self.goals.len();
                if let Some(mut v) = self.engine.world.get_mut::<BrainVars>(self.npc) {
                    v.values.insert(GOAL_VAR.into(), goal as f32);
                }
                if self.uses_nav_agent
                    && let Some(mut a) = self.engine.world.get_mut::<NavAgent>(self.npc)
                {
                    a.destination = None;
                }
            }
            let r = match &self.reward {
                Some(l) => l.call(&before, &after)?,
                None => default_reward(&before, &after),
            };
            ep.reward += r;
            if let Some(last) = ep.decision_rewards.last_mut() {
                *last += r;
            }
            ep.ticks = tick + 1;
            if after.done {
                ep.success = true;
                break;
            }
            before = if after.reached {
                self.state(goal, tick + 1)
            } else {
                after
            };
        }
        ep.blocked = self.state(goal, 0).blocked;
        Ok(ep)
    }
}
