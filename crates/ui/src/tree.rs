use glam::Vec2;
use taffy::prelude::*;

use crate::draw::{Color, DrawCmd, Rect, hex};
use crate::{Font, UiError};

/// Hauteur de la résolution virtuelle par défaut : l'UI est pensée pour 720 unités de haut,
/// puis agrandie ou réduite à la taille réelle de l'écran.
pub const DEFAULT_VIRTUAL_HEIGHT: f32 = 720.0;

/// Identifiant d'un widget dans un [`Ui`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct WidgetId(usize);

impl std::fmt::Display for WidgetId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "#{}", self.0)
    }
}

/// Style d'un texte.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextStyle {
    /// Taille de police (unités virtuelles).
    pub size: f32,
    /// Couleur.
    pub color: Color,
}

impl TextStyle {
    /// Texte blanc de cette taille.
    #[must_use]
    pub fn new(size: f32) -> Self {
        Self {
            size,
            color: [1.0; 4],
        }
    }

    /// Même style, autre couleur.
    #[must_use]
    pub fn color(mut self, color: Color) -> Self {
        self.color = color;
        self
    }
}

/// Style d'un bouton (normal et avec le focus).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ButtonStyle {
    /// Taille du libellé.
    pub text_size: f32,
    /// Largeur minimale.
    pub min_width: f32,
    /// Marge intérieure (horizontale, verticale).
    pub padding: (f32, f32),
    /// Épaisseur de la bordure.
    pub border: f32,
    /// Fond normal.
    pub background: Color,
    /// Libellé normal.
    pub text_color: Color,
    /// Bordure normale.
    pub border_color: Color,
    /// Fond avec le focus.
    pub focus_background: Color,
    /// Libellé avec le focus.
    pub focus_text_color: Color,
    /// Bordure avec le focus.
    pub focus_border_color: Color,
}

impl Default for ButtonStyle {
    /// Thème « Forge » : sombre neutre, accent orange.
    fn default() -> Self {
        Self {
            text_size: 30.0,
            min_width: 360.0,
            padding: (28.0, 12.0),
            border: 3.0,
            background: hex(0x1f1f24, 0.94),
            text_color: hex(0xe4e4e8, 1.0),
            border_color: hex(0x3a3a42, 1.0),
            focus_background: hex(0xf2782a, 1.0),
            focus_text_color: hex(0x141416, 1.0),
            focus_border_color: hex(0xffc08a, 1.0),
        }
    }
}

/// Style d'un panneau : mise en page taffy + fond optionnel.
#[derive(Debug, Clone, PartialEq)]
pub struct PanelStyle {
    /// Style taffy (flexbox, tailles, marges…).
    pub layout: Style,
    /// Couleur de fond.
    pub background: Option<Color>,
}

impl PanelStyle {
    /// Colonne centrée, espacement `gap`.
    #[must_use]
    pub fn column(gap: f32) -> Self {
        Self {
            layout: Style {
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::CENTER,
                justify_content: JustifyContent::CENTER,
                gap: Size {
                    width: length(gap),
                    height: length(gap),
                },
                ..Style::default()
            },
            background: None,
        }
    }

    /// Ligne centrée, espacement `gap`.
    #[must_use]
    pub fn row(gap: f32) -> Self {
        let mut style = Self::column(gap);
        style.layout.flex_direction = FlexDirection::Row;
        style
    }

    /// Ajoute un fond et une marge intérieure.
    #[must_use]
    pub fn with_background(mut self, color: Color, padding: f32) -> Self {
        self.background = Some(color);
        self.layout.padding = Rect::length(padding).into_taffy();
        self
    }
}

trait IntoTaffy {
    fn into_taffy(self) -> taffy::Rect<LengthPercentage>;
}

impl IntoTaffy for Rect {
    fn into_taffy(self) -> taffy::Rect<LengthPercentage> {
        taffy::Rect {
            left: length(self.x),
            right: length(self.w),
            top: length(self.y),
            bottom: length(self.h),
        }
    }
}

impl Rect {
    fn length(v: f32) -> Self {
        Self {
            x: v,
            y: v,
            w: v,
            h: v,
        }
    }
}

#[derive(Debug, Clone)]
enum Kind {
    Panel(Option<Color>),
    Text { text: String, style: TextStyle },
    Image { path: String, tint: Color },
    Button { label: String, style: ButtonStyle },
}

#[derive(Debug, Clone)]
struct Widget {
    node: NodeId,
    kind: Kind,
    children: Vec<WidgetId>,
    rect: Rect,
}

