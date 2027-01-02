//! Rendu du navigateur (wasm32) : les composants répliqués dessinés par `se_render`.
//!
//! - 2D : `Sprite` + `Transform` par le `SpriteRenderer` du moteur (mêmes règles que le
//!   client PC : taille × échelle, teinte, région de spritesheet, filtrage) ;
//! - 3D : `Model3d` + `Transform3d` (+ `Animator`, ou marche / repos des avatars) et le
//!   soleil `DirectionalLight` par le `Renderer3d` du moteur, caméra qui suit le joueur ;
//! - les images (PNG) et modèles (`.glb`) sont téléchargés par HTTP depuis le dossier
//!   d'assets de la page (`assets/` par défaut, `?assets=URL` pour un autre) ; en attendant,
//!   ou si un fichier manque, l'entité est dessinée en repère de couleur.
//!
//! WebGPU dessine tout ; WebGL2 (secours) dessine la 2D et les repères, la 3D du moteur
//! demandant des fonctions que WebGL2 n'a pas (l'erreur est publiée dans `__toile`).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};

use glam::{DVec3, Vec2, Vec3};
use se_core::blades::{BladeSpin, Blades};
use se_ecs::SpriteFilter;
use se_render::{
    AnimationPose, Camera2d, Camera3d, DirectionalLight, Frame3d, GpuContext, ImageData, ModelData,
    ModelId, ModelInstance, PostSettings, Quality, RenderError, Renderer3d, Sprite, SpriteRenderer,
    TextureFilter, TextureId,
};
use se_ui::{TextureLoader, UiFlow, UiRenderer};
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;

use crate::session::{DrawEntity, WebScene};

/// Hauteur visible en 2D (m), comme le client PC.
const VIEW_HEIGHT: f32 = 14.0;
/// Finesse d'un arbre dans la page : la silhouette du proche, quatre fois moins de triangles.
const WEB_TREE: se_tree::Detail = se_tree::Detail::Step(1);
/// Côté d'un repère (m).
const MARKER_SIZE: f32 = 0.9;
/// Caméra 3D par rapport au joueur (m) : derrière (+Z) et au-dessus, comme le client PC.
const FOLLOW_OFFSET: Vec3 = Vec3::new(0.0, 7.0, 11.0);
/// Couleur du joueur local quand il est dessiné en repère.
const OWN_COLOR: [f32; 4] = [0.94, 0.54, 0.17, 1.0];
/// Erreurs gardées pour `__toile.errors`.
const MAX_ERRORS: usize = 16;

/// Disque flou des hélices.
const DISC: &str = "@cylindre";

/// Erreurs signalées par le GPU (rappel sans accès au rendu), relevées à chaque image.
static GPU_ERRORS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// Fichier en cours de téléchargement, prêt ou en échec.
enum Slot<T> {
    Loading,
    Ready(T),
    Failed,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Image,
    Model,
    /// Lumière précalculée : sa fiche, un octet nul, puis ses données.
    Light,
    /// Fichier rendu tel quel à la partie (terrains).
    File,
}

/// Texture chargée et sa taille en pixels.
type Loaded = (TextureId, (u32, u32));

/// Fichiers reçus, à envoyer au GPU à la prochaine image.
type Inbox = Rc<RefCell<Vec<(Kind, String, Result<Vec<u8>, String>)>>>;

/// Pales d'un engin et de quoi mesurer sa vitesse.
struct Engine {
    spin: BladeSpin,
    last: DVec3,
    speed: f32,
}

/// Un déplacement plus grand entre deux images est une téléportation (m).
const JUMP: f64 = 6.0;

/// Images et modèles du jeu, téléchargés à la demande.
struct Assets {
    base: String,
    images: HashMap<String, Slot<Loaded>>,
    models: HashMap<String, Slot<ModelId>>,
    /// Hélices et rotors des modèles qui en ont.
    blades: HashMap<String, (Vec<Blades>, Vec<ModelId>)>,
    /// Lumières précalculées.
    lights: HashMap<String, Slot<Rc<se_render::BakedLight>>>,
    inbox: Inbox,
}

impl Assets {
    fn new(base: String) -> Self {
        let base = if base.ends_with('/') {
            base
        } else {
            format!("{base}/")
        };
        Self {
            base,
            images: HashMap::new(),
            models: HashMap::new(),
            blades: HashMap::new(),
            lights: HashMap::new(),
            inbox: Rc::new(RefCell::new(Vec::new())),
        }
    }

    fn request(&self, kind: Kind, path: &str) {
        let url = format!("{}{}", self.base, path.trim_start_matches('/'));
        let inbox = self.inbox.clone();
        let path = path.to_owned();
        wasm_bindgen_futures::spawn_local(async move {
            let result = fetch_bytes(&url).await;
            inbox.borrow_mut().push((kind, path, result));
        });
    }

    /// Lumière précalculée `path` ; en attendant ses deux fichiers, la scène s'éclaire en direct.
    fn light(&mut self, path: &str) -> Option<Rc<se_render::BakedLight>> {
        match self.lights.get(path) {
            Some(Slot::Ready(light)) => return Some(light.clone()),
            Some(_) => return None,
            None => {}
        }
        self.lights.insert(path.to_owned(), Slot::Loading);
        let url = format!("{}{}", self.base, path.trim_start_matches('/'));
        let inbox = self.inbox.clone();
        let path = path.to_owned();
        wasm_bindgen_futures::spawn_local(async move {
            let result = async {
                let mut both = fetch_bytes(&url).await?;
                both.push(0);
                both.extend(fetch_bytes(&format!("{url}.bin")).await?);
                Ok(both)
            }
            .await;
            inbox.borrow_mut().push((Kind::Light, path, result));
        });
        None
    }

    fn image(&mut self, path: &str) -> Option<Loaded> {
        match self.images.get(path) {
            Some(Slot::Ready(t)) => Some(*t),
            Some(_) => None,
            None => {
                self.images.insert(path.to_owned(), Slot::Loading);
                match se_look::builtin_image(path) {
                    Some(image) => self.inbox.borrow_mut().push((
                        Kind::Image,
                        path.to_owned(),
                        image.and_then(|i| i.to_png()).map_err(|e| e.to_string()),
                    )),
                    None => self.request(Kind::Image, path),
                }
                None
            }
        }
    }

