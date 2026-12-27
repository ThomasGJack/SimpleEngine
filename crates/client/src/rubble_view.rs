//! Phase 174 : gravats de décor ([`LooseDebris`]), et morceaux d'objets brisés que le serveur ne
//! suit plus. La carte graphique les calcule tous ; rien ne revient dans la partie.

use std::collections::HashMap;

use glam::{DVec3, Quat, Vec2, Vec3};
use se_destruction::{RubbleShards, Ruins};
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{LooseDebris, Material3d, Transform3d};
use se_physics::{NearForm, Physics3d, QueryFilter3d, RayQuery3d};
use se_render::rubble::{
    MOST_SOLIDS, Piece, RubbleFrame, RubbleRoom, RubbleSolid, RubbleView as PoolView,
};
use se_render::{GpuContext, ModelData, ModelId, Renderer3d};

/// Points du relief par axe sous un tas.
const FLOOR: u32 = 65;
/// Hauteur du relief là où il n'y a rien dessous (m).
const NOTHING: f32 = -1000.0;
/// Marge autour de la zone de chute (m) : les morceaux roulent.
const SPREAD: f32 = 4.0;
/// Le décor se relève au moins à cet intervalle (s), à chaque image si quelque chose bouge.
const LOOK_AROUND: f64 = 0.5;
/// Sans rien pour le remuer, un tas s'arrête après ce temps et ne coûte plus que son dessin (s).
const CALM: f32 = 12.0;
/// Temps avancé d'avance pour un tas déjà posé (s), et images de calcul par image dessinée.
const AHEAD: f32 = 5.0;
const HURRY: usize = 4;
const TICK: f32 = 1.0 / 60.0;
/// Morceaux d'un objet brisé gardés sur la carte graphique.
const WRECK: u32 = 512;
/// Trou entre deux images au-delà duquel le temps n'est pas rattrapé (s).
const GAP: f64 = 0.1;
/// Vitesse à laquelle un objet remue un tas (m/s).
const STIRS: f32 = 0.05;

/// Un tas à l'écran.
struct Heap {
    settings: LooseDebris,
    /// Milieu bas de la zone, dans le monde.
    at: DVec3,
    turn: Quat,
    /// Coin de la zone, dans le monde.
    corner: DVec3,
    room: RubbleRoom,
    floor: Vec<f32>,
    /// Aucun sol trouvé : un sol plat le remplace, le temps que la physique en donne un.
    guessed: bool,
    /// Restes d'un objet brisé : aucun morceau ne naît du hasard.
    wreck: bool,
    /// Morceaux nés ; fraction du suivant.
    born: u32,
    due: f32,
    /// Morceaux à faire naître, pas encore pris par la carte graphique.
    waiting: Vec<Piece>,
    /// Le relief est parti.
    sent: bool,
    /// Avance encore à prendre (s).
    ahead: f32,
    calm: f32,
    looked: f64,
    instant: Option<f64>,
    solids: Vec<RubbleSolid>,
}

/// Tas dessinés (ressource non-`Send` du monde côté client).
#[derive(Default)]
pub struct RubbleHeaps {
    /// Par moteur de rendu et entité.
    heaps: HashMap<(usize, Entity), Heap>,
    /// Modèle qui prête sa matière, par moteur et couleur.
    looks: HashMap<(usize, [u32; 3]), ModelId>,
    /// Derniers morceaux détachés de chaque objet brisé, à leur place.
    shards: HashMap<Entity, HashMap<u16, Piece>>,
}

fn key(entity: Entity) -> u64 {
    entity.to_bits()
}

