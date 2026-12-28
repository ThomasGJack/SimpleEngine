//! UI en jeu pilotée par des écrans `.seui` (phase 56) : pile d'écrans [`se_ui::UiFlow`] rangée dans
//! le monde ECS (ressource non-`Send`), entrées clavier / souris / manette, liaisons ECS
//! (`Joueur.Data.health`) et rendu par-dessus la scène.
//!
//! Le MCP lit et pilote la même ressource (`ui_list`, `ui_get`, `ui_set`, `ui_click`, `ui_open`) :
//! ce que l'IA fait est exactement ce que ferait un joueur à la manette.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use glam::Vec2;
use se_access::{ReaderAction, ReaderActions};
use se_ecs::world::World;
use se_ecs::{ComponentRegistry, Name};
use se_input::{Gamepads, InputMap, InputState};
use se_render::{Camera2d, Sprite};
use se_ui::{FlowEvent, TextureLoader, Theme, UiFlow, UiInput, UiRenderer, UiValue};
use winit::event::KeyEvent;

use crate::text_entry;

/// Dossier des écrans, relatif aux assets.
pub const UI_DIR: &str = "ui";

/// Actions de navigation : clavier (flèches, ZQSD, Entrée, Échap) et manette (croix, stick, A, B).
const UI_INPUT: &str = r#"
version = 1
[actions]
ui_up = ["Key:ArrowUp", "Key:KeyW", "Pad:DPadUp", "PadAxis:LeftStickY+"]
ui_down = ["Key:ArrowDown", "Key:KeyS", "Pad:DPadDown", "PadAxis:LeftStickY-"]
ui_left = ["Key:ArrowLeft", "Key:KeyA", "Pad:DPadLeft", "PadAxis:LeftStickX-"]
ui_right = ["Key:ArrowRight", "Key:KeyD", "Pad:DPadRight", "PadAxis:LeftStickX+"]
ui_accept = ["Key:Enter", "Key:NumpadEnter", "Key:Space", "Pad:South"]
ui_back = ["Key:Escape", "Key:Backspace", "Pad:East", "Pad:Start"]
"#;

const RELOAD_INTERVAL: Duration = Duration::from_millis(500);

/// Touches et boutons qu'un menu ouvert garde pour lui.
#[must_use]
pub fn menu_bindings() -> Vec<se_input::Binding> {
    InputMap::from_toml_str(UI_INPUT, Path::new("ui (défaut)"))
        .map(|map| {
            map.actions()
                .flat_map(|a| map.bindings(a).to_vec())
                .collect()
        })
        .unwrap_or_default()
}

/// Clavier et manette pour parcourir un écran.
pub(crate) fn menu_input(messages: &mut Vec<String>) -> InputState {
    match InputMap::from_toml_str(UI_INPUT, Path::new("ui (défaut)")) {
        Ok(map) => InputState::new(map),
        Err(e) => {
            messages.push(e.to_string());
            InputState::new(InputMap::new())
        }
    }
}

/// Taille virtuelle de l'UI pour un écran (hauteur 720, largeur selon le format).
#[must_use]
pub fn ui_size(screen: (u32, u32)) -> Vec2 {
    let aspect = screen.0.max(1) as f32 / screen.1.max(1) as f32;
    Vec2::new(
        se_ui::DEFAULT_VIRTUAL_HEIGHT * aspect,
        se_ui::DEFAULT_VIRTUAL_HEIGHT,
    )
}

/// Joueur de cet écran dans une partie en ligne : `@joueur` dans une liaison.
#[derive(se_ecs::resource::Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalPlayer(pub se_ecs::entity::Entity);

/// Joueur désigné par `@joueur` : celui de la connexion, sinon le premier de la scène.
fn local_player(world: &mut World) -> Option<se_ecs::entity::Entity> {
    use se_ecs::query::{With, Without};
    if let Some(player) = world.get_resource::<LocalPlayer>() {
        return Some(player.0);
    }
    let player = world
        .query_filtered::<se_ecs::entity::Entity, With<se_script::Player>>()
        .iter(world)
        .next();
    player.or_else(|| {
        world
            .query_filtered::<se_ecs::entity::Entity, (
                With<se_physics::CharacterController>,
                Without<se_nav::NavAgent>,
            )>()
            .iter(world)
            .next()
    })
}

