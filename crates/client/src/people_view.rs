//! Phase 193 : peau, yeux et cheveux des personnages. Chaque personnage, créé hier ou
//! aujourd'hui, prend l'aspect que dit sa [`Figure`], ou à défaut ses pièces et ses couleurs.
//!
//! Les mèches poussent à côté du jeu ([`PeopleSystem`]) : fines pour les têtes proches, plus
//! larges ensuite, partagées entre les personnages lointains. En attendant, la pièce « cheveux »
//! du catalogue reste à l'écran.

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};

use glam::{DVec3, Mat4, Quat, Vec3};
use se_character::{Character, Figure, PartDraw, parse_hex, srgb_to_linear};
use se_ecs::entity::Entity;
use se_living::strands::{Cut, Style};
use se_living::{eye, skin};
use se_render::{
    GpuContext, HairModel, InstanceList, LivingLook, ModelData, ModelId, ModelInstance, Renderer3d,
};

use crate::character_view::CharacterSlot;

/// En deçà (m), une tête a ses mèches les plus fines ; au-delà de [`FAR`], des mèches partagées.
const NEAR: f32 = 3.0;
const FAR: f32 = 10.0;
/// Marge (part de la distance) avant de changer de finesse dans l'autre sens.
const HOLD: f32 = 1.15;
/// Chevelures gardées par finesse ; au-delà, la moins récente laisse sa place.
const KEPT: [usize; 3] = [6, 24, 48];
/// Images pendant lesquelles une chevelure qui a servi n'est pas remplacée.
const REST: u64 = 90;
/// Chevelures qui poussent en même temps à côté du jeu.
const GROWING: usize = 2;
/// Point autour duquel les longueurs se balancent (repère du personnage, m).
const NAPE: Vec3 = Vec3::new(0.0, 1.62, -0.03);
/// Raideur (1/s²) et frottement (1/s) du balancement : un pendule de 25 cm, vite amorti.
const SWING: (f32, f32) = (39.0, 5.0);
/// Plus grand écart des pointes (m).
const REACH: f32 = 0.11;

/// Coiffure et barbe d'un personnage, et la tête où elles poussent.
#[derive(Debug, Clone, PartialEq)]
pub struct Hairdo {
    /// Tête, et dossier des assets où la chercher. Le fichier n'est cherché sur le disque que
    /// lorsqu'une chevelure pousse, pas à chaque image.
    pub head: String,
    /// Voir [`Self::head`].
    pub root: PathBuf,
    /// Traits du visage : la peau du crâne suit.
    pub morphs: BTreeMap<String, f32>,
    /// Cheveux.
    pub hair: Option<Style>,
    /// Barbe.
    pub beard: Option<Style>,
}

fn linear(hex: &str) -> Option<[f32; 3]> {
    parse_hex(hex).ok().map(|c| c.map(srgb_to_linear))
}

/// Graine propre au personnage : la même à chaque partie.
fn seed_of(character: &Character) -> u64 {
    let mut h = DefaultHasher::new();
    character.name.hash(&mut h);
    character.parts.hash(&mut h);
    character.colors.hash(&mut h);
    h.finish()
}

/// Clarté du plus sombre des iris bruns : même très foncé, un iris reste plus clair que sa pupille.
const DARKEST_IRIS: f32 = 0.05;

/// Pigments d'un iris de couleur `color` : moins vifs qu'un aplat de cette couleur, et sombres,
/// puisque la couleur choisie est celle de l'œil éclairé.
fn iris_of(color: [f32; 3]) -> [f32; 3] {
    let [r, g, b] = color;
    let grey = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let lit = 0.75f32.max(DARKEST_IRIS / grey.max(1e-3));
    color.map(|c| (grey + (c - grey) * 0.65) * lit)
}

