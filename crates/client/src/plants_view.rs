//! Affichage des plantations (phase 162) : un champ massif par espèce, une cellule par zone et
//! un aspect par génération. D'un jour à l'autre, seuls les aspects changent : ils glissent de
//! l'ancien vers le nouveau, sans que rien n'apparaisse d'un coup.

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result};
use glam::{DVec3, Vec2, Vec3};
use se_ecs::prelude::{Entity, World};
use se_ecs::{PlantView, Planting, Transform3d, Water, local_origin};
use se_render::{
    FieldId, FieldLook, FieldModel, FieldSettings, MAX_LOOKS, MassiveRenderer, ModelData,
    PAGE_SIZE, ScatterInstance,
};
use se_seasons::place::Places;
use se_seasons::view::{CohortView, ZoneView, decode};
use se_seasons::{Growth, Species, species};
use se_terrain::TerrainSolids;

use crate::view3d::FieldHost;

/// Arbres différents par espèce dans une plantation.
const VARIANTS: u32 = 8;
/// Part du vert renvoyée par une feuille au plus.
const LEAF_GREEN: f32 = 0.2;

/// Temps (s) pour parcourir les deux tiers du chemin vers le nouvel aspect.
const BLEND: f32 = 0.35;
/// Tapis de feuilles mortes par plantation, au plus.
const MAX_LITTER: f32 = 400_000.0;
/// Distance d'affichage des feuilles mortes (m).
const LITTER_DISTANCE: f32 = 90.0;

/// Temps par image après lequel les plantations à créer attendent la suivante. Chaque image en crée
/// au moins une : sur une machine lente, tenir à jour les autres peut déjà prendre ce temps.
const CREATE_TIME: Duration = Duration::from_millis(3);

/// Un champ massif et les aspects de ses zones.
struct Layer {
    /// Un champ, ou un par arbre différent de la famille (phase 178) : même aspect, autre forme.
    fields: Vec<FieldId>,
    /// Zone → générations affichées (numéro, plantes) et leurs aspects.
    zones: BTreeMap<u32, Vec<(u16, u32, usize)>>,
    /// Aspect des arbres brûlés de chaque génération : zone et numéro.
    burnt: BTreeMap<(u32, u16), usize>,
    shown: Vec<FieldLook>,
    wanted: Vec<FieldLook>,
    free: Vec<usize>,
    moving: bool,
}

impl Layer {
    /// Remplace les plantes d'une zone ; chacune garde le même arbre d'un jour à l'autre.
    fn sow(&self, massive: &mut MassiveRenderer, zone: u32, plants: Vec<ScatterInstance>) {
        let count = self.fields.len();
        let mut shares = vec![Vec::with_capacity(plants.len() / count.max(1) + 1); count];
        for plant in plants {
            let place = (u64::from(plant.position.x.to_bits()) << 32)
                | u64::from(plant.position.z.to_bits());
            shares[se_tree::pick(place, count)].push(plant);
        }
        for (field, share) in self.fields.iter().zip(shares) {
            massive.replace_cell(*field, zone, share);
        }
    }

    fn slot(&mut self, look: FieldLook) -> Option<usize> {
        let slot = self.free.pop().or_else(|| {
            (self.shown.len() < self.shown.capacity()).then(|| {
                self.shown.push(look);
                self.wanted.push(look);
                self.shown.len() - 1
            })
        })?;
        self.shown[slot] = look;
        self.wanted[slot] = look;
        self.moving = true;
        Some(slot)
    }

    /// Avance vers les aspects voulus ; `None` : y va d'un coup.
    fn blend(&mut self, dt: Option<f32>) {
        let step = dt.map_or(1.0, |dt| 1.0 - (-dt.max(0.0) / BLEND).exp());
        let mut far = false;
        let shown: &mut [f32] = bytemuck::cast_slice_mut(&mut self.shown);
        for (a, b) in shown.iter_mut().zip(bytemuck::cast_slice(&self.wanted)) {
            let gap: f32 = b - *a;
            if step >= 1.0 || gap.abs() < 1e-3 {
                *a = *b;
            } else {
                *a += gap * step;
                far = true;
            }
        }
        self.moving = far;
    }
}

