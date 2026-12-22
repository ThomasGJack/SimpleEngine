//! Partie navigateur (wasm32) : relie une démo au canevas de la page. Le script de la page
//! (`page/demo.js`) appelle [`Demo`] et garde le chargement, les boutons et les textes.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bevy_ecs::entity::Entity;
use glam::{Mat4, Vec2, Vec3};
use se_look::{RubbleScene, RubbleViews};
use se_render::{CrowdAgent, CrowdModelId, ModelData, PostSettings, Quality, pack_look_color};
use se_web::canvas::{Extra3d, Renderer};
use se_web::session::WebScene;
use wasm_bindgen::prelude::*;

use crate::stage::{NAMES, Ray, Stage, Walker, open};

/// Glissement (part de la hauteur d'image) à partir duquel un toucher tourne la caméra.
const DRAG: f32 = 0.018;
/// Retard rattrapé d'une image à l'autre (s) : au-delà, le jeu ralentit au lieu de se figer.
const MOST_LATE: f32 = 0.1;
/// Durée d'image (s) à partir de laquelle l'image s'allège, et temps d'observation (s).
const SLOW: f32 = 1.0 / 38.0;
const WATCH: f32 = 1.5;

/// Images préparées avant de montrer la scène.
const HIDDEN: u32 = 4;

/// Personnage de foule, du plus détaillé au plus simple.
const PERSON: [&str; 3] = [
    "personnage_lod0.glb",
    "personnage_lod1.glb",
    "personnage_lod2.glb",
];

/// Un doigt, ou la souris.
struct Finger {
    start: Vec2,
    now: Vec2,
    dragged: bool,
}

/// Modèle de foule sur la carte graphique ; clips « repos » et « marche ».
#[derive(Clone, Copy)]
struct Person {
    model: CrowdModelId,
    clips: [Option<usize>; 2],
    height: f32,
}

/// Une démo ouverte dans un canevas.
#[wasm_bindgen]
pub struct Demo {
    stage: Box<dyn Stage>,
    renderer: Renderer,
    rubble: RubbleViews,
    files: BTreeMap<String, Vec<u8>>,
    person: Option<Person>,
    camera: Option<Entity>,
    fingers: BTreeMap<i32, Finger>,
    keys: BTreeSet<String>,
    last: Option<f64>,
    late: f32,
    images: u32,
    drawn: Arc<AtomicBool>,
    /// Cran de netteté (0 : le plus net) et durée moyenne des images.
    level: usize,
    pace: f32,
    since: f32,
}

/// Noms des démos.
#[wasm_bindgen]
#[must_use]
pub fn names() -> Vec<String> {
    NAMES.map(str::to_owned).to_vec()
}

/// Effets, fixés à l'ouverture : en changer en cours de partie refait les calculs de la carte
/// graphique et fige l'image.
fn effects(modest: bool) -> PostSettings {
    let mut post = PostSettings::preset(Quality::Low);
    if !modest {
        post.shadows.cascades = 3;
        post.shadows.resolution = 2048;
        post.shadows.distance = 60.0;
        post.shadows.point_shadows = true;
        post.bloom.levels = 5;
    }
    post
}

/// Pixels dessinés par pixel affiché, cran par cran, du plus net au plus léger.
const DENSITY: [f64; 5] = [2.0, 1.5, 1.0, 0.75, 0.5];

impl Demo {
    fn grade(&mut self, level: usize) {
        self.level = level.min(DENSITY.len() - 1);
        self.renderer.max_density = DENSITY[self.level];
        (self.pace, self.since) = (0.0, 0.0);
    }

    /// Allège l'image tant que les images tardent.
    fn watch(&mut self, dt: f32) {
        // Un onglet caché, ou les premières images qui compilent, ne comptent pas.
        if self.images < 20 || dt > 0.5 {
            return;
        }
        self.since += dt;
        self.pace += (dt - self.pace) * if self.pace == 0.0 { 1.0 } else { 0.05 };
        if self.since > WATCH && self.pace > SLOW && self.level + 1 < DENSITY.len() {
            self.grade(self.level + 1);
        }
    }

    fn aspect(&self) -> f32 {
        let (w, h) = self.renderer.size();
        w as f32 / h.max(1) as f32
    }

