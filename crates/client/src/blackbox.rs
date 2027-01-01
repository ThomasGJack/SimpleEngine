//! Ce que la boîte noire ([`se_debug::blackbox`]) relève dans le jeu et dans l'éditeur.
//!
//! Presque rien à chaque image ; le monde et le rendu sont lus deux fois par seconde, le contenu
//! de la mémoire toutes les cinq secondes.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use se_audio::AudioEngine;
use se_core::{SceneLoads, TickProfile, memory_report};
use se_debug::ProfilerHandle;
use se_debug::blackbox::{Activity, BlackBox, Facts, Holder, Metric, Values, VideoProbe, round2};
use se_ecs::RenderInfo;
use se_ecs::world::World;
use se_render::{GpuContext, Renderer3d};

/// Étapes, passes et éléments cités à chaque relevé.
const NAMED: usize = 5;

/// Ce que l'application fait, et ce qu'elle montre de sa dernière image.
pub struct Seen<'a> {
    /// Un changement commence un nouvel enregistrement.
    pub activity: Activity,
    /// Scène ouverte.
    pub scene: Option<&'a Path>,
    /// Partie en pause.
    pub paused: bool,
    /// Durée (ms) des images montrées depuis le dernier appel, voir [`BlackBox::frame`].
    pub images: Option<&'a [f64]>,
    /// Attente de l'écran comprise dans l'image (ms).
    pub waited_ms: f64,
    /// Moteur 3D de la vue.
    pub three: Option<&'a Renderer3d>,
    /// Sons du jeu.
    pub audio: Option<&'a AudioEngine>,
    /// Taille de l'image (pixels).
    pub size: Option<(u32, u32)>,
}

impl Seen<'_> {
    /// Rien d'autre que ce que fait le moteur.
    #[must_use]
    pub const fn new(activity: Activity) -> Self {
        Self {
            activity,
            scene: None,
            paused: false,
            images: None,
            waited_ms: 0.0,
            three: None,
            audio: None,
            size: None,
        }
    }
}

/// Alimente la boîte noire d'un monde, image après image.
#[derive(Default)]
pub struct Feed {
    scenes: Option<SceneLoads>,
    scene: Option<PathBuf>,
    paused: bool,
    size: Option<(u32, u32)>,
    quality: Option<String>,
    ticks: u64,
    /// Programmes graphiques compilés : pour la dernière image lue, puis depuis le lancement.
    compiled: (u32, f32),
    compiled_before: u32,
}

fn mb(bytes: u64) -> f64 {
    #[allow(clippy::cast_precision_loss)]
    let bytes = bytes as f64;
    bytes / (1024.0 * 1024.0)
}

/// Les plus gros éléments, en Mo ; ceux qui ne pèsent rien sont tus.
/// Les éléments de même nom (formes calculées, modèle posé sous plusieurs réglages) s'additionnent.
fn largest(items: impl IntoIterator<Item = (String, u64)>) -> Vec<(String, f64)> {
    let mut sums: BTreeMap<String, u64> = BTreeMap::new();
    for (name, bytes) in items {
        *sums.entry(name).or_default() += bytes;
    }
    let mut items: Vec<(String, u64)> = sums.into_iter().filter(|(_, b)| *b >= 10_486).collect();
    items.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    items.truncate(NAMED);
    (items.into_iter())
        .map(|(name, bytes)| (name, round2(mb(bytes))))
        .collect()
}

fn holder(name: &str, bytes: u64, items: Vec<(String, u64)>) -> Option<Holder> {
    (bytes >= 10_486).then(|| Holder {
        name: name.to_owned(),
        mb: round2(mb(bytes)),
        largest: largest(items),
    })
}

/// Chemin court d'un fichier : à partir du dossier des assets. Une forme calculée par le moteur
/// n'a pas de fichier : son origine est sa description (`{"gear":{…}}`).
fn short(path: &str) -> String {
    if path.is_empty() {
        return "forme calculée".to_owned();
    }
    if let Some(kind) = (path.strip_prefix("{\"")).and_then(|rest| rest.split('"').next()) {
        return format!("forme calculée ({kind})");
    }
    let path = path.replace('\\', "/");
    match path.rsplit_once("/assets/") {
        Some((_, inside)) => inside.to_owned(),
        None => (path.rsplit_once('/')).map_or(path.clone(), |(_, file)| file.to_owned()),
    }
}