/// Sol creusé sous une plante qui l'emporte, et dépôt qui la recouvre (m).
const UPROOTED: f32 = -0.35;
const BURIED: f32 = 1.0;
/// Temps entre deux regards sur l'usure du sol.
const GROUND_LOOK: Duration = Duration::from_secs(2);

/// Une plantation affichée.
struct Drawn {
    key: String,
    /// État déjà affiché de chaque zone.
    seen: BTreeMap<u32, String>,
    /// Usure du sol déjà suivie, par zone, et moment du prochain regard.
    worn: BTreeMap<u32, u64>,
    next_look: Option<Instant>,
    /// Un champ par espèce de la plantation.
    layers: Vec<Layer>,
    litter: Option<Layer>,
}

/// Plantations envoyées au moteur 3D.
#[derive(Default)]
pub struct PlantsView {
    drawn: HashMap<Entity, Drawn>,
    models: Models,
    /// Des plantations attendent encore leurs champs.
    loading: bool,
}

/// Modèles de plantes préparés, partagés par tous les champs qui les sèment.
type Models = HashMap<(&'static str, bool), Vec<Arc<FieldModel>>>;

impl PlantsView {
    /// Oublie tout (GPU perdu) : les champs seront recréés à la prochaine image.
    pub fn clear(&mut self) {
        self.drawn.clear();
        self.models.clear();
    }

    /// Des plantations attendent encore : elles apparaissent aux images suivantes.
    pub(crate) fn loading(&self) -> bool {
        self.loading
    }

    /// Met les champs d'accord avec les plantations du monde. `dt` : temps depuis l'image
    /// précédente, `None` pour une image isolée, qui crée tous les champs ; sinon, ceux qui ne
    /// tiennent pas dans [`CREATE_TIME`] attendent l'image suivante.
    ///
    /// # Errors
    /// Espèce inconnue, erreur GPU.
    pub fn sync(
        &mut self,
        world: &mut World,
        host: &mut impl FieldHost,
        dt: Option<f32>,
    ) -> Result<()> {
        self.sync_within(world, host, dt, CREATE_TIME)
    }

    fn sync_within(
        &mut self,
        world: &mut World,
        host: &mut impl FieldHost,
        dt: Option<f32>,
        limit: Duration,
    ) -> Result<()> {
        let mut query = world.query::<(Entity, &Planting, &PlantView, Option<&Transform3d>)>();
        let alive: BTreeSet<Entity> = query.iter(world).map(|(e, ..)| e).collect();
        let gone: Vec<Entity> = self
            .drawn
            .keys()
            .filter(|e| !alive.contains(e))
            .copied()
            .collect();
        for entity in gone {
            self.forget(entity, host);
        }
        let mut waters: Vec<(DVec3, [f32; 2])> = world
            .query::<(&Water, &Transform3d)>()
            .iter(world)
            .map(|(w, t)| (t.position(), w.size))
            .collect();
        waters.sort_by(|a, b| a.0.x.total_cmp(&b.0.x).then(a.0.z.total_cmp(&b.0.z)));
        let solids = world.get_resource::<TerrainSolids>();
        let start = Instant::now();
        self.loading = false;
        let mut created = false;
        for (entity, planting, view, transform) in query.iter(world) {
            // Champ posé loin du centre du monde : ses plantes sont mesurées depuis un point proche.
            let place = transform.map_or(DVec3::ZERO, Transform3d::position);
            let origin = local_origin(place);
            let center = (place - origin).as_vec3();
            // Rien ne pousse au fond des lacs qui touchent la plantation.
            let near = |(at, size): &(Vec3, [f32; 2])| {
                (at.x - center.x).abs() * 2.0 < size[0] + planting.area[0]
                    && (at.z - center.z).abs() * 2.0 < size[1] + planting.area[1]
            };
            let ground = Ground {
                solids,
                origin,
                center,
                waters: waters
                    .iter()
                    .map(|(at, size)| ((at - origin).as_vec3(), *size))
                    .filter(near)
                    .collect(),
            };
            let key = format!(
                "{}@{place}/{}/{:?}",
                serde_json::to_string(&Planting {
                    irrigation: 0.0,
                    ..planting.clone()
                })
                .unwrap_or_default(),
                ground.height(center.x, center.z),
                ground.waters,
            );
            let short = |d: &Drawn, host: &mut dyn FnMut(FieldId) -> bool| {
                d.layers
                    .iter()
                    .chain(&d.litter)
                    .flat_map(|l| &l.fields)
                    .any(|f| host(*f))
            };
            let keep = self.drawn.get(&entity).is_some_and(|d| {
                d.key == key
                    && !short(d, &mut |id| {
                        host.massive().is_some_and(|m| m.is_short_of_pages(id))
                    })
            });
            let fresh = !keep;
            if fresh {
                if dt.is_some() && created && start.elapsed() >= limit {
                    // L'ancien champ, s'il y en a un, reste tel quel jusqu'à son tour.
                    self.loading = true;
                    continue;
                }
                self.forget(entity, host);
                let drawn = Drawn::new(key, planting, view, &ground, (host, &mut self.models))
                    .with_context(|| format!("Planting de l'entité {entity}"))?;
                self.drawn.insert(entity, drawn);
                created = true;
            }
            if let Some(drawn) = self.drawn.get_mut(&entity) {
                drawn.update(planting, view, &ground, host)?;
                drawn.show(host, if fresh { None } else { dt });
            }
        }
        // Un modèle que plus aucun champ ne sème rend sa mémoire vidéo.
        self.models
            .retain(|_, m| m.iter().any(|m| Arc::strong_count(m) > 1));
        Ok(())
    }

    fn forget(&mut self, entity: Entity, host: &mut impl FieldHost) {
        if let Some(old) = self.drawn.remove(&entity) {
            for field in old.layers.iter().chain(&old.litter).flat_map(|l| &l.fields) {
                host.remove_field(*field);
            }
        }
    }
}

/// Hauteur du sol sous une plantation.
struct Ground<'a> {
    solids: Option<&'a TerrainSolids>,
    /// Point du monde d'où tout ce qui suit est mesuré.
    origin: DVec3,
    center: Vec3,
    /// Étendues d'eau proches : milieu de la surface et taille.
    waters: Vec<(Vec3, [f32; 2])>,
}

