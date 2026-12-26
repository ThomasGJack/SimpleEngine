//! Phase 188 : banc de sol à l'écran. Le bac, le pied ou la roue, et les grains.
//!
//! Un banc qui tourne calcule ses grains en direct sur la carte graphique ([`SoilLive`]). Un banc
//! arrêté sur un instant, une capture ou une coulée sans fin montrent les grains du calcul exact
//! (`se_grains::bench`), celui des mesures.

use std::collections::HashMap;

use anyhow::Result;
use glam::{DVec3, Mat4, Quat, Vec2, Vec3};
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{SoilBench, SoilKind, SoilTrial, Transform3d};
use se_grains::Shape;
use se_grains::bench::{Asked, Recording, SoilTest, ask, shown_time};
use se_render::grains::GrainView;
use se_render::{GpuContext, ModelData, ModelId, ModelInstance, Renderer3d};

use crate::loose_view::{PATCH, sample};
use crate::soil_live::{SLOWEST, SoilLive, starts};

/// Épaisseur des parois du bac (m), et ce qui dépasse de la matière.
const WALL: f32 = 0.012;
const RIM: f32 = 0.02;
/// Volume dessiné d'un grain, rapporté au vrai : une couche fine ne laisse pas voir le bac.
const FULL: f32 = 1.6;
/// Zones de grains de ce module, pour ne pas prendre celles du joueur.
const KEYS: u64 = 0x5e18_8000_0000_0000;

/// Ce qu'un banc montre en ce moment.
struct Shown {
    test: SoilTest,
    /// Image montrée et orientation : tant qu'elles ne changent pas, rien n'est renvoyé.
    drawn: Option<(Option<usize>, Quat)>,
    /// Essai en cours sur la carte graphique.
    live: Option<SoilLive>,
    key: u64,
}

/// Modèles communs à tous les bancs d'un moteur de rendu.
struct Parts {
    /// Cube et cylindre d'un mètre.
    tray: ModelId,
    shoe: ModelId,
    leg: ModelId,
    tyre: ModelId,
    rim: ModelId,
    soils: [ModelId; 3],
}

/// Bancs dessinés (ressource non-`Send` du monde côté client).
#[derive(Default)]
pub struct SoilBenchView {
    /// Par moteur de rendu : un modèle appartient à un moteur précis.
    parts: HashMap<usize, Parts>,
    shown: HashMap<(usize, Entity), Shown>,
    next: u64,
    /// Par moteur de rendu : instant de l'image d'avant et part de l'avance permise.
    paces: HashMap<usize, (f64, f32)>,
}

/// Image trop longue (s) : les essais en direct ralentissent.
const SLOW: f64 = 0.035;

/// Ajoute à l'image les bancs de sol de `world`, à l'instant `clock`. Les instances sont mesurées
/// depuis `origin`.
pub(crate) fn draw(
    world: &mut World,
    gpu: &GpuContext,
    renderer: &mut Renderer3d,
    (clock, origin): (f64, DVec3),
    capture: bool,
    out: &mut Vec<ModelInstance>,
) {
    let mut query = world.query::<(Entity, &SoilBench, &Transform3d)>();
    let benches: Vec<(Entity, SoilBench, Transform3d)> =
        query.iter(world).map(|(e, b, t)| (e, *b, *t)).collect();
    let known = world.remove_non_send::<SoilBenchView>();
    if benches.is_empty() && known.is_none() {
        return;
    }
    let mut view = known.unwrap_or_default();
    let owner = std::ptr::from_ref::<Renderer3d>(renderer) as usize;
    let gone: Vec<(usize, Entity)> = (view.shown.keys())
        .filter(|(o, e)| *o == owner && !benches.iter().any(|b| b.0 == *e))
        .copied()
        .collect();
    for id in gone {
        if let Some(old) = view.shown.remove(&id) {
            renderer.drop_grains(old.key);
        }
    }
    let (before, pace) = view.paces.entry(owner).or_insert((clock, 1.0));
    match clock - *before {
        spent if spent > SLOW => *pace = (*pace * 0.7).max(SLOWEST),
        spent if spent > 0.0 => *pace = (*pace * 1.05).min(1.0),
        _ => {}
    }
    *before = clock;
    let pace = *pace;
    for (entity, bench, place) in benches {
        let id = (owner, entity);
        let now = (clock, origin, capture, pace);
        if let Err(e) = view.show(gpu, renderer, id, &bench, &place, now, out) {
            eprintln!("[rendu] banc de sol : {e:#}");
        }
    }
    world.insert_non_send(view);
}