/// Direction de navigation au clavier / à la manette.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Nav {
    /// Vers le haut.
    Up,
    /// Vers le bas.
    Down,
    /// Vers la gauche.
    Left,
    /// Vers la droite.
    Right,
}

/// Entrées de l'UI pour une image, déjà traduites depuis les actions du jeu.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct UiInput {
    /// Action « haut » venant d'être enfoncée.
    pub up: bool,
    /// Action « bas ».
    pub down: bool,
    /// Action « gauche ».
    pub left: bool,
    /// Action « droite ».
    pub right: bool,
    /// Valider (Entrée, bouton A).
    pub accept: bool,
    /// Retour (Échap, bouton B).
    pub back: bool,
    /// Position du pointeur en unités virtuelles (voir [`Ui::screen_to_ui`]).
    pub pointer: Option<Vec2>,
    /// Clic gauche venant d'être fait.
    pub click: bool,
}

/// Ce qui s'est passé dans l'UI pendant [`Ui::handle_input`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UiResponse {
    /// Bouton activé (validation ou clic).
    pub activated: Option<WidgetId>,
    /// Le focus a changé (pour jouer un son de navigation).
    pub focus_changed: bool,
    /// Retour demandé.
    pub back: bool,
    /// Gauche/droite sans voisin dans cette direction : -1 ou +1 pour régler la valeur du widget focalisé.
    pub adjust: i32,
}

/// Arbre d'UI : widgets, mise en page taffy, focus.
pub struct Ui {
    taffy: TaffyTree<usize>,
    widgets: Vec<Widget>,
    focus: Option<WidgetId>,
    font: Font,
    size: Vec2,
    dirty: bool,
    text_scale: f32,
    high_contrast: bool,
}

/// Bornes de l'échelle du texte (accessibilité).
pub const TEXT_SCALE_RANGE: (f32, f32) = (0.75, 2.0);

/// Thème contraste élevé : fond noir opaque, texte blanc, focus jaune.
mod contrast {
    use crate::draw::{Color, hex};
    pub fn panel() -> Color {
        hex(0x000000, 1.0)
    }
    pub fn text() -> Color {
        hex(0xffffff, 1.0)
    }
    pub fn focus() -> Color {
        hex(0xffd400, 1.0)
    }
    pub fn focus_text() -> Color {
        hex(0x000000, 1.0)
    }
}

impl Ui {
    /// UI vide ; la racine occupe tout l'écran et centre son contenu en colonne.
    #[must_use]
    pub fn new(font: Font) -> Self {
        let mut ui = Self {
            taffy: TaffyTree::new(),
            widgets: Vec::new(),
            focus: None,
            font,
            size: Vec2::new(DEFAULT_VIRTUAL_HEIGHT * 16.0 / 9.0, DEFAULT_VIRTUAL_HEIGHT),
            dirty: true,
            text_scale: 1.0,
            high_contrast: false,
        };
        ui.clear();
        ui
    }

    /// Supprime tous les widgets sauf la racine (changement d'écran).
    pub fn clear(&mut self) {
        self.taffy = TaffyTree::new();
        self.widgets.clear();
        self.focus = None;
        let mut style = PanelStyle::column(18.0).layout;
        style.size = Size {
            width: percent(1.0),
            height: percent(1.0),
        };
        // La racine n'a pas de parent : on ne peut pas échouer ici, sauf bogue taffy.
        if let Ok(node) = self.taffy.new_leaf_with_context(style, 0) {
            self.widgets.push(Widget {
                node,
                kind: Kind::Panel(None),
                children: Vec::new(),
                rect: Rect::default(),
            });
        }
        self.dirty = true;
    }

    /// Racine de l'arbre.
    #[must_use]
    pub fn root(&self) -> WidgetId {
        WidgetId(0)
    }

    /// Police utilisée.
    #[must_use]
    pub fn font(&self) -> &Font {
        &self.font
    }

    /// Échelle appliquée à tous les textes (accessibilité), bornée à [`TEXT_SCALE_RANGE`].
    pub fn set_text_scale(&mut self, scale: f32) {
        let scale = if scale.is_finite() {
            scale.clamp(TEXT_SCALE_RANGE.0, TEXT_SCALE_RANGE.1)
        } else {
            1.0
        };
        if (scale - self.text_scale).abs() > f32::EPSILON {
            self.text_scale = scale;
            self.mark_all_dirty();
        }
    }

    /// Échelle actuelle des textes.
    #[must_use]
    pub fn text_scale(&self) -> f32 {
        self.text_scale
    }

    /// Active le thème contraste élevé (fonds noirs opaques, textes blancs, focus jaune épais).
    pub fn set_high_contrast(&mut self, on: bool) {
        self.high_contrast = on;
    }