impl Ground<'_> {
    fn height(&self, x: f32, z: f32) -> f32 {
        let at = self.origin + Vec3::new(x, self.center.y + 1000.0, z).as_dvec3();
        let at = at.as_vec3();
        self.solids
            .and_then(|s| s.ground_below(at.x, at.y, at.z))
            .unwrap_or(self.center.y)
    }

    /// Usure du sol sous une zone.
    fn stamp(&self, planting: &Planting, zone: u32) -> Option<u64> {
        let (grid, size) = (planting.grid(), Vec2::from(planting.zone_size()));
        let cell = Vec2::new(
            (zone as usize % grid[0]) as f32,
            (zone as usize / grid[0]) as f32,
        );
        let middle = (self.origin + self.center.as_dvec3()).as_vec3();
        let low = Vec2::new(middle.x, middle.z) - Vec2::from(planting.area) * 0.5 + cell * size;
        Some(self.solids?.worn_stamp(low, low + size, 0.15))
    }

    /// Pied d'une plante ; `None` au fond de l'eau, ou si le sol l'a emportée ou recouverte.
    fn at(&self, [x, z]: [f32; 2]) -> Option<Vec3> {
        let (x, z) = (self.center.x + x, self.center.z + z);
        let foot = Vec3::new(x, self.height(x, z), z);
        let at = self.origin + foot.as_dvec3();
        if let Some(solids) = self.solids {
            // La berge est partie avec ses plantes ; un dépôt épais les a recouvertes.
            let worn = solids.worn_at(at.x as f32, at.z as f32);
            let river = solids.water_at(at.x as f32, at.z as f32);
            if !(UPROOTED..BURIED).contains(&worn) || river.is_some_and(|w| f64::from(w) > at.y) {
                return None;
            }
        }
        let drowned = self.waters.iter().any(|(at, size)| {
            foot.y < at.y && (x - at.x).abs() * 2.0 < size[0] && (z - at.z).abs() * 2.0 < size[1]
        });
        (!drowned).then_some(foot)
    }
}