impl SoilBenchView {
    /// Le GPU a été perdu (phase 120) : tout se recrée.
    pub fn gpu_lost(&mut self) {
        self.parts.clear();
        self.shown.clear();
        self.paces.clear();
    }

    fn parts(&mut self, gpu: &GpuContext, renderer: &mut Renderer3d, owner: usize) -> Result<()> {
        let stale = |p: &Parts| p.soils[2].0 as usize >= renderer.model_count();
        if self.parts.get(&owner).is_some_and(stale) {
            // Un autre moteur de rendu, au même endroit de la mémoire.
            self.gpu_lost();
        }
        if self.parts.contains_key(&owner) {
            return Ok(());
        }
        let mut load = |data: ModelData| renderer.load_dynamic_model(gpu, &data, None);
        let rod = |color| ModelData::cylinder(1.0, 1.0, 40, color);
        let parts = Parts {
            tray: load(ModelData::cube(1.0, [0.16, 0.17, 0.19, 1.0]))?,
            shoe: load(ModelData::cube(1.0, [0.09, 0.05, 0.03, 1.0]))?,
            leg: load(rod([0.05, 0.08, 0.16, 1.0]))?,
            tyre: load(rod([0.015, 0.015, 0.016, 1.0]))?,
            rim: load(rod([0.45, 0.46, 0.48, 1.0]))?,
            soils: [
                load(sample(SoilKind::Sand)?)?,
                load(sample(SoilKind::Snow)?)?,
                load(sample(SoilKind::Mud)?)?,
            ],
        };
        self.parts.insert(owner, parts);
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn show(
        &mut self,
        gpu: &GpuContext,
        renderer: &mut Renderer3d,
        id: (usize, Entity),
        bench: &SoilBench,
        place: &Transform3d,
        (clock, origin, capture, pace): (f64, DVec3, bool, f32),
        out: &mut Vec<ModelInstance>,
    ) -> Result<()> {
        // Un réglage impossible est expliqué par l'inspecteur et les outils.
        let Ok(test) = SoilTest::of(bench) else {
            return Ok(());
        };
        self.parts(gpu, renderer, id.0)?;
        let known = self.shown.remove(&id);
        let mut shown = known.filter(|s| s.test == test).unwrap_or_else(|| {
            self.next += 1;
            Shown {
                test,
                drawn: None,
                live: None,
                key: KEYS | self.next,
            }
        });
        let Some(parts) = self.parts.get(&id.0) else {
            return Ok(());
        };
        let middle = (place.position() - origin).as_vec3();
        let mut turn = Quat::from_rotation_y(place.rotation.y.to_radians());
        let size = test.size();
        let mut middle = middle + Vec3::Y * WALL;
        if test.trial == SoilTrial::Slope {
            // Son bas reste au-dessus du sol.
            middle.y += 0.5 * size.x * test.slope.to_radians().sin();
            turn *= Quat::from_rotation_z(-test.slope.to_radians());
        }
        let base = Mat4::from_rotation_translation(turn, middle);
        tray(parts, base, size, test.trial, out);
        let time = shown_time(bench, &test, clock);
        let view = |corner: Vec3| GrainView {
            corner,
            look: parts.soils[bench.soil as usize],
            uv: Vec2::ZERO,
            patch: PATCH,
            relief: 0.6,
        };
        let running = bench.at.is_none() && !capture && SoilLive::can(&test);
        if running {
            // Un cylindre n'attend aucun calcul ; un pied et une roue suivent leur descente mesurée.
            let guide = match test.trial {
                SoilTrial::Cylinder => None,
                _ => match ask(test) {
                    Asked::Ready(recording) => Some(recording),
                    Asked::Working(_) => None,
                },
            };
            let mut again = shown.live.is_none();
            if let Some(live) = &mut shown.live {
                let led = live.guide().is_none() && guide.is_some();
                if led || (live.ended() && time < live.time() - 0.05) {
                    // Tour suivant, ou descente enfin connue : les mêmes grains reviennent à leur
                    // place, sans rien recréer.
                    again = live.time() > 0.0 && !renderer.rewind_grains(gpu, shown.key);
                    live.rewind(guide.clone());
                }
            }
            if again || shown.drawn.is_none_or(|d| d.1 != turn) {
                renderer.drop_grains(shown.key);
                self.next += 1;
                shown.key = KEYS | self.next;
                shown.live = Some(SoilLive::new(test, turn, guide));
                shown.drawn = Some((None, turn));
            }
        } else if shown.live.take().is_some() {
            renderer.drop_grains(shown.key);
            shown.drawn = None;
        }
        if let Some(live) = &mut shown.live {
            if let Some(guide) = live.guide() {
                solids(parts, base, guide, guide.frame_index(live.time()), out);
            }
            let setup = live.setup();
            let look = view(middle - live.middle());
            // Une machine lente finit l'essai commencé avant de suivre le tour suivant.
            let late = time < live.time() - 0.05;
            live.set_pace(pace);
            let frame = live.advance(if late { test.seconds() } else { time });
            if !renderer.advance_grains(gpu, shown.key, setup, &look, &frame) {
                // Programmes de calcul encore en préparation : l'essai partira avec eux.
                *live = SoilLive::new(test, turn, live.guide().cloned());
            } else if live.loaded() {
                renderer.remember_grains(gpu, shown.key);
            }
        } else {
            let recording = match ask(test) {
                Asked::Ready(recording) => Some(recording),
                Asked::Working(_) => None,
            };
            let frame = recording.as_ref().map(|r| r.frame_index(time));
            if let (Some(recording), Some(frame)) = (&recording, frame) {
                solids(parts, base, recording, frame, out);
            }
            let now = Some((frame, turn));
            let places = (shown.drawn != now).then(|| {
                let mut places = match (&recording, frame) {
                    (Some(recording), Some(frame)) => (recording.frames.get(frame))
                        .map(|f| recording.places(f))
                        .unwrap_or_default(),
                    // En attendant le calcul, la matière au départ.
                    _ => starts(&test),
                };
                places.iter_mut().for_each(|p| *p = turn * *p);
                places
            });
            shown.drawn = now;
            let volume = FULL * test.cell().powi(3) / se_grains::PER_CELL;
            renderer.place_grains(gpu, shown.key, volume, &view(middle), places.as_deref());
        }
        self.shown.insert(id, shown);
        Ok(())
    }
}

/// Le bac : un fond, et des parois basses autour d'une couche.
fn tray(parts: &Parts, base: Mat4, size: Vec3, trial: SoilTrial, out: &mut Vec<ModelInstance>) {
    let mut slab = |at: Vec3, size: Vec3| {
        let local = Mat4::from_scale_rotation_translation(size, Quat::IDENTITY, at);
        out.push(ModelInstance::new(parts.tray, base * local));
    };
    let wide = Vec3::new(size.x + 2.0 * WALL, WALL, size.z + 2.0 * WALL);
    slab(Vec3::NEG_Y * 0.5 * WALL, wide);
    if matches!(trial, SoilTrial::Cylinder | SoilTrial::Slope) {
        return;
    }
    let high = size.y + RIM;
    for side in [-1.0, 1.0] {
        let x = side * 0.5 * (size.x + WALL);
        slab(Vec3::new(x, 0.5 * high, 0.0), Vec3::new(WALL, high, wide.z));
        let z = side * 0.5 * (size.z + WALL);
        slab(Vec3::new(0.0, 0.5 * high, z), Vec3::new(wide.x, high, WALL));
    }
}

/// Le pied ou la roue, à l'image `frame`.
fn solids(
    parts: &Parts,
    base: Mat4,
    recording: &Recording,
    frame: usize,
    out: &mut Vec<ModelInstance>,
) {
    let Some(frame) = recording.frames.get(frame) else {
        return;
    };
    let mut add = |model, at: Vec3, turn: Quat, size: Vec3| {
        let local = Mat4::from_scale_rotation_translation(size, turn, at);
        out.push(ModelInstance::new(model, base * local));
    };
    for (i, (shape, (at, turn))) in recording.shapes.iter().zip(&frame.solids).enumerate() {
        match shape {
            Shape::Block(half, _) => {
                add(parts.shoe, *at, *turn, *half * 2.0);
                if i == 0 {
                    // Le bas de la jambe, au-dessus du talon.
                    let ankle = *at + *turn * Vec3::new(-0.035, half.y + 0.16, 0.0);
                    add(parts.leg, ankle, *turn, Vec3::new(0.048, 0.36, 0.048));
                }
            }
            Shape::Wheel(radius, half) => {
                // Un cylindre se dresse sur Y ; l'axe de la roue suit X.
                let turn = *turn * Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
                let tyre = Vec3::new(*radius, 2.0 * half, *radius);
                add(parts.tyre, *at, turn, tyre);
                let rim = Vec3::new(0.62 * radius, 2.0 * half + 0.006, 0.62 * radius);
                add(parts.rim, *at, turn, rim);
                // Une barre pour la voir tourner.
                let bar = Vec3::new(1.1 * radius, 2.0 * half + 0.014, 0.05);
                add(parts.tray, *at, turn, bar);
            }
            Shape::Ball(_) | Shape::Capsule(..) => {}
        }
    }
}