/// Valeur JSON d'un chemin `Entité.Composant.champ[.sous-champ…]` (entité trouvée par son `Name`,
/// ou `@joueur` : le joueur devant cet écran).
#[must_use]
pub fn resolve_path(
    world: &mut World,
    registry: &ComponentRegistry,
    path: &str,
) -> Option<serde_json::Value> {
    let mut parts = path.split('.');
    let (entity_name, component) = (parts.next()?, parts.next()?);
    let own = match entity_name {
        crate::player_hud::LOCAL_PLAYER => crate::player_hud::value(world, component),
        crate::key_labels::KEYS => crate::key_labels::value(world, component),
        _ => None,
    };
    if let Some(value) = own {
        return se_ui::field_at(&value, parts).cloned();
    }
    let entity = if entity_name == se_ui::orders::PLAYER {
        local_player(world)?
    } else {
        let mut query = world.query::<(se_ecs::entity::Entity, &Name)>();
        query
            .iter(world)
            .find(|(_, n)| n.0 == entity_name)
            .map(|(e, _)| e)?
    };
    let value = registry.get(world, entity, component).ok()??;
    se_ui::field_at(&value, parts).cloned()
}

/// Charge les écrans `<assets>/ui/*.seui` dans le monde (ressource [`UiFlow`]), sans fenêtre
/// ni entrées : le mode headless piloté par l'IA s'en contente. `false` : pas d'écrans.
pub fn load_flow(world: &mut World, assets: &Path, start: Option<&str>) -> (bool, Vec<String>) {
    if !assets.join(UI_DIR).is_dir() {
        return (false, Vec::new());
    }
    insert_flow(world, assets, start)
}

/// Comme [`load_flow`], même si le jeu n'a pas d'écrans à lui (écrans générés par le moteur).
pub fn insert_flow(world: &mut World, assets: &Path, start: Option<&str>) -> (bool, Vec<String>) {
    let mut messages = Vec::new();
    let dir = assets.join(UI_DIR);
    let flow = crate::hud::project_font(assets)
        .map_err(|e| format!("{e:#}"))
        .and_then(|font| UiFlow::new(&dir, font, Theme::forge_doux()).map_err(|e| e.to_string()));
    let mut flow = match flow {
        Ok(f) => f,
        Err(e) => {
            messages.push(format!("UI en jeu désactivée : {e}"));
            return (false, messages);
        }
    };
    messages.extend(flow.errors().iter().cloned());
    if dir.is_dir() {
        messages.push(format!(
            "UI en jeu : {} écran(s) ({})",
            flow.screens().len(),
            flow.screens().join(", ")
        ));
    }
    if let Some(name) = start
        && let Err(e) = flow.reset(name)
    {
        messages.push(e.to_string());
    }
    if !world.contains_resource::<se_ui::AccessibilitySettings>() {
        messages.extend(crate::accessibility::load(world, assets));
    }
    world.insert_non_send(flow);
    sync_settings(world);
    (true, messages)
}

/// Traductions déjà données aux écrans ([`se_i18n::Translator::revision`]).
#[derive(se_ecs::resource::Resource)]
struct ShownLanguage(u64);

/// Donne aux écrans la langue du jeu et l'accessibilité choisie par le joueur.
pub fn sync_settings(world: &mut World) {
    sync_language(world);
    if let Some(mut flow) = world.remove_non_send::<UiFlow>() {
        crate::accessibility::sync(world, &mut flow);
        crate::player_options::sync(world, &mut flow);
        world.insert_non_send(flow);
    }
}