/// Aspect de la peau, des yeux et des cheveux.
#[must_use]
pub fn look(character: &Character, figure: Option<&Figure>) -> LivingLook {
    let color = |key: &str| character.colors.get(key).and_then(|c| linear(c));
    let tint = skin::plausible(color("peau").unwrap_or([0.55, 0.32, 0.22]));
    let hair = color("cheveux").unwrap_or([0.045, 0.02, 0.01]);
    let iris = color("yeux").map_or([0.09, 0.045, 0.02], iris_of);
    let mut out = LivingLook {
        irises: [iris; 2],
        seed: (seed_of(character) % 997) as f32,
        rooted: f32::from(u8::from(character.parts.contains_key("cheveux"))),
        ..LivingLook::default().with_skin(tint).with_hair(hair)
    };
    let Some(f) = figure else {
        return out;
    };
    let paint = |hex: &Option<String>, much: f32| {
        let c = hex.as_deref().and_then(linear);
        c.map_or([0.0; 4], |[r, g, b]| [r, g, b, much])
    };
    out.oil = f.skin.gras;
    out.sweat = f.skin.sueur;
    out.pores = f.skin.pores;
    out.wrinkles = f.skin.rides;
    out.freckles = f.skin.rousseur;
    out.redness = f.skin.rougeurs;
    out.lips = paint(&f.skin.maquillage.levres, 0.6);
    out.lids = paint(&f.skin.maquillage.paupieres, 0.7);
    out.liner = f.skin.maquillage.eyeliner;
    out.blush = f.skin.maquillage.blush;
    if let Some(left) = f.eyes.iris_gauche.as_deref().and_then(linear) {
        out.irises[1] = iris_of(left);
    }
    out.wetness = f.eyes.humidite;
    out.whiteness = f.teeth.blancheur;
    out.bloodshot = ((f.age as f32 - 40.0) / 120.0).clamp(0.0, 0.4);
    out.rooted = match f.hair.style.as_str() {
        "chauve" => 0.0,
        "rase" => 0.75,
        _ => 1.0,
    };
    out.shaved = match f.hair.barbe.as_str() {
        "courte" | "longue" => 1.0,
        // Un homme rasé garde l'ombre de sa barbe.
        _ if f.age >= 16 => ((0.4 - f.feminite) * 1.2).clamp(0.0, 0.4),
        _ => 0.0,
    };
    out
}

/// Coiffure du personnage fait des pièces `parts` ; `None` : sa tête n'est pas une pièce connue du
/// catalogue.
#[must_use]
pub fn hairdo(
    parts: &[PartDraw],
    character: &Character,
    figure: Option<&Figure>,
    asset_root: &Path,
) -> Option<Hairdo> {
    let head = parts.iter().find(|p| p.slot == "tete")?;
    let base = Style {
        cut: Cut::Short,
        length: 0.05,
        curl: 0.0,
        density: 0.5,
        hat: character.parts.contains_key("chapeau"),
        seed: seed_of(character),
    };
    let (hair, beard) = match figure {
        Some(f) => (figure_hair(f, base), figure_beard(f, base)),
        None => {
            let part = character.parts.get("cheveux").map(String::as_str);
            let style = match part {
                Some("cheveux_courts") => Some((Cut::Short, 0.05)),
                Some("cheveux_longs") => Some((Cut::Long, 0.32)),
                Some("cheveux_herisses") => Some((Cut::Spiky, 0.07)),
                Some("cheveux_chignon") => Some((Cut::Bun, 0.3)),
                _ => None,
            };
            let hair = style.map(|(cut, length)| Style {
                cut,
                length,
                ..base
            });
            (hair, None)
        }
    };
    (hair.is_some() || beard.is_some()).then(|| Hairdo {
        head: head.model.clone(),
        root: asset_root.to_path_buf(),
        // La bouche bouge en parlant : la barbe pousse sur le visage au repos.
        morphs: (head.morphs.iter())
            .filter(|(name, w)| **w != 0.0 && !se_character::MOUTH_MORPHS.contains(&name.as_str()))
            .map(|(name, w)| (name.clone(), *w))
            .collect(),
        hair,
        beard,
    })
}

fn figure_hair(f: &Figure, base: Style) -> Option<Style> {
    let cut = match f.hair.style.as_str() {
        "chauve" | "rase" => return None,
        "mi_long" | "long" => Cut::Long,
        "boucle" => Cut::Curly,
        "afro" => Cut::Afro,
        "chignon" => Cut::Bun,
        "queue" => Cut::Ponytail,
        "herisse" => Cut::Spiky,
        _ => Cut::Short,
    };
    let least = match cut {
        Cut::Bun | Cut::Ponytail => 0.26,
        _ => 0.02,
    };
    // Une boule crépue compte sa longueur tendue : à l'œil, elle en fait la moitié.
    let shown = if cut == Cut::Afro { 0.5 } else { 1.0 };
    Some(Style {
        cut,
        length: (f.hair.longueur * shown).max(least),
        curl: f.hair.boucles,
        density: f.hair.densite,
        ..base
    })
}

