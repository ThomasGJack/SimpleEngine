//! Éditeur complet sans fenêtre (phase 146) : même état, même interface et même viewport que
//! l'éditeur affiché, avec une souris et un clavier simulés.
//!
//! Chaque élément de l'interface est retrouvé par son libellé dans l'arbre d'accessibilité
//! d'egui : un bouton déplacé reste trouvé, un bouton renommé ou disparu fait échouer le
//! parcours. Le temps avance d'un soixantième de seconde par image, quelle que soit la machine.

use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

use anyhow::{Context as _, Result};
use egui::accesskit::{Node, Role, Toggled};
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect, Vec2, vec2};
use se_render::{GpuContext, ImageData};

use crate::gfx::{update_textures, window_texture};
use crate::panels::EditorUi;
use crate::state::{EditorState, PlayMode};
use crate::viewport::Viewport;

/// Durée d'une image simulée.
pub const FRAME: Duration = Duration::from_nanos(16_666_667);

/// Format de l'image de l'interface (egui attend une cible non sRGB).
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// Élément visible de l'interface.
#[derive(Debug, Clone, PartialEq)]
pub struct Widget {
    /// Texte affiché.
    pub label: String,
    /// Nature (bouton, texte, champ…).
    pub role: Role,
    /// Place à l'écran.
    pub rect: Rect,
    /// `false` : grisé.
    pub enabled: bool,
    /// Coché ou choisi, si l'élément peut l'être.
    pub on: Option<bool>,
    /// Contenu d'un champ de saisie.
    pub value: Option<String>,
}

/// Durée des étapes de la dernière image.
#[derive(Debug, Clone, Copy, Default)]
pub struct FrameTimes {
    /// Logique (MCP, simulation, console).
    pub update: Duration,
    /// Viewport, commandes GPU comprises.
    pub viewport: Duration,
    /// Interface (egui et ses triangles).
    pub interface: Duration,
}

impl FrameTimes {
    /// Temps processeur de l'image.
    #[must_use]
    pub fn total(&self) -> Duration {
        self.update + self.viewport + self.interface
    }
}

/// Éditeur piloté par le code.
pub struct HeadlessEditor {
    /// État (scène, historique, console).
    pub state: EditorState,
    /// Interface.
    pub ui: EditorUi,
    /// Vue de la scène.
    pub viewport: Viewport,
    /// GPU.
    pub gpu: GpuContext,
    egui: egui::Context,
    renderer: egui_wgpu::Renderer,
    size: Vec2,
    time: f64,
    events: Vec<Event>,
    modifiers: Modifiers,
    pointer: Pos2,
    render_scale: f32,
    /// Pixels par point de l'interface.
    density: f32,
    project_generation: u64,
    widgets: Vec<Widget>,
    jobs: Vec<egui::ClippedPrimitive>,
    /// Temps de la dernière image.
    pub times: FrameTimes,
}

impl HeadlessEditor {
    /// Interface de `size` points pour `state`.
    ///
    /// # Errors
    /// Aucun GPU utilisable (sans carte graphique : Vulkan logiciel, `lavapipe`).
    pub fn new(state: EditorState, size: (u32, u32)) -> Result<Self> {
        let gpu = GpuContext::new_headless().context("éditeur sans fenêtre")?;
        let egui = egui::Context::default();
        crate::theme::apply(&egui);
        egui.enable_accesskit();
        let renderer =
            egui_wgpu::Renderer::new(&gpu.device, FORMAT, egui_wgpu::RendererOptions::default());
        let viewport = Viewport::new(&gpu, &state.assets_root);
        // Sans carte graphique, la 3D pleine taille prend plus d'une seconde par image.
        let software = gpu.adapter.get_info().device_type == wgpu::DeviceType::Cpu;
        Ok(Self {
            render_scale: if software { 0.2 } else { 1.0 },
            density: 1.0,
            project_generation: state.project_generation,
            state,
            ui: EditorUi::default(),
            viewport,
            gpu,
            egui,
            renderer,
            size: vec2(size.0 as f32, size.1 as f32),
            time: 0.0,
            events: Vec::new(),
            modifiers: Modifiers::NONE,
            pointer: Pos2::ZERO,
            widgets: Vec::new(),
            jobs: Vec::new(),
            times: FrameTimes::default(),
        })
    }

