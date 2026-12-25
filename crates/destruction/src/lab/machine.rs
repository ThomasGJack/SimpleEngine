//! Machine d'essai posée dans la scène : une éprouvette que l'on tire, écrase, plie ou frappe
//! jusqu'à la casse, et la courbe qui se trace à côté.
//!
//! Le composant [`TestBench`] ne garde que l'essai demandé et son avancement. Serveur et clients
//! refont la même courbe ([`super::run`]) ; quand l'éprouvette rompt, ses morceaux sont un
//! [`Rubble`] comme les autres.

use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::{DVec3, Vec3};
use se_command::{EntityId, entity_by_id};
use se_core::FixedStep;
use se_ecs::{ComponentRegistry, RealMaterial, Transform3d};
use se_physics::{Collider3d, ColliderShape3d};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::{Report, TestRequest, Trial, dice};
use crate::authoring::{Draft, Plan, json_of, library, place_of, within};
use crate::components::{Anchors, Cut, Rubble, RubbleShards};

/// Hauteur (m) du plateau de la machine.
const BED: f32 = 0.8;
/// Hauteur (m) des appuis ou des mors.
const SEAT: f32 = 0.1;
/// Ticks entre deux avancées : la courbe est lissée à l'écran, et le réseau n'envoie que cela.
const EVERY: u64 = 3;

/// Machine d'essai.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct TestBench {
    /// Essai.
    pub test: TestRequest,
    /// Avancement le long de la courbe (0 : éprouvette neuve, 1 : fini).
    pub progress: f32,
    /// L'essai avance.
    pub running: bool,
    /// Durée d'un essai (s).
    pub duration: f32,
}

impl Default for TestBench {
    fn default() -> Self {
        Self {
            test: TestRequest::default(),
            progress: 0.0,
            running: false,
            duration: 8.0,
        }
    }
}

/// Place des pièces de la machine, depuis le sol sous son milieu, face vers +Z.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layout {
    /// Dessus du plateau.
    pub bed: f32,
    /// Demi-écart entre les deux colonnes.
    pub half_width: f32,
    /// Hauteur des colonnes.
    pub top: f32,
    /// Centre de l'éprouvette.
    pub center: Vec3,
    /// Demi-tailles de l'éprouvette.
    pub half: Vec3,
    /// L'éprouvette est debout (traction, compression).
    pub upright: bool,
}

impl Layout {
    /// Machine à la taille de l'éprouvette `[longueur, largeur, hauteur]`.
    #[must_use]
    pub fn new(trial: Trial, [span, width, height]: [f64; 3]) -> Self {
        let [span, width, height] = [span as f32, width as f32, height as f32];
        let upright = matches!(trial, Trial::Tension | Trial::Compression);
        let half = if upright {
            0.5 * Vec3::new(height, span, width)
        } else {
            // Elle dépasse un peu de ses appuis.
            0.5 * Vec3::new(1.12 * span, height, width)
        };
        let center = Vec3::new(0.0, BED + SEAT + half.y, 0.0);
        Self {
            bed: BED,
            half_width: (half.x + 0.08).max(0.22),
            top: center.y + half.y + 0.45,
            center,
            half,
            upright,
        }
    }

    /// Demi-profondeur du bâti.
    #[must_use]
    pub fn half_depth(&self) -> f32 {
        (self.half.z + 0.08).max(0.2)
    }

    /// Boîtes solides du bâti : centre et demi-tailles.
    #[must_use]
    pub fn boxes(&self) -> Vec<(Vec3, Vec3)> {
        let wide = self.half_width + 0.12;
        let post = Vec3::new(0.04, 0.5 * (self.top - self.bed), 0.05);
        let at = Vec3::new(self.half_width + 0.05, self.bed + post.y, 0.0);
        vec![
            (
                Vec3::new(0.0, 0.5 * self.bed, 0.0),
                Vec3::new(wide, 0.5 * self.bed, self.half_depth()),
            ),
            (at, post),
            (at * Vec3::new(-1.0, 1.0, 1.0), post),
            (
                Vec3::new(0.0, self.top + 0.06, 0.0),
                Vec3::new(wide, 0.06, 0.08),
            ),
        ]
    }
}