/// Ce qui occupe la mémoire vive, puis les modèles les plus gros en mémoire vidéo.
fn memory(world: &World, seen: &Seen) -> (Vec<Holder>, Vec<(String, f64)>) {
    let mut ram = Vec::new();
    let mut video = Vec::new();
    if let Some(three) = seen.three {
        let models = three.model_memory();
        let list = |bytes: fn(&se_render::ModelMemory) -> u64| -> Vec<(String, u64)> {
            (models.iter())
                .map(|m| (short(&m.origin), bytes(m)))
                .collect()
        };
        let all = models.iter().map(|m| m.ram).sum();
        ram.extend(holder("modèles 3D et leurs textures", all, list(|m| m.ram)));
        video = largest(list(|m| m.video));
    }
    if let Some(audio) = seen.audio {
        let sounds: Vec<(String, u64)> = (audio.sound_memory())
            .map(|(path, bytes)| (short(&path.display().to_string()), bytes))
            .collect();
        ram.extend(holder(
            "sons décodés",
            sounds.iter().map(|s| s.1).sum(),
            sounds,
        ));
    }
    let objects = memory_report(world);
    ram.extend(holder(
        "objets du monde",
        objects.component_bytes,
        (objects.top(NAMED).iter())
            .map(|c| (format!("{} × {}", c.entities, c.name), c.bytes))
            .collect(),
    ));
    ram.extend(holder("scripts", script_bytes(world), Vec::new()));
    let clips = se_anim::clip_memory().bytes;
    ram.extend(holder("animations", clips, Vec::new()));
    (ram, video)
}

fn script_bytes(world: &World) -> u64 {
    world
        .get_non_send::<se_script::ScriptHost>()
        .map_or(0, |host| host.used_memory() as u64)
}

/// Place de la caméra du jeu.
fn camera(world: &mut World) -> Option<[f64; 3]> {
    let solid = world
        .query_filtered::<&se_ecs::Transform3d, se_ecs::query::With<se_ecs::Camera3d>>()
        .iter(world)
        .next()
        .map(|t| t.translation);
    let point = solid.or_else(|| {
        se_script_api::camera::view_2d(world, 1.0).map(|(center, _)| center.extend(0.0))
    })?;
    Some([point.x.into(), point.y.into(), point.z.into()])
}

impl Feed {
    /// À appeler après chaque image, une fois le profileur refermé.
    pub fn frame(&mut self, world: &mut World, profiler: &ProfilerHandle, seen: &Seen) {
        let Some(recorder) = world.get_resource::<BlackBox>().cloned() else {
            return;
        };
        let on = recorder.is_on();
        let frame = {
            let mut profiler = profiler.lock();
            profiler.watch(on);
            profiler.take_last()
        };
        let Some(frame) = frame.filter(|_| on) else {
            return;
        };
        if recorder.activity() != Some(seen.activity) {
            let scene = seen.scene.map(|s| short(&s.display().to_string()));
            recorder.begin(seen.activity, scene.as_deref());
            *self = Self {
                scenes: world.get_resource().copied(),
                scene: seen.scene.map(Path::to_path_buf),
                ticks: self.ticks,
                compiled: self.compiled,
                compiled_before: self.compiled_before,
                ..Self::default()
            };
        }
        self.note_events(world, &recorder, seen);
        let need = recorder.frame(&frame, seen.waited_ms, seen.images);
        if need.hitch {
            recorder.explain_hitch(self.hitch_causes(world, seen));
        }
        if let Some(p) = seen.three.map(Renderer3d::profile) {
            self.compiled = (p.pipelines_created, p.pipelines_ms);
        }
        self.ticks = world.get_resource().map_or(0, TickProfile::ticks);
        if need.facts {
            recorder.complete(self.facts(world, seen, need.memory));
        }
    }

