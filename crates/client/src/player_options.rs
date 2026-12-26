//! Écrans d'options fournis (`options.audio`, `options.graphics`, `options.controls`) : ce que
//! le joueur y change s'applique tout de suite, sans script, et revient à la partie suivante.
//!
//! - **Son** : les curseurs sont les volumes du jeu. Tant que le joueur n'y touche pas, la valeur
//!   écrite dans l'écran du projet s'applique.
//! - **Graphismes** : seul ce que le joueur choisit passe devant les réglages du jeu ; le reste
//!   montre l'état réel de la fenêtre et du rendu.
//! - **Contrôles** : souris et touches passent par les demandes des scripts
//!   (`input.rebind`…), gardées avec les touches du joueur.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use se_audio::{AudioEngine, Bus};
use se_ecs::resource::Resource;
use se_ecs::world::World;
use se_ecs::{AutoTune, RenderInfo, RenderQuality, TuneRequest};
use se_render::{PostSettings, Quality, TextureFilter};
use se_script::{InputRequest, ScriptActions};
use se_ui::{FlowEvent, Node, UiFlow, UiValue};
use winit::dpi::PhysicalSize;
use winit::window::{Fullscreen, Window};

/// Choix du joueur, dans son dossier de données.
pub const USER_OPTIONS_FILE: &str = "options_user.json";

const AUDIO: &str = "options.audio";
const GRAPHICS: &str = "options.graphics";
const CONTROLS: &str = "options.controls";
/// Bouton « Régler pour mon PC » (phase 175).
const TUNE: &str = "auto_tune";
const RESOLUTION: &str = "options.graphics.resolution";
const MOUSE: &str = "options.controls.mouse";
const INVERT: &str = "options.controls.invert";
const KEY: &str = "options.controls.key.";

/// Distance d'affichage qui laisse les détails comme le jeu les a réglés (m).
const USUAL_VIEW: f32 = 300.0;

/// Curseur de l'écran audio et bus qu'il règle ; ambiance et radio suivent les effets et la voix.
const SLIDERS: [(&str, Bus); 6] = [
    ("options.audio.music", Bus::Music),
    ("options.audio.sfx", Bus::Effects),
    ("options.audio.sfx", Bus::Ambience),
    ("options.audio.ui", Bus::Ui),
    ("options.audio.voice", Bus::Voice),
    ("options.audio.voice", Bus::Radio),
];

/// Choix du joueur dans les écrans d'options.
#[derive(Resource, Debug, Default)]
pub struct PlayerOptions {
    file: Option<PathBuf>,
    chosen: BTreeMap<String, UiValue>,
    /// Valeurs écrites dans les écrans du projet, et version des écrans où elles ont été lues.
    defaults: BTreeMap<String, UiValue>,
    read_at: Option<u64>,
    /// Tailles de fenêtre que l'écran propose.
    sizes: Vec<String>,
    /// La fenêtre du jeu n'est pas au premier plan.
    background: bool,
}

/// Volumes voulus : général, puis un par bus de [`SLIDERS`].
pub type Volumes = (f32, [f32; SLIDERS.len()]);

/// Le réglage de cet écran est appliqué par ce module.
fn is_ours(key: &str) -> bool {
    [AUDIO, GRAPHICS, CONTROLS].iter().any(|s| {
        key.strip_prefix(s)
            .is_some_and(|rest| rest.starts_with('.'))
    })
}

/// Valeurs des widgets d'un écran, et choix de tailles de fenêtre.
fn collect(node: &Node, out: &mut BTreeMap<String, UiValue>, sizes: &mut Vec<String>) {
    if node.id.as_deref() == Some(RESOLUTION) {
        sizes.clone_from(&node.options);
    }
    if let (Some(id), Some(value)) = (&node.id, &node.value)
        && let Ok(value) = UiValue::try_from(value.clone())
    {
        out.insert(id.clone(), value);
    }
    for child in node.children.iter().chain(node.control.as_deref()) {
        collect(child, out, sizes);
    }
}

/// « 1280 × 720 ».
fn parse_size(text: &str) -> Option<(u32, u32)> {
    let (w, h) = text.split_once('×')?;
    Some((w.trim().parse().ok()?, h.trim().parse().ok()?))
}

