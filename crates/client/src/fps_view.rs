//! Compteur d'images par seconde en bas du jeu (phase 147), demandé par `show_fps` dans la
//! section `[mobile]` du projet. Une capture d'écran suffit alors à rapporter un essai :
//! images par seconde, images les plus lentes, modèle du téléphone, puce graphique et qualité.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::Result;
use se_render::{Camera2d, PassTime, RenderProfile, Sprite};
use se_ui::taffy::{
    self,
    style_helpers::{auto, length},
};
use se_ui::{PanelStyle, TextStyle, TextureLoader, Ui, UiRenderer, hex};

/// Le texte change deux fois par seconde : assez pour suivre, assez peu pour lire.
const REFRESH: f32 = 0.5;
/// Les premières secondes ne comptent pas : le jeu finit de se charger.
const SETTLING: f32 = 3.0;
/// Temps entre deux lignes de coût dans le journal.
const COST_EVERY: Duration = Duration::from_secs(10);
/// Largeur d'une case de l'histogramme, en secondes.
const BIN: f32 = 0.000_5;
/// Cases de 0 à 1 s ; une image plus lente compte dans la dernière.
const BINS: usize = 2000;

/// Durées des images depuis le début de la partie, en mémoire fixe.
struct FrameStats {
    settling: f32,
    bins: Vec<u32>,
    frames: u32,
    seconds: f64,
}

impl Default for FrameStats {
    fn default() -> Self {
        Self {
            settling: SETTLING,
            bins: vec![0; BINS],
            frames: 0,
            seconds: 0.0,
        }
    }
}

impl FrameStats {
    fn add(&mut self, dt: f32) {
        if self.settling > 0.0 {
            self.settling -= dt;
            return;
        }
        let bin = ((dt / BIN) as usize).min(BINS - 1);
        self.bins[bin] += 1;
        self.frames += 1;
        self.seconds += f64::from(dt);
    }

    fn average(&self) -> Option<f64> {
        (self.frames > 0 && self.seconds > 0.0).then(|| f64::from(self.frames) / self.seconds)
    }

    /// Images par seconde que donnerait la durée dépassée par une image sur cent.
    fn slowest(&self) -> Option<f64> {
        let mut left = self.frames.div_ceil(100);
        if left == 0 {
            return None;
        }
        for (i, count) in self.bins.iter().enumerate().rev() {
            if *count >= left {
                return Some(1.0 / ((i as f64 + 0.5) * f64::from(BIN)));
            }
            left -= count;
        }
        None
    }
}

/// Compteur affiché par-dessus le jeu.
pub struct FpsOverlay {
    asset_root: PathBuf,
    enabled: bool,
    device: String,
    ui: Option<Ui>,
    renderer: UiRenderer,
    stats: FrameStats,
    window: (f32, u32),
    fps: f32,
    shown: Option<([String; 3], f32)>,
    costed: Option<Instant>,
}

impl FpsOverlay {
    /// Compteur dessiné avec la police du projet ; rien ne s'affiche si `enabled` est faux.
    #[must_use]
    pub fn new(asset_root: PathBuf, enabled: bool) -> Self {
        Self {
            renderer: UiRenderer::new(&asset_root),
            asset_root,
            enabled,
            device: if enabled {
                device_model()
            } else {
                String::new()
            },
            ui: None,
            stats: FrameStats::default(),
            window: (0.0, 0),
            fps: 0.0,
            shown: None,
            costed: None,
        }
    }

    /// Le GPU a été perdu : les textures seront recréées au prochain dessin.
    pub fn gpu_lost(&mut self) {
        self.renderer.forget_textures();
    }

    /// Toutes les [`COST_EVERY`], où passe le temps de l'image 3D : de quoi choisir quoi alléger
    /// dans le journal du téléphone, sans outil.
    pub fn cost(&mut self, profile: &RenderProfile) -> Option<String> {
        let due = self.costed.is_none_or(|last| last.elapsed() >= COST_EVERY);
        if !self.enabled || !due {
            return None;
        }
        self.costed = Some(Instant::now());
        Some(cost_line(profile))
    }

    /// Une image a été montrée `dt` secondes après la précédente.
    pub fn image_shown(&mut self, dt: f32) {
        if !self.enabled || dt <= 0.0 {
            return;
        }
        self.stats.add(dt);
        self.window.0 += dt;
        self.window.1 += 1;
        if self.window.0 >= REFRESH {
            self.fps = self.window.1 as f32 / self.window.0;
            self.window = (0.0, 0);
        }
    }