    /// Finesse du viewport (1 : un pixel par point). Ne change ni l'interface ni les gestes.
    pub fn set_render_scale(&mut self, scale: f32) {
        self.render_scale = scale.clamp(0.05, 1.0);
    }

    /// Finesse de l'écran, en pixels par point (2 : écran très fin, comme en 4K). Les gestes et
    /// les places restent en points.
    pub fn set_density(&mut self, density: f32) {
        self.density = density.clamp(0.5, 4.0);
        self.egui.set_pixels_per_point(self.density);
    }

    /// Lit les modèles sur d'autres fils, comme la vraie fenêtre ([`Viewport::beside_window`]).
    /// La vue repart de zéro.
    pub fn load_beside_window(&mut self) {
        self.viewport = Viewport::new(&self.gpu, &self.state.assets_root).beside_window();
    }

    /// Une image : logique, viewport, interface, comme la boucle de la fenêtre.
    ///
    /// # Errors
    /// Le viewport n'a pas pu être dessiné.
    pub fn frame(&mut self) -> Result<(), String> {
        let start = std::time::Instant::now();
        self.state.update(FRAME);
        if self.project_generation != self.state.project_generation {
            self.project_generation = self.state.project_generation;
            self.viewport
                .change_project(&self.gpu, &self.state.assets_root);
        }
        let updated = std::time::Instant::now();
        let scaled = |pixels: u32| ((pixels as f32 * self.render_scale) as u32).max(1);
        let (width, height) = self.ui.viewport_pixels;
        self.viewport.game_scale = self.render_scale;
        crate::shot::render_view(
            &mut self.viewport,
            &self.gpu,
            &mut self.renderer,
            &mut self.state,
            (scaled(width), scaled(height)),
        )?;
        let rendered = std::time::Instant::now();
        self.time += FRAME.as_secs_f64();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            max_texture_side: Some(8192),
            time: Some(self.time),
            predicted_dt: FRAME.as_secs_f32(),
            events: std::mem::take(&mut self.events),
            focused: true,
            ..Default::default()
        };
        let (ui, state, viewport) = (&mut self.ui, &mut self.state, &mut self.viewport);
        let mut output = self
            .egui
            .run_ui(input, |root| ui.show(root, state, viewport));
        let wanted = self.state.game_wants_mouse();
        let running = self.state.mode() != PlayMode::Edit;
        self.ui.game_mouse.update(running, wanted, true);
        if let Some(tree) = output.platform_output.accesskit_update.take() {
            let screen = Rect::from_min_size(Pos2::ZERO, self.size);
            // Partie visible de chaque élément : une ligne défilée sous un bouton ne se clique pas.
            let visible: HashMap<u64, Rect> = self.egui.viewport(|v| {
                let layers = v.prev_pass.widgets.layers();
                layers
                    .flat_map(|(_, list)| list)
                    .map(|w| (w.id.value(), w.interact_rect))
                    .collect()
            });
            self.widgets = widgets_of(&tree.nodes, screen, &visible);
        }
        let unused = update_textures(&self.gpu, &mut self.renderer, &mut output.textures_delta);
        self.jobs = self
            .egui
            .tessellate(std::mem::take(&mut output.shapes), output.pixels_per_point);
        for id in &unused {
            self.renderer.free_texture(id);
        }
        if self.state.shots.wants_window() {
            let texture = self.window_texture();
            self.state.shots.window_drawn(&self.gpu, &texture);
        }
        self.times = FrameTimes {
            update: updated - start,
            viewport: rendered - updated,
            interface: rendered.elapsed(),
        };
        Ok(())
    }

    /// Attend que le GPU ait fini les images envoyées (mesures).
    ///
    /// # Errors
    /// GPU perdu.
    pub fn wait_gpu(&self) -> Result<(), String> {
        self.gpu
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// `count` images.
    ///
    /// # Errors
    /// Voir [`Self::frame`].
    pub fn frames(&mut self, count: u32) -> Result<(), String> {
        (0..count).try_for_each(|_| self.frame())
    }

    /// Éléments visibles de la dernière image, de haut en bas puis de gauche à droite.
    #[must_use]
    pub fn widgets(&self) -> &[Widget] {
        &self.widgets
    }

    /// Image de toute la fenêtre.
    ///
    /// # Errors
    /// Lecture de l'image impossible.
    pub fn screenshot(&mut self) -> Result<ImageData, String> {
        let texture = self.window_texture();
        se_render::read_texture(&self.gpu, &texture).map_err(|e| e.to_string())
    }

    /// Image de la vue seule, telle que la dernière image l'a affichée.
    ///
    /// # Errors
    /// Vue jamais dessinée, ou lecture impossible.
    pub fn view_image(&self) -> Result<ImageData, String> {
        let texture = self.viewport.texture().ok_or("vue jamais dessinée")?;
        se_render::read_texture(&self.gpu, texture).map_err(|e| e.to_string())
    }

    fn window_texture(&mut self) -> wgpu::Texture {
        let size = [self.size.x, self.size.y].map(|v| (v * self.density).round() as u32);
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: size,
            pixels_per_point: self.density,
        };
        window_texture(&self.gpu, &mut self.renderer, FORMAT, &self.jobs, &screen)
    }

    /// Écrit [`Self::screenshot`] en PNG.
    ///
    /// # Errors
    /// Image ou fichier impossible à écrire.
    pub fn save_screenshot(&mut self, path: &Path) -> Result<(), String> {
        let png = self.screenshot()?.to_png().map_err(|e| e.to_string())?;
        std::fs::write(path, png).map_err(|e| format!("« {} » : {e}", path.display()))
    }

    // ----- Souris et clavier -----

    /// Déplace la souris.
    ///
    /// # Errors
    /// Voir [`Self::frame`].
    pub fn move_to(&mut self, pos: Pos2) -> Result<(), String> {
        self.pointer = pos;
        self.events.push(Event::PointerMoved(pos));
        self.frame()
    }

    /// Appuie ou relâche un bouton de la souris, là où elle est.
    ///
    /// # Errors
    /// Voir [`Self::frame`].
    pub fn button(&mut self, button: PointerButton, pressed: bool) -> Result<(), String> {
        self.events.push(Event::PointerButton {
            pos: self.pointer,
            button,
            pressed,
            modifiers: self.modifiers,
        });
        self.frame()
    }

    /// Clique en `pos`.
    ///
    /// # Errors
    /// Voir [`Self::frame`].
    pub fn click_at(&mut self, pos: Pos2, button: PointerButton, count: u32) -> Result<(), String> {
        self.move_to(pos)?;
        for _ in 0..count {
            self.button(button, true)?;
            self.button(button, false)?;
        }
        if count == 1 {
            // Laisse passer le délai du double-clic : deux clics voulus restent deux clics.
            self.time += 0.4;
        }
        // L'effet du clic (menu, fenêtre, sélection) se voit à l'image suivante.
        self.frame()
    }

    /// Glisse de `from` à `to` avec le bouton gauche, en `steps` mouvements.
    ///
    /// # Errors
    /// Voir [`Self::frame`].
    pub fn drag(&mut self, from: Pos2, to: Pos2, steps: u32) -> Result<(), String> {
        self.drag_with_keys(from, to, steps, &[])
    }

    /// Glisse avec le bouton gauche et tape `keys` avant de relâcher.
    ///
    /// # Errors
    /// Voir [`Self::frame`].
    pub fn drag_with_keys(
        &mut self,
        from: Pos2,
        to: Pos2,
        steps: u32,
        keys: &[(egui::Key, egui::Modifiers)],
    ) -> Result<(), String> {
        self.move_to(from)?;
        self.button(PointerButton::Primary, true)?;
        let steps = steps.max(2);
        for i in 1..=steps {
            self.move_to(from + (to - from) * (i as f32 / steps as f32))?;
        }
        for (key, modifiers) in keys {
            self.key(*key, *modifiers)?;
        }
        // Une image immobile : la cible du dépôt est survolée avant le relâchement.
        self.frame()?;
        self.button(PointerButton::Primary, false)?;
        self.time += 0.4;
        self.frame()
    }

    /// Appuie ou relâche une touche, sans l'autre moitié du geste.
    ///
    /// # Errors
    /// Voir [`Self::frame`].
    pub fn press(&mut self, key: Key, pressed: bool) -> Result<(), String> {
        self.events.push(Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers: self.modifiers,
        });
        self.frame()
    }

    /// Clic droit maintenu de `from` à `to`, puis `keys` enfoncées pendant `count` images : se
    /// promener dans la vue 3D.
    ///
    /// # Errors
    /// Voir [`Self::frame`].
    pub fn look(&mut self, from: Pos2, to: Pos2, keys: &[Key], count: u32) -> Result<(), String> {
        self.move_to(from)?;
        self.button(PointerButton::Secondary, true)?;
        for i in 1..=8 {
            self.move_to(from + (to - from) * (i as f32 / 8.0))?;
        }
        for key in keys {
            self.press(*key, true)?;
        }
        self.frames(count)?;
        for key in keys {
            self.press(*key, false)?;
        }
        self.button(PointerButton::Secondary, false)?;
        self.time += 0.4;
        self.frame()
    }

    /// Molette, en points (positif : vers le haut).
    ///
    /// # Errors
    /// Voir [`Self::frame`].
    pub fn scroll(&mut self, pos: Pos2, amount: f32) -> Result<(), String> {
        self.move_to(pos)?;
        self.events.push(Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0.0, amount),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: self.modifiers,
        });
        // egui étale le défilement sur quelques images.
        self.frames(12)
    }

    /// Touches maintenues pendant les clics et glissers suivants.
    ///
    /// # Errors
    /// Voir [`Self::frame`].
    pub fn hold(&mut self, modifiers: Modifiers) -> Result<(), String> {
        self.modifiers = modifiers;
        self.events.push(Event::ModifiersChanged(modifiers));
        self.frame()
    }

    /// Appuie sur une touche avec `modifiers`, puis la relâche.
    ///
    /// # Errors
    /// Voir [`Self::frame`].
    pub fn key(&mut self, key: Key, modifiers: Modifiers) -> Result<(), String> {
        let before = self.modifiers;
        self.hold(modifiers)?;
        for pressed in [true, false] {
            self.events.push(Event::Key {
                key,
                physical_key: Some(key),
                pressed,
                repeat: false,
                modifiers,
            });
            self.frame()?;
        }
        self.hold(before)
    }

    /// Écrit du texte dans le champ actif.
    ///
    /// # Errors
    /// Voir [`Self::frame`].
    pub fn type_text(&mut self, text: &str) -> Result<(), String> {
        self.events.push(Event::Text(text.to_owned()));
        self.frame()
    }
}