impl PlayerOptions {
    fn number(&self, key: &str) -> Option<f32> {
        match self.chosen.get(key).or_else(|| self.defaults.get(key))? {
            UiValue::Number(v) => Some(*v as f32),
            _ => None,
        }
    }

    fn chosen_text(&self, name: &str) -> Option<&str> {
        match self.chosen.get(&format!("{GRAPHICS}.{name}"))? {
            UiValue::Text(text) => Some(text),
            _ => None,
        }
    }

    fn chosen_number(&self, name: &str) -> Option<f32> {
        match self.chosen.get(&format!("{GRAPHICS}.{name}"))? {
            UiValue::Number(v) => Some(*v as f32),
            _ => None,
        }
    }

    /// Volumes de l'écran audio ; `None` si le jeu n'en a pas.
    #[must_use]
    pub fn volumes(&self) -> Option<Volumes> {
        let part = |key: &str| self.number(key).map(|v| (v / 100.0).clamp(0.0, 1.0));
        if !self.defaults.keys().any(|k| k.starts_with(AUDIO)) {
            return None;
        }
        let in_background = "options.audio.background";
        let heard = !self.background
            || match self
                .chosen
                .get(in_background)
                .or_else(|| self.defaults.get(in_background))
            {
                Some(UiValue::Bool(on)) => *on,
                _ => true,
            };
        let master = if heard {
            part("options.audio.master").unwrap_or(1.0)
        } else {
            0.0
        };
        Some((master, SLIDERS.map(|(key, _)| part(key).unwrap_or(1.0))))
    }

    /// Synchronisation verticale choisie.
    #[must_use]
    pub fn vsync(&self) -> Option<bool> {
        match self.chosen.get("options.graphics.vsync")? {
            UiValue::Bool(on) => Some(*on),
            _ => None,
        }
    }

    /// Limite d'images par seconde choisie (0 : aucune).
    #[must_use]
    pub fn fps_limit(&self) -> Option<f32> {
        let text = self.chosen_text("fps")?;
        Some(text.trim().parse().unwrap_or(0.0))
    }

    /// Filtrage des images 2D choisi.
    #[must_use]
    pub fn filter(&self) -> Option<TextureFilter> {
        let text = self.chosen_text("filter")?;
        Some(if text.contains("linear") {
            TextureFilter::Linear
        } else {
            TextureFilter::Nearest
        })
    }

    /// Préréglage de qualité choisi.
    #[must_use]
    pub fn quality(&self) -> Option<RenderQuality> {
        Some(match self.chosen_text("preset")? {
            "Bas" => RenderQuality::Low,
            "Moyen" => RenderQuality::Medium,
            "Élevé" => RenderQuality::High,
            "Ultra" => RenderQuality::Ultra,
            _ => return None,
        })
    }

    /// Oublie le préréglage choisi dans les écrans du jeu : l'éditeur vient d'en choisir un autre.
    pub fn forget_quality(&mut self) {
        self.chosen.remove(&format!("{GRAPHICS}.preset"));
    }

    /// Oublie les choix de graphismes que le réglage automatique remplace. Renvoie une ligne pour
    /// la console si l'enregistrement échoue.
    pub(crate) fn leave_graphics_to_tuning(&mut self) -> Option<String> {
        let before = self.chosen.len();
        for name in ["preset", "scale", "shadows", "view"] {
            self.chosen.remove(&format!("{GRAPHICS}.{name}"));
        }
        (self.chosen.len() != before).then(|| self.save())?
    }