/// Avance et montre les tas de `world`. `origin` : l'origine de l'image ; `all` : image isolée,
/// tout doit y être à sa place.
pub(crate) fn draw(
    world: &mut World,
    gpu: &GpuContext,
    renderer: &mut Renderer3d,
    (instant, origin): (f64, DVec3),
    all: bool,
) {
    let mut query = world.query::<(Entity, &LooseDebris, &Transform3d)>();
    let asked: Vec<(Entity, LooseDebris, Transform3d)> =
        query.iter(world).map(|(e, d, t)| (e, *d, *t)).collect();
    let known = world.remove_non_send::<RubbleHeaps>();
    let broken = world.query::<&RubbleShards>().iter(world).next().is_some();
    if asked.is_empty() && !broken && known.is_none() {
        return;
    }
    let mut view = known.unwrap_or_default();
    let owner = std::ptr::from_ref::<Renderer3d>(renderer) as usize;
    let mut alive: Vec<Entity> = Vec::new();
    for (entity, settings, place) in asked {
        if settings.validate().is_err() {
            continue;
        }
        alive.push(entity);
        let same = |h: &&mut Heap| {
            h.settings == settings && h.at == place.position() && h.turn == place.quat()
        };
        let known = view.heaps.get_mut(&(owner, entity)).filter(same);
        let grounded = match known {
            None => Some(Heap::new(world, entity, settings, &place)),
            Some(heap) if heap.guessed && heap.ages(instant) => {
                heap.looked = instant;
                Some(Heap::new(world, entity, settings, &place)).filter(|h| !h.guessed)
            }
            Some(_) => None,
        };
        if let Some(mut heap) = grounded {
            renderer.drop_rubble(key(entity));
            heap.pour(0.0);
            view.heaps.insert((owner, entity), heap);
        }
    }
    view.fallen(world, owner, &mut alive);
    let gone: Vec<(usize, Entity)> = (view.heaps.keys())
        .filter(|(o, e)| *o == owner && !alive.contains(e))
        .copied()
        .collect();
    for id in gone {
        view.heaps.remove(&id);
        renderer.drop_rubble(key(id.1));
    }
    for entity in alive {
        if let Err(e) = view.show(
            world,
            gpu,
            renderer,
            (owner, entity),
            (instant, origin),
            all,
        ) {
            eprintln!("[rendu] gravats : {e}");
        }
    }
    world.insert_non_send(view);
}

impl RubbleHeaps {
    /// Le GPU a été perdu (phase 120) : tout se recrée.
    pub fn gpu_lost(&mut self) {
        self.heaps.clear();
        self.looks.clear();
    }

    /// Morceaux en place, toutes vues confondues.
    #[must_use]
    pub fn pieces(&self) -> u32 {
        self.heaps.values().map(|h| h.born).sum()
    }

