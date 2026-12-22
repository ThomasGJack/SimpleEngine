//! UI en jeu pilotée par des écrans `.seui` (phase 56) : pile d'écrans [`se_ui::UiFlow`] rangée dans
//! le monde ECS (ressource non-`Send`), entrées clavier / souris / manette, liaisons ECS
//! (`Joueur.Data.health`) et rendu par-dessus la scène.
//!
//! Le MCP lit et pilote la même ressource (`ui_list`, `ui_get`, `ui_set`, `ui_click`, `ui_open`) :
//! ce que l'IA fait est exactement ce que ferait un joueur à la manette.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use bevy_ecs::world::World;
use glam::Vec2;
use se_ecs::{ComponentRegistry, Name};
use se_input::{Gamepads, InputMap, InputState};
use se_render::{Camera2d, Sprite};
use se_ui::{FlowEvent, TextureLoader, Theme, UiFlow, UiInput, UiRenderer};
use winit::event::KeyEvent;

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

/// Taille virtuelle de l'UI pour un écran (hauteur 720, largeur selon le format).
#[must_use]
pub fn ui_size(screen: (u32, u32)) -> Vec2 {
    let aspect = screen.0.max(1) as f32 / screen.1.max(1) as f32;
    Vec2::new(
        se_ui::DEFAULT_VIRTUAL_HEIGHT * aspect,
        se_ui::DEFAULT_VIRTUAL_HEIGHT,
    )
}

/// Valeur JSON d'un chemin `Entité.Composant.champ[.sous-champ…]` (entité trouvée par son `Name`).
#[must_use]
pub fn resolve_path(
    world: &mut World,
    registry: &ComponentRegistry,
    path: &str,
) -> Option<serde_json::Value> {
    let mut parts = path.split('.');
    let (entity_name, component) = (parts.next()?, parts.next()?);
    let mut query = world.query::<(bevy_ecs::entity::Entity, &Name)>();
    let entity = query
        .iter(world)
        .find(|(_, n)| n.0 == entity_name)
        .map(|(e, _)| e)?;
    let mut value = registry.get(world, entity, component).ok()??;
    for field in parts {
        // Un nombre désigne la case d'une liste (`Course.RaceHud.standings.0`).
        value = match field.parse::<usize>() {
            Ok(index) if value.is_array() => value.get(index)?.clone(),
            _ => value.get(field)?.clone(),
        };
    }
    Some(value)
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
    world.insert_non_send(flow);
    (true, messages)
}

/// Donne aux widgets liés (`bind`) la valeur actuelle de l'ECS.
pub fn apply_bindings(world: &mut World, registry: &ComponentRegistry) {
    let Some(mut flow) = world.remove_non_send::<UiFlow>() else {
        return;
    };
    let paths = flow.binding_paths();
    if !paths.is_empty() {
        let values: std::collections::HashMap<String, serde_json::Value> = paths
            .into_iter()
            .filter_map(|p: String| resolve_path(world, registry, &p).map(|v| (p, v)))
            .collect();
        flow.apply_bindings(&|p| values.get(p).cloned());
    }
    world.insert_non_send(flow);
}

/// UI en jeu d'un client.
pub struct GameUi {
    assets: PathBuf,
    renderer: UiRenderer,
    input: InputState,
    gamepads: Gamepads,
    last_check: Instant,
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
        let (loaded, messages) = load_flow(world, assets, start);
        if !loaded {
            return (None, messages);
        }
        Self::with_flow(assets, messages)
    }

    /// Comme [`Self::load`], même si le jeu n'a pas d'écrans à lui.
    pub fn load_empty(world: &mut World, assets: &Path) -> (Option<Self>, Vec<String>) {
        let (loaded, messages) = insert_flow(world, assets, None);
        if !loaded {
            return (None, messages);
        }
        Self::with_flow(assets, messages)
    }

    fn with_flow(assets: &Path, mut messages: Vec<String>) -> (Option<Self>, Vec<String>) {
        let input = match InputMap::from_toml_str(UI_INPUT, Path::new("ui (défaut)")) {
            Ok(map) => InputState::new(map),
            Err(e) => {
                messages.push(e.to_string());
                InputState::new(InputMap::new())
            }
        };
        let ui = Self {
            assets: assets.to_path_buf(),
            renderer: UiRenderer::new(assets),
            input,
            gamepads: Gamepads::new(),
            last_check: Instant::now(),
            messages: Vec::new(),
        };
        (Some(ui), messages)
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

    /// Un écran est ouvert (l'UI capte alors Échap et la navigation).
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

    /// Relâche tout (fenêtre inactive).
    pub fn release_all(&mut self) {
        self.input.release_all();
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
        self.gamepads.poll(&mut self.input);
        self.input.update();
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
        let size = ui_size(screen);
        let pointer = pointer.and_then(|p| {
            flow.top()
                .map(|ui| ui.screen_to_ui(p, Vec2::new(screen.0 as f32, screen.1 as f32)))
        });
        let input = UiInput {
            up: self.input.just_pressed("ui_up"),
            down: self.input.just_pressed("ui_down"),
            left: self.input.just_pressed("ui_left"),
            right: self.input.just_pressed("ui_right"),
            accept: self.input.just_pressed("ui_accept"),
            back: self.input.just_pressed("ui_back"),
            pointer,
            click,
        };
        let events = match flow.frame(&input, size) {
            Ok(e) => e,
            Err(e) => {
                self.messages.push(e.to_string());
                Vec::new()
            }
        };
        world.insert_non_send(flow);
        apply_bindings(world, registry);
        se_script_api::ui::report_events(world, &events);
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