fn figure_beard(f: &Figure, base: Style) -> Option<Style> {
    let (cut, length) = match f.hair.barbe.as_str() {
        "courte" => (Cut::Beard, 0.008),
        "longue" => (Cut::Beard, 0.07),
        "moustache" => (Cut::Moustache, 0.016),
        "bouc" => (Cut::Goatee, 0.028),
        _ => return None,
    };
    Some(Style {
        cut,
        length,
        curl: (0.15 + f.hair.boucles * 0.6).min(0.9),
        density: 0.7,
        hat: false,
        ..base
    })
}

/// Diamètre de la pupille (mm) pour une luminance `light` (cd/m²) ; `chosen` : réglage de la
/// `Figure`, 0,5 au naturel.
#[must_use]
pub fn pupil(light: f32, age: f32, chosen: f32) -> f32 {
    let own = eye::pupil_diameter_mm(light, eye::SCENE_FIELD_DEG2, 2, age);
    (own + (chosen - 0.5) * 3.0).clamp(1.5, 8.5)
}

/// Même chevelure pour deux personnages.
type Key = (PathBuf, u64, u8);

fn key_of(hairdo: &Hairdo, style: &Style, tier: u8) -> Key {
    let mut h = DefaultHasher::new();
    let mut put = |v: f32, step: f32| ((v / step).round() as i32).hash(&mut h);
    if tier < 2 {
        for w in hairdo.morphs.values() {
            put(*w, 0.02);
        }
    }
    let (length, curl) = if tier < 2 {
        (0.002, 0.02)
    } else {
        (0.06, 0.34)
    };
    put(style.length, length);
    put(style.curl, curl);
    put(style.density, if tier < 2 { 0.05 } else { 0.5 });
    (style.cut, style.hat).hash(&mut h);
    if tier < 2 {
        style.seed.hash(&mut h);
        for name in hairdo.morphs.keys() {
            name.hash(&mut h);
        }
    }
    (hairdo.root.join(&hairdo.head), h.finish(), tier)
}

enum Made {
    /// Pousse à côté du jeu.
    Growing,
    /// Cette tête n'a pas de racines.
    Nothing,
    Ready {
        model: ModelId,
        used: u64,
    },
}

/// Balancement des longueurs.
#[derive(Debug, Clone, Copy)]
struct Swing {
    offset: Vec3,
    speed: Vec3,
    place: DVec3,
    moving: Vec3,
    at: f64,
}

type Heads = Arc<Mutex<HashMap<PathBuf, Option<Arc<ModelData>>>>>;

/// Ce dont dépend l'aspect des personnages d'une image.
pub struct Around<'a> {
    /// Œil qui regarde ; `None` : toutes les têtes sont proches.
    pub eye: Option<Vec3>,
    /// Point du monde d'où sont mesurées les instances.
    pub origin: DVec3,
    /// Instant affiché (s).
    pub instant: f64,
    /// Vent.
    pub wind: Option<&'a se_wind::WindField>,
    /// Attendre que les cheveux aient poussé (image isolée).
    pub wait: bool,
}

/// Chevelures chargées et leur balancement (ressource non-`Send` du monde, côté client).
#[derive(Default)]
pub struct PeopleSystem {
    heads: Heads,
    /// Les modèles appartiennent à un moteur 3D précis.
    made: HashMap<(usize, Key), Made>,
    free: HashMap<usize, Vec<ModelId>>,
    jobs: Option<Jobs>,
    growing: usize,
    swings: HashMap<Entity, Swing>,
    pupils: HashMap<Entity, (f32, f64)>,
    tiers: HashMap<Entity, u8>,
    image: u64,
}

type Grown = ((usize, Key), Option<HairModel>);

struct Jobs {
    send: mpsc::Sender<Grown>,
    grown: mpsc::Receiver<Grown>,
}