/// Donne aux écrans la langue du jeu : textes `@clé` traduits, interface en miroir pour l'arabe
/// et l'hébreu. Ne fait rien si les traductions n'ont pas changé.
fn sync_language(world: &mut World) {
    let Some(i18n) = world.get_resource::<se_script::ScriptI18n>() else {
        return;
    };
    let revision = i18n.0.revision();
    if world
        .get_resource::<ShownLanguage>()
        .is_some_and(|s| s.0 == revision)
    {
        return;
    }
    let (strings, rtl) = (
        i18n.0.strings(),
        se_i18n::is_right_to_left(i18n.0.language()),
    );
    if let Some(mut flow) = world.get_non_send_mut::<UiFlow>() {
        // Un écran devenu invalide garde son ancienne version ; `scan` signale déjà l'erreur.
        let _ = flow.set_language(strings, rtl);
        world.insert_resource(ShownLanguage(revision));
    }
}

/// Donne aux widgets liés (`bind`) la valeur actuelle de l'ECS.
pub fn apply_bindings(world: &mut World, registry: &ComponentRegistry) {
    sync_settings(world);
    let Some(mut flow) = world.remove_non_send::<UiFlow>() else {
        return;
    };
    let paths = flow.binding_paths();
    let reads = |root: &str| {
        paths
            .iter()
            .any(|p| p.split('.').next().is_some_and(|first| first == root))
    };
    if reads(crate::player_hud::LOCAL_PLAYER) {
        crate::player_hud::refresh(world);
    }
    if reads(crate::key_labels::KEYS) {
        crate::key_labels::ensure(world);
    }
    if !paths.is_empty() {
        let values: std::collections::HashMap<String, serde_json::Value> = paths
            .into_iter()
            .filter_map(|p: String| {
                // Sinon une valeur d'écran (`online.lan`), rangée sous le même nom.
                let value = resolve_path(world, registry, &p)
                    .or_else(|| serde_json::to_value(flow.stored(&p)?).ok())?;
                Some((p, value))
            })
            .collect();
        flow.apply_bindings(&|p| values.get(p).cloned());
    }
    world.insert_non_send(flow);
}

/// Souris du joueur sur les écrans posés dans la scène.
fn panel_pointer(
    world: &mut World,
    screen: (u32, u32),
    cursor: Option<Vec2>,
    click: bool,
) -> Vec<FlowEvent> {
    let (Some(cursor), true) = (
        cursor,
        world.contains_non_send::<crate::world_panels::WorldPanels>(),
    ) else {
        return Vec::new();
    };
    let size = Vec2::new(screen.0 as f32, screen.1 as f32);
    let Some(view) = crate::pick::camera_view(world, cursor, size) else {
        return Vec::new();
    };
    crate::world_panels::pointer(world, &view, click).1
}