    /// Note les changements qui expliquent une mesure : scène, taille de l'image, qualité.
    fn note_events(&mut self, world: &World, recorder: &BlackBox, seen: &Seen) {
        let scenes = world.get_resource::<SceneLoads>().copied();
        if seen.scene != self.scene.as_deref() {
            self.scene = seen.scene.map(Path::to_path_buf);
            if let Some(scene) = seen.scene {
                recorder.event(format!(
                    "scène {} ouverte",
                    short(&scene.display().to_string())
                ));
            }
        } else if scenes != self.scenes {
            recorder.event("scène chargée");
        }
        self.scenes = scenes;
        if seen.paused != self.paused {
            self.paused = seen.paused;
            recorder.event(if seen.paused { "pause" } else { "reprise" });
        }
        if seen.size != self.size {
            if let Some((w, h)) = seen.size {
                recorder.event(format!("image en {w} × {h} pixels"));
            }
            self.size = seen.size;
        }
    }

    /// Ce qui a retardé une image, quand le moteur le sait.
    fn hitch_causes(&self, world: &World, seen: &Seen) -> Vec<(String, f64)> {
        let mut causes = Vec::new();
        if let Some(ticks) = world.get_resource::<TickProfile>()
            && ticks.ticks() != self.ticks
        {
            causes.extend(
                (ticks.heaviest_last(3).into_iter())
                    .filter(|(_, ms)| *ms >= 1.0)
                    .map(|(name, ms)| (format!("logique : {name}"), ms)),
            );
        }
        if let Some(p) = seen.three.map(Renderer3d::profile)
            && p.pipelines_ms >= 1.0
            && (p.pipelines_created, p.pipelines_ms) != self.compiled
        {
            causes.push((
                format!("{} programmes graphiques compilés", p.pipelines_created),
                f64::from(p.pipelines_ms),
            ));
        }
        causes
    }

    fn facts(&mut self, world: &mut World, seen: &Seen, with_memory: bool) -> Facts {
        let mut values = Values::default();
        let mut facts = Facts::default();
        #[allow(clippy::cast_precision_loss)]
        let count = |n: usize| n as f64;
        values.set(
            Metric::Entities,
            f64::from(world.entities().count_spawned()),
        );
        if let Some(ticks) = world
            .get_resource::<TickProfile>()
            .filter(|t| t.ticks() > 0)
        {
            values.set(Metric::TickMs, ticks.mean_ms());
            facts.systems = (ticks.heaviest(NAMED).into_iter())
                .filter(|(_, ms)| *ms >= 0.01)
                .map(|(name, ms)| (name, round2(ms)))
                .collect();
        }
        if let Some(physics) = world.get_resource::<se_physics::Physics3d>() {
            let stats = physics.stats();
            values.set(Metric::Bodies, count(stats.bodies));
            values.set(Metric::BodiesAwake, count(stats.active_bodies));
        }
        values.set(Metric::ScriptsMb, mb(script_bytes(world)));
        if let Some(p) = seen.three.map(Renderer3d::profile) {
            values.set(Metric::SubmitMs, f64::from(p.submit_ms));
            values.set(Metric::ModelsVideoMb, f64::from(p.streaming.resident_mb));
            let hidden = p.main_drawn.saturating_sub(p.main_occluded);
            values.set(Metric::Drawn, f64::from(hidden));
            values.set(Metric::DrawCalls, f64::from(p.draw_calls));
            #[allow(clippy::cast_precision_loss)]
            values.set(Metric::Triangles, p.triangles as f64);
            // Tous fils confondus : la plupart se compilent à côté du jeu.
            let compiled = se_render::pipelines_compiled();
            values.set(
                Metric::Pipelines,
                f64::from(compiled.wrapping_sub(self.compiled_before)),
            );
            self.compiled_before = compiled;
            let mut passes: Vec<(String, f64)> = (p.passes.iter())
                .filter(|pass| pass.ms >= 0.01)
                .map(|pass| (pass.name.to_string(), round2(f64::from(pass.ms))))
                .collect();
            passes.sort_by(|a, b| b.1.total_cmp(&a.1));
            passes.truncate(NAMED);
            facts.passes = passes;
        }
        facts.values = values;
        facts.at = camera(world);
        self.note_quality(world);
        if with_memory {
            let (ram, video) = memory(world, seen);
            facts.ram = Some(ram);
            facts.video_models = video;
        }
        facts
    }

    fn note_quality(&mut self, world: &World) {
        let now = world.get_resource::<RenderInfo>().and_then(|info| {
            let wanted = info.editor_quality.as_deref();
            wanted
                .or_else(|| info.effective["quality"].as_str())
                .map(str::to_owned)
        });
        if now != self.quality {
            if let (Some(quality), Some(recorder)) = (&now, world.get_resource::<BlackBox>()) {
                recorder.event(format!("qualité d'image : {quality}"));
            }
            self.quality = now;
        }
    }
}