fn grow(heads: &Heads, hairdo: &Hairdo, style: &Style, tier: u8) -> Option<HairModel> {
    let place = hairdo.root.join(&hairdo.head);
    let known = heads.lock().ok()?.get(&place).cloned();
    let head = match known {
        Some(head) => head,
        None => {
            let head = ModelData::from_glb_file(se_core::asset_path(&hairdo.root, &hairdo.head))
                .ok()
                .map(Arc::new);
            (heads.lock().ok()?).insert(place, head.clone());
            head
        }
    }?;
    let names = head.morph_names();
    let weights: Vec<f32> = names
        .iter()
        .map(|n| hairdo.morphs.get(n).copied().unwrap_or(0.0))
        .collect();
    HairModel::new(&head.frozen(&[], &weights), style, tier, true)
}

impl PeopleSystem {
    /// Le GPU a été perdu : les chevelures repoussent.
    pub fn gpu_lost(&mut self) {
        self.made.clear();
        self.free.clear();
        self.jobs = None;
        self.growing = 0;
    }

    /// Chevelures prêtes et en train de pousser (tests, réglages).
    #[must_use]
    pub fn counts(&self) -> (usize, usize) {
        let ready = |m: &&Made| matches!(m, Made::Ready { .. });
        (self.made.values().filter(ready).count(), self.growing)
    }

    /// Écart (m) entre les pointes des longueurs d'un personnage et leur place au repos : vent,
    /// marche et arrêts. `None` : il n'a pas de mèches à l'écran.
    #[must_use]
    pub fn sway(&self, entity: Entity) -> Option<Vec3> {
        self.swings.get(&entity).map(|s| s.offset)
    }

    /// Range un modèle qui a poussé, à la place d'un ancien qui ne sert plus s'il y en a trop.
    fn store(
        &mut self,
        (gpu, renderer): (&GpuContext, &mut Renderer3d),
        id: (usize, Key),
        hair: Option<HairModel>,
    ) {
        let Some(hair) = hair else {
            self.made.insert(id, Made::Nothing);
            return;
        };
        let (owner, tier) = (id.0, id.1.2);
        let mut same: Vec<(u64, (usize, Key), ModelId)> = (self.made.iter())
            .filter(|((o, k), _)| *o == owner && k.2 == tier)
            .filter_map(|(k, m)| match m {
                Made::Ready { model, used } => Some((*used, k.clone(), *model)),
                _ => None,
            })
            .collect();
        if same.len() >= KEPT[usize::from(tier.min(2))] {
            same.sort_by_key(|s| s.0);
            if let Some((used, old, model)) = same.into_iter().next()
                && used + REST < self.image
            {
                self.made.remove(&old);
                self.free.entry(owner).or_default().push(model);
            }
        }
        let slot = self.free.get_mut(&owner).and_then(Vec::pop);
        let made = match renderer.load_hair(gpu, &hair, slot) {
            Ok(model) => Made::Ready {
                model,
                used: self.image,
            },
            Err(e) => {
                eprintln!("[cheveux] {e}");
                Made::Nothing
            }
        };
        self.made.insert(id, made);
    }

    /// Modèle de `style`, ou celui d'une autre finesse en attendant.
    fn model(
        &mut self,
        (gpu, renderer): (&GpuContext, &mut Renderer3d),
        hairdo: &Hairdo,
        style: &Style,
        (tier, wait): (u8, bool),
    ) -> Option<ModelId> {
        let owner = std::ptr::from_ref::<Renderer3d>(renderer) as usize;
        let count = renderer.model_count();
        let id = (owner, key_of(hairdo, style, tier));
        let lost = matches!(self.made.get(&id), Some(Made::Ready { model, .. }) if model.0 as usize >= count);
        if lost {
            self.made.remove(&id);
        }
        if let Entry::Vacant(empty) = self.made.entry(id.clone()) {
            if wait {
                let hair = grow(&self.heads, hairdo, style, tier);
                self.store((gpu, renderer), id.clone(), hair);
            } else if self.growing < GROWING {
                empty.insert(Made::Growing);
                self.growing += 1;
                let jobs = self.jobs.get_or_insert_with(|| {
                    let (send, grown) = mpsc::channel();
                    Jobs { send, grown }
                });
                let send = jobs.send.clone();
                let (heads, hairdo, style) = (self.heads.clone(), hairdo.clone(), *style);
                let job = id.clone();
                // Sans fil libre, la coiffure reste « en pousse » : la finesse déjà prête est montrée.
                let _ = se_core::beside::spawn("coiffure", move || {
                    let hair = grow(&heads, &hairdo, &style, tier);
                    let _ = send.send((job, hair));
                });
            }
        }
        let image = self.image;
        let mut ready = |tier: u8| match self.made.get_mut(&(owner, key_of(hairdo, style, tier))) {
            Some(Made::Ready { model, used }) => {
                *used = image;
                Some(*model)
            }
            _ => None,
        };
        ready(tier).or_else(|| (0..3).rev().find_map(ready))
    }