    fn ray(&mut self, at: Vec2) -> Ray {
        self.stage.rig().map_or(
            Ray {
                origin: Vec3::ZERO,
                dir: Vec3::NEG_Z,
            },
            |rig| rig.ray(at),
        )
    }

    /// Point du monde 2D sous un point de l'image.
    fn flat(&self, at: Vec2) -> Vec2 {
        let (view, aspect) = (self.renderer.view_2d, self.aspect());
        let height = view.y.max(view.x / aspect);
        at * Vec2::new(height * aspect, height) * 0.5
    }

    fn place_camera(&mut self) {
        let aspect = self.aspect();
        let Some(rig) = self.stage.rig() else { return };
        rig.aspect = aspect;
        let camera = rig.camera();
        let world = &mut self.stage.engine().world;
        match self.camera.and_then(|e| world.get_entity_mut(e).ok()) {
            Some(mut entity) => {
                entity.insert(camera);
            }
            None => self.camera = Some(world.spawn(camera).id()),
        }
    }

    /// Ajoute à l'image les morceaux et la foule.
    fn draw(&mut self, dt: f32, alpha: f32) {
        let walkers = self.stage.crowd(alpha);
        let world = &mut self.stage.engine().world;
        let time = se_core::effect_time(world);
        let step = world
            .get_resource::<se_core::FixedStep>()
            .map_or(0.0, |s| s.0);
        let scene = WebScene::of_world(world, (time + (alpha - 1.0) * step).max(0.0), alpha);
        let (rubble, person, files) = (&mut self.rubble, &mut self.person, &self.files);
        self.renderer
            .draw_with(&scene, dt, None, &mut |extra: Extra3d<'_>| {
                let mut broken = RubbleScene {
                    origin: extra.origin,
                    instances: &mut *extra.instances,
                    entities: &mut Vec::new(),
                    shader_requests: &mut Vec::new(),
                };
                rubble
                    .extract(&mut broken, world, (extra.gpu, &mut *extra.three), alpha)
                    .map_err(|e| e.to_string())?;
                if walkers.is_empty() {
                    return Ok(());
                }
                let known = match *person {
                    Some(known) => known,
                    None => *person.insert(load_person(files, extra.gpu, extra.three)?),
                };
                extra.crowd.extend(
                    walkers
                        .iter()
                        .map(|w| agent(known, w, extra.origin.as_vec3())),
                );
                Ok(())
            });
    }
}

fn load_person(
    files: &BTreeMap<String, Vec<u8>>,
    gpu: &se_render::GpuContext,
    three: &mut se_render::Renderer3d,
) -> Result<Person, String> {
    let mut lods = Vec::new();
    for name in PERSON {
        let bytes = files
            .get(name)
            .ok_or_else(|| format!("fichier « {name} » non reçu"))?;
        lods.push(ModelData::from_glb_bytes(bytes, name).map_err(|e| e.to_string())?);
    }
    let height = lods
        .first()
        .and_then(ModelData::bounds)
        .map_or(1.8, |(min, max)| max.y - min.y);
    let model = three
        .load_crowd_model(gpu, "personnage", &lods)
        .map_err(|e| e.to_string())?;
    let crowd = three.crowd().ok_or("rendu de foule absent")?;
    let clips = ["repos", "marche"].map(|clip| crowd.clip_index(model, clip).ok());
    Ok(Person {
        model,
        clips,
        height,
    })
}

fn agent(person: Person, w: &Walker, origin: Vec3) -> CrowdAgent {
    let transform = Mat4::from_translation(w.place - origin)
        * Mat4::from_rotation_y(w.yaw)
        * Mat4::from_scale(Vec3::splat(w.height / person.height.max(0.1)));
    CrowdAgent {
        clip: person.clips[usize::from(w.walking)],
        time: w.time,
        looping: true,
        colors: w.colors.map(pack_look_color),
        ..CrowdAgent::new(person.model, w.key, transform)
    }
}