    /// Réglages fins par-dessus ceux du jeu : échelle, ombres, distance des détails.
    pub fn adjust(&self, post: &mut PostSettings) {
        if let Some(scale) = self.chosen_number("scale") {
            post.render_scale = (scale / 100.0).clamp(0.25, 2.0);
        }
        let level = match self.chosen_text("shadows") {
            Some("Désactivées") => {
                post.shadows.enabled = false;
                post.contact_shadows.enabled = false;
                post.ray_tracing.shadows = false;
                None
            }
            Some("Basses") => Some(Quality::Low),
            Some("Moyennes") => Some(Quality::Medium),
            Some("Hautes") => Some(Quality::High),
            _ => None,
        };
        // Un jeu qui a coupé ses ombres les garde coupées.
        if let Some(level) = level {
            let wanted = PostSettings::preset(level);
            post.shadows = se_render::Shadows {
                enabled: post.shadows.enabled,
                ..wanted.shadows
            };
            post.contact_shadows.enabled = wanted.contact_shadows.enabled;
        }
        if let Some(view) = self.chosen_number("view") {
            let farther = (view / USUAL_VIEW).clamp(0.25, 4.0);
            post.culling.hlod_distance *= farther;
            post.culling.lod_error_px /= farther;
            post.culling.min_screen_px /= farther;
        }
    }

    /// Mode de fenêtre et taille choisis (`true` : plein écran).
    #[must_use]
    pub fn window(&self) -> (Option<bool>, Option<(u32, u32)>) {
        let mode = self.chosen_text("mode").map(|m| m != "Fenêtré");
        let size = self.chosen_text("resolution").and_then(parse_size);
        (mode, size)
    }

    fn save(&self) -> Option<String> {
        let file = self.file.as_ref()?;
        let error = |e: String| {
            format!(
                "options du joueur non gardées dans « {} » : {e}",
                file.display()
            )
        };
        let text = match serde_json::to_string_pretty(&self.chosen) {
            Ok(text) => text,
            Err(e) => return Some(error(e.to_string())),
        };
        file.parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(file, text + "\n"))
            .err()
            .map(|e| error(e.to_string()))
    }
}

/// Relit les choix gardés dans `dir` et y gardera les suivants. Renvoie une ligne pour la
/// console si le fichier est illisible (les réglages du jeu restent).
pub fn set_user_dir(world: &mut World, dir: &Path) -> Option<String> {
    let file = dir.join(USER_OPTIONS_FILE);
    let mut error = None;
    let chosen = match std::fs::read_to_string(&file) {
        Ok(text) => serde_json::from_str(&text).unwrap_or_else(|e| {
            error = Some(format!(
                "options du joueur ignorées (« {} ») : {e}",
                file.display()
            ));
            BTreeMap::new()
        }),
        Err(_) => BTreeMap::new(),
    };
    let mut options = world.get_resource_or_insert_with(PlayerOptions::default);
    options.chosen = chosen;
    options.file = Some(file);
    error
}

/// La fenêtre passe à l'arrière-plan ou revient.
pub fn set_background(world: &mut World, background: bool) {
    world
        .get_resource_or_insert_with(PlayerOptions::default)
        .background = background;
}

/// Montre dans les écrans ce qui s'applique vraiment. Appelé à chaque image.
pub(crate) fn sync(world: &mut World, flow: &mut UiFlow) {
    let mut options = world.remove_resource::<PlayerOptions>().unwrap_or_default();
    if options.read_at != Some(flow.revision()) {
        options.read_at = Some(flow.revision());
        options.defaults.clear();
        for screen in [AUDIO, GRAPHICS, CONTROLS] {
            if let Ok(doc) = flow.doc(screen) {
                collect(&doc.root, &mut options.defaults, &mut options.sizes);
            }
        }
    }
    let mut show = |key: &str, value: UiValue| {
        if flow.stored(key) != Some(&value) {
            flow.remember(key, value);
        }
    };
    for (key, value) in &options.chosen {
        show(key, value.clone());
    }
    let free = |name: &str| {
        let key = format!("{GRAPHICS}.{name}");
        (options.defaults.contains_key(&key) && !options.chosen.contains_key(&key)).then_some(key)
    };
    if let Some(info) = world.get_resource::<RenderInfo>()
        && options.defaults.keys().any(|k| k.starts_with(GRAPHICS))
        && let Ok(now) = serde_json::from_value::<PostSettings>(info.effective.clone())
    {
        let level = match now.quality {
            Quality::Low => ["Bas", "Basses"],
            Quality::Medium => ["Moyen", "Moyennes"],
            Quality::High => ["Élevé", "Hautes"],
            Quality::Ultra => ["Ultra", "Hautes"],
        };
        if let Some(key) = free("preset") {
            show(&key, UiValue::Text(level[0].into()));
        }
        if let Some(key) = free("shadows") {
            let text = if now.shadows.enabled {
                level[1]
            } else {
                "Désactivées"
            };
            show(&key, UiValue::Text(text.into()));
        }
        if let Some(key) = free("scale") {
            show(
                &key,
                UiValue::Number(f64::from((now.render_scale * 100.0).round())),
            );
        }
    }
    // Touches réellement jouées, à la place de celles écrites dans le modèle.
    if let Some(actions) = world.get_resource::<ScriptActions>()
        && flow.current() == Some(CONTROLS)
    {
        for (action, bindings) in &actions.bindings {
            let text = if actions.rebinding.as_ref() == Some(action) {
                "…".to_owned()
            } else {
                bindings
                    .iter()
                    .find(|b| !b.starts_with("Pad"))
                    .and_then(|b| b.parse::<se_input::Binding>().ok())
                    .map_or_else(|| "—".to_owned(), |b| b.label())
            };
            let key = format!("{KEY}{action}");
            if flow.stored(&key) != Some(&UiValue::Text(text.clone())) {
                flow.remember(&key, UiValue::Text(text));
            }
        }
    }
    world.insert_resource(options);
}