    /// `three` : présent si le rendu 3D est disponible (les modèles intégrés `@cube`…
    /// sont chargés tout de suite).
    fn model(&mut self, path: &str, gpu: &GpuContext, three: &mut Renderer3d) -> Option<ModelId> {
        match self.models.get(path) {
            Some(Slot::Ready(id)) => Some(*id),
            Some(_) => None,
            None => {
                // Un arbre `@pousse:` se fait ici ; un fichier `.setree` se télécharge d'abord.
                let grown = se_tree::Shape::from_model(path)
                    .and_then(|shape| se_look::tree_model(&shape.ok()?, WEB_TREE, path).ok());
                if let Some(data) = grown.or_else(|| ModelData::builtin(path)) {
                    let slot = three
                        .load_model(gpu, &data)
                        .map_or(Slot::Failed, Slot::Ready);
                    let id = if let Slot::Ready(id) = slot {
                        Some(id)
                    } else {
                        None
                    };
                    self.models.insert(path.to_owned(), slot);
                    return id;
                }
                self.models.insert(path.to_owned(), Slot::Loading);
                self.request(Kind::Model, path);
                None
            }
        }
    }
}

fn js_error(e: &wasm_bindgen::JsValue) -> String {
    e.as_string().unwrap_or_else(|| format!("{e:?}"))
}

/// Télécharge `url` (même origine que la page, ou CORS autorisé).
pub(crate) async fn fetch_bytes(url: &str) -> Result<Vec<u8>, String> {
    let window = web_sys::window().ok_or("pas de fenêtre")?;
    let response: web_sys::Response = JsFuture::from(window.fetch_with_str(url))
        .await
        .map_err(|e| format!("{url} : {}", js_error(&e)))?
        .dyn_into()
        .map_err(|e| js_error(&e))?;
    if !response.ok() {
        return Err(format!("{url} : HTTP {}", response.status()));
    }
    let buffer = JsFuture::from(response.array_buffer().map_err(|e| js_error(&e))?)
        .await
        .map_err(|e| js_error(&e))?;
    Ok(js_sys::Uint8Array::new(&buffer).to_vec())
}

/// Disque blanc lissé (repères, grille), teinté par sprite.
fn disc_image() -> Option<ImageData> {
    const SIZE: u32 = 64;
    let mut rgba = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    let half = SIZE as f32 / 2.0;
    for y in 0..SIZE {
        for x in 0..SIZE {
            let d = Vec2::new(x as f32 + 0.5 - half, y as f32 + 0.5 - half).length();
            let alpha = (half - d).clamp(0.0, 1.0);
            rgba.extend_from_slice(&[255, 255, 255, (alpha * 255.0) as u8]);
        }
    }
    ImageData::from_rgba(SIZE, SIZE, rgba).ok()
}

fn to_filter(filter: SpriteFilter) -> TextureFilter {
    match filter {
        SpriteFilter::Nearest => TextureFilter::Nearest,
        SpriteFilter::Linear => TextureFilter::Linear,
    }
}

fn marker_color(e: &DrawEntity) -> [f32; 4] {
    if e.own {
        OWN_COLOR
    } else {
        se_net::player_color(u64::from(e.net_id))
    }
}

/// Ce qui a été dessiné à la dernière image (publié dans `__toile.render`).
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct RenderReport {
    /// `"2d"` ou `"3d"`.
    pub mode: &'static str,
    /// Sprites du jeu dessinés avec leur image.
    pub sprites: usize,
    /// Modèles 3D dessinés.
    pub models: usize,
    /// Modèles animés (clip trouvé).
    pub animated: usize,
    /// Hélices et rotors en mouvement.
    pub blades: usize,
    /// Lampes allumées.
    pub lights: usize,
    /// Feux et fumées simulés.
    pub fires: usize,
    /// Gerbes de particules.
    pub particles: usize,
    /// Entités dont l'image ou le modèle se télécharge.
    pub loading: usize,
    /// Entités dessinées en repère de couleur (3D indisponible, joueur sans image).
    pub markers: usize,
    /// La lumière du décor est lue dans son fichier précalculé.
    pub baked_light: bool,
    /// Dernières erreurs (fichier manquant, modèle invalide, 3D indisponible…).
    pub errors: Vec<String>,
}

/// Ce que la page ajoute à une image 3D, dans le repère de l'image (mesuré depuis `origin`).
pub struct Extra3d<'a> {
    pub gpu: &'a GpuContext,
    pub three: &'a mut Renderer3d,
    pub origin: DVec3,
    pub instances: &'a mut Vec<ModelInstance>,
    pub crowd: &'a mut Vec<se_render::CrowdAgent>,
}

/// Textures des textes et des images de l'interface, dans le moteur de sprites de la page.
struct UiTextures<'a> {
    gpu: &'a GpuContext,
    sprites: &'a mut SpriteRenderer,
}

impl TextureLoader for UiTextures<'_> {
    fn load_texture(&mut self, image: &ImageData) -> Result<TextureId, RenderError> {
        self.sprites.load_texture(self.gpu, image)
    }

    fn replace_texture(&mut self, id: TextureId, image: &ImageData) -> Result<(), RenderError> {
        self.sprites.replace_texture(self.gpu, id, image)
    }
}