/// Ce que le moteur fait lui-même des événements des écrans : options, accessibilité, choix
/// gardés d'une partie à l'autre et repère de la carte. Renvoie les lignes pour la console.
pub fn on_events(world: &mut World, events: &[FlowEvent]) -> Option<String> {
    crate::world_map::on_events(world, events);
    let lines = [
        crate::menu_memory::on_events(world, events),
        crate::player_options::on_events(world, events),
        crate::accessibility::on_events(world, events),
    ];
    let lines: Vec<String> = lines.into_iter().flatten().collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// UI en jeu d'un client.
pub struct GameUi {
    assets: PathBuf,
    renderer: UiRenderer,
    input: InputState,
    gamepads: Gamepads,
    last_check: Instant,
    last_frame: Instant,
    /// Écran au sommet à la fin de l'image précédente.
    shown: Option<String>,
    /// Messages pour la console (écrans invalides, actions…).
    pub messages: Vec<String>,
}

impl GameUi {
    /// Charge `<assets>/ui/*.seui` dans le monde (ressource [`UiFlow`]) et ouvre `start` s'il est
    /// donné. Renvoie `None` (avec la raison dans `messages`) s'il n'y a pas d'écrans.
    pub fn load(
        world: &mut World,
        assets: &Path,
        start: Option<&str>,
    ) -> (Option<Self>, Vec<String>) {
        let (loaded, mut messages) = load_flow(world, assets, start);
        if !loaded {
            return (None, messages);
        }
        let (ui, more) = Self::new(assets);
        messages.extend(more);
        (Some(ui), messages)
    }

    /// UI d'un jeu en ligne : écrans du projet s'il en a, plus ceux livrés avec le moteur
    /// (`screens`, textes `.seui`) qu'il n'a pas redéfinis.
    ///
    /// # Errors
    /// Police illisible ou écran livré invalide.
    pub fn with_screens(
        world: &mut World,
        assets: &Path,
        screens: &[&str],
    ) -> anyhow::Result<(Self, Vec<String>)> {
        if world.get_non_send::<UiFlow>().is_none() {
            let font = crate::hud::project_font(assets)?;
            let flow = UiFlow::new(assets.join(UI_DIR), font, Theme::forge_doux())?;
            world.insert_non_send(flow);
        }
        if let Some(mut flow) = world.get_non_send_mut::<UiFlow>() {
            for text in screens {
                let doc = se_ui::ScreenDoc::parse(text, "écran du moteur")?;
                if flow.doc(&doc.name).is_err() {
                    flow.insert(doc)?;
                }
            }
        }
        if !world.contains_resource::<se_ui::AccessibilitySettings>() {
            crate::accessibility::load(world, assets);
        }
        sync_settings(world);
        Ok(Self::new(assets))
    }

    /// Affiche les écrans déjà dans le monde, avec ceux que les scripts ont ouverts. Sans eux,
    /// les charge, même si le jeu n'a pas d'écrans à lui.
    pub fn attach(world: &mut World, assets: &Path) -> (Option<Self>, Vec<String>) {
        let mut messages = Vec::new();
        if world.get_non_send::<UiFlow>().is_none() {
            let (loaded, more) = insert_flow(world, assets, None);
            messages.extend(more);
            if !loaded {
                return (None, messages);
            }
        }
        let (ui, more) = Self::new(assets);
        messages.extend(more);
        (Some(ui), messages)
    }

    pub(crate) fn new(assets: &Path) -> (Self, Vec<String>) {
        let mut messages = Vec::new();
        let input = menu_input(&mut messages);
        let ui = Self {
            assets: assets.to_path_buf(),
            renderer: UiRenderer::new(assets),
            input,
            gamepads: Gamepads::new(),
            last_check: Instant::now(),
            last_frame: Instant::now(),
            shown: None,
            messages: Vec::new(),
        };
        (ui, messages)
    }

    /// Le GPU a été perdu : les textures seront recréées au prochain dessin (phase 120).
    pub fn gpu_lost(&mut self) {
        self.renderer.forget_textures();
    }

    /// Dossier des assets.
    #[must_use]
    pub fn assets(&self) -> &Path {
        &self.assets
    }

    /// Un menu est ouvert : clavier, manette, souris et doigt sont pour lui. Un affichage de jeu
    /// (score, vie) les laisse au jeu.
    #[must_use]
    pub fn takes_input(world: &World) -> bool {
        world
            .get_non_send::<UiFlow>()
            .is_some_and(|f| f.takes_input())
    }

    /// Un clic en `cursor` (pixels) est pour l'interface : menu ouvert, ou bouton de l'affichage.
    #[must_use]
    pub fn takes_click(world: &World, cursor: Option<Vec2>, screen: Option<(u32, u32)>) -> bool {
        let Some(flow) = world.get_non_send::<UiFlow>() else {
            return false;
        };
        let button = || {
            let ((w, h), at, ui) = (screen?, cursor?, flow.top()?);
            ui.hit(ui.screen_to_ui(at, Vec2::new(w as f32, h as f32)))
        };
        flow.takes_input() || button().is_some()
    }

    /// Un écran est ouvert, même un simple affichage (Échap est alors pour lui).
    #[must_use]
    pub fn is_open(world: &World) -> bool {
        world
            .get_non_send::<UiFlow>()
            .is_some_and(|f| f.current().is_some())
    }

    /// Touche clavier (à transmettre en plus du jeu).
    pub fn handle_key_event(&mut self, event: &KeyEvent) {
        self.input.handle_key_event(event);
    }

    /// Saisie dans le champ de texte qui a le focus : vrai si l'événement est pour lui (il ne
    /// doit alors ni piloter le jeu, ni naviguer dans l'écran).
    pub fn handle_text_event(world: &mut World, event: &winit::event::WindowEvent) -> bool {
        let Some(mut flow) = world.get_non_send_mut::<UiFlow>() else {
            return false;
        };
        let Some(composing) = flow
            .top()
            .and_then(|ui| ui.focused_input())
            .map(|(_, e)| e.composing())
        else {
            return false;
        };
        match text_entry::translate(event, composing) {
            text_entry::Entry::Edit(edit) => flow.edit_text(&edit),
            text_entry::Entry::Taken => true,
            text_entry::Entry::Other => false,
        }
    }

    /// Ligne du champ de texte actif, pour l'IME et le clavier d'un téléphone.
    #[must_use]
    pub fn typed_line(world: &World) -> Option<text_entry::TypedLine> {
        let ui = world.get_non_send::<UiFlow>()?.top()?;
        Some(text_entry::TypedLine {
            editor: ui.focused_input()?.1.clone(),
            caret: ui.caret_rect()?,
            sentence: false,
        })
    }

    /// Applique au champ actif ce qu'a tapé le clavier d'un téléphone.
    pub fn edit_line(world: &mut World, edit: &se_ui::TextEdit) {
        if let Some(mut flow) = world.get_non_send_mut::<UiFlow>() {
            flow.edit_text(edit);
        }
    }

    /// Relâche tout (fenêtre inactive).
    pub fn release_all(&mut self) {
        self.input.release_all();
    }

    /// Exécute une demande du lecteur d'écran (une par image, comme un appui du joueur).
    fn obey_reader(
        &mut self,
        world: &mut World,
        flow: &mut UiFlow,
        mut input: UiInput,
    ) -> (UiInput, Vec<FlowEvent>) {
        let mut events = Vec::new();
        let Some(mut actions) = world.get_resource_mut::<ReaderActions>() else {
            return (input, events);
        };
        if actions.0.is_empty() {
            return (input, events);
        }
        let action = actions.0.remove(0);
        let found = flow
            .current()
            .zip(flow.top())
            .and_then(|(name, ui)| se_access::screen_reader::target(name, ui, &action));
        // L'écran a changé entre-temps : la demande n'a plus d'objet.
        let Some((widget, key)) = found else {
            return (input, events);
        };
        if let Some(ui) = flow.top_mut() {
            ui.set_focus(Some(widget));
        }
        match action {
            ReaderAction::Focus(_) => {}
            ReaderAction::Press(_) => input.accept = true,
            ReaderAction::Increase(_) => input.right = true,
            ReaderAction::Decrease(_) => input.left = true,
            ReaderAction::Set(_, value) => {
                if let Some(key) = key {
                    match flow.set_value(&key, UiValue::Number(value)) {
                        Ok(event) => events.push(event),
                        Err(e) => self.messages.push(e.to_string()),
                    }
                }
            }
        }
        // La souris immobile ne reprend pas le focus.
        input.pointer = None;
        (input, events)
    }

    /// Entrées de l'interface (tests : clavier et manette simulés).
    pub fn input_mut(&mut self) -> &mut InputState {
        &mut self.input
    }

    /// Transmet les boutons tactiles : « Pause » (`Pad:Start`) ouvre le menu comme une manette.
    pub fn use_touch(&mut self, touched: &[se_input::TouchOutput]) {
        for output in touched {
            output.apply(&mut self.input);
        }
    }

    #[cfg(test)]
    pub(crate) fn press_for_test(&mut self, key: winit::keyboard::KeyCode, down: bool) {
        let input = se_input::PhysicalInput::Key(format!("{key:?}"));
        if down {
            self.input.press(input);
        } else {
            self.input.release(&input);
        }
    }

    /// Les menus se parcourent aussi d'une seule main.
    fn use_hand(&mut self, world: &World) {
        let hand = world
            .get_resource::<se_access::PlayerAssist>()
            .map(|a| a.settings.one_hand)
            .unwrap_or_default();
        let mut map = self.input.map().clone();
        let mut assist = map.assist();
        if assist.one_hand != hand {
            assist.one_hand = hand;
            if map.set_assist(assist).is_ok() {
                self.input.set_map(map);
            }
        }
    }

    /// Une image : entrées, rechargement à chaud, liaisons ECS. `pointer` est en pixels écran.
    pub fn frame(
        &mut self,
        world: &mut World,
        registry: &ComponentRegistry,
        screen: (u32, u32),
        pointer: Option<Vec2>,
        click: bool,
    ) -> Vec<FlowEvent> {
        self.use_hand(world);
        self.gamepads.poll(&mut self.input);
        self.input.update();
        se_script_api::ui::report_pending(world);
        let Some(mut flow) = world.remove_non_send::<UiFlow>() else {
            return Vec::new();
        };
        if self.last_check.elapsed() >= RELOAD_INTERVAL {
            self.last_check = Instant::now();
            match flow.scan() {
                Ok(changed) => {
                    for name in changed {
                        self.messages
                            .push(format!("écran d'UI « {name} » rechargé à chaud"));
                    }
                    self.messages.extend(flow.errors().iter().cloned());
                }
                Err(e) => self.messages.push(e.to_string()),
            }
        }
        let now = Instant::now();
        // Une image très longue (chargement) ne saute pas les transitions.
        flow.advance((now - self.last_frame).as_secs_f32().min(0.1));
        self.last_frame = now;
        let size = ui_size(screen);
        let cursor = pointer;
        let pointer = pointer.and_then(|p| {
            flow.top()
                .map(|ui| ui.screen_to_ui(p, Vec2::new(screen.0 as f32, screen.1 as f32)))
        });
        // Un écran ouvert par le jeu depuis la dernière image ne reçoit pas la touche qui l'a
        // ouvert : Échap ouvrirait la pause et la fermerait aussitôt.
        let fresh = flow.current() != self.shown.as_deref();
        let pressed = |action: &str| !fresh && self.input.just_pressed(action);
        let input = UiInput {
            up: pressed("ui_up"),
            down: pressed("ui_down"),
            left: pressed("ui_left"),
            right: pressed("ui_right"),
            accept: pressed("ui_accept"),
            back: pressed("ui_back"),
            pointer,
            click,
        };
        // L'aide des touches n'a rien à choisir : un clic n'importe où la ferme.
        let input = if click && !fresh && flow.current() == Some(crate::play_screens::HELP_SCREEN) {
            UiInput {
                back: true,
                ..UiInput::default()
            }
        } else {
            input
        };
        let (input, asked) = self.obey_reader(world, &mut flow, input);
        // Clics de l'IA : les scripts viennent de les recevoir.
        let told = flow.waiting();
        let mut events = match flow.frame(&input, size) {
            Ok(e) => e,
            Err(e) => {
                self.messages.push(e.to_string());
                Vec::new()
            }
        };
        events.extend(asked);
        // Un menu ouvert garde la souris ; un simple affichage la laisse aux écrans du monde.
        let menu = flow.takes_input();
        self.shown = flow.current().map(str::to_owned);
        world.insert_non_send(flow);
        apply_bindings(world, registry);
        crate::world_map::update(world, &self.assets, false);
        crate::world_panels::sync(world, registry, &self.assets);
        if !menu {
            events.extend(panel_pointer(world, screen, cursor, click));
        }
        self.messages.extend(on_events(world, &events));
        if let Some(mut panels) = world.get_non_send_mut::<crate::world_panels::WorldPanels>() {
            self.messages.append(&mut panels.messages);
        }
        se_script_api::ui::report_events(world, events.get(told..).unwrap_or_default());
        for e in &events {
            if let FlowEvent::Action { action, screen, .. } = e {
                self.messages
                    .push(format!("UI : action « {action} » (écran {screen})"));
            }
        }
        events
    }

    /// Sprites de l'UI à ajouter après ceux de la scène.
    ///
    /// # Errors
    /// Texture ou texte impossible à créer.
    pub fn sprites(
        &mut self,
        world: &World,
        loader: &mut dyn TextureLoader,
        camera: &Camera2d,
        screen: (u32, u32),
    ) -> Result<Vec<Sprite>, se_ui::UiError> {
        let Some(flow) = world.get_non_send::<UiFlow>() else {
            return Ok(Vec::new());
        };
        self.renderer
            .sprites_layers(loader, &flow.visible(), camera, screen)
    }
}