/// Montre l'état réel de la fenêtre pour ce que le joueur n'a pas choisi.
fn show_window(world: &mut World, window: &Window, vsync: bool, filter: TextureFilter) {
    let Some(mut flow) = world.remove_non_send::<UiFlow>() else {
        return;
    };
    if let Some(options) = world.get_resource::<PlayerOptions>() {
        let mode = if window.fullscreen().is_some() {
            "Plein écran"
        } else {
            "Fenêtré"
        };
        let filter = match filter {
            TextureFilter::Nearest => "Pixel art (nearest)",
            TextureFilter::Linear => "Lisse (linear)",
        };
        let size = window.inner_size();
        let size = (options.sizes.iter())
            .find(|text| parse_size(text) == Some((size.width, size.height)))
            .map(|text| ("resolution", UiValue::Text(text.clone())));
        for (name, value) in [
            ("mode", UiValue::Text(mode.into())),
            ("vsync", UiValue::Bool(vsync)),
            ("fps", UiValue::Text("Illimitée".into())),
            ("filter", UiValue::Text(filter.into())),
        ]
        .into_iter()
        .chain(size)
        {
            let key = format!("{GRAPHICS}.{name}");
            if options.defaults.contains_key(&key)
                && !options.chosen.contains_key(&key)
                && flow.stored(&key) != Some(&value)
            {
                flow.remember(&key, value);
            }
        }
    }
    world.insert_non_send(flow);
}

/// Dernier état de fenêtre demandé par le joueur.
#[derive(Debug, Default)]
pub struct WindowChoice {
    applied: (Option<bool>, Option<(u32, u32)>),
}

impl WindowChoice {
    /// Applique le mode, la taille, la synchronisation et le filtrage choisis. `vsync` et
    /// `filter` : réglages en cours de la fenêtre, changés si le joueur en a choisi d'autres.
    pub fn apply(
        &mut self,
        world: &mut World,
        window: &Window,
        vsync: &mut bool,
        filter: &mut TextureFilter,
    ) {
        let Some(options) = world.get_resource::<PlayerOptions>() else {
            return;
        };
        *vsync = options.vsync().unwrap_or(*vsync);
        *filter = options.filter().unwrap_or(*filter);
        let wanted = options.window();
        if wanted != self.applied {
            let full = wanted.0.unwrap_or(false);
            if wanted.0 != self.applied.0 && full != window.fullscreen().is_some() {
                window.set_fullscreen(full.then_some(Fullscreen::Borderless(None)));
            }
            if let Some((w, h)) = wanted.1
                && !full
                && window.fullscreen().is_none()
            {
                let _ = window.request_inner_size(PhysicalSize::new(w, h));
            }
            self.applied = wanted;
        }
        show_window(world, window, *vsync, *filter);
    }
}