/// Avancement où l'éprouvette se sépare ; `None` : elle plie, se tasse ou reste tenue.
#[must_use]
pub fn parts_at(report: &Report, test: &TestRequest) -> Option<f32> {
    let stays = report.laminated || report.family == "metal" || test.rebar.unwrap_or(0.0) > 0.0;
    if !report.broken || stays {
        return None;
    }
    if report.trial == Trial::Impact {
        return Some(0.5);
    }
    let peak = report.curve.iter().fold(0.0_f64, |m, p| m.max(p[1]));
    let top = report.curve.iter().position(|p| p[1] >= peak)?;
    // Une machine lente voit tomber la force avant que les morceaux se quittent.
    let gone = report.curve[top..].iter().position(|p| p[1] < 0.05 * peak);
    Some(gone.map_or(1.0, |i| moment(report, top + i)))
}

/// Avancement où la machine passe par le point `index` de la courbe : elle avance à vitesse
/// constante.
#[must_use]
pub fn moment(report: &Report, index: usize) -> f32 {
    let end = report.curve.last().map_or(0.0, |p| p[0]).max(1e-12);
    report.curve.get(index).map_or(1.0, |p| (p[0] / end) as f32)
}

/// Point de la courbe à l'avancement `progress` : course (mm), force (N), part fissurée.
#[must_use]
pub fn point_at(report: &Report, progress: f32) -> [f64; 3] {
    let Some(end) = report.curve.last() else {
        return [0.0; 3];
    };
    if progress >= 1.0 {
        return *end;
    }
    let far = f64::from(progress.max(0.0)) * end[0];
    let i = report.curve.partition_point(|p| p[0] < far);
    let (Some(a), Some(b)) = (report.curve.get(i.saturating_sub(1)), report.curve.get(i)) else {
        return *end;
    };
    let t = (far - a[0]) / (b[0] - a[0]).max(1e-12);
    [0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * t.clamp(0.0, 1.0))
}

/// Machine à poser, à régler ou à relancer.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct BenchRequest {
    /// Machine existante.
    pub id: Option<EntityId>,
    /// Objet de la scène à essayer : sa matière et sa taille sont recopiées, il reste intact.
    pub of: Option<EntityId>,
    /// Nom affiché dans la hiérarchie.
    pub name: Option<String>,
    /// Milieu du dessous (m), à la création.
    pub position: Option<[f64; 3]>,
    /// Rotation autour de la verticale (degrés), à la création.
    pub yaw: Option<f32>,
    /// Durée de l'essai (s).
    pub duration: Option<f32>,
    /// Lance l'essai (défaut) ou l'arrête.
    pub run: Option<bool>,
    /// Avancement imposé (0 à 1).
    pub progress: Option<f32>,
    /// Matière.
    pub material: Option<String>,
    /// Essai.
    pub trial: Option<Trial>,
    /// Longueur entre appuis, largeur, hauteur (m).
    pub size: Option<[f64; 3]>,
    /// Entaille (m).
    pub notch: Option<f64>,
    /// Armatures, en part de la section.
    pub rebar: Option<f64>,
    /// Angle entre l'effort et les fibres du bois (degrés).
    pub grain: Option<f64>,
    /// Masse lancée (kg).
    pub mass: Option<f64>,
    /// Sa vitesse (m/s).
    pub speed: Option<f64>,
}

impl BenchRequest {
    /// Complète `test` avec ce qui est demandé.
    fn apply(&self, world: &mut World, test: &mut TestRequest) -> Result<(), String> {
        if let Some(id) = self.of {
            let (material, size) = matter_of(world, id)?;
            test.material = material;
            test.size = Some(size);
        }
        if let Some(material) = &self.material {
            if self.of.is_none() && *material != test.material {
                // Une autre matière a son éprouvette habituelle.
                test.size = None;
                test.rebar = None;
                test.grain = None;
            }
            test.material.clone_from(material);
        }
        if let Some(trial) = self.trial {
            if trial != test.trial && self.of.is_none() {
                test.size = None;
            }
            test.trial = trial;
        }
        test.size = self.size.or(test.size);
        test.notch = self.notch.or(test.notch);
        test.rebar = self.rebar.or(test.rebar);
        test.grain = self.grain.or(test.grain);
        test.mass = self.mass.or(test.mass);
        test.speed = self.speed.or(test.speed);
        Ok(())
    }