#[wasm_bindgen]
impl Demo {
    /// Prépare la scène et la carte graphique. `modest` : appareil tenu en main, qualité
    /// réduite dès le départ. `webgl` : WebGL2 seulement (jeu 2D).
    ///
    /// # Errors
    /// Démo inconnue, ou aucun GPU utilisable.
    pub async fn open(
        canvas: web_sys::HtmlCanvasElement,
        name: String,
        modest: bool,
        webgl: bool,
    ) -> Result<Demo, JsValue> {
        std::panic::set_hook(Box::new(|info| se_web::log(&format!("Démo : {info}"))));
        let mut stage = open(&name)?;
        let mut renderer = Renderer::new(canvas, webgl, "assets/".to_owned()).await?;
        if stage.rig().is_none() {
            renderer.view_2d = stage.view_2d();
        }
        let mut demo = Self {
            stage,
            renderer,
            rubble: RubbleViews::default(),
            files: BTreeMap::new(),
            person: None,
            camera: None,
            fingers: BTreeMap::new(),
            keys: BTreeSet::new(),
            last: None,
            late: 0.0,
            images: 0,
            drawn: Arc::new(AtomicBool::new(false)),
            level: 0,
            pace: 0.0,
            since: 0.0,
        };
        demo.renderer.post = effects(modest);
        demo.grade(usize::from(modest));
        Ok(demo)
    }

    /// Fichier téléchargé par la page (modèles de la foule).
    pub fn give_file(&mut self, name: String, bytes: Vec<u8>) {
        self.files.insert(name, bytes);
    }

    /// `"WebGPU"` ou `"WebGL2"`.
    #[must_use]
    pub fn backend(&self) -> String {
        self.renderer.backend.clone()
    }

    /// La première image est à l'écran.
    #[must_use]
    pub fn shown(&self) -> bool {
        self.drawn.load(Ordering::Relaxed)
    }

    /// Calcule et dessine une image. `now` : horloge de la page (ms).
    pub fn frame(&mut self, now: f64) {
        let dt = self
            .last
            .map_or(0.0, |last| ((now - last) * 1e-3).clamp(0.0, 1.0) as f32);
        self.last = Some(now);
        self.watch(dt);
        // Rien ne bouge avant que la première image soit visible, sauf un tick par image préparée :
        // fumée, feu et particules compilent leurs calculs derrière la barre de chargement.
        if self.images < HIDDEN {
            self.stage.tick();
        } else if self.shown() {
            let step = self.stage.step().max(1e-3);
            self.late = (self.late + dt.min(MOST_LATE) * self.stage.pace()).min(MOST_LATE);
            if let Some(at) = self.aiming() {
                let ray = self.ray(at);
                self.stage.hold(Some(ray));
            }
            while self.late >= step {
                self.late -= step;
                self.stage.tick();
            }
            self.turn_with_keys(dt);
        }
        self.place_camera();
        let alpha = (self.late / self.stage.step().max(1e-3)).clamp(0.0, 1.0);
        self.draw(dt.min(MOST_LATE), alpha);
        self.images += 1;
        if self.images == HIDDEN {
            let drawn = self.drawn.clone();
            if self.renderer.backend == "WebGPU" {
                self.renderer
                    .when_done(move || drawn.store(true, Ordering::Relaxed));
            } else {
                drawn.store(true, Ordering::Relaxed);
            }
        }
    }

    /// Joue `seconds` secondes sans dessiner (essais automatiques).
    pub fn advance(&mut self, seconds: f32) {
        if let Some(at) = self.aiming() {
            let ray = self.ray(at);
            self.stage.hold(Some(ray));
        }
        for _ in 0..(seconds / self.stage.step().max(1e-3)) as u32 {
            self.stage.tick();
        }
    }

    /// Doigt ou souris : `kind` est le type d'événement ; `x`, `y` de 0 à 1 dans l'image.
    /// `turn` : bouton droit, qui tourne toujours la caméra.
    pub fn pointer(&mut self, kind: &str, id: i32, x: f32, y: f32, turn: bool) {
        let at = Vec2::new(x * 2.0 - 1.0, 1.0 - y * 2.0);
        let flat = self.flat(at);
        self.stage.point(flat);
        match kind {
            "pointerdown" => {
                self.fingers.insert(
                    id,
                    Finger {
                        start: at,
                        now: at,
                        dragged: turn,
                    },
                );
                if self.fingers.len() > 1 {
                    self.stage.hold(None);
                }
            }
            "pointermove" => self.slide(id, at),
            _ => {
                let finger = self.fingers.remove(&id);
                if self.stage.grabs() {
                    self.stage.hold(None);
                } else if kind == "pointerup" && finger.is_some_and(|f| !f.dragged) {
                    let ray = self.ray(at);
                    self.stage.tap(ray);
                }
            }
        }
    }