/// Applique les volumes au moteur audio quand ils changent : `last` est propre à ce moteur. Un
/// script qui règle ensuite un bus garde la main jusqu'au prochain changement du joueur.
pub fn apply_volumes(world: &World, audio: &mut AudioEngine, last: &mut Option<Volumes>) {
    let volumes = world
        .get_resource::<PlayerOptions>()
        .and_then(PlayerOptions::volumes);
    if volumes == *last {
        return;
    }
    if let Some((master, buses)) = volumes {
        let old = last.unwrap_or((f32::NAN, [f32::NAN; SLIDERS.len()]));
        if master != old.0 {
            audio.set_master_volume(master);
        }
        for (i, (_, bus)) in SLIDERS.iter().enumerate() {
            if buses[i] != old.1[i] {
                audio.set_volume(*bus, buses[i]);
            }
        }
    }
    *last = volumes;
}

/// Choix faits par le joueur : retenus, appliqués et gardés. Renvoie une ligne pour la console
/// si l'enregistrement échoue.
pub fn on_events(world: &mut World, events: &[FlowEvent]) -> Option<String> {
    let mut options = world.remove_resource::<PlayerOptions>().unwrap_or_default();
    let mut changed = false;
    let mut requests = Vec::new();
    let mut error = None;
    for event in events {
        match event {
            FlowEvent::Changed { key, value } if is_ours(key) && !key.starts_with(KEY) => {
                match (key.as_str(), value) {
                    // Gardé avec les touches du joueur ; 1 = la sensibilité réglée par le jeu.
                    (MOUSE, UiValue::Number(v)) => {
                        let usual = match options.defaults.get(MOUSE) {
                            Some(UiValue::Number(n)) if *n > 0.0 => *n,
                            _ => 35.0,
                        };
                        requests.push(InputRequest::MouseScale((v / usual) as f32));
                    }
                    (INVERT, UiValue::Bool(on)) => requests.push(InputRequest::InvertMouse(*on)),
                    _ => {}
                }
                changed |=
                    options.chosen.insert(key.clone(), value.clone()).as_ref() != Some(value);
            }
            FlowEvent::Action {
                action,
                screen,
                widget,
            } if is_ours(&format!("{screen}.")) => {
                if action == TUNE {
                    let fps = options.fps_limit().filter(|f| *f >= 10.0).unwrap_or(60.0);
                    let mut tune = world.get_resource_or_insert_with(AutoTune::default);
                    if tune.busy() {
                        tune.stop = true;
                    } else if let Err(e) = tune.ask(TuneRequest {
                        fps,
                        ..TuneRequest::default()
                    }) {
                        error = Some(format!("réglage automatique : {e}"));
                    }
                } else if action == "defaults" {
                    if screen == GRAPHICS {
                        // Le jeu reprend aussi la qualité voulue par son créateur.
                        (world.get_resource_or_insert_with(AutoTune::default)).forget = true;
                    }
                    let prefix = format!("{screen}.");
                    options.chosen.retain(|k, _| !k.starts_with(&prefix));
                    changed = true;
                    if screen == CONTROLS {
                        requests.push(InputRequest::ResetBindings);
                    }
                    if let Some(mut flow) = world.get_non_send_mut::<UiFlow>() {
                        for (key, value) in &options.defaults {
                            if key.starts_with(&prefix) {
                                flow.remember(key, value.clone());
                            }
                        }
                    }
                } else if action == "rebind"
                    && let Some(name) = widget.as_ref().and_then(|w| w.strip_prefix(KEY))
                {
                    requests.push(InputRequest::Rebind {
                        action: name.to_owned(),
                        player: 1,
                    });
                }
            }
            _ => {}
        }
    }
    if changed {
        error = options.save().or(error);
    }
    world.insert_resource(options);
    if let Some(mut actions) = world.get_resource_mut::<ScriptActions>() {
        for request in requests {
            if let InputRequest::Rebind { action, .. } = &request
                && !actions.contains(action)
            {
                error = Some(format!(
                    "UI : action « {action} » inconnue d'input.toml ; actions : {}",
                    actions.known().collect::<Vec<_>>().join(", ")
                ));
                continue;
            }
            actions.request(request);
        }
    }
    error
}