    fn lines(&self, gpu: &str, quality: &str, screen: (u32, u32)) -> [String; 3] {
        let detail = match (self.stats.average(), self.stats.slowest()) {
            (Some(average), Some(slowest)) => format!(
                "moyenne {average:.0}, images lentes {slowest:.0}, {}",
                duration(Duration::from_secs_f64(self.stats.seconds))
            ),
            _ => "mesure…".to_owned(),
        };
        let machine = [
            self.device.as_str(),
            gpu,
            &format!("{} × {}", screen.0, screen.1),
            quality,
        ]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
        [format!("{:.0} FPS", self.fps), detail, machine]
    }

    /// Sprites du compteur (vide s'il est coupé). `gpu` : nom de la puce graphique ;
    /// `quality` : préréglage de l'image, vide en 2D.
    ///
    /// # Errors
    /// Police illisible, mise en page ou texture impossible.
    pub fn sprites(
        &mut self,
        (gpu, quality): (&str, &str),
        loader: &mut dyn TextureLoader,
        camera: &Camera2d,
        screen: (u32, u32),
    ) -> Result<Vec<Sprite>> {
        if !self.enabled || self.fps <= 0.0 {
            return Ok(Vec::new());
        }
        let height = se_ui::DEFAULT_VIRTUAL_HEIGHT;
        let width = height * screen.0.max(1) as f32 / screen.1.max(1) as f32;
        // Le texte de l'image d'avant reste tant que la mesure en cours n'est pas finie.
        let stale = self.window.1 == 0 || self.shown.as_ref().is_none_or(|(_, w)| *w != width);
        let lines = stale.then(|| self.lines(gpu, quality, screen));
        let ui = match &mut self.ui {
            Some(ui) => ui,
            None => self
                .ui
                .insert(Ui::new(crate::hud::project_font(&self.asset_root)?)),
        };
        if let Some(lines) = lines
            && self
                .shown
                .as_ref()
                .is_none_or(|(l, w)| *l != lines || *w != width)
        {
            ui.clear();
            draw(ui, &lines, height);
            self.shown = Some((lines, width));
        }
        ui.layout(width, height)?;
        Ok(self.renderer.sprites(loader, ui, camera, screen)?)
    }
}