/// Rendu de la page.
pub struct Renderer {
    gpu: GpuContext,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    canvas: web_sys::HtmlCanvasElement,
    /// `"WebGPU"` ou `"WebGL2"`.
    pub backend: String,
    /// Carte graphique, telle que le navigateur la nomme (souvent vide).
    pub adapter: String,
    sprites: SpriteRenderer,
    ui: UiRenderer,
    /// Images des écrans qui se téléchargent.
    ui_images: Vec<String>,
    /// Images de l'écran de chargement qui se téléchargent.
    cover_images: Vec<String>,
    /// Créé au premier monde 3D ; `Err` si le GPU ne le permet pas (WebGL2).
    three: Option<Result<Renderer3d, String>>,
    assets: Assets,
    disc: Option<TextureId>,
    /// Feux des objets chauds, gardés d'une image à l'autre.
    fires: se_look::HeatFires,
    /// Nuages du ciel vivant, gardés d'une image à l'autre.
    living: se_look::LivingView,
    view_center: Option<Vec2>,
    focus3d: Option<DVec3>,
    /// Pales de chaque engin affiché, par identifiant réseau.
    engines: HashMap<u32, Engine>,
    /// Point du monde d'où l'image est mesurée ([`se_render::render_origin`]).
    origin: DVec3,
    /// Bilan de la dernière image.
    pub report: RenderReport,
    /// Capture demandée par la page (`window.__toile_want_capture = true`) : PNG publié
    /// dans `window.__toile_capture` (octets) une fois lu sur le GPU.
    capture: Option<Arc<Mutex<Option<CaptureReadback>>>>,
    /// Format de dessin (sRGB), vue de la surface.
    render_format: wgpu::TextureFormat,
    /// Qualité et effets de la 3D.
    pub post: PostSettings,
    /// Largeur et hauteur du monde toujours visibles en 2D (m).
    pub view_2d: Vec2,
    /// Pixels dessinés par pixel affiché, au plus (un téléphone en a trois).
    pub max_density: f64,
    /// Écran de chargement, par-dessus la partie et ses écrans.
    pub cover: Option<se_loading::LoadingView>,
    /// Point de vue de la dernière image.
    pub view: Option<View>,
}

/// Point de vue de la dernière image, dans le monde : un bug signalé se retrouve au même endroit.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
#[serde(untagged)]
pub enum View {
    /// Vue de dessus ou de côté : centre et hauteur visible (m).
    Flat { center: Vec2, height: f32 },
    /// Vue 3D : œil, point regardé (m) et champ de vision vertical (radians).
    Deep {
        eye: DVec3,
        target: DVec3,
        fov_y: f32,
    },
}

/// Images et modèles demandés par la partie.
#[derive(Debug, Clone, Default)]
pub struct Files {
    /// Demandés, prêts ou absents compris.
    pub total: usize,
    /// Prêts ou absents.
    pub done: usize,
    /// Absents ou illisibles.
    pub failed: Vec<String>,
}

/// Image copiée du GPU, en attente de lecture.
struct CaptureReadback {
    buffer: wgpu::Buffer,
    size: (u32, u32),
    padded_row: u32,
    bgra: bool,
}

/// Lit une capture terminée et publie son PNG.
fn finish_capture(readback: &CaptureReadback) {
    let (w, h) = readback.size;
    let Ok(view) = readback.buffer.slice(..).get_mapped_range() else {
        return;
    };
    let data = view.to_vec();
    drop(view);
    readback.buffer.unmap();
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for row in 0..h {
        let start = (row * readback.padded_row) as usize;
        let Some(line) = data.get(start..start + (w * 4) as usize) else {
            return;
        };
        for &[r, g, b, _] in line.as_chunks::<4>().0 {
            if readback.bgra {
                rgba.extend_from_slice(&[b, g, r, 255]);
            } else {
                rgba.extend_from_slice(&[r, g, b, 255]);
            }
        }
    }
    let png = ImageData::from_rgba(w, h, rgba).and_then(|img| img.to_png());
    if let (Some(window), Ok(png)) = (web_sys::window(), png) {
        let bytes = js_sys::Uint8Array::from(png.as_slice());
        let _ = js_sys::Reflect::set(&window, &"__toile_capture".into(), &bytes);
    }
}

fn capture_wanted() -> bool {
    web_sys::window().is_some_and(|w| {
        let wanted =
            js_sys::Reflect::get(&w, &"__toile_want_capture".into()).is_ok_and(|v| v.is_truthy());
        if wanted {
            let _ = js_sys::Reflect::set(&w, &"__toile_want_capture".into(), &false.into());
        }
        wanted
    })
}