    /// Confie à la carte graphique les morceaux que le budget de la destruction vient de retirer.
    fn fallen(&mut self, world: &mut World, owner: usize, alive: &mut Vec<Entity>) {
        let mut query = world.query::<(Entity, &RubbleShards)>();
        let ruined: Vec<Entity> = query.iter(world).map(|(e, _)| e).collect();
        self.shards.retain(|e, _| ruined.contains(e));
        for entity in ruined {
            let (Some(place), Some(shards), Some(pattern)) = (
                world.get::<Transform3d>(entity),
                world.get::<RubbleShards>(entity),
                (world.get_resource::<Ruins>()).and_then(|r| r.pattern(entity)),
            ) else {
                continue;
            };
            let before = self.shards.remove(&entity).unwrap_or_default();
            let lost: Vec<Piece> = (shards.gone.iter())
                .filter_map(|i| before.get(i).copied())
                .collect();
            // Les morceaux se mesurent depuis là, pas depuis leur objet.
            let origin = se_ecs::local_origin(place.position());
            let now = (shards.loose.iter())
                .filter_map(|s| {
                    let shard = pattern.shards.get(usize::from(s.shard))?;
                    let piece = Piece {
                        at: s.position,
                        turn: Quat::from_array(s.rotation),
                        half: Vec3::splat(0.5 * shard.volume.max(0.0).cbrt()),
                        velocity: s.velocity,
                        spin: s.spin,
                        density: 2000.0,
                    };
                    Some((s.shard, piece))
                })
                .collect();
            self.shards.insert(entity, now);
            let id = (owner, entity);
            if lost.is_empty() {
                if self.heaps.contains_key(&id) {
                    alive.push(entity);
                }
                continue;
            }
            alive.push(entity);
            let heap = self.heaps.entry(id).or_insert_with(|| {
                let color = world.get::<Material3d>(entity).map_or([0.45; 3], |m| {
                    let [r, g, b, _] = m.base_color;
                    [r, g, b]
                });
                let widest = lost.iter().map(|p| p.half.length()).fold(0.0, f32::max);
                let settings = LooseDebris {
                    count: WRECK,
                    size: [0.02, 4.0 * widest.max(0.02) / 3f32.sqrt()],
                    settled: false,
                    color,
                    ..LooseDebris::default()
                };
                let place = Transform3d {
                    rotation: Vec3::ZERO,
                    ..*place
                };
                Heap {
                    wreck: true,
                    ..Heap::new(world, entity, settings, &place)
                }
            });
            let shift = (origin - heap.corner).as_vec3();
            heap.born = (heap.born + lost.len() as u32).min(WRECK);
            heap.waiting.extend(lost.into_iter().map(|p| Piece {
                at: p.at + shift,
                ..p
            }));
            heap.calm = 0.0;
        }
    }

    fn show(
        &mut self,
        world: &World,
        gpu: &GpuContext,
        renderer: &mut Renderer3d,
        id: (usize, Entity),
        (instant, origin): (f64, DVec3),
        all: bool,
    ) -> Result<(), String> {
        let Some(heap) = self.heaps.get_mut(&id) else {
            return Ok(());
        };
        let color = heap.settings.color.map(f32::to_bits);
        let owned = |m: &ModelId| (m.0 as usize) < renderer.model_count();
        let look = match self.looks.get(&(id.0, color)).filter(|m| owned(m)) {
            Some(look) => *look,
            None => {
                let [r, g, b] = heap.settings.color;
                let cube = ModelData::cube(1.0, [r, g, b, 1.0]);
                let look = renderer
                    .load_dynamic_model(gpu, &cube, None)
                    .map_err(|e| e.to_string())?;
                self.looks.insert((id.0, color), look);
                look
            }
        };
        let past = heap.instant.replace(instant);
        let elapsed = past.map_or(0.0, |p| instant - p);
        let dt = if (0.0..GAP).contains(&elapsed) {
            elapsed as f32
        } else {
            0.0
        };
        heap.pour(dt);
        let ages = heap.ages(instant);
        let stirred = heap.look_around(world, ages);
        if ages {
            heap.looked = instant;
        }
        heap.calm = if stirred || !heap.waiting.is_empty() {
            0.0
        } else {
            heap.calm + dt
        };
        let view = PoolView {
            corner: (heap.corner - origin).as_vec3(),
            look,
            patch: 1.0,
            broken: heap.settings.broken,
        };
        let hurry = match (heap.ahead > 0.0, all) {
            (false, _) => 0,
            (true, true) => (heap.ahead / TICK).ceil() as usize,
            (true, false) => HURRY,
        };
        let own = if heap.calm < CALM { dt } else { 0.0 };
        for dt in std::iter::once(own).chain(std::iter::repeat_n(TICK, hurry)) {
            let frame = RubbleFrame {
                dt,
                floor: if heap.sent { &[] } else { &heap.floor },
                solids: Some(&heap.solids),
                births: &heap.waiting,
            };
            // Pas encore prêt : tout est redonné à l'image suivante.
            if !renderer.advance_rubble(gpu, key(id.1), heap.room, &view, &frame) {
                return Ok(());
            }
            heap.waiting.clear();
            heap.sent = true;
        }
        heap.ahead = (heap.ahead - hurry as f32 * TICK).max(0.0);
        Ok(())
    }
}