    /// Essai demandé, sans machine.
    ///
    /// # Errors
    /// Objet introuvable ou sans matière.
    pub fn test(&self, world: &mut World) -> Result<TestRequest, String> {
        let mut test = TestRequest::default();
        self.apply(world, &mut test)?;
        Ok(test)
    }
}

/// Matière d'un objet de la scène, et sa taille : longueur, largeur, hauteur.
fn matter_of(world: &mut World, id: EntityId) -> Result<(String, [f64; 3]), String> {
    let entity = entity_by_id(world, id).map_err(|e| e.to_string())?;
    let material = world
        .get::<RealMaterial>(entity)
        .map(|m| m.material.clone())
        .ok_or_else(|| {
            format!("l'entité {id} n'a pas de matière réelle : matter_apply lui en donne une")
        })?;
    let scale = world
        .get::<Transform3d>(entity)
        .map_or(Vec3::ONE, |t| t.scale);
    let shape = match (world.get::<Collider3d>(entity), world.get::<Rubble>(entity)) {
        (_, Some(r)) => r.shape.clone(),
        (Some(c), _) => c.shape.scaled(scale),
        _ => {
            return Err(format!(
                "l'entité {id} n'a pas de « Collider3d » : sa taille est inconnue"
            ));
        }
    };
    let mut size = (2.0 * shape.half_size()).to_array().map(f64::from);
    size.sort_by(|a, b| b.total_cmp(a));
    Ok((material, size))
}

/// Prépare une machine d'essai : création, réglage ou nouvel essai. Renvoie aussi le résultat.
///
/// # Errors
/// Matière ou dimension impossible, entité qui n'est pas une machine, avec le remède.
pub fn bench_command(
    world: &mut World,
    registry: &ComponentRegistry,
    request: &BenchRequest,
) -> Result<(Plan, Report), String> {
    let library = library(world)?;
    let mut draft = Draft::open(world, registry, request.id)?;
    let mut bench = match draft.entity {
        Some(e) => world.get::<TestBench>(e).cloned().ok_or_else(|| {
            format!(
                "l'entité {} n'est pas une machine d'essai : test_bench sans « id » en pose une, \
                 « of » essaie la matière d'un objet",
                draft.id
            )
        })?,
        None => TestBench::default(),
    };
    request.apply(world, &mut bench.test)?;
    let report = super::run(&library, &bench.test)?;
    if let Some(duration) = request.duration {
        bench.duration = within("duration", duration, 0.5, 600.0)?;
    }
    if request.progress.is_some() || request.run != Some(false) || draft.entity.is_none() {
        // Une éprouvette neuve.
        bench.progress = within("progress", request.progress.unwrap_or(0.0), 0.0, 1.0)?;
        draft.drop(&["Rubble", "RubbleShards"]);
    }
    bench.running = request.run.unwrap_or(request.progress.is_none());
    if draft.entity.is_none() {
        let at = request.position.map_or(Ok(DVec3::ZERO), place_of)?;
        let mut place = Transform3d::at(at);
        place.rotation.y = within("yaw", request.yaw.unwrap_or(0.0), -3600.0, 3600.0)?;
        draft.set("Name", json!("Machine d'essai"));
        draft.set("Transform3d", json_of(&place)?);
        draft.set("Material3d", json!({}));
    } else if request.position.is_some() || request.yaw.is_some() {
        return Err(
            "« position » et « yaw » ne servent qu'à la création : déplacer la machine avec \
             set_component sur « Transform3d »"
                .to_owned(),
        );
    }
    if let Some(name) = &request.name {
        draft.set("Name", json!(name));
    }
    let frame = Layout::new(report.trial, report.size);
    let parts: Vec<_> = frame
        .boxes()
        .into_iter()
        .map(|(at, half)| json!({ "shape": { "box": { "half_extents": half } }, "offset": at }))
        .collect();
    draft.set(
        "Collider3d",
        json!({ "shape": { "compound": { "parts": parts } } }),
    );
    draft.matter(registry, &library, &report.material, None)?;
    draft.set("TestBench", json_of(&bench)?);
    let summary = format!(
        "machine d'essai {} : {} sur « {} »",
        draft.id,
        report.trial.label(),
        report.material
    );
    Ok((draft.finish(summary), report))
}

