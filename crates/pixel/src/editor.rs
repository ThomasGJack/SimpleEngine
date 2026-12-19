//! État du panneau pixel art, indépendant de l'interface (egui l'affiche, les tests le
//! pilotent directement).
//!
//! Chaque trait terminé produit une [`Command`] (lot de [`Command::WriteFile`] : `.sesprite`,
//! spritesheet `.png` et `.seanim`) que l'éditeur exécute dans son historique : undo/redo,
//! journal et rechargement à chaud en jeu sont ainsi les mêmes que pour le MCP.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use se_command::Command;

use crate::{
    ANIM_EXTENSION, Brush, Canvas, Palette, PixelError, Rgba, SPRITE_EXTENSION, SpriteDoc,
    Symmetry, export_sheet, onion_skin, pick,
};

/// Outil actif du panneau.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tool {
    /// Crayon (1 pixel).
    #[default]
    Pencil,
    /// Gomme.
    Eraser,
    /// Ligne.
    Line,
    /// Rectangle (contour).
    Rect,
    /// Cercle / ellipse (contour) inscrit dans le rectangle tracé.
    Ellipse,
    /// Pot de peinture.
    Fill,
    /// Pipette.
    Picker,
}

impl Tool {
    /// Tous les outils, dans l'ordre de la barre d'outils.
    pub const ALL: [Self; 7] = [
        Self::Pencil,
        Self::Eraser,
        Self::Line,
        Self::Rect,
        Self::Ellipse,
        Self::Fill,
        Self::Picker,
    ];

    /// Nom affiché.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Pencil => "Crayon",
            Self::Eraser => "Gomme",
            Self::Line => "Ligne",
            Self::Rect => "Rectangle",
            Self::Ellipse => "Cercle",
            Self::Fill => "Remplissage",
            Self::Picker => "Pipette",
        }
    }

    /// Raccourci clavier.
    #[must_use]
    pub fn shortcut(self) -> char {
        match self {
            Self::Pencil => 'B',
            Self::Eraser => 'E',
            Self::Line => 'L',
            Self::Rect => 'R',
            Self::Ellipse => 'C',
            Self::Fill => 'G',
            Self::Picker => 'I',
        }
    }
}

/// Chemins dérivés d'un `.sesprite` : spritesheet PNG et `.seanim` à côté.
#[must_use]
pub fn derived_paths(sprite_rel: &str) -> (String, String) {
    let stem = sprite_rel
        .strip_suffix(&format!(".{SPRITE_EXTENSION}"))
        .unwrap_or(sprite_rel);
    (format!("{stem}.png"), format!("{stem}.{ANIM_EXTENSION}"))
}

/// Lot de commandes qui écrit le sprite, exporte sa spritesheet et son `.seanim`.
///
/// `sprite_rel` est relatif à `assets_root` (séparateur `/`).
///
/// # Errors
/// Export impossible (spritesheet trop large, encodage PNG).
pub fn save_command(
    doc: &SpriteDoc,
    assets_root: &Path,
    sprite_rel: &str,
    label: &str,
) -> Result<Command, PixelError> {
    let (png_rel, anim_rel) = derived_paths(sprite_rel);
    let export = export_sheet(doc, &png_rel)?;
    let file = |rel: &str, bytes: Vec<u8>| Command::WriteFile {
        path: assets_root.join(rel).to_string_lossy().into_owned(),
        contents: Some(bytes),
    };
    Ok(Command::Batch {
        label: label.to_owned(),
        commands: vec![
            file(sprite_rel, doc.to_json().into_bytes()),
            file(&png_rel, export.sheet.to_png()?),
            file(&anim_rel, export.anim.to_json().into_bytes()),
        ],
    })
}

/// Trait en cours (outil, point de départ, état de la cel avant le trait).
#[derive(Debug, Clone)]
struct Stroke {
    tool: Tool,
    color: Rgba,
    start: (i32, i32),
    last: (i32, i32),
    before: Canvas,
}