    /// Thème contraste élevé actif.
    #[must_use]
    pub fn high_contrast(&self) -> bool {
        self.high_contrast
    }

    fn mark_all_dirty(&mut self) {
        for w in &self.widgets {
            let _ = self.taffy.mark_dirty(w.node);
        }
        self.dirty = true;
    }

    /// Taille virtuelle utilisée par la dernière mise en page.
    #[must_use]
    pub fn size(&self) -> Vec2 {
        self.size
    }

    fn add(&mut self, parent: WidgetId, style: Style, kind: Kind) -> WidgetId {
        let id = WidgetId(self.widgets.len());
        let Ok(node) = self.taffy.new_leaf_with_context(style, id.0) else {
            return self.root();
        };
        let parent_index = if parent.0 < self.widgets.len() {
            parent.0
        } else {
            0
        };
        if let Some(p) = self.widgets.get_mut(parent_index) {
            let _ = self.taffy.add_child(p.node, node);
            p.children.push(id);
        }
        self.widgets.push(Widget {
            node,
            kind,
            children: Vec::new(),
            rect: Rect::default(),
        });
        self.dirty = true;
        id
    }

    /// Ajoute un panneau (conteneur).
    pub fn panel(&mut self, parent: WidgetId, style: PanelStyle) -> WidgetId {
        self.add(parent, style.layout, Kind::Panel(style.background))
    }

    /// Ajoute un texte.
    pub fn text(
        &mut self,
        parent: WidgetId,
        text: impl Into<String>,
        style: TextStyle,
    ) -> WidgetId {
        self.add(
            parent,
            Style::default(),
            Kind::Text {
                text: text.into(),
                style,
            },
        )
    }

    /// Ajoute une image PNG affichée à la taille donnée (unités virtuelles).
    pub fn image(&mut self, parent: WidgetId, path: impl Into<String>, size: Vec2) -> WidgetId {
        let style = Style {
            size: Size {
                width: length(size.x),
                height: length(size.y),
            },
            ..Style::default()
        };
        self.add(
            parent,
            style,
            Kind::Image {
                path: path.into(),
                tint: [1.0; 4],
            },
        )
    }

    /// Ajoute un bouton (focalisable).
    pub fn button(
        &mut self,
        parent: WidgetId,
        label: impl Into<String>,
        style: ButtonStyle,
    ) -> WidgetId {
        let layout = Style {
            min_size: Size {
                width: length(style.min_width),
                height: auto(),
            },
            padding: taffy::Rect {
                left: length(style.padding.0),
                right: length(style.padding.0),
                top: length(style.padding.1),
                bottom: length(style.padding.1),
            },
            ..Style::default()
        };
        self.add(
            parent,
            layout,
            Kind::Button {
                label: label.into(),
                style,
            },
        )
    }

    fn widget(&self, id: WidgetId) -> Result<&Widget, UiError> {
        self.widgets.get(id.0).ok_or_else(|| self.unknown(id))
    }

    fn unknown(&self, id: WidgetId) -> UiError {
        UiError::UnknownWidget {
            id: id.to_string(),
            existing: format!("#0 à #{}", self.widgets.len().saturating_sub(1)),
        }
    }

    /// Change le texte d'un texte ou le libellé d'un bouton.
    ///
    /// # Errors
    /// [`UiError::UnknownWidget`].
    pub fn set_text(&mut self, id: WidgetId, new_text: impl Into<String>) -> Result<(), UiError> {
        let unknown = self.unknown(id);
        let widget = self.widgets.get_mut(id.0).ok_or(unknown)?;
        let new_text = new_text.into();
        match &mut widget.kind {
            Kind::Text { text, .. } | Kind::Button { label: text, .. } => {
                if *text != new_text {
                    *text = new_text;
                    let _ = self.taffy.mark_dirty(widget.node);
                    self.dirty = true;
                }
            }
            Kind::Panel(_) | Kind::Image { .. } => {}
        }
        Ok(())
    }

    /// Texte d'un texte ou libellé d'un bouton.
    #[must_use]
    pub fn text_of(&self, id: WidgetId) -> Option<&str> {
        match &self.widgets.get(id.0)?.kind {
            Kind::Text { text, .. } | Kind::Button { label: text, .. } => Some(text),
            Kind::Panel(_) | Kind::Image { .. } => None,
        }
    }

