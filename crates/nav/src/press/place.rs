//! Le lieu vu par la foule serrée : murs exacts, sols fins et distances jusqu'aux sorties.
//! Tout se recalcule depuis l'ECS et le navmesh.

use std::collections::BTreeMap;

use glam::{DVec2, Vec2, Vec3};
use se_ecs::prelude::Resource;

use super::body::{Body, Solver};
use super::field::{Field, Surface};
use super::grid::Grid;
use super::walls::Walls;
use crate::levels::NavSolid;
use crate::{Footprint, LinkMask, NavConfig, NavMesh};

/// Côté d'une case du sol fin (m).
const CELL: f32 = 0.2;
/// Rayon sous lequel le sol fin ne passe pas. Il ne donne que le chemin : les murs exacts
/// arrêtent les corps, et une porte de 60 cm doit rester ouverte.
const NARROW: f32 = 0.06;
/// Marge autour des gens et des sorties (m).
const MARGIN: f32 = 8.0;
/// Cases au plus : un très grand lieu prend des cases plus grandes.
const MAX_CELLS: f32 = 600_000.0;
/// Cases de distance calculées par tick, toutes sorties confondues.
const GROW: usize = 8_000;
/// Ticks entre deux relectures du décor quand il change sans arrêt.
const REREAD: u32 = 20;
/// Ticks sans que personne ne le suive avant d'oublier un champ de distances.
const FORGET: u32 = 1200;

/// Trajets propres à une personne calculés par tick : les autres attendent leur tour.
const WALKS: u32 = 48;
/// Un coin est passé à cette distance (m).
const TURN_M: f32 = 0.5;
/// Ticks entre deux regards vers le prochain coin, et avant d'oublier un trajet.
const LOOK: u64 = 20;
const LEFT: u64 = 200;

/// Où mène un champ de distances.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Way {
    /// Une sortie (`EntityId`).
    Exit(u64),
    /// Un lieu (cases de 0,5 m).
    Place([i32; 3]),
}

/// Zone d'arrivée, dans le repère local : un rectangle posé au sol.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Spot {
    pub center: Vec2,
    pub y: f32,
    pub axis: Vec2,
    pub half: Vec2,
}

impl Spot {
    pub(crate) fn holds(&self, p: Vec2, y: f32, margin: f32) -> bool {
        let d = p - self.center;
        let l = Vec2::new(d.dot(self.axis), d.dot(self.axis.perp())).abs();
        (y - self.y).abs() < 1.5 && l.x <= self.half.x + margin && l.y <= self.half.y + margin
    }
}

/// Fumée vue par la foule : un cylindre où la vue porte à `visibility` mètres.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Haze {
    pub center: Vec2,
    pub y: f32,
    pub radius: f32,
    pub height: f32,
    pub visibility: f32,
    /// Rayon qu'on ne traverse pas : le feu et sa chaleur (m).
    pub hot: f32,
}

impl Haze {
    fn reaches(&self, y: f32) -> bool {
        y > self.y - 2.0 && y < self.y + self.height
    }
}

#[derive(Debug)]
struct Track {
    spot: Spot,
    field: Field,
    /// Remplaçant en cours de calcul (un feu a pris) : l'ancien sert en attendant.
    next: Option<Field>,
    idle: u32,
}

/// Trajet d'une personne vers un but qu'elle est seule, ou presque, à viser.
#[derive(Debug, Default)]
struct Walk {
    goal: Vec3,
    /// Coins qui restent, le prochain à la fin (repère local, hauteur du sol) ; vide :
    /// injoignable.
    turns: Vec<(Vec2, f32)>,
    used: u64,
}