/// État du panneau pixel art.
pub struct PixelEditor {
    /// Sprite édité.
    pub doc: SpriteDoc,
    /// Chemin du `.sesprite`, relatif au dossier d'assets.
    pub path: String,
    /// Dossier d'assets.
    pub assets_root: PathBuf,
    /// Outil actif.
    pub tool: Tool,
    /// Couleur du bouton gauche.
    pub primary: Rgba,
    /// Couleur du bouton droit.
    pub secondary: Rgba,
    /// Palette affichée.
    pub palette: Palette,
    /// Frame éditée.
    pub frame: usize,
    /// Calque édité.
    pub layer: usize,
    /// Symétrie des outils.
    pub symmetry: Symmetry,
    /// Pelure d'oignon (frames voisines en transparence).
    pub onion: bool,
    /// Lecture de l'animation dans l'aperçu.
    pub playing: bool,
    /// Temps de lecture de l'aperçu, en secondes.
    pub play_time: f64,
    stroke: Option<Stroke>,
    saved: SpriteDoc,
    modified: Option<SystemTime>,
}

fn file_time(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

impl PixelEditor {
    /// Ouvre `rel` (un `.sesprite`) sous `assets_root`. La palette vient du champ `palette`
    /// du sprite s'il pointe vers un fichier lisible, sinon [`Palette::simple16`].
    ///
    /// # Errors
    /// Fichier absent ou invalide.
    pub fn open(assets_root: impl Into<PathBuf>, rel: &str) -> Result<Self, PixelError> {
        let assets_root = assets_root.into();
        let path = assets_root.join(rel);
        let text = std::fs::read_to_string(&path).map_err(|e| PixelError::BadFile {
            file: rel.to_owned(),
            reason: format!("lecture impossible ({}) : {e}", path.display()),
        })?;
        let doc = SpriteDoc::from_json(&text, rel)?;
        Ok(Self::with_doc(assets_root, rel, doc, file_time(&path)))
    }

    /// Éditeur sur un sprite pas encore enregistré (le premier trait l'écrira).
    #[must_use]
    pub fn new_sprite(assets_root: impl Into<PathBuf>, rel: &str, doc: SpriteDoc) -> Self {
        let mut editor = Self::with_doc(assets_root.into(), rel, doc, None);
        // Rien sur le disque : la première sauvegarde doit tout écrire.
        editor.saved = SpriteDoc::new(1, 1, 1).unwrap_or_else(|_| editor.doc.clone());
        editor
    }

    fn with_doc(
        assets_root: PathBuf,
        rel: &str,
        doc: SpriteDoc,
        modified: Option<SystemTime>,
    ) -> Self {
        let palette = doc
            .palette
            .as_ref()
            .and_then(|p| {
                std::fs::read_to_string(assets_root.join(p))
                    .ok()
                    .map(|t| (p, t))
            })
            .and_then(|(p, t)| Palette::from_json(&t, p).ok())
            .unwrap_or_else(Palette::simple16);
        let primary = palette.colors.first().copied().unwrap_or(Rgba::BLACK);
        Self {
            saved: doc.clone(),
            doc,
            path: rel.to_owned(),
            assets_root,
            tool: Tool::Pencil,
            primary,
            secondary: Rgba::TRANSPARENT,
            palette,
            frame: 0,
            layer: 0,
            symmetry: Symmetry::default(),
            onion: false,
            playing: false,
            play_time: 0.0,
            stroke: None,
            modified,
        }
    }

    /// `true` si le sprite diffère de la dernière version écrite.
    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.doc != self.saved
    }

    /// `true` pendant un trait.
    #[must_use]
    pub fn is_drawing(&self) -> bool {
        self.stroke.is_some()
    }

    fn clamp_selection(&mut self) {
        self.frame = self.frame.min(self.doc.frames.len().saturating_sub(1));
        self.layer = self.layer.min(self.doc.layers.len().saturating_sub(1));
    }

    /// Relit le fichier s'il a changé sur le disque (undo/redo, édition par le MCP).
    /// Renvoie `true` s'il a été relu. Sans effet pendant un trait.
    pub fn reload_if_changed(&mut self) -> bool {
        if self.stroke.is_some() {
            return false;
        }
        let path = self.assets_root.join(&self.path);
        let now = file_time(&path);
        if now.is_none() || now == self.modified {
            return false;
        }
        self.modified = now;
        let Ok(text) = std::fs::read_to_string(&path) else {
            return false;
        };
        match SpriteDoc::from_json(&text, &self.path) {
            Ok(doc) if doc != self.doc || doc != self.saved => {
                self.doc = doc.clone();
                self.saved = doc;
                self.clamp_selection();
                true
            }
            _ => false,
        }
    }

    /// Image affichée dans le canevas : frame éditée (avec pelure d'oignon si activée).
    #[must_use]
    pub fn display(&self) -> Canvas {
        let frame = self.frame.min(self.doc.frames.len().saturating_sub(1));
        let result = if self.onion {
            onion_skin(&self.doc, frame, 1, 1)
        } else {
            self.doc.flatten(frame)
        };
        result.unwrap_or_else(|_| Canvas::new(self.doc.width(), self.doc.height()))
    }

    /// Frame affichée par l'aperçu animé au temps `play_time`.
    #[must_use]
    pub fn playing_frame(&self) -> usize {
        let total = self.doc.total_duration_ms().max(1);
        let mut ms = ((self.play_time.max(0.0) * 1000.0) as u64) % total;
        for (i, f) in self.doc.frames.iter().enumerate() {
            let d = u64::from(f.duration_ms.max(1));
            if ms < d {
                return i;
            }
            ms -= d;
        }
        0
    }

    /// Début d'un trait en (x, y) (pixels du sprite). `secondary` = bouton droit.
    pub fn pointer_down(&mut self, x: i32, y: i32, secondary: bool) {
        let color = match self.tool {
            Tool::Eraser => Rgba::TRANSPARENT,
            _ if secondary => self.secondary,
            _ => self.primary,
        };
        let Ok(cel) = self.doc.cel(self.frame, self.layer) else {
            return;
        };
        if self.tool == Tool::Picker {
            if let Ok(flat) = self.doc.flatten(self.frame)
                && let Ok(c) = pick(&flat, x, y)
            {
                if secondary {
                    self.secondary = c;
                } else {
                    self.primary = c;
                }
            }
            return;
        }
        self.stroke = Some(Stroke {
            tool: self.tool,
            color,
            start: (x, y),
            last: (x, y),
            before: cel.clone(),
        });
        self.paint(x, y);
    }

    /// Déplacement pendant un trait.
    pub fn pointer_move(&mut self, x: i32, y: i32) {
        if self.stroke.is_some() {
            self.paint(x, y);
        }
    }

    fn paint(&mut self, x: i32, y: i32) {
        let Some(stroke) = self.stroke.as_mut() else {
            return;
        };
        let symmetry = self.symmetry;
        let Ok(cel) = self.doc.cel_mut(self.frame, self.layer) else {
            return;
        };
        let (sx, sy) = stroke.start;
        match stroke.tool {
            Tool::Pencil | Tool::Eraser => {
                let (lx, ly) = stroke.last;
                Brush::new(cel, stroke.color, symmetry).line(lx, ly, x, y);
            }
            Tool::Line | Tool::Rect | Tool::Ellipse => {
                // Aperçu : on repart de l'état d'avant le trait à chaque mouvement.
                cel.clone_from(&stroke.before);
                let mut b = Brush::new(cel, stroke.color, symmetry);
                let (x0, x1, y0, y1) = (sx.min(x), sx.max(x), sy.min(y), sy.max(y));
                match stroke.tool {
                    Tool::Line => b.line(sx, sy, x, y),
                    Tool::Rect => b.rect(x0, y0, x1 - x0 + 1, y1 - y0 + 1, false),
                    _ => {
                        let (rx, ry) = ((x1 - x0) / 2, (y1 - y0) / 2);
                        b.ellipse(x0 + rx, y0 + ry, rx, ry, false);
                    }
                }
            }
            Tool::Fill => {
                if stroke.last == (x, y) && stroke.start == (x, y) {
                    Brush::new(cel, stroke.color, symmetry).fill(x, y);
                }
            }
            Tool::Picker => {}
        }
        stroke.last = (x, y);
    }

    /// Fin du trait : renvoie la commande d'enregistrement si le sprite a changé.
    ///
    /// # Errors
    /// Export impossible.
    pub fn pointer_up(&mut self) -> Result<Option<Command>, PixelError> {
        let Some(stroke) = self.stroke.take() else {
            return Ok(None);
        };
        self.commit(stroke.tool.label())
    }

    /// Commande d'enregistrement (sprite + spritesheet + `.seanim`) si le sprite a changé.
    /// À exécuter dans l'historique de l'éditeur.
    ///
    /// # Errors
    /// Export impossible.
    pub fn commit(&mut self, what: &str) -> Result<Option<Command>, PixelError> {
        if !self.is_dirty() {
            return Ok(None);
        }
        let command = save_command(
            &self.doc,
            &self.assets_root,
            &self.path,
            &format!("pixel art : {what} sur « {} »", self.path),
        )?;
        self.saved = self.doc.clone();
        Ok(Some(command))
    }

    /// À appeler après l'exécution de la commande renvoyée : retient la date du fichier pour
    /// ne pas le relire inutilement.
    pub fn mark_written(&mut self) {
        self.modified = file_time(&self.assets_root.join(&self.path));
    }

    /// Ajoute un calque au-dessus du calque courant… (à la fin) et le sélectionne.
    ///
    /// # Errors
    /// Voir [`Self::commit`].
    pub fn add_layer(&mut self) -> Result<Option<Command>, PixelError> {
        let n = self.doc.layers.len() + 1;
        self.layer = self.doc.add_layer(format!("calque {n}"));
        self.commit("nouveau calque")
    }

    /// Ajoute une frame après la frame courante (copie de celle-ci) et la sélectionne.
    ///
    /// # Errors
    /// Voir [`Self::commit`].
    pub fn add_frame(&mut self) -> Result<Option<Command>, PixelError> {
        self.frame = self
            .doc
            .add_frame(Some(self.frame + 1), Some(self.frame), None)?;
        self.commit("nouvelle frame")
    }

    /// Supprime la frame courante.
    ///
    /// # Errors
    /// Dernière frame, ou voir [`Self::commit`].
    pub fn remove_frame(&mut self) -> Result<Option<Command>, PixelError> {
        self.doc.remove_frame(self.frame)?;
        self.clamp_selection();
        self.commit("frame supprimée")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use se_command::CommandHistory;
    use se_command::CommandSource;

    #[test]
    fn strokes_produce_undoable_commands_and_reload() {
        let dir = std::env::temp_dir().join(format!("se_pixel_editor_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut world = bevy_ecs::world::World::new();
        let registry = se_ecs::ComponentRegistry::with_base_components();
        let mut history = CommandHistory::default();
        let doc = SpriteDoc::new(8, 8, 2).unwrap();
        let mut ed = PixelEditor::new_sprite(&dir, "sprites/a.sesprite", doc);
        ed.primary = Rgba::rgb(255, 0, 0);
        ed.tool = Tool::Rect;
        ed.pointer_down(1, 1, false);
        ed.pointer_move(3, 2);
        ed.pointer_move(5, 4);
        let cmd = ed.pointer_up().unwrap().unwrap();
        history
            .execute(&mut world, &registry, CommandSource::Editor, cmd)
            .unwrap();
        ed.mark_written();
        let flat = ed.doc.flatten(0).unwrap();
        assert_eq!(flat.get(5, 4), Some(Rgba::rgb(255, 0, 0)));
        assert_eq!(flat.get(3, 2), Some(Rgba::TRANSPARENT), "rectangle creux");
        assert_eq!(flat.get(3, 1), Some(Rgba::rgb(255, 0, 0)));
        assert!(dir.join("sprites/a.png").exists() && dir.join("sprites/a.seanim").exists());

        ed.tool = Tool::Picker;
        ed.pointer_down(1, 1, true);
        assert_eq!(ed.secondary, Rgba::rgb(255, 0, 0));
        assert!(ed.pointer_up().unwrap().is_none());

        ed.tool = Tool::Pencil;
        ed.pointer_down(7, 7, false);
        let cmd = ed.pointer_up().unwrap().unwrap();
        history
            .execute(&mut world, &registry, CommandSource::Editor, cmd)
            .unwrap();
        ed.mark_written();
        // Undo : le fichier revient en arrière, l'éditeur le relit.
        history
            .undo(&mut world, &registry, CommandSource::Editor)
            .unwrap();
        let later = SystemTime::now() + std::time::Duration::from_secs(3);
        std::fs::File::options()
            .write(true)
            .open(dir.join("sprites/a.sesprite"))
            .unwrap()
            .set_modified(later)
            .unwrap();
        assert!(ed.reload_if_changed());
        assert_eq!(
            ed.doc.flatten(0).unwrap().get(7, 7),
            Some(Rgba::TRANSPARENT)
        );
        assert_eq!(
            ed.doc.flatten(0).unwrap().get(5, 4),
            Some(Rgba::rgb(255, 0, 0))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