    /// Calcule la mise en page pour une taille virtuelle `width` × `height`.
    ///
    /// # Errors
    /// [`UiError::Layout`] si taffy échoue.
    pub fn layout(&mut self, width: f32, height: f32) -> Result<(), UiError> {
        let size = Vec2::new(width.max(1.0), height.max(1.0));
        if !self.dirty && size == self.size {
            return Ok(());
        }
        self.size = size;
        let root = self.widget(self.root())?.node;
        let Self {
            taffy,
            widgets,
            font,
            text_scale,
            ..
        } = self;
        let scale = *text_scale;
        taffy
            .compute_layout_with_measure(
                root,
                Size {
                    width: AvailableSpace::Definite(size.x),
                    height: AvailableSpace::Definite(size.y),
                },
                |inputs, _node, context, style| {
                    let content = context
                        .and_then(|i| widgets.get(*i))
                        .map(|w| match &w.kind {
                            Kind::Text { text, style } => font.measure(text, style.size * scale),
                            Kind::Button { label, style } => {
                                font.measure(label, style.text_size * scale)
                            }
                            Kind::Panel(_) | Kind::Image { .. } => (0.0, 0.0),
                        })
                        .unwrap_or((0.0, 0.0));
                    taffy::compute_leaf_layout(
                        inputs,
                        style,
                        |_, _| 0.0,
                        |known, _| Size {
                            width: known.width.unwrap_or(content.0),
                            height: known.height.unwrap_or(content.1),
                        },
                    )
                },
            )
            .map_err(|e| UiError::Layout(e.to_string()))?;
        self.place(self.root(), Vec2::ZERO)?;
        self.dirty = false;
        Ok(())
    }

    fn place(&mut self, id: WidgetId, origin: Vec2) -> Result<(), UiError> {
        let widget = self.widget(id)?;
        let layout = self
            .taffy
            .layout(widget.node)
            .map_err(|e| UiError::Layout(e.to_string()))?;
        let pos = origin + Vec2::new(layout.location.x, layout.location.y);
        let rect = Rect {
            x: pos.x,
            y: pos.y,
            w: layout.size.width,
            h: layout.size.height,
        };
        let children = widget.children.clone();
        if let Some(w) = self.widgets.get_mut(id.0) {
            w.rect = rect;
        }
        for child in children {
            self.place(child, pos)?;
        }
        Ok(())
    }

    /// Zone d'un widget après la dernière mise en page.
    #[must_use]
    pub fn rect(&self, id: WidgetId) -> Option<Rect> {
        self.widgets.get(id.0).map(|w| w.rect)
    }

    /// Boutons focalisables, dans l'ordre de création.
    #[must_use]
    pub fn focusables(&self) -> Vec<WidgetId> {
        self.widgets
            .iter()
            .enumerate()
            .filter(|(_, w)| matches!(w.kind, Kind::Button { .. }))
            .map(|(i, _)| WidgetId(i))
            .collect()
    }

    /// Widget qui a le focus.
    #[must_use]
    pub fn focus(&self) -> Option<WidgetId> {
        self.focus
    }

    /// Donne le focus à un bouton (ou le retire avec `None`).
    pub fn set_focus(&mut self, id: Option<WidgetId>) {
        self.focus = id.filter(|i| self.focusables().contains(i));
    }

    /// Déplace le focus vers le bouton le plus proche dans une direction (avec retour à l'autre bout).
    /// Renvoie `false` s'il n'y a aucun autre bouton dans cet axe.
    pub fn navigate(&mut self, nav: Nav) -> bool {
        let focusables = self.focusables();
        let Some(current) = self.focus.and_then(|f| self.rect(f)) else {
            self.focus = focusables.first().copied();
            return self.focus.is_some();
        };
        let from = current.center();
        let dir = match nav {
            Nav::Up => Vec2::NEG_Y,
            Nav::Down => Vec2::Y,
            Nav::Left => Vec2::NEG_X,
            Nav::Right => Vec2::X,
        };
        let others: Vec<(WidgetId, f32, f32)> = focusables
            .iter()
            .filter(|id| Some(**id) != self.focus)
            .filter_map(|id| {
                let d = self.rect(*id)?.center() - from;
                let primary = d.dot(dir);
                let secondary = (d - dir * primary).length();
                Some((*id, primary, secondary))
            })
            .collect();
        // Voisin devant : distance dans l'axe + 2 × écart latéral, et pas trop de biais.
        let ahead = others
            .iter()
            .filter(|(_, p, s)| *p > 1.0 && *s <= *p * 2.0)
            .min_by(|a, b| (a.1 + 2.0 * a.2).total_cmp(&(b.1 + 2.0 * b.2)));
        // Sinon, on repart de l'autre bout, dans le même alignement.
        let wrap = || {
            others
                .iter()
                .filter(|(_, p, s)| *p < -1.0 && *s <= -*p * 2.0)
                .min_by(|a, b| (a.1 + 0.5 * a.2).total_cmp(&(b.1 + 0.5 * b.2)))
        };
        match ahead.or_else(wrap) {
            Some((id, _, _)) => {
                self.focus = Some(*id);
                true
            }
            None => false,
        }
    }