/// Catégories de la mémoire vidéo : la première dont un mot est dans le nom l'emporte.
const VIDEO_KINDS: &[(&str, &[&str])] = &[
    ("interface de l'éditeur", &["egui", "editor"]),
    ("lancer de rayons", &["tlas", "blas", "rt_"]),
    (
        "lumière indirecte",
        &["lueur", "light_cache", "photon", "probe", "light_surface"],
    ),
    ("ombres", &["shadow"]),
    (
        "ciel et nuages",
        &["sky", "vault", "cloud", "heavens", "rain"],
    ),
    (
        "foule, herbe et objets en masse",
        &[
            "massive", "impostor", "grass", "nature", "myriade", "swarm", "crowd",
        ],
    ),
    (
        "eau, fumée et particules",
        &[
            "sea",
            "liquid",
            "caustic",
            "wake",
            "volume",
            "particles",
            "grains",
            "rubble",
            "shards",
        ],
    ),
    ("géométrie fine (Maille)", &["maille"]),
    (
        "modèles : maillages",
        &["mesh_", "morph", "joints", "instances"],
    ),
    ("textures", &["texture", "sprite", "model_map"]),
    (
        "images de travail et effets",
        &[
            "hdr",
            "post",
            "velocity",
            "depth",
            "hiz",
            "occlu",
            "mirror",
            "vitrail",
            "target",
            "bloom",
            "ldr",
            "smaa",
            "normal",
            "indirect",
            "exposure",
            "ssao",
            "ssr",
            "taa",
            "upscale",
            "light",
            "veil",
            "offscreen",
        ],
    ),
    ("transferts", &["staging", "readback", "upload"]),
];

fn video_kind(label: &str) -> &'static str {
    let label = label.to_lowercase();
    VIDEO_KINDS
        .iter()
        .find(|(_, words)| words.iter().any(|w| label.contains(w)))
        .map_or("autres", |(kind, _)| kind)
}

fn video_holders(allocations: impl IntoIterator<Item = (String, u64)>) -> Vec<Holder> {
    let mut kinds: BTreeMap<&str, (u64, BTreeMap<String, u64>)> = BTreeMap::new();
    for (name, bytes) in allocations {
        let kind = kinds.entry(video_kind(&name)).or_default();
        kind.0 += bytes;
        let name = name.trim_start_matches("se_render.").to_owned();
        *kind.1.entry(name).or_default() += bytes;
    }
    let mut out: Vec<Holder> = (kinds.into_iter())
        .filter_map(|(kind, (bytes, items))| holder(kind, bytes, items.into_iter().collect()))
        .collect();
    out.sort_by(|a, b| b.mb.total_cmp(&a.mb));
    out
}