    /// Finesse des mèches d'une tête à `distance` mètres.
    fn tier(&mut self, entity: Option<Entity>, distance: f32) -> u8 {
        let old = entity.and_then(|e| self.tiers.get(&e).copied());
        let pick = |scale: f32| match distance * scale {
            d if d < NEAR => 0,
            d if d < FAR => 1,
            _ => 2,
        };
        // Les seuils s'écartent du côté de la finesse actuelle.
        let tier = match old {
            Some(old) if pick(HOLD) >= old && pick(1.0 / HOLD) <= old => old,
            _ => pick(1.0),
        };
        if let Some(e) = entity {
            self.tiers.insert(e, tier);
        }
        tier
    }

    /// Donne leurs mèches aux personnages (après `resolve_characters`, qui a posé leurs os).
    /// Ajoute les barbes à `instances` (`entities` dit à qui elles sont) et les os des longueurs à `palette`.
    pub fn dress(
        &mut self,
        (gpu, renderer): (&GpuContext, &mut Renderer3d),
        slots: &[CharacterSlot],
        (instances, entities): (&mut InstanceList, &mut Vec<Entity>),
        palette: &mut Vec<Mat4>,
        around: &Around<'_>,
    ) {
        self.image += 1;
        let grown: Vec<Grown> = (self.jobs.iter())
            .flat_map(|j| j.grown.try_iter().take(1))
            .collect();
        for (id, hair) in grown {
            self.growing = self.growing.saturating_sub(1);
            self.store((gpu, &mut *renderer), id, hair);
        }
        let mut seen = HashSet::new();
        for slot in slots {
            let Some(hairdo) = &slot.hairdo else {
                continue;
            };
            let Some(body) = instances.get(slot.first) else {
                continue;
            };
            let (body, head_joint) = (*body, head_index(renderer, body.model));
            let head = (body.joints)
                .zip(head_joint)
                .and_then(|([start, count], j)| {
                    (j < count as usize).then(|| palette.get(start as usize + j).copied())?
                })
                .unwrap_or(Mat4::IDENTITY);
            let place = (body.transform * head).transform_point3(NAPE);
            let distance = around.eye.map_or(0.0, |eye| eye.distance(place));
            let tier = self.tier(slot.entity, distance);
            if let Some(e) = slot.entity {
                seen.insert(e);
            }
            let tip = self.tip(slot.entity, (&body.transform, &head), around);
            let start = palette.len() as u32;
            palette.extend([head, tip]);
            let mut worn = |style: &Style| {
                let model =
                    self.model((gpu, &mut *renderer), hairdo, style, (tier, around.wait))?;
                Some(ModelInstance {
                    tint: [1.0; 4],
                    living: body.living,
                    joints: Some([start, 2]),
                    ..ModelInstance::new(model, body.transform)
                })
            };
            let own = slot.parts.iter().position(|p| p.slot == "cheveux");
            // Un tissu posé à la main sur les cheveux garde le dernier mot.
            let cloth = slot.cloth.as_ref().is_some_and(|c| c.garment == "cheveux");
            if let Some(hair) = hairdo.hair.as_ref().filter(|_| !cloth).and_then(&mut worn) {
                match own.and_then(|k| instances.get_mut(slot.first + k)) {
                    Some(cap) => *cap = hair,
                    None => instances.push(hair),
                }
            }
            if let Some(beard) = hairdo.beard.as_ref().and_then(&mut worn) {
                instances.push(beard);
            }
            entities.resize(instances.len(), slot.entity.unwrap_or(Entity::PLACEHOLDER));
        }
        self.swings.retain(|e, _| seen.contains(e));
        self.tiers.retain(|e, _| seen.contains(e));
    }