impl Renderer {
    /// `webgl` : WebGL2 seulement (`?backend=webgl`), sinon WebGPU d'abord. `assets` :
    /// URL du dossier d'assets du jeu.
    ///
    /// # Errors
    /// Aucun GPU utilisable (ni WebGPU ni WebGL2).
    pub async fn new(
        canvas: web_sys::HtmlCanvasElement,
        webgl: bool,
        assets: String,
    ) -> Result<Self, String> {
        // Un seul backend par instance : un canvas n'a qu'un contexte, et une instance
        // WebGPU + WebGL2 en ouvre parfois un de chaque (le périphérique WebGPU est alors
        // détruit). WebGPU d'abord (adaptateur demandé avant de toucher au canvas), sinon
        // WebGL2.
        let mut found = None;
        if !webgl {
            let instance = Self::instance(wgpu::Backends::BROWSER_WEBGPU);
            if let Ok(adapter) = instance.request_adapter(&Self::adapter_options(None)).await {
                found = Some((instance, adapter));
            }
        }
        let (instance, surface, adapter) = match found {
            Some((instance, adapter)) => {
                let surface = instance
                    .create_surface(wgpu::SurfaceTarget::Canvas(canvas.clone()))
                    .map_err(|e| format!("surface WebGPU : {e}"))?;
                (instance, surface, adapter)
            }
            None => {
                let instance = Self::instance(wgpu::Backends::GL);
                let surface = instance
                    .create_surface(wgpu::SurfaceTarget::Canvas(canvas.clone()))
                    .map_err(|e| format!("surface WebGL2 : {e}"))?;
                let adapter = instance
                    .request_adapter(&Self::adapter_options(Some(&surface)))
                    .await
                    .map_err(|e| format!("aucun GPU (WebGPU ni WebGL2) : {e}"))?;
                (instance, surface, adapter)
            }
        };
        let info = adapter.get_info();
        let gl = info.backend == wgpu::Backend::Gl;
        let adapter_name = format!("{} {}", info.name, info.driver).trim().to_owned();
        let backend = match info.backend {
            wgpu::Backend::BrowserWebGpu => "WebGPU".to_owned(),
            wgpu::Backend::Gl => "WebGL2".to_owned(),
            other => format!("{other:?}"),
        };
        // WebGPU : toutes les limites de l'adaptateur (la 3D du moteur en a besoin) ;
        // WebGL2 : celles de WebGL2.
        let required_limits = if gl {
            wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits())
        } else {
            wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits())
        };
        let required_features = adapter.features() & wgpu::Features::FLOAT32_FILTERABLE;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("toile.device"),
                required_limits,
                required_features,
                ..Default::default()
            })
            .await
            .map_err(|e| format!("périphérique GPU : {e}"))?;
        // Erreurs GPU et perte du périphérique : dans la console (et dans `__toile` par les
        // journaux), sinon WebGPU les tait.
        device.on_uncaptured_error(Arc::new(|e: wgpu::Error| {
            crate::log(&format!("Toile : erreur GPU : {e}"));
            let first = e.to_string().lines().next().unwrap_or_default().to_owned();
            if let Ok(mut errors) = GPU_ERRORS.lock()
                && errors.len() < MAX_ERRORS
            {
                errors.push(format!("erreur GPU : {first}"));
            }
        }));
        device.set_device_lost_callback(|reason, message| {
            crate::log(&format!("Toile : GPU perdu ({reason:?}) : {message}"));
        });
        let (width, height) = (canvas.width().max(1), canvas.height().max(1));
        let mut config = surface
            .get_default_config(&adapter, width, height)
            .ok_or("surface non prise en charge")?;
        // Capture de l'image (tests, `window.__toile_capture`) : copie depuis la surface.
        // WebGPU l'autorise sur un canvas (wgpu n'y annonce que RENDER_ATTACHMENT).
        if !gl
            || surface
                .get_capabilities(&adapter)
                .usages
                .contains(wgpu::TextureUsages::COPY_SRC)
        {
            config.usage |= wgpu::TextureUsages::COPY_SRC;
        }
        // Rendu en sRGB comme le client PC : WebGPU donne un canvas `rgba8unorm` /
        // `bgra8unorm`, dessiné à travers une vue sRGB.
        let render_format = config.format.add_srgb_suffix();
        if render_format != config.format {
            config.view_formats.push(render_format);
        }
        surface.configure(&device, &config);
        // Erreurs GPU suivies et journalisées, sans panique : dans le navigateur, une
        // panique tuerait la page entière.
        let health = se_render::GpuHealth::install(&device);
        health.set_strict(false);
        let gpu = GpuContext {
            instance,
            adapter,
            device,
            queue,
            health,
        };
        let mut sprites = SpriteRenderer::new(&gpu, render_format);
        sprites.clear_color = [0.094, 0.098, 0.11, 1.0];
        let disc = disc_image().and_then(|img| sprites.load_texture(&gpu, &img).ok());

        Ok(Self {
            gpu,
            surface,
            config,
            canvas,
            backend,
            sprites,
            ui: UiRenderer::remote(),
            ui_images: Vec::new(),
            cover_images: Vec::new(),
            adapter: adapter_name,
            three: None,
            assets: Assets::new(assets),
            engines: HashMap::new(),
            disc,
            fires: se_look::HeatFires::default(),
            living: se_look::LivingView::default(),
            view_center: None,
            focus3d: None,
            origin: DVec3::ZERO,
            report: RenderReport::default(),
            capture: None,
            render_format,
            post: PostSettings::preset(Quality::Low),
            view_2d: Vec2::new(0.0, VIEW_HEIGHT),
            max_density: f64::INFINITY,
            cover: None,
            view: None,
        })
    }

    fn instance(backends: wgpu::Backends) -> wgpu::Instance {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = backends;
        wgpu::Instance::new(desc)
    }

    fn adapter_options<'a>(
        surface: Option<&'a wgpu::Surface<'a>>,
    ) -> wgpu::RequestAdapterOptions<'a, 'a> {
        wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: surface,
            apply_limit_buckets: false,
        }
    }

    fn error(&mut self, text: String) {
        crate::log(&format!("Toile : {text}"));
        if self.report.errors.len() >= MAX_ERRORS {
            self.report.errors.remove(0);
        }
        self.report.errors.push(text);
    }

    /// Envoie au GPU les fichiers reçus depuis l'image précédente.
    fn receive_assets(&mut self) {
        let gpu_errors: Vec<String> = GPU_ERRORS
            .lock()
            .map(|mut e| e.drain(..).collect())
            .unwrap_or_default();
        for e in gpu_errors {
            self.error(e);
        }
        let received: Vec<_> = self.assets.inbox.borrow_mut().drain(..).collect();
        for (kind, path, bytes) in received {
            let bytes = match bytes {
                Ok(b) => b,
                Err(e) => {
                    self.failed(kind, &path);
                    self.error(format!("fichier introuvable : {e}"));
                    continue;
                }
            };
            match kind {
                Kind::Image => {
                    let loaded = ImageData::from_png_bytes(&bytes, &path).and_then(|img| {
                        let size = (img.width(), img.height());
                        self.sprites
                            .load_texture(&self.gpu, &img)
                            .map(|id| (id, size))
                    });
                    match loaded {
                        Ok(t) => {
                            self.assets.images.insert(path, Slot::Ready(t));
                        }
                        Err(e) => {
                            self.failed(kind, &path);
                            self.error(format!("image « {path} » : {e}"));
                        }
                    }
                }
                Kind::File => {}
                Kind::Light => {
                    let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
                    let (text, data) = bytes.split_at(end);
                    let text = String::from_utf8_lossy(text);
                    let data = data.get(1..).unwrap_or_default();
                    match se_render::BakedLight::from_files(&text, data) {
                        Ok(light) => {
                            (self.assets.lights).insert(path, Slot::Ready(Rc::new(light)));
                        }
                        Err(e) => {
                            self.failed(kind, &path);
                            self.error(format!("lumière précalculée « {path} » : {e}"));
                        }
                    }
                }
                Kind::Model => {
                    let Some(Ok(three)) = self.three.as_mut() else {
                        continue;
                    };
                    let text = || String::from_utf8(bytes.clone()).map_err(std::io::Error::other);
                    let read = match se_look::tree_shape(&path, text) {
                        Some(shape) => shape.and_then(|s| se_look::tree_model(&s, WEB_TREE, &path)),
                        None => ModelData::from_glb_bytes(&bytes, &path),
                    };
                    let loaded = read.and_then(|mut data| {
                        let mut turning = (Vec::new(), Vec::new());
                        for (blades, part) in se_look::take_blades(&bytes, &mut data) {
                            turning.1.push(three.load_model(&self.gpu, &part)?);
                            turning.0.push(blades);
                        }
                        Ok((three.load_model(&self.gpu, &data)?, turning))
                    });
                    match loaded {
                        Ok((id, turning)) => {
                            if !turning.0.is_empty() {
                                self.assets.blades.insert(path.clone(), turning);
                            }
                            self.assets.models.insert(path, Slot::Ready(id));
                        }
                        Err(e) => {
                            self.failed(kind, &path);
                            self.error(format!("modèle « {path} » : {e}"));
                        }
                    }
                }
            }
        }
    }

    /// Où en sont les fichiers de la partie.
    #[must_use]
    pub fn files(&self) -> Files {
        fn add<T>(files: &mut Files, slots: &HashMap<String, Slot<T>>) {
            for (path, slot) in slots {
                files.total += 1;
                files.done += usize::from(!matches!(slot, Slot::Loading));
                if matches!(slot, Slot::Failed) {
                    files.failed.push(path.clone());
                }
            }
        }
        let mut files = Files::default();
        add(&mut files, &self.assets.images);
        add(&mut files, &self.assets.models);
        files.failed.sort_unstable();
        files
    }

    /// Redemande les fichiers absents.
    pub fn retry_failed(&mut self) {
        let images = &mut self.assets.images;
        images.retain(|_, slot| !matches!(slot, Slot::Failed));
        let models = &mut self.assets.models;
        models.retain(|_, slot| !matches!(slot, Slot::Failed));
    }

    /// Dossier des assets, terminé par `/`.
    pub fn assets_base(&self) -> &str {
        &self.assets.base
    }

    /// Télécharge les fichiers que la partie demande (terrains).
    pub fn request_files(&self, paths: Vec<String>) {
        for path in paths {
            self.assets.request(Kind::File, &path);
        }
    }

    /// Fichiers demandés par [`Self::request_files`] et arrivés depuis.
    pub fn take_files(&mut self) -> Vec<(String, Result<Vec<u8>, String>)> {
        let mut inbox = self.assets.inbox.borrow_mut();
        let (files, others) = inbox.drain(..).partition(|(kind, ..)| *kind == Kind::File);
        *inbox = others;
        let files: Vec<(Kind, String, Result<Vec<u8>, String>)> = files;
        files.into_iter().map(|(_, path, r)| (path, r)).collect()
    }

    fn failed(&mut self, kind: Kind, path: &str) {
        match kind {
            Kind::File => {}
            Kind::Light => {
                self.assets.lights.insert(path.to_owned(), Slot::Failed);
            }
            // Même remplacement voyant que sur PC : l'objet reste à sa place et à sa taille.
            Kind::Image => {
                let stand_in = se_look::builtin_image(se_look::MISSING_IMAGE)
                    .and_then(Result::ok)
                    .and_then(|image| {
                        let size = (image.width(), image.height());
                        let id = self.sprites.load_texture(&self.gpu, &image).ok()?;
                        Some((id, size))
                    });
                let slot = stand_in.map_or(Slot::Failed, Slot::Ready);
                self.assets.images.insert(path.to_owned(), slot);
            }
            Kind::Model => {
                let stand_in = match self.three.as_mut() {
                    Some(Ok(three)) => ModelData::builtin(se_render::MISSING_MODEL)
                        .and_then(|data| three.load_model(&self.gpu, &data).ok()),
                    _ => None,
                };
                let slot = stand_in.map_or(Slot::Failed, Slot::Ready);
                self.assets.models.insert(path.to_owned(), slot);
            }
        }
    }

    /// Taille du canvas = taille affichée × densité de pixels.
    fn fit_canvas(&mut self) {
        let ratio = web_sys::window()
            .map_or(1.0, |w| w.device_pixel_ratio())
            .min(self.max_density);
        let w = (f64::from(self.canvas.client_width()) * ratio)
            .round()
            .max(1.0) as u32;
        let h = (f64::from(self.canvas.client_height()) * ratio)
            .round()
            .max(1.0) as u32;
        if (w, h) != (self.config.width, self.config.height) {
            self.canvas.set_width(w);
            self.canvas.set_height(h);
            self.config.width = w;
            self.config.height = h;
            self.surface.configure(&self.gpu.device, &self.config);
        }
    }

    /// Taille de l'image (pixels).
    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        (self.config.width, self.config.height)
    }

    /// Appelle `done` quand la carte graphique a fini tout ce qui lui a été envoyé.
    pub fn when_done(&self, done: impl FnOnce() + Send + 'static) {
        self.gpu.queue.on_submitted_work_done(done);
    }

    /// Taille de l'image dans la page (px CSS).
    #[must_use]
    pub fn page_size(&self) -> Vec2 {
        let (w, h) = (self.canvas.client_width(), self.canvas.client_height());
        Vec2::new(w.max(1) as f32, h.max(1) as f32)
    }

    /// La carte est en 3D et ce navigateur ne sait pas la dessiner.
    #[must_use]
    pub fn lacks_3d(&self) -> bool {
        matches!(self.three, Some(Err(_)))
    }

    /// Sprites des écrans ouverts, vus par `camera`.
    fn ui_sprites(&mut self, flow: &UiFlow, camera: &Camera2d) -> Vec<Sprite> {
        let size = (self.config.width, self.config.height);
        self.ui_images.extend(self.ui.wanted_images());
        let (assets, ui) = (&mut self.assets, &mut self.ui);
        self.ui_images.retain(|path| match assets.image(path) {
            Some((texture, size)) => {
                ui.give_image(path, texture, size);
                false
            }
            None => !matches!(assets.images.get(path), Some(Slot::Failed)),
        });
        let mut textures = UiTextures {
            gpu: &self.gpu,
            sprites: &mut self.sprites,
        };
        match ui.sprites_layers(&mut textures, &flow.visible(), camera, size) {
            Ok(sprites) => sprites,
            Err(e) => {
                self.error(format!("interface : {e}"));
                Vec::new()
            }
        }
    }

    /// Écrans du jeu, puis celui du chargement.
    fn overlay(&mut self, screens: Option<&UiFlow>, camera: &Camera2d) -> Vec<Sprite> {
        let mut sprites = screens
            .map(|flow| self.ui_sprites(flow, camera))
            .unwrap_or_default();
        let Some(mut cover) = self.cover.take() else {
            return sprites;
        };
        for path in cover.renderer().wanted_images() {
            if !self.cover_images.contains(&path) {
                self.cover_images.push(path);
            }
        }
        let assets = &mut self.assets;
        self.cover_images.retain(|path| match assets.image(path) {
            Some((texture, size)) => {
                cover.renderer().give_image(path, texture, size);
                false
            }
            None => !matches!(assets.images.get(path), Some(Slot::Failed)),
        });
        let size = (self.config.width, self.config.height);
        let mut textures = UiTextures {
            gpu: &self.gpu,
            sprites: &mut self.sprites,
        };
        match cover.sprites(&mut textures, camera, size) {
            Ok(more) => sprites.extend(more),
            Err(e) => self.error(format!("écran de chargement : {e}")),
        }
        self.cover = Some(cover);
        sprites
    }

    /// Dessine une image. `dt` : secondes depuis la précédente ; `screens` : écrans du jeu,
    /// par-dessus la partie.
    pub fn draw(&mut self, scene: &WebScene, dt: f32, screens: Option<&UiFlow>) {
        self.draw_with(scene, dt, screens, &mut |_| Ok(()));
    }

    /// Comme [`Self::draw`] ; `extra` ajoute à l'image 3D ce que `scene` ne décrit pas (morceaux,
    /// foule).
    pub fn draw_with(
        &mut self,
        scene: &WebScene,
        dt: f32,
        screens: Option<&UiFlow>,
        extra: &mut dyn FnMut(Extra3d<'_>) -> Result<(), String>,
    ) {
        self.fit_canvas();
        self.receive_assets();
        if scene.is_3d && self.three.is_none() {
            // WebGL2 accepte de créer le rendu 3D, puis ne dessine rien et ne signale rien.
            let three = if self.backend == "WebGL2" {
                Err("il demande WebGPU".to_owned())
            } else {
                Renderer3d::new(&self.gpu, self.render_format).map_err(|e| e.to_string())
            };
            if let Err(e) = &three {
                self.error(format!(
                    "rendu 3D indisponible avec {} ({e}) : repères à la place",
                    self.backend
                ));
            }
            self.three = Some(three);
        }
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f)
            | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            _ => {
                self.surface.configure(&self.gpu.device, &self.config);
                return;
            }
        };
        let target = frame.texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(self.render_format),
            ..Default::default()
        });
        let mut encoder = self
            .gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("toile.frame"),
            });
        let size = (self.config.width, self.config.height);
        let scene_3d = scene.is_3d && matches!(self.three, Some(Ok(_)));
        let result = if scene_3d {
            self.draw_3d((scene, dt), extra, &mut encoder, &target, size)
                .and_then(|()| {
                    let camera = Camera2d::new(Vec2::ZERO, VIEW_HEIGHT);
                    let sprites = self.overlay(screens, &camera);
                    if sprites.is_empty() {
                        return Ok(());
                    }
                    self.sprites
                        .draw_over(&self.gpu, &mut encoder, &target, size, &camera, &sprites)
                        .map_err(|e| e.to_string())
                })
        } else {
            self.draw_2d(scene, &mut encoder, &target, size, screens)
        };
        if let Err(e) = result {
            self.error(e);
        }
        let readback = (self.config.usage.contains(wgpu::TextureUsages::COPY_SRC)
            && self.capture.is_none()
            && capture_wanted())
        .then(|| self.copy_frame(&mut encoder, &frame.texture));
        match self.three.as_mut() {
            // Le temps d'envoi compte dans le profil de l'image 3D (phase 105).
            Some(Ok(three)) if scene_3d => three.submit(&self.gpu, encoder),
            _ => {
                self.gpu.queue.submit([encoder.finish()]);
            }
        }
        self.gpu.queue.present(frame);
        if let Some(readback) = readback {
            let slot = Arc::new(Mutex::new(Some(readback)));
            let done = slot.clone();
            if let Some(r) = slot.lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
                r.buffer
                    .slice(..)
                    .map_async(wgpu::MapMode::Read, move |result| {
                        if result.is_ok()
                            && let Some(r) =
                                done.lock().unwrap_or_else(PoisonError::into_inner).take()
                        {
                            finish_capture(&r);
                        }
                    });
            }
            self.capture = Some(slot);
        }
        // WebGL2 : les lectures GPU ne se terminent qu'à l'interrogation du périphérique.
        if self.capture.is_some() {
            let _ = self.gpu.device.poll(wgpu::PollType::Poll);
        }
        // Capture lue : une autre peut être demandée.
        if self
            .capture
            .as_ref()
            .is_some_and(|c| c.lock().is_ok_and(|read| read.is_none()))
        {
            self.capture = None;
        }
    }

    /// Copie l'image `texture` dans un tampon lisible.
    fn copy_frame(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        texture: &wgpu::Texture,
    ) -> CaptureReadback {
        let (w, h) = (self.config.width, self.config.height);
        let padded_row = (w * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let buffer = self.gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("toile.capture"),
            size: u64::from(padded_row) * u64::from(h),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_row),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        CaptureReadback {
            buffer,
            size: (w, h),
            padded_row,
            bgra: matches!(
                self.config.format,
                wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
            ),
        }
    }

    fn marker(&self, position: Vec2, size: f32, color: [f32; 4]) -> Option<Sprite> {
        self.disc.map(|texture| Sprite {
            color,
            ..Sprite::new(texture, position, Vec2::splat(size))
        })
    }

    fn draw_2d(
        &mut self,
        scene: &WebScene,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        size: (u32, u32),
        screens: Option<&UiFlow>,
    ) -> Result<(), String> {
        let mut report = RenderReport {
            mode: "2d",
            errors: std::mem::take(&mut self.report.errors),
            ..RenderReport::default()
        };
        if let Some(own) = scene.own() {
            let p = own.transform.translation;
            let center = self.view_center.get_or_insert(p);
            *center += (p - *center) * 0.15;
        }
        let center = self.view_center.unwrap_or(Vec2::ZERO);
        let aspect = size.0.max(1) as f32 / size.1.max(1) as f32;
        let height = self.view_2d.y.max(self.view_2d.x / aspect);
        let camera = Camera2d::new(center, height);
        self.view = Some(View::Flat { center, height });
        let mut sprites = Vec::with_capacity(scene.entities.len());
        let mut ordered: Vec<_> = scene.entities.iter().collect();
        ordered.sort_by_key(|e| e.look.sprite.as_ref().map_or(0, |s| s.layer));
        for e in ordered {
            let t = &e.transform;
            // Rien à montrer (caméra, zone, monde 3D sans rendu 3D : repère).
            if e.look.sprite.is_none() && !scene.is_3d && !e.own {
                continue;
            }
            let drawn = e.look.sprite.as_ref().and_then(|s| {
                let (texture, texture_size) = self.assets.image(&s.image)?;
                Some(Sprite {
                    rotation: t.rotation,
                    color: s.color,
                    filter: s.filter.map(to_filter),
                    uv: s.region.map_or(Sprite::FULL_UV, |rect| {
                        Sprite::uv_from_pixels(rect, texture_size)
                    }),
                    ..Sprite::new(texture, t.translation, s.size * t.scale)
                })
            });
            match drawn {
                Some(sprite) => {
                    report.sprites += 1;
                    sprites.push(sprite);
                }
                None if e.look.sprite.is_some() => report.loading += 1,
                None => {
                    report.markers += 1;
                    sprites.extend(self.marker(t.translation, MARKER_SIZE, marker_color(e)));
                }
            }
        }
        self.report = report;
        sprites.extend(self.overlay(screens, &camera));
        self.sprites
            .draw(&self.gpu, encoder, target, size, &camera, &sprites)
            .map_err(|e| e.to_string())
    }

    fn draw_3d(
        &mut self,
        (scene, dt): (&WebScene, f32),
        extra: &mut dyn FnMut(Extra3d<'_>) -> Result<(), String>,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        size: (u32, u32),
    ) -> Result<(), String> {
        let mut report = RenderReport {
            mode: "3d",
            errors: std::mem::take(&mut self.report.errors),
            ..RenderReport::default()
        };
        let Some(Ok(three)) = self.three.as_mut() else {
            return Ok(());
        };
        // Loin du centre du monde, l'image se mesure depuis un point proche du joueur.
        let eye = scene.own().and_then(|e| e.transform3d);
        self.origin =
            se_render::render_origin(eye.map_or(DVec3::ZERO, |t| t.position()), self.origin);
        let origin = self.origin;
        let time = scene.time;
        let mean_wind = scene
            .environment
            .map_or(Vec3::ZERO, |e| Vec3::new(e.wind[0], 0.0, e.wind[1]));
        let wind_at = |at: Vec3| scene.wind.as_ref().map_or(mean_wind, |w| w.mean_at(at));
        let mut instances = Vec::with_capacity(scene.entities.len());
        let (mut lights, mut volumes, mut particles) = (Vec::new(), Vec::new(), Vec::new());
        let (mut decals, mut grass, mut hearths) = (Vec::new(), Vec::new(), Vec::new());
        let mut style = se_render::StyleSettings::default();
        let mut map_camera = None;
        let mut map_photo = None;
        let mut turning_seen = Vec::new();
        let piloted: Vec<u32> = (scene.entities.iter())
            .filter_map(|e| e.look.drives)
            .collect();
        for e in &scene.entities {
            let look = &*e.look;
            if let Some(s) = &look.style {
                style = se_look::style_settings(s);
            }
            let Some(t) = &e.transform3d else {
                continue;
            };
            let placed = t.seen_from(origin);
            let key = u64::from(e.net_id);
            if let (None, Some(camera)) = (map_camera, &look.camera) {
                map_camera = Some(se_look::to_render_camera(t, camera, origin));
                map_photo = look.photo.as_ref().filter(|p| p.enabled);
            }
            let start = look.start.map_or(0.0, |s| s.start).min(time);
            if let Some(fire) = &look.fire {
                let burned = look.start.and_then(|s| s.stop.map(|stop| stop - s.start));
                volumes.extend(se_look::volume_system(
                    (key, placed.translation),
                    fire,
                    (start, burned),
                    wind_at(t.translation + Vec3::Y * 2.0),
                ));
            } else if let Some(heat) = &look.heat {
                hearths.extend(se_look::Hearth::of(key, heat, t));
            }
            if let Some(emitter) = &look.emitter {
                let mut system = se_look::particle_system(key, placed.matrix(), emitter);
                let at = t.translation + Vec3::Y * 0.5;
                system.params.wind = wind_at(at);
                system.params.wind_above = wind_at(at + Vec3::Y * 8.0);
                system.params.start = start;
                particles.push(system);
            }
            if let Some(decal) = &look.decal {
                decals.push(se_look::decal_instance(placed.matrix(), decal));
            }
            // Une carte du sol n'est pas lue dans le navigateur : à plat, l'herbe flotterait.
            if let Some(field) = look.grass.as_ref().filter(|g| g.ground.is_none()) {
                grass.push(se_look::grass_patch(placed.translation, field));
            }
            if let Some(light) = &look.light {
                let mut lamp = se_look::lamp(light, &placed);
                if self.post.light_scale == se_render::LightScale::Real {
                    lamp.intensity *= se_look::flux_kept(light);
                }
                if lamp.modelled {
                    let (gpu, assets) = (&self.gpu, &mut self.assets);
                    let mut load = |path: &str| {
                        assets
                            .model(path, gpu, three)
                            .ok_or("modèle intégré absent")
                    };
                    se_look::push_surface(&mut instances, &lamp, &placed, &mut load)?;
                }
                lights.push(lamp);
            }
            let Some(model) = &look.model else {
                continue;
            };
            let Some(id) = self.assets.model(&model.model, &self.gpu, three) else {
                report.loading += 1;
                continue;
            };
            let mut instance = ModelInstance::new(id, placed.matrix());
            instance.tint = model.tint;
            instance.material = look.material.as_ref().map(se_look::material_override);
            if let Some(anim) = &e.animation
                && let Ok(clip) = three.clip_index(id, &anim.clip)
            {
                instance.pose = Some(AnimationPose {
                    clip: Some(clip),
                    time: anim.time,
                    looping: anim.looping,
                });
                report.animated += 1;
            }
            if let Some((blades, parts)) = self.assets.blades.get(&model.model) {
                let at = t.position();
                let engine = self.engines.entry(e.net_id).or_insert_with(|| Engine {
                    spin: BladeSpin::default(),
                    last: at,
                    speed: 0.0,
                });
                let moved = at.distance(engine.last);
                engine.last = at;
                if dt > 1e-4 && moved < JUMP {
                    let now = moved as f32 / dt;
                    engine.speed += (now - engine.speed) * (1.0 - (-8.0 * dt).exp());
                }
                let wanted = look.flies.map_or(0.0, |flies| {
                    BladeSpin::seen_regime(flies, piloted.contains(&e.net_id), engine.speed)
                });
                engine.spin.advance(blades, wanted, dt);
                let disc = self.assets.models.get(DISC).and_then(|slot| match slot {
                    Slot::Ready(id) => Some(*id),
                    _ => None,
                });
                for ((b, part), turn) in blades.iter().zip(parts).zip(&engine.spin.turns) {
                    let blur = engine.spin.blur(b);
                    let place = se_look::blade_pose(instance.transform, b, *turn);
                    let mut turning = ModelInstance::new(*part, place);
                    turning.tint = se_look::blade_tint(model.tint, blur);
                    turning.material = instance.material;
                    instances.push(turning);
                    if let Some(disc) = disc.filter(|_| blur > 0.01) {
                        let (place, haze) = se_look::blade_haze(instance.transform, b, blur);
                        let mut flat = ModelInstance::new(disc, place);
                        flat.material = Some(haze);
                        instances.push(flat);
                    }
                }
                turning_seen.push(e.net_id);
                if wanted > 0.0 {
                    report.blades += blades.len();
                }
            }
            instances.push(instance);
        }
        self.engines.retain(|id, _| turning_seen.contains(id));
        if !self.engines.is_empty() {
            // Prêt à l'image suivante.
            self.assets.model(DISC, &self.gpu, three);
        }
        let mut crowd = Vec::new();
        extra(Extra3d {
            gpu: &self.gpu,
            three: &mut *three,
            origin,
            instances: &mut instances,
            crowd: &mut crowd,
        })?;
        volumes.extend(
            self.fires
                .volumes(hearths, time, wind_at)
                .into_iter()
                .map(|mut fire| {
                    fire.position = (fire.position.as_dvec3() - origin).as_vec3();
                    fire
                }),
        );
        (report.lights, report.fires, report.particles) =
            (lights.len(), volumes.len(), particles.len());
        report.models = instances.len();
        let aspect = size.0.max(1) as f32 / size.1.max(1) as f32;
        let mut post = self.post.clone();
        let camera = match eye {
            Some(t) => {
                let p = t.position();
                let focus = self.focus3d.get_or_insert(p);
                *focus += (p - *focus) * 0.15;
                let focus = (*focus - origin).as_vec3();
                Camera3d::look_at(focus + FOLLOW_OFFSET, focus + Vec3::Y)
            }
            None => match map_camera.map_or_else(
                || three.scene_bounds(&instances).map(Err),
                |camera| Some(Ok(camera)),
            ) {
                Some(Ok(mut camera)) => {
                    if let Some(photo) = map_photo {
                        let fov = photo.fov_for(camera.fov_y.to_degrees(), aspect);
                        camera.fov_y = fov.to_radians();
                        post.camera = se_look::physical_camera(photo, aspect);
                    }
                    camera
                }
                Some(Err((min, max))) => {
                    Camera3d::framing(min, max, Vec3::new(0.0, 0.6, 1.0), aspect)
                }
                None => Camera3d::look_at(FOLLOW_OFFSET, Vec3::Y),
            },
        };
        self.view = Some(View::Deep {
            eye: origin + camera.position.as_dvec3(),
            target: origin + camera.target.as_dvec3(),
            fov_y: camera.fov_y,
        });
        let mut sky = scene
            .environment
            .as_ref()
            .map(|env| se_look::sky_from_environment(env, time));
        // Ciel vivant : ses nuages, et le temps qu'il fait là où se trouve la caméra.
        let clouds = match (&scene.living_sky, &scene.environment, &mut sky) {
            (Some(living), Some(env), Some(sky)) => {
                let place = (origin + camera.position.as_dvec3(), origin);
                let clouds = self.living.scene(living, env, place, true);
                se_look::weather_at(sky, (living, env), &clouds, (camera.position, origin));
                Some(clouds)
            }
            _ => None,
        };
        // L'environnement décide du soleil (heure, saison, nuages), comme sur PC.
        let light = match (&sky, &scene.sun) {
            (Some(sky), _) => sky.light(),
            (None, Some(sun)) => se_look::sun(sun),
            (None, None) => DirectionalLight::default(),
        };
        let baked = (scene.baked.as_ref()).and_then(|path| self.assets.light(path));
        let frame = Frame3d {
            light,
            baked: baked.as_deref(),
            post,
            dt,
            time,
            sky,
            clouds: clouds.as_ref(),
            style,
            point_lights: &lights,
            volumes: &volumes,
            particles: &particles,
            decals: &decals,
            grass: &grass,
            crowd: &crowd,
            continuous: true,
            origin,
            ..Frame3d::new(camera, &instances)
        }
        .in_light_scale();
        let result = three
            .draw(&self.gpu, encoder, target, size, &frame)
            .map_err(|e| e.to_string());
        report.baked_light = three.baked_status().active;
        self.report = report;
        result
    }
}