/// Donne la carte graphique à la boîte noire ; à refaire quand elle est recréée.
pub fn watch_gpu(recorder: &BlackBox, gpu: &GpuContext) {
    let device = gpu.device.clone();
    let probe: VideoProbe = Arc::new(move || {
        let Some(report) = device.generate_allocator_report() else {
            return Vec::new();
        };
        // La mémoire se demande au pilote par gros blocs, remplis ensuite peu à peu.
        let spare = (report.total_reserved_bytes).saturating_sub(report.total_allocated_bytes);
        let mut held = video_holders(report.allocations.into_iter().map(|a| (a.name, a.size)));
        held.extend(holder(se_debug::blackbox::SPARE_HOLDER, spare, Vec::new()));
        held.sort_by(|a, b| b.mb.total_cmp(&a.mb));
        held
    });
    recorder.set_gpu(&gpu.adapter_name(), gpu.shares_memory(), probe);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_holds_memory_has_a_readable_name() {
        assert_eq!(short("/jeu/assets/models/a.glb"), "models/a.glb");
        assert_eq!(short(""), "forme calculée");
        assert_eq!(video_kind("se_render.model_map_3"), "textures");
        let (a, b) = (("a".to_owned(), 3 << 20), ("b".to_owned(), 2 << 20));
        assert_eq!(
            largest([a, b.clone(), b]),
            [("b".to_owned(), 4.0), ("a".to_owned(), 3.0)]
        );
        assert_eq!(short(r#"{"gear":{"teeth":85}}"#), "forme calculée (gear)");
    }

    #[test]
    fn video_memory_is_grouped_by_use() {
        let mo = 1024 * 1024;
        let held = video_holders([
            ("se_render.shadow_map".to_owned(), 64 * mo),
            ("se_render.shadow_map".to_owned(), 64 * mo),
            ("se_render.mesh_vertices".to_owned(), 30 * mo),
            ("inconnu".to_owned(), 2 * mo),
            ("minuscule".to_owned(), 12),
        ]);
        let names: Vec<_> = held.iter().map(|h| (h.name.as_str(), h.mb)).collect();
        assert_eq!(
            names,
            [
                ("ombres", 128.0),
                ("modèles : maillages", 30.0),
                ("autres", 2.0)
            ]
        );
        assert_eq!(held[0].largest, [("shadow_map".to_owned(), 128.0)]);
    }

    #[test]
    fn a_world_fills_the_box_by_itself() {
        let mut engine = se_core::Engine::new(20.0).unwrap();
        let recorder = BlackBox::default();
        let profiler = ProfilerHandle::default();
        engine.world.insert_resource(recorder.clone());
        for _ in 0..50_000 {
            engine.world.spawn(se_ecs::Transform3d::default());
        }
        recorder.start(None);
        let mut feed = Feed::default();
        let start = std::time::Instant::now();
        while start.elapsed().as_secs_f64() < 1.3 {
            profiler.begin_frame();
            {
                let _s = profiler.scope("logique");
                engine.tick();
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
            profiler.end_frame();
            feed.frame(
                &mut engine.world,
                &profiler,
                &Seen {
                    scene: Some(Path::new("/x/assets/scenes/a.sescene")),
                    size: Some((320, 200)),
                    ..Seen::new(Activity::Game)
                },
            );
        }
        let live = recorder.live().unwrap();
        assert_eq!(live.header.scene.as_deref(), Some("scenes/a.sescene"));
        assert!(live.moments.len() >= 2, "{live:?}");
        let last = live.moments.last().unwrap();
        assert!(last.values.get(Metric::Entities).unwrap() >= 50_000.0);
        assert!(last.values.get(Metric::Fps).unwrap() > 1.0);
        assert!(live.events.iter().any(|e| e.text.contains("320 × 200")));
        let held = &live.memory[0].ram;
        assert!(
            held.iter().any(|h| h.name == "objets du monde"
                && h.largest.iter().any(|(n, _)| n.contains("Transform3d"))),
            "{held:?}"
        );
        assert_eq!(profiler.frame_count(), 0, "le profileur reste à l'arrêt");
    }

    /// Coût pour le jeu, à lire avec `--nocapture`. Un seul seuil, très large : la machine des
    /// tests est partagée.
    #[test]
    fn recording_costs_almost_nothing() {
        let mut engine = se_core::Engine::new(20.0).unwrap();
        let recorder = BlackBox::default();
        let profiler = ProfilerHandle::default();
        engine.world.insert_resource(recorder.clone());
        for _ in 0..50_000 {
            engine.world.spawn(se_ecs::Transform3d::default());
        }
        engine.tick();
        recorder.start(None);
        let mut feed = Feed::default();
        let seen = Seen::new(Activity::Game);
        let (mut usual, mut reads) = (Vec::new(), Vec::new());
        let start = std::time::Instant::now();
        while start.elapsed().as_secs_f64() < 2.2 {
            let moments = recorder.recent(1.0).map_or(0.0, |r| r.seconds());
            let asked = std::time::Instant::now();
            profiler.begin_frame();
            drop(profiler.scope("logique"));
            profiler.end_frame();
            feed.frame(&mut engine.world, &profiler, &seen);
            let ms = asked.elapsed().as_secs_f64() * 1000.0;
            if recorder.recent(1.0).map_or(0.0, |r| r.seconds()) > moments {
                reads.push(ms);
            } else {
                usual.push(ms);
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        usual.sort_by(f64::total_cmp);
        let median = usual[usual.len() / 2];
        println!("par image : {median:.4} ms ; relevés, deux par seconde : {reads:.3?} ms");
        assert!(median < 0.5, "{median} ms par image");
    }
}