    /// Os des pointes : elles pendent vers le bas, traînent derrière la tête et suivent le vent.
    fn tip(
        &mut self,
        entity: Option<Entity>,
        (body, head): (&Mat4, &Mat4),
        around: &Around<'_>,
    ) -> Mat4 {
        let whole = *body * *head;
        let (scale, turn, _) = whole.to_scale_rotation_translation();
        let nape = whole.transform_point3(NAPE);
        // Une tête penchée garde ses longueurs à la verticale, sans les plier en deux.
        let hang =
            Quat::from_rotation_arc((turn * Vec3::NEG_Y).normalize_or(Vec3::NEG_Y), Vec3::NEG_Y);
        let (axis, angle) = hang.to_axis_angle();
        let hang = Quat::from_axis_angle(axis, (angle * 0.75).min(0.9));
        let place = nape.as_dvec3() + around.origin;
        let wind = around.wind.map_or(Vec3::ZERO, |w| w.at(place.as_vec3()));
        let speed = wind.length();
        let flutter = 1.0 + 0.25 * (around.instant * 7.3 + place.x * 3.1).sin() as f32;
        let push = wind.normalize_or_zero() * (0.0016 * speed * speed * flutter).min(REACH);
        let offset = match entity {
            Some(e) => self.swing(e, place, push, around.instant),
            None => push,
        };
        let tip = Mat4::from_translation(nape + offset)
            * Mat4::from_scale_rotation_translation(scale, hang * turn, Vec3::ZERO)
            * Mat4::from_translation(-NAPE);
        body.inverse() * tip
    }

    fn swing(&mut self, entity: Entity, place: DVec3, push: Vec3, now: f64) -> Vec3 {
        let still = Swing {
            offset: push,
            speed: Vec3::ZERO,
            place,
            moving: Vec3::ZERO,
            at: now,
        };
        let s = self.swings.entry(entity).or_insert(still);
        let dt = (now - s.at) as f32;
        // La même image, ou l'état d'avant : rien n'a bougé.
        if (-0.2..=1e-5).contains(&dt) {
            return s.offset;
        }
        let moving = ((place - s.place) / f64::from(dt)).as_vec3();
        if !(0.0..0.3).contains(&dt) || moving.length() > 60.0 {
            *s = still;
            return s.offset;
        }
        let drag = (moving - s.moving) / dt;
        // Marcher contre l'air couche aussi les longueurs vers l'arrière.
        let target = (push - moving * 0.006).clamp_length_max(REACH);
        let steps = (dt / 0.01).ceil().max(1.0);
        let h = dt / steps;
        for _ in 0..steps as u32 {
            let pull = (target - s.offset) * SWING.0 - s.speed * SWING.1;
            s.speed += (pull - drag.clamp_length_max(25.0)) * h;
            s.offset = (s.offset + s.speed * h).clamp_length_max(REACH);
        }
        (s.place, s.moving, s.at) = (place, moving, now);
        s.offset
    }

    /// Pupilles : chaque œil suit la lumière qu'il reçoit. `light` : luminance (cd/m²) devant
    /// un visage placé en un point du monde, tourné vers une direction.
    pub fn adapt(
        &mut self,
        slots: &[CharacterSlot],
        instances: &[ModelInstance],
        looks: &mut [LivingLook],
        (instant, eye): (f64, Option<Vec3>),
        light: &dyn Fn(Vec3, Vec3, Entity) -> f32,
    ) {
        let mut seen = HashSet::new();
        for slot in slots {
            let (Some(entity), Some(instance)) = (slot.entity, instances.get(slot.first)) else {
                continue;
            };
            let Some(look) = instance.living.and_then(|i| looks.get_mut(i as usize)) else {
                continue;
            };
            match &slot.face {
                Some(face) => crate::face_view::paint(&face.pose(instant), look),
                None => look.mouth = mouth_gap(slot),
            }
            let place = instance.transform.w_axis.truncate();
            if eye.is_some_and(|e| e.distance(place) > FAR) {
                continue;
            }
            seen.insert(entity);
            let at = instance
                .transform
                .transform_point3(Vec3::new(0.0, 1.667, 0.1));
            let ahead = instance
                .transform
                .transform_vector3(Vec3::Z)
                .normalize_or(Vec3::Z);
            let target = pupil(light(at, ahead, entity), slot.age, slot.pupil);
            let (size, last) = self.pupils.entry(entity).or_insert((target, instant));
            *size = eye::pupil_follow(*size, target, (instant - *last).max(0.0) as f32);
            *last = instant;
            look.pupil = *size * 0.5;
        }
        self.pupils.retain(|e, _| seen.contains(e));
    }
}