/// Trois nombres de 0 à 1 qui ne dépendent que de `seed`.
fn luck(seed: u32) -> Vec3 {
    let mut x = seed.wrapping_mul(0x9e37_79b9) ^ 0x85eb_ca6b;
    let mut next = || {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        (x >> 8) as f32 / (1u32 << 24) as f32
    };
    next();
    Vec3::new(next(), next(), next())
}

impl Heap {
    fn new(world: &World, entity: Entity, settings: LooseDebris, place: &Transform3d) -> Self {
        let at = place.position();
        let turn = place.quat();
        let area = Vec2::from(settings.area);
        let mean = 0.5 * (settings.size[0] + settings.size[1]);
        // Un tas de cette quantité s'étale sur deux fois sa hauteur.
        let pile = (settings.count as f32 * mean.powi(3) * 2.0).cbrt();
        let side = area.length() + 2.0 * (SPREAD + pile);
        let corner = at - DVec3::new(f64::from(side), 0.0, f64::from(side)) * 0.5;
        let room = RubbleRoom {
            pieces: settings.count,
            reach: 0.5 * settings.size[1] * 3f32.sqrt(),
            floor: [FLOOR; 2],
            floor_corner: Vec3::ZERO,
            floor_step: side / (FLOOR - 1) as f32,
            friction: settings.friction,
            gravity: 9.81,
        };
        let mut heap = Self {
            settings,
            at,
            turn,
            corner,
            room,
            floor: Vec::new(),
            guessed: false,
            wreck: false,
            born: 0,
            due: 0.0,
            waiting: Vec::new(),
            sent: false,
            ahead: if settings.settled && settings.pour == 0.0 {
                AHEAD
            } else {
                0.0
            },
            calm: 0.0,
            looked: f64::NEG_INFINITY,
            instant: None,
            solids: Vec::new(),
        };
        heap.look_around(world, true);
        heap.floor = heap.ground(world, entity);
        let nothing = |h: &f32| *h <= NOTHING;
        heap.guessed = heap.solids.is_empty() && heap.floor.iter().all(nothing);
        if heap.guessed {
            heap.floor.fill(0.0);
        }
        heap
    }

    /// Le décor relevé date.
    fn ages(&self, instant: f64) -> bool {
        !(0.0..LOOK_AROUND).contains(&(instant - self.looked))
    }

    /// Hauteur du sol sous la zone, depuis son coin. Les objets simples n'y sont pas : ils sont
    /// donnés tels quels.
    fn ground(&self, world: &World, own: Entity) -> Vec<f32> {
        let count = (FLOOR * FLOOR) as usize;
        // Sans rien dessous, les morceaux tombent hors de vue.
        let nothing = vec![NOTHING; count];
        let Some(physics) = world.get_resource::<Physics3d>() else {
            return nothing;
        };
        let origin = se_ecs::local_origin(self.at);
        let filter = QueryFilter3d {
            fixed_only: true,
            origin,
            ..QueryFilter3d::default()
        };
        let side = self.room.floor_step * (FLOOR - 1) as f32;
        let low = (self.corner - origin).as_vec3() - Vec3::Y * side;
        let high = low + Vec3::new(side, 3.0 * side, side);
        let simple: Vec<Entity> = (physics.solids_near(low, high, &filter).iter())
            .filter(|s| s.is_solid())
            .map(|s| s.entity)
            .collect();
        let accept = |e: Entity| e != own && !simple.contains(&e);
        let step = self.room.floor_step;
        let points: Vec<Vec3> = (0..FLOOR * FLOOR)
            .map(|i| Vec3::new((i % FLOOR) as f32, 0.0, (i / FLOOR) as f32) * step)
            .collect();
        let start = (self.corner - origin).as_vec3() + Vec3::Y * 0.5;
        se_core::par_map(&points, 64, |_, p| {
            let query = RayQuery3d {
                origin: start + *p,
                dir: Vec3::NEG_Y,
                max_distance: -NOTHING,
            };
            let hit = physics.cast_ray_where(&query, &filter, &accept);
            hit.map_or(NOTHING, |h| 0.5 - h.distance)
        })
    }

