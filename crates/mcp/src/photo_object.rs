//! Phase 216 : une photo devient un objet du jeu.
//!
//! - `photo_object` lance le travail dans un fil à part et rend la main ;
//! - `photo_object_status` suit l'avancement ; à la fin, l'objet est écrit (modèle, niveaux de
//!   détail, prefab, fiche), posé dans la scène et montré par une capture. Une seule annulation
//!   retire le tout ;
//! - `photo_models` : les modèles facultatifs, téléchargés seulement sur demande.
//!
//! L'état vit dans une ressource du monde ([`PhotoJobs`]), partagée avec l'éditeur, qui appelle
//! [`finish_photo_object`] à chaque image. Les photos ne quittent jamais la machine.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use glam::Vec3;
use se_command::prefab::{change_prefab, link_commands};
use se_command::{Command, EntityId, IdAllocator, assign_ids};
use se_core::{PREFAB_VERSION, PrefabEntity, PrefabFile};
use se_ecs::SerializedComponents;
use se_ecs::prelude::Resource;
use se_ecs::world::World;
use se_gen::{GeneratedManifest, GeneratedModel, LodFile, MANIFEST_FILE, PhotoOrigin, check_name};
use se_matter::Library;
use se_photo::PhotoError;
use se_photo::fetch::{Model, Store};
use se_photo::maker::{Ask, Made, make, scale_from_text};
use se_photo::skin::mesh::Mesh;
use se_physics::{Collider3d, ColliderShape3d, FitKind, fit_shape};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, arg_str, confirmed, json_text};
use crate::generation::GENERATED_DIR;
use crate::tools::object;
use crate::{Permission, ToolContent, ToolContext, ToolDef, ToolHints};

/// Triangles du modèle le plus fin, sauf budget plus petit du guide de style.
const TRIANGLES: usize = 6000;
/// Au-delà, un joueur ne porte pas l'objet dans ses bras.
const HEAVY: f64 = 30.0;
const WIDE: f32 = 1.3;
/// Matières qui se brisent ; les autres se cabossent ou se déchirent.
const BRITTLE: [&str; 5] = ["glass", "ceramic", "stone", "concrete", "wood"];

/// Dossier des modèles d'IA, commun à tous les projets de la machine.
#[derive(Resource, Debug, Clone)]
pub struct PhotoModels(pub Store);

impl Default for PhotoModels {
    fn default() -> Self {
        Self(Store::new(se_platform::paths::user_data_dir(
            "modeles-photo",
        )))
    }
}

/// Objet calculé, prêt à être écrit et posé par le fil principal.
struct Ready {
    name: String,
    at: Vec3,
    files: Vec<(String, Vec<u8>)>,
    entry: GeneratedModel,
    components: SerializedComponents,
    report: Value,
    size: Vec3,
}

enum Work {
    Idle,
    Running,
    Ready(Box<Ready>),
    Placed {
        report: Value,
        id: u64,
        look: [Vec3; 2],
    },
    Fetched(String),
    Failed(String),
}

struct Job {
    work: Work,
    what: String,
    step: String,
    part: f32,
    since: Instant,
    stop: bool,
    seq: u64,
}

/// Travail en cours ou dernier travail (ressource du monde, partagée avec le fil de calcul).
#[derive(Resource, Clone)]
pub struct PhotoJobs(Arc<Mutex<Job>>);

impl Default for PhotoJobs {
    fn default() -> Self {
        Self(Arc::new(Mutex::new(Job {
            work: Work::Idle,
            what: String::new(),
            step: String::new(),
            part: 0.0,
            since: Instant::now(),
            stop: false,
            seq: 0,
        })))
    }
}

/// Ce que l'éditeur montre du travail.
#[derive(Debug, Clone, PartialEq)]
pub enum PhotoState {
    /// Rien.
    Idle,
    /// En cours : étape et avancement (0 à 1).
    Running {
        /// Étape, en clair.
        step: String,
        /// Avancement.
        part: f32,
    },
    /// Terminé : résumé, notes, entité posée.
    Done {
        /// Numéro du travail, pour n'annoncer la fin qu'une fois.
        seq: u64,
        /// Résumé.
        summary: String,
        /// Ce qu'il faut savoir.
        notes: Vec<String>,
        /// Objet posé.
        id: Option<u64>,
    },
    /// Raté ou arrêté.
    Failed {
        /// Numéro du travail.
        seq: u64,
        /// Ce qu'il faut refaire.
        error: String,
    },
}