/// Système exclusif : fait avancer les machines en marche et sépare les éprouvettes rompues.
pub fn bench_step(world: &mut World) {
    let mut query = world.query::<(Entity, &TestBench)>();
    let now = world.get_resource::<se_core::Tick>().map_or(0, |t| t.0);
    if !now.is_multiple_of(EVERY) {
        return;
    }
    let running: Vec<Entity> = query
        .iter(world)
        .filter(|(_, b)| b.running)
        .map(|(e, _)| e)
        .collect();
    if running.is_empty() {
        return;
    }
    let dt = world.get_resource::<FixedStep>().map_or(0.05, |s| s.0) * EVERY as f32;
    let Ok(library) = library(world) else {
        return;
    };
    for entity in running {
        let Some(bench) = world.get::<TestBench>(entity).cloned() else {
            continue;
        };
        // La courbe n'est refaite qu'aux instants utiles : au départ de chaque essai.
        let known = world.get::<BenchReport>(entity);
        let report = match known.filter(|r| r.test == bench.test) {
            Some(r) => r.clone(),
            None => {
                let Ok(report) = super::run(&library, &bench.test) else {
                    if let Some(mut b) = world.get_mut::<TestBench>(entity) {
                        b.running = false;
                    }
                    continue;
                };
                let fresh = BenchReport {
                    test: bench.test.clone(),
                    report: std::sync::Arc::new(report),
                };
                world.entity_mut(entity).insert(fresh.clone());
                fresh
            }
        };
        let next = (bench.progress + dt / bench.duration.max(0.1)).min(1.0);
        if let Some(mut b) = world.get_mut::<TestBench>(entity) {
            b.progress = next;
            b.running = next < 1.0;
        }
        let parts = parts_at(&report.report, &bench.test);
        if parts.is_some_and(|at| next >= at) && world.get::<Rubble>(entity).is_none() {
            part(world, entity, &report.report);
        }
    }
}

/// Résultat gardé par le serveur le temps d'un essai (jamais enregistré : il se recalcule).
#[derive(Component, Debug, Clone)]
struct BenchReport {
    test: TestRequest,
    report: std::sync::Arc<Report>,
}

/// Remplace l'éprouvette par ses morceaux.
fn part(world: &mut World, entity: Entity, report: &Report) {
    let frame = Layout::new(report.trial, report.size);
    let size = 2.0 * frame.half;
    let (cut, pieces) = match report.pieces_per_square {
        Some(count) => {
            // Le plus petit côté est l'épaisseur du verre.
            let face = f64::from(size.element_product() / size.min_element());
            let all = count * face / (dice::COUNTING_SQUARE * dice::COUNTING_SQUARE);
            (
                Cut::Dice(count.clamp(1.0, 5000.0) as u16),
                all.clamp(8.0, 200.0) as u16,
            )
        }
        None => {
            let cut = Cut::of_family(&report.family, [1; 3]);
            let pieces = match cut {
                Cut::Radial => 24,
                Cut::Splinters => 12,
                _ => 16,
            };
            (cut, pieces)
        }
    };
    // Côté tendu, au milieu : la fissure est partie de là.
    let origin = if frame.upright {
        Vec3::ZERO
    } else {
        Vec3::new(0.0, -frame.half.y, 0.0)
    };
    let rubble = Rubble {
        shape: ColliderShape3d::Box {
            half_extents: frame.half,
        },
        offset: frame.center,
        pieces,
        origin: origin.to_array(),
        seed: 7,
        shell: None,
        anchors: Anchors::None,
        strength: 1.0,
        joint: None,
        density: report.density as f32,
        friction: 0.6,
        broken_at: world.get_resource::<se_core::Tick>().map_or(0, |t| t.0),
        tint: [1.0; 4],
        model: None,
        movable: false,
        cut,
        grain: None,
        rebar: 0.0,
    };
    world
        .entity_mut(entity)
        .insert((rubble, RubbleShards::default()));
    crate::step::let_go(world, entity);
}