    /// Fait naître les morceaux du moment.
    fn pour(&mut self, dt: f32) {
        if self.wreck {
            return;
        }
        let left = self.settings.count.saturating_sub(self.born);
        let now = if self.settings.pour > 0.0 {
            self.due += self.settings.pour * dt;
            let whole = self.due.floor();
            self.due -= whole;
            (whole as u32).min(left)
        } else {
            left
        };
        let [small, large] = self.settings.size;
        // Des rangs assez espacés pour que rien ne naisse dans un autre.
        let gap = large * 3f32.sqrt() * 1.02;
        let across = (Vec2::from(self.settings.area) / gap)
            .floor()
            .max(Vec2::ONE);
        let row = across.x as u32;
        let layer = row * across.y as u32;
        let middle = (self.at - self.corner).as_vec3();
        for i in self.born..self.born + now {
            // Versés peu à peu, ils partent tous de la même hauteur.
            let slot = if self.settings.pour > 0.0 {
                i % layer
            } else {
                i
            };
            let flat = Vec2::new((slot % row) as f32, (slot % layer / row) as f32);
            let flat = (flat + 0.5 - across * 0.5) * gap;
            let high = ((slot / layer) as f32 + 0.6) * gap;
            let [form, tilt, more] =
                [0u32, 1, 2].map(|k| luck(self.settings.seed ^ i.wrapping_mul(3).wrapping_add(k)));
            let side = small + (large - small) * more.x * more.x;
            let half = 0.5 * side * (Vec3::splat(0.6) + 0.4 * form);
            let turn = tilt * std::f32::consts::TAU;
            self.waiting.push(Piece {
                at: middle + self.turn * Vec3::new(flat.x, high, flat.y),
                turn: self.turn * Quat::from_euler(glam::EulerRot::YXZ, turn.x, turn.y, turn.z),
                half,
                velocity: Vec3::ZERO,
                spin: Vec3::ZERO,
                density: self.settings.density,
            });
        }
        self.born += now;
    }

    /// Relève les objets qui touchent la zone. Vrai si l'un d'eux y remue.
    fn look_around(&mut self, world: &World, ages: bool) -> bool {
        let Some(physics) = world.get_resource::<Physics3d>() else {
            return false;
        };
        let origin = se_ecs::local_origin(self.at);
        let side = self.room.floor_step * (FLOOR - 1) as f32;
        let low = (self.corner - origin).as_vec3() - Vec3::Y * side;
        let high = low + Vec3::new(side, 3.0 * side, side);
        let filter = QueryFilter3d {
            origin,
            ..QueryFilter3d::default()
        };
        let near = physics.solids_near(low, high, &filter);
        let moves = |s: &se_physics::NearSolid| {
            !s.fixed && s.velocity_at(s.form().1.as_vec3()).length() + s.spin().length() > STIRS
        };
        let stirred = near.iter().any(moves);
        if ages || stirred {
            let corner = (self.corner - origin).as_vec3();
            self.solids = (near.iter())
                .filter(|s| s.is_solid())
                .take(MOST_SOLIDS)
                .map(|s| {
                    let (form, at, turn) = s.form();
                    let at = at.as_vec3();
                    RubbleSolid {
                        at: at - corner,
                        turn,
                        half: match form {
                            // La boîte qui a le volume de la boule.
                            NearForm::Ball(radius) => Vec3::splat(0.806 * radius),
                            NearForm::Block(half) => half,
                        },
                        velocity: s.velocity_at(at),
                        spin: s.spin(),
                    }
                })
                .collect();
        }
        stirred
    }
}