impl PhotoJobs {
    fn with<T>(&self, f: impl FnOnce(&mut Job) -> T) -> T {
        f(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// État affichable.
    #[must_use]
    pub fn state(&self) -> PhotoState {
        self.with(|j| match &j.work {
            Work::Idle => PhotoState::Idle,
            Work::Running => PhotoState::Running {
                step: j.step.clone(),
                part: j.part,
            },
            Work::Ready(_) => PhotoState::Running {
                step: "pose dans la scène".into(),
                part: 1.0,
            },
            Work::Placed { report, id, .. } => PhotoState::Done {
                seq: j.seq,
                summary: report["summary"].as_str().unwrap_or_default().to_owned(),
                notes: serde_json::from_value(report["notes"].clone()).unwrap_or_default(),
                id: Some(*id),
            },
            Work::Fetched(summary) => PhotoState::Done {
                seq: j.seq,
                summary: summary.clone(),
                notes: Vec::new(),
                id: None,
            },
            Work::Failed(error) => PhotoState::Failed {
                seq: j.seq,
                error: error.clone(),
            },
        })
    }

    /// Demande l'arrêt du travail en cours.
    pub fn cancel(&self) {
        self.with(|j| j.stop = true);
    }

    /// Lance `run` dans un fil, si rien ne tourne.
    fn start(
        &self,
        what: &str,
        run: impl FnOnce(&mut dyn FnMut(&str, f32) -> bool) -> Result<Work, String> + Send + 'static,
    ) -> Result<(), String> {
        self.with(|j| {
            if matches!(j.work, Work::Running | Work::Ready(_)) {
                return Err(format!(
                    "« {} » est en cours ({}) : suivre ou arrêter avec photo_object_status",
                    j.what, j.step
                ));
            }
            *j = Job {
                work: Work::Running,
                what: what.to_owned(),
                step: "préparation".into(),
                part: 0.0,
                since: Instant::now(),
                stop: false,
                seq: j.seq + 1,
            };
            Ok(())
        })?;
        let jobs = self.clone();
        let spawned = std::thread::Builder::new()
            .name("se-photo".to_owned())
            .spawn(move || {
                let mut tick = |step: &str, part: f32| {
                    jobs.with(|j| {
                        step.clone_into(&mut j.step);
                        j.part = part;
                        !j.stop
                    })
                };
                let work = run(&mut tick).unwrap_or_else(Work::Failed);
                jobs.with(|j| j.work = work);
            });
        spawned.map(|_| ()).map_err(|e| {
            let error = format!("fil de calcul impossible à créer : {e}");
            self.with(|j| j.work = Work::Failed(error.clone()));
            error
        })
    }
}

pub(crate) fn defs() -> Vec<ToolDef> {
    vec![
        ToolDef {
            name: "photo_object",
            description: "Une ou plusieurs photos d'un objet réel → objet du jeu prêt à jouer, posé dans la scène : forme complète, vraie taille, matière reconnue, poids, texture sans la lumière de la pièce, niveaux de détail, collisions, son, casse, prise en main. Une photo : la forme est devinée (la part inventée est dite). 8 à 40 photos prises tout autour (20 conseillées : deux tours, plus quatre d'en haut) : la forme est mesurée. Taille : `size`, ou une feuille A4 posée à plat à côté de l'objet. Tout est calculé sur la machine, rien n'est envoyé. Rend la main tout de suite : suivre avec photo_object_status. Demande des modèles facultatifs : voir photo_models. Une seule annulation retire tout.",
            schema: object(
                json!({
                    "photos": { "type": ["array", "string"], "items": { "type": "string" }, "description": "Fichiers JPEG ou PNG, ou un dossier : chemin relatif aux assets, ou complet sur cette machine. Un détourage corrigé à la main se pose à côté : vase.jpg, vase.masque.png (blanc sur l'objet)" },
                    "name": { "type": "string", "description": "Nom de l'objet (lettres, chiffres, _ et -)" },
                    "size": { "type": "string", "description": "Taille réelle dite simplement : « 80 cm de haut », « 1,2 m de large », « 80 cm » (plus grand côté), « feuille A4 » ou « pièce de 1 euro » posée à côté. Absente : feuille A4 si elle est là, sinon taille courante d'un tel objet" },
                    "material": { "type": "string", "description": "Matière, si celle reconnue n'est pas la bonne (« chêne », « acier »… voir matter_list)" },
                    "hollow": { "type": "boolean", "description": "Récipient ouvert (bol, pot) ; absent : d'après l'objet reconnu" },
                    "at": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3, "description": "Où poser l'objet : milieu de son dessous, en mètres" },
                    "moves": { "type": "boolean", "description": "true (défaut) : il tombe et se pousse ; false : décor fixe" },
                    "triangles": { "type": "integer", "minimum": 200, "maximum": 50000, "description": "Budget du modèle le plus fin ; défaut : celui du guide de style" },
                    "confirm": { "type": "boolean", "description": "true pour remplacer un objet du même nom" }
                }),
                &["photos", "name"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "photo_object_status",
            description: "Avancement de photo_object ou d'un téléchargement de photo_models. Une fois fini : l'objet posé (id, prefab), ses mesures, sa matière, son poids, la part devinée, les avertissements (personne, marque, œuvre) et une capture. `cancel: true` arrête.",
            schema: object(json!({ "cancel": { "type": "boolean" } }), &[]),
            permission: Permission::Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "photo_models",
            description: "Modèles d'IA facultatifs des photos : présents ou non, taille, licence, à quoi ils servent. `download` en télécharge (depuis leur site d'origine, avec reprise et vérification ; demander d'abord à l'utilisateur, c'est jusqu'à 2,2 Go) ; `remove` libère la place. Suivre avec photo_object_status.",
            schema: object(
                json!({
                    "download": { "type": "array", "items": { "type": "string", "enum": ["detourage", "matiere", "forme"] } },
                    "remove": { "type": "array", "items": { "type": "string", "enum": ["detourage", "matiere", "forme"] } }
                }),
                &[],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::OVERWRITE.online(),
        },
    ]
}

fn is_photo(path: &Path) -> bool {
    !path.to_string_lossy().ends_with(MASK)
        && path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| ["jpg", "jpeg", "png"].contains(&e.to_ascii_lowercase().as_str()))
}

/// Fin du nom d'un détourage fait à la main, à côté de sa photo : `vase.jpg`, `vase.masque.png`.
const MASK: &str = ".masque.png";

/// Détourage posé à côté d'une photo.
fn mask_of(photo: &Path) -> PathBuf {
    let stem = photo.file_stem().unwrap_or_default().to_string_lossy();
    photo.with_file_name(format!("{stem}{MASK}"))
}

/// Fichiers demandés ; un dossier donne toutes ses photos, par nom.
fn photo_files(assets: &Path, args: &Map<String, Value>) -> Result<Vec<PathBuf>, String> {
    let asked: Vec<String> = match args.get("photos") {
        Some(Value::String(s)) => vec![s.clone()],
        Some(v) => serde_json::from_value(v.clone())
            .map_err(|_| "« photos » : liste de chemins attendue".to_owned())?,
        None => return Err("« photos » manquant : une photo, une liste ou un dossier".to_owned()),
    };
    let mut out = Vec::new();
    for one in asked {
        // Un chemin complet remplace le dossier des assets.
        let path = assets.join(&one);
        if path.is_dir() {
            let list = std::fs::read_dir(&path).map_err(|e| format!("dossier « {one} » : {e}"))?;
            let mut inside: Vec<PathBuf> = list
                .flatten()
                .map(|e| e.path())
                .filter(|p| is_photo(p))
                .collect();
            if inside.is_empty() {
                return Err(format!(
                    "aucune photo JPEG ou PNG dans le dossier « {one} »"
                ));
            }
            inside.sort();
            out.append(&mut inside);
        } else if !is_photo(&path) {
            return Err(format!(
                "« {one} » : photo JPEG ou PNG attendue (un iPhone peut enregistrer en JPEG : \
                 Réglages, Appareil photo, Formats, « Le plus compatible » ; d'une vidéo, exporter \
                 une vingtaine d'images)"
            ));
        } else if path.is_file() {
            out.push(path);
        } else {
            return Err(format!("photo « {one} » introuvable"));
        }
    }
    Ok(out)
}

fn model_of(name: &str) -> Result<Model, String> {
    Model::ALL
        .into_iter()
        .find(|m| m.id() == name)
        .ok_or_else(|| {
            format!(
                "modèle « {name} » inconnu ; existants : {}",
                Model::ALL.map(Model::id).join(", ")
            )
        })
}

fn models_arg(args: &Map<String, Value>, key: &str) -> Result<Vec<Model>, String> {
    let names: Vec<String> = match args.get(key) {
        None | Some(Value::Null) => Vec::new(),
        Some(v) => serde_json::from_value(v.clone())
            .map_err(|_| format!("« {key} » : liste de noms attendue"))?,
    };
    names.iter().map(|n| model_of(n)).collect()
}

/// Lance le téléchargement de modèles (bouton de l'éditeur et outil `photo_models`).
///
/// # Errors
/// Un autre travail tourne.
pub fn fetch_photo_models(world: &mut World, models: Vec<Model>) -> Result<(), String> {
    let store = world.get_resource_or_init::<PhotoModels>().0.clone();
    let jobs = world.get_resource_or_init::<PhotoJobs>().clone();
    jobs.start("téléchargement des modèles", move |tick| {
        let total: u64 = models.iter().map(|m| m.bytes()).sum();
        let mut before = 0;
        for model in &models {
            store
                .fetch(*model, &mut |done| {
                    let done = before + done;
                    tick(
                        &format!(
                            "téléchargement : {} Mo sur {}",
                            done / 1_000_000,
                            total / 1_000_000
                        ),
                        done as f32 / total.max(1) as f32,
                    )
                })
                .map_err(|e| e.to_string())?;
            before += model.bytes();
        }
        Ok(Work::Fetched(format!(
            "modèles téléchargés et vérifiés : {}",
            models.iter().map(|m| m.id()).collect::<Vec<_>>().join(", ")
        )))
    })
}

/// Modèle à écrire.
fn glb(name: &str, mesh: Mesh, png: Vec<u8>, looks: (f32, f32)) -> Vec<u8> {
    se_gen::write_glb(&se_gen::Model {
        name: name.to_owned(),
        parts: vec![se_gen::Part {
            name: name.to_owned(),
            mesh: se_gen::Mesh {
                positions: mesh.positions,
                normals: mesh.normals,
                uvs: mesh.uvs,
                indices: mesh.indices,
            },
            material: se_gen::Material {
                name: "photo".to_owned(),
                base_color: [1.0; 4],
                roughness: looks.0,
                metallic: looks.1,
                emissive: [0.0; 3],
                texture: Some(png),
            },
        }],
        skeleton: None,
    })
}

/// Du calcul aux fichiers et aux composants : tout ce qui n'a pas besoin de la scène.
fn prepare(
    made: &Made,
    library: &Library,
    names: (&str, Vec<String>),
    (at, moves): (Vec3, bool),
    style: &se_gen::StyleGuide,
) -> Result<Ready, String> {
    let (name, photos) = names;
    let o = &made.object;
    let material = library
        .material(&made.material)
        .map_err(|e| e.to_string())?;
    let finish = library
        .finish(&material.finish)
        .map_err(|e| e.to_string())?;
    let look = library.appearance(material, finish, false);
    // Un métal peint montre sa peinture ; la texture d'un métal nu garde sa couleur.
    let bare = material.family == "metal" && material.id != "steel";
    let looks = (
        look.roughness.clamp(0.08, 1.0),
        if bare { 1.0 } else { 0.0 },
    );

    let mut files = Vec::new();
    let mut lods = Vec::new();
    let mut first = None;
    for (n, level) in o.levels.iter().enumerate() {
        let file = if n == 0 {
            format!("{name}.glb")
        } else {
            format!("{name}_lod{n}.glb")
        };
        let png = level.paint.picture().png().map_err(|e| e.to_string())?;
        let mesh = level.mesh();
        let triangles = mesh.indices.len() / 3;
        if n == 0 {
            first = Some(mesh.clone());
        } else {
            // Distances de `se_gen` : l'objet ne fait plus que quelques dizaines de pixels.
            let distance = o.size.largest() as f32 * 10.0 * n as f32;
            lods.push(LodFile {
                distance,
                file: file.clone(),
                triangles,
            });
        }
        files.push((
            format!("{GENERATED_DIR}/{file}"),
            glb(name, mesh, png, looks),
        ));
    }
    let mesh = first.ok_or("objet sans modèle")?;
    let points: Vec<Vec3> = mesh.positions.iter().copied().map(Vec3::from).collect();
    let faces = mesh.indices.as_chunks::<3>().0;
    let (shape, offset) = fit_shape(FitKind::Auto, &points, faces, moves, 48, 16)?;
    let (low, high) = points
        .iter()
        .fold((Vec3::MAX, Vec3::MIN), |(a, b), p| (a.min(*p), b.max(*p)));
    let size = high - low;

    let physics = library.physics(material, false);
    let mut collider = Collider3d::new(shape);
    collider.offset = offset;
    collider.friction = physics.friction.value as f32;
    collider.restitution = physics.restitution.value as f32;
    // Le poids est celui de la matière ; la forme de collision, elle, est pleine.
    let around = match &collider.shape {
        ColliderShape3d::Mesh { .. } => o.volume as f32,
        s => s.volume(),
    };
    if around > 0.0 {
        collider.density = made.mass as f32 / around;
        let full = (made.matter_volume as f32 / around).clamp(0.0, 1.0);
        if full < 0.9 && !matches!(collider.shape, ColliderShape3d::Mesh { .. }) {
            collider.hollow = (1.0 - full).cbrt();
        }
    }
    let mut components = SerializedComponents::new();
    let mut put = |name: &str, value: Value| components.insert(name.to_owned(), value);
    put(
        "Model3d",
        json!({ "model": format!("{GENERATED_DIR}/{name}.glb") }),
    );
    put(
        "RigidBody3d",
        json!({ "kind": if moves { "dynamic" } else { "fixed" } }),
    );
    put(
        "Collider3d",
        serde_json::to_value(&collider).map_err(|e| e.to_string())?,
    );
    put(
        "RealMaterial",
        json!({ "material": material.id, "finish": finish.id, "wet": false }),
    );
    let breaks = BRITTLE.contains(&material.family.as_str());
    if breaks {
        let mut b = json!({ "anchors": if moves { "none" } else { "bottom" } });
        // Épaisseur de matière : paroi mesurée, ou coque de même poids.
        let area = o.levels.first().map_or(0.0, |l| l.surface.area());
        let wall = o.wall.or_else(|| {
            (made.matter_volume < 0.7 * o.volume).then(|| made.matter_volume / area.max(1e-9))
        });
        if let Some(wall) = wall {
            b["shell"] = json!(wall.max(0.0005) as f32);
        }
        put("Breakable", b);
    }
    let carried = moves && made.mass <= HEAVY && size.max_element() <= WIDE;
    if carried {
        put(
            "Grabbable",
            json!({ "reach": 0.4 + 0.5 * size.max_element() }),
        );
    }

    let mut notes = o.notes.clone();
    let seen = made.seen.as_ref();
    let warnings: Vec<String> = seen.map(|s| s.warnings.clone()).unwrap_or_default();
    notes.extend(warnings.iter().cloned());
    let origin = PhotoOrigin {
        photos,
        measured: made.measured,
        invented: o.invented,
        material: material.id.clone(),
        mass_kg: made.mass,
        volume_m3: made.matter_volume,
        made_with: Model::ALL
            .iter()
            .filter(|m| match m {
                Model::Cutout => true,
                Model::Looker => seen.is_some(),
                Model::Shape => !made.measured,
            })
            .map(|m| m.about().to_owned())
            .collect(),
        notes: notes.clone(),
    };
    let kind = made.kind.as_ref().map(|k| k.id.clone());
    let summary = format!(
        "objet « {name} »{} posé : {:.1} × {:.1} × {:.1} cm (longueur, largeur, hauteur), {}, {}, \
         {:.0} % de la surface inventée",
        kind.as_ref().map(|k| format!(" ({k})")).unwrap_or_default(),
        o.size.length * 100.0,
        o.size.width * 100.0,
        o.size.height * 100.0,
        material.name_fr,
        if made.mass < 1.0 {
            format!("{:.0} g", made.mass * 1000.0)
        } else {
            format!("{:.1} kg", made.mass)
        },
        o.invented * 100.0
    );
    let guesses = seen.map(|s| {
        s.matters.iter().take(3).map(|(m, p)| {
            json!({ "material": m.id, "name": m.name, "probability": (p * 100.0).round() / 100.0 })
        }).collect::<Vec<_>>()
    });
    let report = json!({
        "summary": summary,
        "name": name,
        "prefab": format!("prefabs/{name}.seprefab"),
        "model": format!("{GENERATED_DIR}/{name}.glb"),
        "kind": kind,
        "size_m": { "length": o.size.length, "width": o.size.width, "height": o.size.height },
        "mass_kg": made.mass,
        "matter_volume_m3": made.matter_volume,
        "wall_m": o.wall,
        "material": material.id,
        "material_guesses": guesses,
        "shape": if made.measured { "mesurée" } else { "devinée d'après une photo" },
        "invented_share": o.invented,
        "triangles": o.levels.iter().map(|l| l.surface.faces.len()).collect::<Vec<_>>(),
        "breaks": breaks,
        "can_be_carried": carried,
        "notes": notes,
        "computed_on": made.machine,
    });
    let model = se_gen::read_glb(&files[0].1)?;
    let entry = GeneratedModel {
        name: name.to_owned(),
        prompt: format!("{} photo(s)", made.photos),
        object: kind.unwrap_or_else(|| "objet photographié".to_owned()),
        provider: "photo".to_owned(),
        seed: 0,
        file: format!("{name}.glb"),
        triangles: mesh.indices.len() / 3,
        welded: 0,
        size: size.to_array(),
        lods,
        bones: 0,
        style: style.score(&model),
        photo: Some(origin),
    };
    Ok(Ready {
        name: name.to_owned(),
        at,
        files,
        entry,
        components,
        report,
        size,
    })
}

/// `true` si un objet calculé attend d'être posé.
#[must_use]
pub fn photo_object_ready(world: &World) -> bool {
    world
        .get_resource::<PhotoJobs>()
        .is_some_and(|jobs| jobs.with(|j| matches!(j.work, Work::Ready(_))))
}

/// Écrit et pose l'objet terminé, s'il y en a un. L'éditeur l'appelle à chaque image ; les outils,
/// quand on demande l'avancement. Rend l'entité posée.
///
/// # Errors
/// Fichier impossible à écrire, prefab invalide.
pub fn finish_photo_object(ctx: &mut ToolContext<'_>, client: &str) -> Result<Option<u64>, String> {
    let Some(jobs) = ctx.engine.world.get_resource::<PhotoJobs>().cloned() else {
        return Ok(None);
    };
    let Some(ready) = jobs.with(|j| match std::mem::replace(&mut j.work, Work::Idle) {
        Work::Ready(r) => Some(r),
        other => {
            j.work = other;
            None
        }
    }) else {
        return Ok(None);
    };
    match ctx.place_photo_object(client, &ready) {
        Ok(id) => {
            let center = ready.at + Vec3::Y * ready.size.y * 0.5;
            let away = ready.size.length().max(0.02) * 1.5;
            let eye = center + Vec3::new(0.6, 0.5, 0.75).normalize() * away;
            let mut report = ready.report;
            report["id"] = json!(id);
            jobs.with(|j| {
                j.work = Work::Placed {
                    report,
                    id,
                    look: [eye, center],
                }
            });
            Ok(Some(id))
        }
        Err(e) => {
            jobs.with(|j| j.work = Work::Failed(e.clone()));
            Err(e)
        }
    }
}

impl ToolContext<'_> {
    fn place_photo_object(&mut self, client: &str, ready: &Ready) -> Result<u64, String> {
        self.install_physics_components()?;
        let rel = format!("prefabs/{}.seprefab", ready.name);
        let registry = &self.engine.registry;
        // Un moteur réduit (outil sans jeu) ne connaît pas la casse ou la prise en main.
        let known: SerializedComponents = ready
            .components
            .iter()
            .filter(|(k, _)| registry.contains(k))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let mut inside = known.clone();
        inside.insert(
            "Transform3d".into(),
            json!({ "translation": [0.0, 0.0, 0.0] }),
        );
        let file = PrefabFile {
            version: PREFAB_VERSION,
            description: ready.report["summary"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
            entities: vec![PrefabEntity {
                name: ready.name.clone(),
                components: inside,
                ..PrefabEntity::default()
            }],
            ..PrefabFile::default()
        };
        let mut commands: Vec<Command> = ready
            .files
            .iter()
            .map(|(rel, bytes)| Command::WriteFile {
                path: self.assets_root.join(rel).display().to_string(),
                contents: Some(bytes.clone()),
            })
            .collect();
        let out_dir = self.assets_root.join(GENERATED_DIR);
        let style = crate::generation::style(self.assets_root)?;
        let mut manifest =
            GeneratedManifest::load_or_new(&out_dir, &style).map_err(|e| e.to_string())?;
        manifest.record_model(ready.entry.clone());
        let text = serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())? + "\n";
        commands.push(Command::WriteFile {
            path: out_dir.join(MANIFEST_FILE).display().to_string(),
            contents: Some(text.into_bytes()),
        });
        let world = &mut self.engine.world;
        assign_ids(world, registry);
        let change = change_prefab(self.assets_root, world, registry, &rel, &file)?;
        commands.extend(change.commands);
        let mut alloc = world
            .get_resource::<IdAllocator>()
            .copied()
            .unwrap_or_default();
        let id: EntityId = alloc.allocate();
        let mut components = known;
        components.insert("Name".into(), json!(ready.name));
        components.insert(
            "Transform3d".into(),
            json!({ "translation": ready.at.to_array() }),
        );
        commands.push(Command::CreateEntity {
            id: Some(id),
            components,
            scene_order: None,
        });
        commands.extend(link_commands(&rel, &[(id, ready.name.clone())]));
        self.execute(
            client,
            "photo_object",
            Command::Batch {
                label: format!("objet photographié « {} »", ready.name),
                commands,
            },
        )?;
        se_core::forget_asset_index(self.assets_root);
        Ok(id.0)
    }

    pub(crate) fn call_photo(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "photo_object" => self.photo_object(args),
            "photo_object_status" => self.photo_object_status(client, args),
            "photo_models" => self.photo_models(args),
            _ => return None,
        })
    }