    /// Bouton sous un point (unités virtuelles).
    #[must_use]
    pub fn hit(&self, point: Vec2) -> Option<WidgetId> {
        self.focusables()
            .into_iter()
            .rev()
            .find(|id| self.rect(*id).is_some_and(|r| r.contains(point)))
    }

    /// Convertit une position écran (pixels, haut gauche) en unités virtuelles.
    #[must_use]
    pub fn screen_to_ui(&self, screen: Vec2, screen_size: Vec2) -> Vec2 {
        screen / screen_size.max(Vec2::ONE) * self.size
    }

    /// Applique les entrées d'une image : navigation, validation, souris.
    pub fn handle_input(&mut self, input: &UiInput) -> UiResponse {
        let mut response = UiResponse {
            back: input.back,
            ..UiResponse::default()
        };
        let before = self.focus;
        if let Some(pointer) = input.pointer
            && let Some(hit) = self.hit(pointer)
        {
            self.focus = Some(hit);
            if input.click {
                response.activated = Some(hit);
            }
        }
        for (pressed, nav) in [
            (input.up, Nav::Up),
            (input.down, Nav::Down),
            (input.left, Nav::Left),
            (input.right, Nav::Right),
        ] {
            if pressed && !self.navigate(nav) {
                match nav {
                    Nav::Left => response.adjust -= 1,
                    Nav::Right => response.adjust += 1,
                    Nav::Up | Nav::Down => {}
                }
            }
        }
        if input.accept && response.activated.is_none() {
            response.activated = self.focus;
        }
        response.focus_changed = self.focus != before;
        response
    }

    /// Primitives de dessin, du fond vers l'avant (après [`Ui::layout`]).
    #[must_use]
    pub fn draw_list(&self) -> Vec<DrawCmd> {
        let mut out = Vec::new();
        self.draw_widget(self.root(), &mut out);
        out
    }

    fn draw_widget(&self, id: WidgetId, out: &mut Vec<DrawCmd>) {
        let Some(widget) = self.widgets.get(id.0) else {
            return;
        };
        let rect = widget.rect;
        let hc = self.high_contrast;
        let scale = self.text_scale;
        match &widget.kind {
            Kind::Panel(background) => {
                if let Some(color) = background {
                    out.push(DrawCmd::Rect {
                        rect,
                        color: if hc { contrast::panel() } else { *color },
                    });
                }
            }
            Kind::Text { text, style } => out.push(DrawCmd::Text {
                rect,
                text: text.clone(),
                size: style.size * scale,
                color: if hc {
                    let mut c = contrast::text();
                    c[3] = style.color[3].max(0.9);
                    c
                } else {
                    style.color
                },
            }),
            Kind::Image { path, tint } => out.push(DrawCmd::Image {
                rect,
                path: path.clone(),
                tint: *tint,
            }),
            Kind::Button { label, style } => {
                let focused = self.focus == Some(id);
                let (bg, fg, border) = match (hc, focused) {
                    (true, true) => (contrast::focus(), contrast::focus_text(), contrast::text()),
                    (true, false) => (contrast::panel(), contrast::text(), contrast::text()),
                    (false, true) => (
                        style.focus_background,
                        style.focus_text_color,
                        style.focus_border_color,
                    ),
                    (false, false) => (style.background, style.text_color, style.border_color),
                };
                // Contraste élevé : bordure toujours visible, plus épaisse avec le focus.
                let thickness = match (hc, focused) {
                    (true, true) => style.border.max(2.0) * 2.0,
                    (true, false) => style.border.max(2.0),
                    (false, _) => style.border,
                };
                if thickness > 0.0 {
                    out.push(DrawCmd::Rect {
                        rect,
                        color: border,
                    });
                }
                out.push(DrawCmd::Rect {
                    rect: rect.inset(thickness),
                    color: bg,
                });
                let text_size = style.text_size * scale;
                let (tw, th) = self.font.measure(label, text_size);
                out.push(DrawCmd::Text {
                    rect: Rect {
                        x: rect.x + (rect.w - tw) * 0.5,
                        y: rect.y + (rect.h - th) * 0.5,
                        w: tw,
                        h: th,
                    },
                    text: label.clone(),
                    size: text_size,
                    color: fg,
                });
            }
        }
        for child in &widget.children {
            self.draw_widget(*child, out);
        }
    }
}