/// Ouverture de la bouche (0 à 1) d'un visage au repos, réglée dans ses traits.
fn mouth_gap(slot: &CharacterSlot) -> f32 {
    let of = |name: &str| {
        let posed = slot
            .parts
            .iter()
            .filter_map(|p| p.morphs.get(name).copied());
        posed.fold(0.0, f32::max)
    };
    of("bouche_ouverte")
        .max(0.5 * of("levres_etirees"))
        .clamp(0.0, 1.0)
}

/// Lumière qu'un visage a devant lui, sans attendre le GPU.
pub struct FaceLight<'a> {
    /// Soleil ou lune.
    pub sun: se_render::DirectionalLight,
    /// Lampes.
    pub lamps: &'a [se_render::PointLight],
    /// Point du monde d'où sont mesurées les positions.
    pub origin: DVec3,
    /// Murs et toits qui font de l'ombre.
    pub physics: Option<&'a se_physics::Physics3d>,
}

impl FaceLight<'_> {
    /// Part du soleil que renvoie ce qui entoure le visage, et part du ciel dans la lumière du
    /// jour.
    const AROUND: f32 = 0.25;
    const SKY: f32 = 0.18;

    /// Luminance moyenne (cd/m²) devant un visage placé en `at`, tourné vers `ahead`.
    #[must_use]
    pub fn luminance(&self, at: Vec3, ahead: Vec3, entity: Entity) -> f32 {
        use std::f32::consts::PI;
        let luma = |c: Vec3| c.dot(Vec3::new(0.2126, 0.7152, 0.0722));
        let sun = luma(self.sun.color) * self.sun.intensity * se_render::LUX_PER_UNIT;
        let toward = -self.sun.direction.normalize_or(Vec3::NEG_Y);
        let hidden = |dir: Vec3, far: f32| {
            self.physics.is_some_and(|p| {
                let ray = se_physics::RayQuery3d {
                    origin: at,
                    dir,
                    max_distance: far,
                };
                let filter = se_physics::QueryFilter3d {
                    exclude: Some(entity),
                    origin: self.origin,
                    ..se_physics::QueryFilter3d::fixed()
                };
                p.cast_ray(&ray, &filter).is_some()
            })
        };
        let shade = toward.y <= 0.0 || hidden(toward, 200.0);
        let roof = hidden(Vec3::Y, 60.0);
        let ground = if shade { 0.0 } else { sun * toward.y };
        // Sous un toit, le ciel n'entre que par les ouvertures.
        let sky = sun * toward.y.max(0.0) * Self::SKY * if roof { 0.03 } else { 1.0 };
        let own = luma(self.sun.ambient) * se_render::CANDELA_PER_UNIT;
        let mut received = (ground + sky) * Self::AROUND + sky * 0.5;
        // Face au soleil, le ciel qui l'entoure éblouit.
        if !shade {
            received += sun * 0.12 * ahead.dot(toward).max(0.0);
        }
        for lamp in self.lamps {
            let to = lamp.position - at;
            let d2 = to.length_squared();
            if d2 < lamp.range * lamp.range {
                let candela = luma(lamp.color) * lamp.intensity * se_render::CANDELA_PER_UNIT;
                let front = 0.35 + 0.65 * ahead.dot(to.normalize_or(ahead)).max(0.0);
                received += candela * front / d2.max(0.04);
            }
        }
        (received / PI + own).max(0.01)
    }
}

/// Place de l'os « tete » dans la palette du modèle `body`.
fn head_index(renderer: &Renderer3d, body: ModelId) -> Option<usize> {
    let skeleton = renderer.skeleton(body)?;
    let joints = skeleton.skins.iter().flat_map(|s| &s.joints);
    let mut names = joints.map(|j| skeleton.nodes.get(*j).map(|n| n.name.as_str()));
    names.position(|n| n == Some("tete"))
}

/// Teinte « #rrggbb » d'une peau de `melanine` et de `sang` donnés (parts du volume, 0 à 0,5 et
/// 0 à 0,12).
#[must_use]
pub fn tone_hex(melanine: f32, sang: f32) -> String {
    se_character::to_hex(skin::tone(melanine, sang))
}