/// Lieu et tampons de la foule serrée (ressource, recalculable).
#[derive(Resource, Default)]
pub struct PressWorld {
    /// Origine du repère local (m) : le calcul reste au centième loin du centre du monde.
    pub(crate) origin: DVec2,
    area: Option<(Vec2, Vec2)>,
    version: u64,
    wait: u32,
    obstacles: Vec<Footprint>,
    solids: Vec<NavSolid>,
    pub(crate) mesh: Option<NavMesh>,
    pub(crate) surface: Surface,
    pub(crate) walls: Walls,
    tracks: BTreeMap<Way, Track>,
    /// Trajets propres à une personne (`EntityId`).
    walks: BTreeMap<u64, Walk>,
    /// Trajets encore calculables pendant ce tick.
    walks_left: u32,
    /// Cases à éviter (abords d'un feu).
    avoid: Vec<bool>,
    hazes: Vec<Haze>,
    pub(crate) grid: Grid,
    pub(crate) bodies: Vec<Body>,
    pub(crate) solver: Solver,
    /// Durée du dernier tick (ms, affichage seulement).
    pub last_step_ms: f32,
}

impl PressWorld {
    pub(crate) fn world(&self, p: Vec2) -> Vec2 {
        (self.origin + p.as_dvec2()).as_vec2()
    }

    /// Relit le lieu si les gens en sortent ou si le décor a changé. `need` : zone occupée,
    /// en coordonnées du monde.
    pub(crate) fn refresh(&mut self, main: &NavMesh, origin: DVec2, need: (Vec2, Vec2)) {
        self.wait = self.wait.saturating_sub(1);
        let config = main.config();
        let (min, max) = (Vec2::from(config.min), Vec2::from(config.max));
        let clip = |p: Vec2| p.clamp(min, max);
        let need = (clip(need.0), clip(need.1));
        let inside = self
            .area
            .is_some_and(|(a, b)| need.0.cmpge(a).all() && need.1.cmple(b).all());
        if inside && origin == self.origin && (self.version == main.version() || self.wait > 0) {
            return;
        }
        let area = if inside && origin == self.origin {
            self.area.unwrap_or(need)
        } else {
            (clip(need.0 - MARGIN), clip(need.1 + MARGIN))
        };
        let size = (area.1 - area.0).max(Vec2::splat(1.0));
        let in_area =
            |(low, high): (Vec2, Vec2)| high.cmpge(area.0).all() && low.cmple(area.1).all();
        let obstacles: Vec<Footprint> = main
            .obstacles()
            .values()
            .filter(|f| in_area(f.aabb(0.0)))
            .copied()
            .collect();
        let solids: Vec<NavSolid> = main
            .solids()
            .values()
            .filter(|s| {
                let (low, high) = s.aabb();
                in_area((Vec2::new(low.x, low.z), Vec2::new(high.x, high.z)))
            })
            .copied()
            .collect();
        self.version = main.version();
        let same = self.mesh.is_some()
            && self.area == Some(area)
            && self.origin == origin
            && self.obstacles == obstacles
            && self.solids == solids;
        if same {
            return;
        }
        self.wait = REREAD;
        let fine = NavConfig {
            cell_size: CELL.max((size.x * size.y / MAX_CELLS).sqrt()),
            agent_radius: NARROW,
            min: area.0.to_array(),
            max: (area.0 + size).to_array(),
            ..*config
        };
        self.walls = Walls::new(
            obstacles.iter().copied(),
            solids.iter().copied(),
            origin,
            config.max_step,
            config.agent_height,
        );
        let key = |i: usize| i as u64;
        // Réglages déjà validés par le navmesh principal, à la finesse près.
        self.mesh = NavMesh::build_with_levels(
            fine,
            main.ground().clone(),
            obstacles.iter().enumerate().map(|(i, f)| (key(i), *f)),
            solids.iter().enumerate().map(|(i, s)| (key(i), *s)),
            std::iter::empty(),
        )
        .ok();
        self.surface = self.mesh.as_ref().map(Surface::new).unwrap_or_default();
        (self.area, self.origin) = (Some(area), origin);
        (self.obstacles, self.solids) = (obstacles, solids);
        self.avoid.clear();
        self.tracks.clear();
        self.walks.clear();
    }