/// Éléments nommés de l'arbre d'accessibilité dont le centre est dans `screen`.
fn widgets_of(
    nodes: &[(egui::accesskit::NodeId, Node)],
    screen: Rect,
    visible: &HashMap<u64, Rect>,
) -> Vec<Widget> {
    let mut list: Vec<Widget> = nodes
        .iter()
        .filter_map(|(id, node)| {
            let b = node.bounds()?;
            let rect = Rect::from_min_max(
                Pos2::new(b.x0 as f32, b.y0 as f32),
                Pos2::new(b.x1 as f32, b.y1 as f32),
            );
            let role = node.role();
            let field = matches!(
                role,
                Role::TextInput | Role::MultilineTextInput | Role::PasswordInput | Role::SpinButton
            );
            let label = if role == Role::Label {
                node.value()
            } else {
                node.label().or(node.placeholder())
            };
            let label = label.unwrap_or_default();
            if (label.is_empty() && !field) || !screen.contains(rect.center()) {
                return None;
            }
            if visible
                .get(&id.0)
                .is_some_and(|v| !v.contains(rect.center()))
            {
                return None;
            }
            Some(Widget {
                label: label.to_owned(),
                role,
                rect,
                enabled: !node.is_disabled(),
                on: node.toggled().map(|t| t == Toggled::True),
                value: field.then(|| node.value().unwrap_or_default().to_owned()),
            })
        })
        .collect();
    list.sort_by(|a, b| {
        (a.rect.top(), a.rect.left())
            .partial_cmp(&(b.rect.top(), b.rect.left()))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    /// L'éditeur passe de main en main par copie : trop gros, il déborde la pile d'un fil (2 Mo)
    /// à l'ouverture d'un projet. Un gros champ se range dans une `Box`.
    #[test]
    fn the_editor_stays_small_enough_for_the_stack() {
        let size = std::mem::size_of::<HeadlessEditor>();
        assert!(size < 40_000, "{size} octets");
    }
}