    fn photo_object(&mut self, args: &Map<String, Value>) -> Out {
        let name = arg_str(args, "name")?.to_owned();
        check_name(&name).map_err(|e| e.to_string())?;
        for rel in [
            format!("{GENERATED_DIR}/{name}.glb"),
            format!("prefabs/{name}.seprefab"),
        ] {
            if self.assets_root.join(&rel).exists() && !confirmed(args) {
                return Err(format!(
                    "confirmation requise : « {rel} » existe déjà ; rappelez avec \"confirm\": \
                     true pour le remplacer, ou changez de nom"
                ));
            }
        }
        let paths = photo_files(self.assets_root, args)?;
        let scale = match args.get("size") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) => Some(scale_from_text(s).map_err(|e| e.to_string())?),
            Some(v) => Some(scale_from_text(&format!("{v} m")).map_err(|e| e.to_string())?),
        };
        let at = match args.get("at") {
            None | Some(Value::Null) => Vec3::ZERO,
            Some(v) => serde_json::from_value::<[f32; 3]>(v.clone())
                .map(Vec3::from)
                .map_err(|_| "« at » : [x, y, z] attendu".to_owned())?,
        };
        let moves = args.get("moves").and_then(Value::as_bool).unwrap_or(true);
        let library = Library::for_assets(self.assets_root).map_err(|e| e.to_string())?;
        let material = args
            .get("material")
            .and_then(Value::as_str)
            .map(str::to_owned);
        if let Some(m) = &material {
            library.material(m).map_err(|e| e.to_string())?;
        }
        let style = crate::generation::style(self.assets_root)?;
        let triangles = args
            .get("triangles")
            .and_then(Value::as_u64)
            .map_or(TRIANGLES.min(style.max_triangles), |t| {
                (t as usize).clamp(200, 50_000)
            });
        let hollow = args.get("hollow").and_then(Value::as_bool);
        let world = &mut self.engine.world;
        let store = world.get_resource_or_init::<PhotoModels>().0.clone();
        let several = paths.len() >= se_photo::maker::ENOUGH;
        let mut traced = paths.iter().take(if several { paths.len() } else { 1 });
        let traced = traced.all(|p| mask_of(p).is_file());
        // Le dire tout de suite, pas après une minute de calcul.
        for model in Model::ALL {
            let needed = match model {
                Model::Cutout => !traced,
                Model::Looker => false,
                Model::Shape => !several,
            };
            if needed && !store.has(model) {
                store.open(model).map_err(|e| {
                    format!(
                        "{e}. L'accepter : photo_models {{\"download\": [\"{}\"]}}, ou le bouton \
                         « Télécharger » du panneau « Photo en objet »",
                        model.id()
                    )
                })?;
            }
        }
        let jobs = world.get_resource_or_init::<PhotoJobs>().clone();
        let count = paths.len();
        let shown = name.clone();
        jobs.start(&name.clone(), move |tick| {
            let (mut photos, mut cutouts) = (Vec::new(), Vec::new());
            for path in paths {
                let short = path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                let bytes = std::fs::read(&path).map_err(|e| format!("photo « {short} » : {e}"))?;
                photos.push((short, bytes));
                cutouts.push(std::fs::read(mask_of(&path)).ok());
            }
            let names = photos.iter().map(|(n, _)| n.clone()).collect();
            let ask = Ask {
                photos,
                cutouts,
                scale,
                material,
                hollow,
                triangles,
                texture: 1024,
                lods: 2,
            };
            let made = make(&ask, &store, &library, tick).map_err(|e: PhotoError| e.to_string())?;
            tick("collisions", 1.0);
            prepare(&made, &library, (&name, names), (at, moves), &style)
                .map(|r| Work::Ready(Box::new(r)))
        })?;
        let summary = format!(
            "objet « {shown} » en préparation à partir de {count} photo(s) ; suivre avec \
             photo_object_status"
        );
        Ok((vec![ToolContent::Text(summary.clone())], summary))
    }

    fn photo_object_status(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        finish_photo_object(self, client)?;
        let jobs = self
            .engine
            .world
            .get_resource_or_init::<PhotoJobs>()
            .clone();
        if args.get("cancel").and_then(Value::as_bool) == Some(true) {
            jobs.cancel();
        }
        let placed = jobs.with(|j| match &j.work {
            Work::Placed { report, look, .. } => Some((report.clone(), *look)),
            _ => None,
        });
        if let Some((report, [eye, center])) = placed {
            let summary = report["summary"].as_str().unwrap_or_default().to_owned();
            let mut content = vec![json_text(&report)];
            let view = json!({
                "eye": eye.to_array(), "look_at": center.to_array(), "width": 640, "height": 480
            });
            match self.capture_png(view.as_object().unwrap_or(&Map::new())) {
                Ok(png) => content.push(ToolContent::Png(png)),
                Err(e) => content.push(ToolContent::Text(e)),
            }
            return Ok((content, summary));
        }
        let (value, summary) = match jobs.state() {
            PhotoState::Idle => (
                json!({ "state": "idle" }),
                "aucun objet photographié en cours ; en lancer un avec photo_object".to_owned(),
            ),
            PhotoState::Running { step, part } => {
                let (what, seconds) = jobs.with(|j| (j.what.clone(), j.since.elapsed().as_secs()));
                (
                    json!({
                        "state": "running", "what": what, "step": step,
                        "progress": (part * 100.0).round() / 100.0, "seconds": seconds
                    }),
                    format!("« {what} » : {step}, {:.0} %, {seconds} s", part * 100.0),
                )
            }
            PhotoState::Done { summary, .. } => {
                (json!({ "state": "done", "summary": summary }), summary)
            }
            PhotoState::Failed { error, .. } => return Err(error),
        };
        Ok((vec![json_text(&value)], summary))
    }

    fn photo_models(&mut self, args: &Map<String, Value>) -> Out {
        let download = models_arg(args, "download")?;
        let remove = models_arg(args, "remove")?;
        let store = self
            .engine
            .world
            .get_resource_or_init::<PhotoModels>()
            .0
            .clone();
        for model in &remove {
            store.remove(*model).map_err(|e| e.to_string())?;
        }
        if !download.is_empty() {
            fetch_photo_models(&mut self.engine.world, download.clone())?;
        }
        let list: Vec<Value> = Model::ALL
            .iter()
            .map(|m| {
                json!({
                    "name": m.id(), "here": store.has(*m), "megabytes": m.bytes() / 1_000_000,
                    "about": m.about()
                })
            })
            .collect();
        let here = Model::ALL.iter().filter(|m| store.has(**m)).count();
        let summary = if download.is_empty() {
            format!("{here} modèle(s) sur {} présent(s)", Model::ALL.len())
        } else {
            "téléchargement lancé ; suivre avec photo_object_status".to_owned()
        };
        Ok((
            vec![json_text(&json!(list)), ToolContent::Text(summary.clone())],
            summary,
        ))
    }
}