    /// Case du sol sous `p` (repère local).
    pub(crate) fn locate(&self, p: Vec2, y: f32) -> Option<u32> {
        self.surface.locate(self.world(p), y, 3)
    }

    /// Demande le champ de distances d'une arrivée.
    pub(crate) fn ask(&mut self, way: Way, spot: Spot) {
        if let Some(track) = self.tracks.get_mut(&way)
            && track.spot == spot
        {
            track.idle = 0;
            return;
        }
        let field = self.start(spot);
        self.tracks.insert(
            way,
            Track {
                spot,
                field,
                next: None,
                idle: 0,
            },
        );
    }

    /// Nouveau tick : des trajets redeviennent calculables, les anciens s'oublient.
    pub(crate) fn renew_walks(&mut self, tick: u64) {
        self.walks_left = WALKS;
        if tick.is_multiple_of(LEFT) {
            self.walks.retain(|_, w| w.used + LEFT > tick);
        }
    }

    /// Point vers lequel `id` marche maintenant pour aller en `goal`, par son propre trajet.
    /// `None` : injoignable, ou pas encore calculé.
    pub(crate) fn walk_to(
        &mut self,
        id: u64,
        (pos, y): (Vec2, f32),
        (at, goal): (Vec2, Vec3),
        tick: u64,
    ) -> Option<Vec2> {
        let known = self.walks.get_mut(&id).filter(|w| w.goal == goal);
        let mut fresh = false;
        if let Some(walk) = known {
            walk.used = tick;
            while walk.turns.len() > 1
                && walk
                    .turns
                    .last()
                    .is_some_and(|t| t.0.distance(pos) < TURN_M)
            {
                walk.turns.pop();
            }
            let next = walk.turns.last().copied();
            // Poussé hors de son chemin : le prochain coin est derrière un mur.
            let lost = (tick + id).is_multiple_of(LOOK)
                && next
                    .is_some_and(|(p, h)| (h - y).abs() < 0.6 && !self.walls.sees(pos, p, y + 0.5));
            if !lost {
                return next.map(|t| t.0).map(|p| self.skirt(pos, y, p));
            }
            fresh = true;
        }
        if self.walks_left == 0 {
            let old = self.walks.get(&id).filter(|_| fresh);
            return old.and_then(|w| w.turns.last()).map(|t| t.0);
        }
        let mesh = self.mesh.as_ref()?;
        let (from, to) = (self.world(pos), self.world(at));
        let turns = if !mesh.has_levels() && mesh.segment_walkable(from, to) {
            vec![(at, goal.y)]
        } else {
            self.walks_left -= 1;
            let path = mesh.find_path_3d(
                Vec3::new(from.x, y, from.y),
                Vec3::new(to.x, goal.y, to.y),
                LinkMask::ALL,
            );
            path.map(|route| {
                let corners = route.points.iter().zip(&route.heights).skip(1).rev();
                corners
                    .map(|(p, h)| ((p.as_dvec2() - self.origin).as_vec2(), *h))
                    .collect()
            })
            .unwrap_or_default()
        };
        let next = turns.last().map(|t: &(Vec2, f32)| t.0);
        let walk = Walk {
            goal,
            turns,
            used: tick,
        };
        self.walks.insert(id, walk);
        next.map(|p| self.skirt(pos, y, p))
    }

    /// Contourne un feu qui se trouve entre `pos` et `to`.
    fn skirt(&self, pos: Vec2, y: f32, to: Vec2) -> Vec2 {
        const NEAR_M: f32 = 1.0;
        let Some(dir) = (to - pos).try_normalize() else {
            return to;
        };
        for h in self.hazes.iter().filter(|h| h.hot > 0.0 && h.reaches(y)) {
            let away = pos - h.center;
            let Some(out) = away.try_normalize() else {
                continue;
            };
            if away.length() < h.hot + NEAR_M && dir.dot(out) < 0.0 {
                let side = if dir.dot(out.perp()) < 0.0 { -1.0 } else { 1.0 };
                return pos + (out.perp() * side + out * 0.2) * 2.0;
            }
        }
        to
    }