/// Aspect d'une génération.
fn look_of(kind: &Species, c: &CohortView) -> FieldLook {
    let deciduous = kind.growth == Growth::Deciduous;
    let leaves = if deciduous { c.leaves } else { 1.0 };
    FieldLook {
        present: c.alive,
        scale: c.height * kind.height / kind.model_height,
        leaves,
        living: 1.0,
        turned: kind.autumn,
        turn: c.turn,
        bloom: c.bloom,
        fruit: c.fruit,
        // Feuilles tendres : le temps qu'elles sortent toutes.
        fresh: (1.0 - leaves) * (1.0 - c.turn * 6.0).max(0.0),
        charred: 0.0,
    }
}

/// Modèles d'une plante : les arbres poussent, tous différents ; le reste a un modèle intégré.
fn plant_family(name: &str, height: f32) -> Result<Vec<ModelData>> {
    if se_tree::tree(name).is_none() {
        return Ok(vec![plant_model(name)?]);
    }
    let recipe = se_tree::Recipe {
        height: Some(height),
        ..se_tree::Recipe::new(name, 1)?
    };
    Ok(se_look::tree_family(&recipe.into(), VARIANTS, true)?)
}

/// Modèle intégré d'une plante, aux couleurs d'une vraie.
fn plant_model(name: &str) -> Result<ModelData> {
    let mut model = ModelData::builtin(name)
        .with_context(|| format!("modèle intégré « {name} » introuvable"))?;
    // Une vraie feuille renvoie rarement plus de 20 % du vert, et une écorce est presque grise ;
    // les vieux modèles sont bien plus vifs, ce qui se voit sur une forêt entière.
    for m in &mut model.materials {
        let green = m.base_color[1];
        if m.name.starts_with("feuill") && green > LEAF_GREEN {
            for c in &mut m.base_color[..3] {
                *c *= LEAF_GREEN / green;
            }
        }
    }
    Ok(model)
}

/// Densité (par m²) des tapis de feuilles mortes d'une plantation.
fn litter_density(planting: &Planting) -> f32 {
    (MAX_LITTER / (planting.area[0] * planting.area[1]).max(1.0)).min(0.5)
}