    /// Molette : `factor` au-dessus de 1 éloigne.
    pub fn zoom(&mut self, factor: f32) {
        if let Some(rig) = self.stage.rig() {
            rig.zoom(factor);
        }
    }

    /// Touche du clavier (`KeyboardEvent.code`).
    pub fn key(&mut self, code: String, down: bool) {
        if down {
            let fresh = self.keys.insert(code.clone());
            // Au clavier seul : Entrée ou Espace agit au milieu de l'image.
            if fresh && matches!(code.as_str(), "Enter" | "Space") && self.stage.rig().is_some() {
                let ray = self.ray(Vec2::ZERO);
                self.stage.tap(ray);
            }
        } else {
            self.keys.remove(&code);
        }
        self.stage.keys(&self.keys);
    }

    /// La page perd la main : plus rien n'est tenu.
    pub fn release(&mut self) {
        self.fingers.clear();
        self.keys.clear();
        self.stage.hold(None);
        self.stage.keys(&self.keys);
        self.last = None;
    }

    /// Bouton ou réglage.
    pub fn set(&mut self, name: &str, value: f32) {
        self.stage.set(name, value);
    }

    /// Chiffres, message et état du rendu (JSON).
    pub fn status(&mut self) -> String {
        let (w, h) = self.renderer.size();
        serde_json::json!({
            "figures": self.stage.figures(),
            "banner": self.stage.banner(),
            "backend": self.renderer.backend,
            "lacks3d": self.renderer.lacks_3d(),
            "quality": self.level,
            "size": [w, h],
            "render": self.renderer.report,
        })
        .to_string()
    }
}

impl Demo {
    /// Point visé par le doigt qui agit sur la scène.
    fn aiming(&self) -> Option<Vec2> {
        let mut fingers = self.fingers.values();
        let first = fingers.next().filter(|_| self.stage.grabs())?;
        (fingers.next().is_none() && !first.dragged).then_some(first.now)
    }

    fn slide(&mut self, id: i32, at: Vec2) {
        let (aspect, grabs, count) = (self.aspect(), self.stage.grabs(), self.fingers.len());
        let spread = |fingers: &BTreeMap<i32, Finger>| {
            let mut places = fingers.values().map(|f| f.now * Vec2::new(aspect, 1.0));
            places.next().zip(places.next()).map(|(a, b)| a.distance(b))
        };
        let before = spread(&self.fingers);
        let Some(finger) = self.fingers.get_mut(&id) else {
            return;
        };
        let moved = (at - finger.now) * Vec2::new(aspect, 1.0) * 0.5;
        let far = ((at - finger.start) * Vec2::new(aspect, 1.0) * 0.5).length();
        finger.now = at;
        if !grabs || count > 1 {
            finger.dragged |= far > DRAG;
        }
        let turns = finger.dragged;
        let after = spread(&self.fingers);
        let Some(rig) = self.stage.rig() else { return };
        if turns {
            let share = 1.0 / count.max(1) as f32;
            rig.turn(Vec2::new(moved.x, -moved.y) * share);
        }
        if let (Some(before), Some(after)) = (before, after)
            && after > 0.05
        {
            rig.zoom(before / after);
        }
    }

    fn turn_with_keys(&mut self, dt: f32) {
        let held =
            |names: [&str; 2]| f32::from(u8::from(names.iter().any(|n| self.keys.contains(*n))));
        let way = Vec2::new(
            held(["ArrowLeft", "KeyA"]) - held(["ArrowRight", "KeyD"]),
            held(["ArrowUp", "KeyW"]) - held(["ArrowDown", "KeyS"]),
        );
        if way != Vec2::ZERO
            && let Some(rig) = self.stage.rig()
        {
            rig.turn(way * dt * 0.55);
        }
    }
}