fn cost_line(profile: &RenderProfile) -> String {
    let longest = |stages: &[PassTime]| {
        let mut stages: Vec<_> = stages.iter().collect();
        stages.sort_by(|a, b| b.ms.total_cmp(&a.ms));
        (stages.iter().take(6))
            .map(|s| format!("{} {:.1}", s.name, s.ms))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let gpu = if profile.gpu_timing {
        format!(
            "GPU {:.1} ms ({})",
            profile.gpu_ms,
            longest(&profile.passes)
        )
    } else {
        "GPU sans horodatage".to_owned()
    };
    format!(
        "coût 3D : {gpu} ; CPU {:.1} ms ({}) ; {} appels, {} triangles ; palier {} ({:.1} ms pour {:.1})",
        profile.cpu_ms,
        longest(&profile.cpu_stages),
        profile.draw_calls,
        profile.triangles,
        profile.budget.level,
        profile.budget.measured_ms,
        profile.budget.target_ms,
    )
}

fn draw(ui: &mut Ui, lines: &[String; 3], height: f32) {
    let root = ui.root();
    // Bandeau centré en bas : les commandes tactiles sont sur les côtés, la pause et les scores
    // en haut.
    let mut row = PanelStyle::column(0.0);
    row.layout.position = taffy::Position::Absolute;
    row.layout.inset = taffy::Rect {
        left: length(0.0),
        top: auto(),
        right: length(0.0),
        bottom: length(height * 0.012),
    };
    row.layout.align_items = taffy::AlignItems::CENTER;
    let row = ui.panel(root, row);
    let mut style = PanelStyle::column(height * 0.004).with_background(hex(0x00_00_00, 0.8), 0.0);
    style.radius = height * 0.012;
    style.layout.align_items = taffy::AlignItems::CENTER;
    style.layout.padding = taffy::Rect {
        left: length(height * 0.02),
        right: length(height * 0.02),
        top: length(height * 0.008),
        bottom: length(height * 0.008),
    };
    let panel = ui.panel(row, style);
    for (line, size) in lines.iter().zip([0.05, 0.028, 0.022]) {
        ui.text(
            panel,
            line.clone(),
            TextStyle::new(height * size).color(hex(0xff_ff_ff, 1.0)),
        );
    }
}

fn duration(time: Duration) -> String {
    let seconds = time.as_secs();
    match seconds / 60 {
        0 => format!("{seconds} s"),
        minutes => format!("{minutes} min {:02} s", seconds % 60),
    }
}

/// Marque et modèle du téléphone ; vide ailleurs.
#[cfg(target_os = "android")]
fn device_model() -> String {
    let property = |name: &str| {
        std::process::Command::new("/system/bin/getprop")
            .arg(name)
            .output()
            .ok()
            .and_then(|out| String::from_utf8(out.stdout).ok())
            .map(|text| text.trim().to_owned())
            .unwrap_or_default()
    };
    let brand = property("ro.product.manufacturer");
    let model = property("ro.product.model");
    if model.to_lowercase().starts_with(&brand.to_lowercase()) {
        model
    } else {
        format!("{brand} {model}")
    }
}

#[cfg(not(target_os = "android"))]
fn device_model() -> String {
    String::new()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use glam::Vec2;

    #[test]
    fn average_and_slow_frames_leave_out_the_first_seconds() {
        let mut stats = FrameStats::default();
        // Chargement : des images d'une demi-seconde, non comptées.
        for _ in 0..6 {
            stats.add(0.5);
        }
        assert!(stats.average().is_none() && stats.slowest().is_none());
        for i in 0..1000 {
            // Vingt images sur mille durent 50 ms, les autres 16,7 ms.
            stats.add(if i % 50 == 0 { 0.05 } else { 1.0 / 60.0 });
        }
        let average = stats.average().unwrap();
        assert!((average - 57.7).abs() < 0.2, "{average}");
        let slowest = stats.slowest().unwrap();
        assert!((slowest - 20.0).abs() < 0.5, "{slowest}");
    }

    #[test]
    fn a_very_long_frame_still_counts() {
        let mut stats = FrameStats {
            settling: 0.0,
            ..FrameStats::default()
        };
        stats.add(4.0);
        assert!((stats.average().unwrap() - 0.25).abs() < 1e-6);
        assert!(stats.slowest().unwrap() < 1.1);
    }

    #[test]
    fn the_counter_is_drawn_only_when_asked() {
        let size = (960, 432);
        let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let Ok(mut renderer) = se_render::OffscreenRenderer::new(size.0, size.1) else {
            eprintln!("aucun GPU : essai sauté");
            return;
        };
        renderer.sprites_mut().clear_color = [0.6, 0.6, 0.6, 1.0];
        let camera = Camera2d::new(Vec2::ZERO, se_ui::DEFAULT_VIRTUAL_HEIGHT);
        let mut dark = |enabled: bool| {
            let mut overlay = FpsOverlay::new(assets.clone(), enabled);
            overlay.device = "Marque Modèle 12".to_owned();
            for _ in 0..600 {
                overlay.image_shown(1.0 / 60.0);
            }
            // La mesure en cours est finie : le texte est à jour.
            overlay.window = (0.0, 0);
            let sprites = overlay
                .sprites(("Puce 740", "bas"), &mut renderer, &camera, size)
                .unwrap();
            if enabled {
                let (lines, _) = overlay.shown.as_ref().unwrap();
                assert_eq!(lines[0], "60 FPS");
                assert_eq!(lines[1], "moyenne 60, images lentes 60, 6 s");
                assert_eq!(lines[2], "Marque Modèle 12 · Puce 740 · 960 × 432 · bas");
            }
            let image = renderer.render(&camera, &sprites).unwrap();
            if enabled && let Ok(dir) = std::env::var("SE_CAPTURES") {
                let file = std::path::Path::new(&dir).join("compteur-fps.png");
                std::fs::write(file, image.to_png().unwrap()).unwrap();
            }
            let pixel = image.pixel(480, 422).unwrap();
            assert!(
                image.pixel(20, 400).unwrap()[0] > 150,
                "le jeu reste visible"
            );
            pixel[0] < 150
        };
        assert!(dark(true), "compteur invisible");
        assert!(!dark(false), "compteur affiché sans être demandé");
    }
}