impl Drawn {
    fn new(
        key: String,
        planting: &Planting,
        view: &PlantView,
        ground: &Ground<'_>,
        (host, models): (&mut impl FieldHost, &mut Models),
    ) -> Result<Self> {
        let grid = planting.grid();
        let zones = grid[0] * grid[1];
        let size = planting.zone_size();
        let states: Vec<ZoneView> = view.zones.values().filter_map(|t| decode(t)).collect();
        // Zones à portée de vue en même temps : inutile de prévoir plus de mémoire.
        let near = |distance: f32| {
            let reach = distance * 1.2 + size[0].max(size[1]) * 1.5;
            ((std::f32::consts::PI * reach * reach / (size[0] * size[1])) as usize).clamp(1, zones)
        };
        let mut add =
            |name: &'static str, height: f32, distance: f32, pages: usize, looks: usize| {
                let crown_shade = height > 0.1;
                let looks = looks.clamp(1, MAX_LOOKS);
                let grown = se_tree::tree(name).is_some();
                let mut settings = FieldSettings {
                    draw_distance: distance,
                    // Des brins simplifiés deviendraient de grosses lames : l'herbe et les cultures
                    // passent directement à l'image de loin.
                    lod1_distance: Some(if grown {
                        se_look::tree_distances(height).0
                    } else if height < 3.0 {
                        (height * 9.0).max(20.0)
                    } else {
                        height * 3.0
                    }),
                    impostor_distance: Some(if grown {
                        se_look::tree_distances(height).1
                    } else {
                        (height * 9.0).max(20.0)
                    }),
                    looks,
                    spare_pages: pages,
                    crown_shade,
                    origin: ground.origin,
                    ..FieldSettings::default()
                };
                let (gpu, massive) = host.gpu_and_massive()?;
                let family = match models.entry((name, crown_shade)) {
                    Entry::Occupied(known) => known.into_mut(),
                    Entry::Vacant(place) => place.insert(
                        plant_family(name, height)?
                            .iter()
                            .map(|m| Ok(Arc::new(massive.field_model(gpu, m, crown_shade)?)))
                            .collect::<Result<_>>()?,
                    ),
                };
                // Chaque arbre de la famille prend sa part des pages.
                settings.spare_pages = (pages * 5 / 4).div_ceil(family.len()) + 4;
                let fields = (family.iter())
                    .map(|model| massive.add_field_of(gpu, model, Vec::new(), settings))
                    .collect();
                anyhow::Ok(Layer {
                    fields,
                    zones: BTreeMap::new(),
                    burnt: BTreeMap::new(),
                    shown: Vec::with_capacity(looks),
                    wanted: Vec::with_capacity(looks),
                    free: Vec::new(),
                    moving: false,
                })
            };
        let mut layers = Vec::new();
        let mut falls = None;
        for (rank, sown) in planting.plants.iter().enumerate() {
            let kind = species(&sown.species).map_err(anyhow::Error::msg)?;
            if kind.growth == Growth::Deciduous && kind.leaf_area > 2.0 {
                falls = Some(kind);
            }
            let mine = |z: &ZoneView| -> (usize, usize) {
                let own = z.cohorts.iter().filter(|c| usize::from(c.plant) == rank);
                let (n, plants) = own.fold((0, 0), |(n, p), c| (n + 1, p + c.count as usize));
                (n, plants.div_ceil(PAGE_SIZE))
            };
            let looks: usize = states.iter().map(|z| mine(z).0).sum();
            let mut pages: Vec<usize> = states.iter().map(|z| mine(z).1.max(1)).collect();
            pages.sort_unstable_by(|a, b| b.cmp(a));
            let pages: usize = pages.iter().take(near(planting.draw_distance)).sum();
            // De la marge pour les générations à naître.
            layers.push(add(
                if kind.model.is_empty() {
                    kind.name
                } else {
                    kind.model
                },
                kind.height,
                planting.draw_distance,
                pages * 3 / 2 + 16,
                looks * 2 + zones * 2 + 64,
            )?);
        }
        let litter = match falls {
            Some(kind) => {
                let per_zone = (size[0] * size[1] * litter_density(planting)) as usize;
                let pages = (per_zone.div_ceil(PAGE_SIZE)).max(1) * near(LITTER_DISTANCE);
                let mut layer = add("@feuilles_mortes", 0.05, LITTER_DISTANCE, pages + 8, zones)?;
                let look = FieldLook {
                    present: 0.0,
                    living: 1.0,
                    turned: kind.autumn,
                    turn: 1.0,
                    ..FieldLook::default()
                };
                let bare = Planting {
                    rows: 0.0,
                    ..planting.clone()
                };
                for zone in 0..zones {
                    if layer.slot(look).is_none() {
                        break;
                    }
                    let places = Places::new(&bare, zone, u8::MAX, 0, per_zone.max(1) as u32);
                    let carpet = places
                        .iter()
                        .filter_map(|p| {
                            Some(ScatterInstance {
                                position: ground.at(p.at)?,
                                yaw: p.yaw,
                                scale: p.size,
                                look: zone as u32,
                                rank: p.rank,
                            })
                        })
                        .collect();
                    if let Some(massive) = host.massive() {
                        layer.sow(massive, zone as u32, carpet);
                    }
                }
                Some(layer)
            }
            None => None,
        };
        Ok(Self {
            key,
            seen: BTreeMap::new(),
            worn: BTreeMap::new(),
            next_look: None,
            layers,
            litter,
        })
    }

    /// Reprend les zones dont l'état a changé.
    fn update(
        &mut self,
        planting: &Planting,
        view: &PlantView,
        ground: &Ground<'_>,
        host: &mut impl FieldHost,
    ) -> Result<()> {
        let now = Instant::now();
        let look = self.next_look.is_none_or(|at| now >= at);
        if look {
            self.next_look = Some(now + GROUND_LOOK);
        }
        for (zone, text) in &view.zones {
            let old = self.seen.get(zone);
            let stamp = if look {
                ground.stamp(planting, *zone)
            } else {
                None
            };
            let moved = stamp.is_some_and(|s| s != self.worn.get(zone).copied().unwrap_or(0));
            if let Some(stamp) = stamp.filter(|_| moved || old.is_none()) {
                self.worn.insert(*zone, stamp);
            }
            if old == Some(text) && !moved {
                continue;
            }
            let Some(state) = decode(text) else {
                continue;
            };
            let removed = old.and_then(|t| decode(t)).map(|z| z.removed);
            let same_removed = removed.as_ref() == Some(&state.removed);
            for (rank, layer) in self.layers.iter_mut().enumerate() {
                let kind = species(&planting.plants[rank].species).map_err(anyhow::Error::msg)?;
                let cohorts: Vec<&CohortView> = state
                    .cohorts
                    .iter()
                    .filter(|c| usize::from(c.plant) == rank)
                    .collect();
                let shown = layer.zones.get(zone).cloned().unwrap_or_default();
                let same = shown.len() == cohorts.len()
                    && shown
                        .iter()
                        .zip(&cohorts)
                        .all(|(s, c)| (s.0, s.1) == (c.id, c.count));
                if same && same_removed && !moved {
                    for ((.., slot), c) in shown.iter().zip(&cohorts) {
                        layer.wanted[*slot] = look_of(kind, c);
                    }
                    layer.moving |= !shown.is_empty();
                    continue;
                }
                // Une génération est née ou partie, ou une plante a été enlevée.
                let mut next = Vec::with_capacity(cohorts.len());
                for c in &cohorts {
                    let look = look_of(kind, c);
                    let kept = shown.iter().find(|s| (s.0, s.1) == (c.id, c.count));
                    let slot = if let Some((.., slot)) = kept {
                        layer.wanted[*slot] = look;
                        layer.moving = true;
                        Some(*slot)
                    } else {
                        layer.slot(look)
                    };
                    if let Some(slot) = slot {
                        next.push((c.id, c.count, slot));
                    }
                }
                for old in &shown {
                    if !next.iter().any(|n| n.2 == old.2) {
                        layer.free.push(old.2);
                    }
                }
                let old = std::mem::take(&mut layer.burnt);
                for (key, slot) in old {
                    if key.0 == *zone && !state.charred.iter().any(|b| b.0 == key.1) {
                        layer.free.push(slot);
                    } else {
                        layer.burnt.insert(key, slot);
                    }
                }
                let mut plants = Vec::new();
                for &(id, count, slot) in &next {
                    let charred: BTreeSet<u32> = (state.charred.iter())
                        .filter(|b| b.0 == id)
                        .map(|b| b.1)
                        .collect();
                    let trunks = if charred.is_empty() {
                        None
                    } else if let Some(slot) = layer.burnt.get(&(*zone, id)) {
                        Some(*slot)
                    } else {
                        // Un tronc nu et noir, à la taille de l'arbre le jour du feu.
                        let look = FieldLook {
                            present: 1.0,
                            leaves: 0.0,
                            fresh: 0.0,
                            bloom: 0.0,
                            fruit: 0.0,
                            charred: 1.0,
                            ..layer.wanted[slot]
                        };
                        let slot = layer.slot(look);
                        layer.burnt.extend(slot.map(|s| ((*zone, id), s)));
                        slot
                    };
                    let places = Places::new(planting, *zone as usize, rank as u8, id, count);
                    let gone: BTreeSet<u32> = state
                        .removed
                        .iter()
                        .filter(|r| r.0 == id)
                        .map(|r| r.1)
                        .collect();
                    plants.extend(places.iter().filter_map(|p| {
                        let look = if charred.contains(&p.index) {
                            trunks?
                        } else if gone.contains(&p.index) {
                            return None;
                        } else {
                            slot
                        };
                        Some(ScatterInstance {
                            position: ground.at(p.at)?,
                            yaw: p.yaw,
                            scale: p.size,
                            look: look as u32,
                            rank: p.rank,
                        })
                    }));
                }
                if let Some(massive) = host.massive() {
                    layer.sow(massive, *zone, plants);
                }
                layer.zones.insert(*zone, next);
            }
            if let Some(look) = self.litter.as_mut().and_then(|l| {
                l.moving = true;
                l.wanted.get_mut(*zone as usize)
            }) {
                // La neige recouvre les feuilles tombées.
                look.present = (state.litter * 1.6).min(1.0) * (1.0 - state.snow);
            }
            self.seen.insert(*zone, text.clone());
        }
        Ok(())
    }

    /// Envoie les aspects qui bougent.
    fn show(&mut self, host: &mut impl FieldHost, dt: Option<f32>) {
        for layer in self.layers.iter_mut().chain(&mut self.litter) {
            if !layer.moving {
                continue;
            }
            layer.blend(dt);
            if let Some(massive) = host.massive() {
                for field in &layer.fields {
                    massive.set_looks(*field, layer.shown.clone());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use se_render::OffscreenRenderer;

    use super::*;

    /// En jeu, les champs arrivent peu à peu ; une image isolée les a tous.
    #[test]
    fn fields_arrive_over_a_few_frames_and_share_their_models() {
        let Ok(mut host) = OffscreenRenderer::new(32, 32) else {
            assert!(std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1"));
            return;
        };
        let mut world = World::new();
        for i in 0..6 {
            let planting: Planting = serde_json::from_value(serde_json::json!({
                "area": [60.0, 60.0],
                "plants": [{ "species": "oak", "density": 0.01 }],
            }))
            .expect("plantation");
            let at = Transform3d {
                translation: Vec3::new(i as f32 * 200.0, 0.0, 0.0),
                ..Transform3d::default()
            };
            world.spawn((planting, PlantView::default(), at));
        }
        let mut plants = PlantsView::default();
        let mut turns = 0;
        loop {
            let before = plants.drawn.len();
            plants
                .sync(&mut world, &mut host, Some(0.016))
                .expect("champs");
            assert!(plants.drawn.len() > before, "rien créé à cette image");
            turns += 1;
            if !plants.loading() {
                break;
            }
        }
        assert_eq!(plants.drawn.len(), 6);
        // Le premier chêne se prépare seul : plus long que le temps d'une image.
        assert!(turns > 1, "{turns}");
        // Chêne et feuilles mortes.
        assert_eq!(plants.models.len(), 2);
        assert_eq!(plants.models[&("oak", true)].len(), VARIANTS as usize);

        let mut isolated = PlantsView::default();
        isolated.sync(&mut world, &mut host, None).expect("champs");
        assert_eq!((isolated.drawn.len(), isolated.loading()), (6, false));

        // Une machine si lente que le temps est passé dès le départ : un champ par image quand même,
        // sinon le chargement ne finirait jamais.
        let mut slow = PlantsView::default();
        for done in 1..=6 {
            slow.sync_within(&mut world, &mut host, Some(0.016), Duration::ZERO)
                .expect("champs");
            assert_eq!((slow.drawn.len(), slow.loading()), (done, done < 6));
        }

        world.clear_entities();
        plants
            .sync(&mut world, &mut host, Some(0.016))
            .expect("champs");
        assert!(plants.models.is_empty());
    }
}