    /// Champ de distances à calculer pour une arrivée.
    fn start(&self, spot: Spot) -> Field {
        let mut seeds = Vec::new();
        let center = self.world(spot.center);
        let reach = spot.half.length() + CELL * 2.0;
        self.surface.around(center, spot.y, reach, |i| {
            let p = self.surface.point(i);
            let local = (Vec2::new(p.x, p.z).as_dvec2() - self.origin).as_vec2();
            if spot.holds(local, p.y, 0.0) {
                seeds.push(i);
            }
        });
        if seeds.is_empty() {
            seeds.extend(self.surface.locate(center, spot.y, 5));
        }
        Field::new(&self.surface, &seeds, &self.avoid)
    }

    /// Avance les champs en cours et oublie ceux que personne ne suit.
    pub(crate) fn grow(&mut self) {
        let mut budget = GROW;
        for track in self.tracks.values_mut() {
            track.idle += 1;
            if let Some(next) = &mut track.next {
                budget = next.grow(&self.surface, budget);
                if next.ready() {
                    track.field = std::mem::take(next);
                    track.next = None;
                }
            } else if !track.field.ready() {
                budget = track.field.grow(&self.surface, budget);
            }
        }
        self.tracks.retain(|_, t| t.idle < FORGET);
    }

    /// Fumées et feux du moment : on évite les abords d'un feu, et les chemins se refont.
    pub(crate) fn see_fires(&mut self, hazes: Vec<Haze>) {
        let mut avoid = Vec::new();
        for h in hazes.iter().filter(|h| h.hot > 0.0) {
            avoid.resize(self.surface.len(), false);
            self.surface.around(self.world(h.center), h.y, h.hot, |i| {
                avoid[i as usize] = true
            });
        }
        self.hazes = hazes;
        if self.avoid != avoid {
            self.avoid = avoid;
            let spots: Vec<(Way, Spot)> = self.tracks.iter().map(|(w, t)| (*w, t.spot)).collect();
            for (way, spot) in spots {
                let next = self.start(spot);
                if let Some(track) = self.tracks.get_mut(&way) {
                    track.next = Some(next);
                }
            }
        }
    }

    /// Jusqu'où l'on voit en `p` (m).
    pub(crate) fn visibility(&self, p: Vec2, y: f32) -> f32 {
        self.hazes
            .iter()
            .filter(|h| h.reaches(y) && h.center.distance(p) < h.radius)
            .map(|h| h.visibility)
            .fold(f32::INFINITY, f32::min)
    }

    /// De `a`, voit-on un panneau en `b` ? Ni mur, ni fumée trop épaisse entre les deux.
    pub(crate) fn sees(&self, a: Vec2, b: Vec2, y: f32, eyes: f32) -> bool {
        let d = b - a;
        let long = d.length().max(1e-3);
        // Chaque fumée traversée use sa part de visibilité (loi de Beer-Lambert).
        let used: f32 = self
            .hazes
            .iter()
            .filter(|h| h.reaches(y))
            .map(|h| {
                let from = a - h.center;
                let half = from.dot(d) / long;
                let cut = half * half - from.length_squared() + h.radius * h.radius;
                if cut <= 0.0 {
                    return 0.0;
                }
                let (first, last) = (-half - cut.sqrt(), -half + cut.sqrt());
                (last.min(long) - first.max(0.0)).max(0.0) / h.visibility
            })
            .sum();
        used < 1.0 && self.walls.sees(a, b, y + eyes)
    }

    pub(crate) fn field(&self, way: Way) -> Option<&Field> {
        self.tracks.get(&way).map(|t| &t.field)
    }
}
