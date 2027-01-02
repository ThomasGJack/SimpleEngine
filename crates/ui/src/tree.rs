use std::collections::HashMap;

use glam::Vec2;
use taffy::prelude::*;

use crate::draw::{Color, DrawCmd, Rect, hex};
use crate::edit::LineEditor;
use crate::gauge::{self, GaugeLook};
use crate::map::{self, MapLook, MapView};
use crate::reader::{AccessNode, AccessRole};
use crate::theme::Theme;
use crate::transition::Effect;
use crate::{Fit, Font, RichText, UiError};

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
    /// Retour à la ligne automatique à la largeur disponible.
    pub wrap: bool,
    /// Lit les balises de [`RichText`] : `[b]`, `[u]`, `[color=#f2782a]`, `[icon=…]`.
    pub rich: bool,
}

impl TextStyle {
    /// Texte blanc de cette taille.
    #[must_use]
    pub fn new(size: f32) -> Self {
        Self {
            size,
            color: [1.0; 4],
            wrap: false,
            rich: false,
        }
    }

    /// Même style, avec retour à la ligne automatique.
    #[must_use]
    pub fn wrapped(mut self) -> Self {
        self.wrap = true;
        self
    }

    /// Même style, avec lecture des balises de [`RichText`].
    #[must_use]
    pub fn rich(mut self) -> Self {
        self.rich = true;
        self
    }

    /// Contenu à mettre en forme.
    fn content(&self, text: &str) -> RichText {
        if self.rich {
            RichText::parse(text)
        } else {
            RichText::plain(text)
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
    /// Rayon des coins.
    pub radius: f32,
    /// Libellé aligné à gauche (menus) au lieu d'être centré.
    pub align_left: bool,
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
            radius: 0.0,
            align_left: false,
        }
    }
}

impl ButtonStyle {
    /// Bouton de menu du thème Forge Doux (maquettes `docs/ui-design.md`) : 46 de haut, coins de 14.
    #[must_use]
    pub fn forge(theme: &Theme) -> Self {
        Self {
            text_size: 16.0,
            min_width: 0.0,
            padding: (18.0, 13.0),
            border: 1.0,
            background: theme.panel_header,
            text_color: theme.text,
            border_color: theme.border,
            focus_background: theme.accent,
            focus_text_color: theme.on_accent,
            focus_border_color: theme.focus_border,
            radius: theme.control_radius,
            align_left: true,
        }
    }

    /// Bouton principal (accent même sans focus).
    #[must_use]
    pub fn forge_primary(theme: &Theme) -> Self {
        let mut s = Self::forge(theme);
        s.background = theme.accent;
        s.text_color = theme.on_accent;
        s.border_color = theme.accent;
        s
    }
}

/// Style d'un panneau : mise en page taffy + fond optionnel.
#[derive(Debug, Clone, PartialEq)]
pub struct PanelStyle {
    /// Style taffy (flexbox, tailles, marges…).
    pub layout: Style,
    /// Couleur de fond.
    pub background: Option<Color>,
    /// Rayon des coins.
    pub radius: f32,
    /// Bordure (épaisseur, couleur).
    pub border: Option<(f32, Color)>,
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
            radius: 0.0,
            border: None,
        }
    }

    /// Panneau vide à mise en page libre (taffy par défaut : ligne, sans espacement).
    #[must_use]
    pub fn plain(layout: Style) -> Self {
        Self {
            layout,
            background: None,
            radius: 0.0,
            border: None,
        }
    }

    /// Ajoute des coins arrondis.
    #[must_use]
    pub fn rounded(mut self, radius: f32) -> Self {
        self.radius = radius;
        self
    }

    /// Ajoute une bordure.
    #[must_use]
    pub fn bordered(mut self, width: f32, color: Color) -> Self {
        self.border = Some((width, color));
        self
    }

    /// Ligne centrée, espacement `gap`.
    #[must_use]
    pub fn row(gap: f32) -> Self {
        let mut style = Self::column(gap);
        style.layout.flex_direction = FlexDirection::Row;
        style
    }

    /// Ajoute un fond, sans toucher à la marge intérieure.
    #[must_use]
    pub fn with_fill(mut self, color: Color) -> Self {
        self.background = Some(color);
        self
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
struct PanelLook {
    background: Option<Color>,
    radius: f32,
    border: Option<(f32, Color)>,
    /// Ligne surlignée quand ce widget a le focus (lignes d'options).
    highlight_for: Option<WidgetId>,
}

#[derive(Debug, Clone)]
enum Kind {
    Panel(PanelLook),
    Text {
        text: String,
        style: TextStyle,
    },
    Image {
        path: String,
        tint: Color,
        fit: Fit,
    },
    Button {
        label: String,
        style: ButtonStyle,
        hint: Option<String>,
        action: Option<String>,
    },
    Toggle {
        on: bool,
    },
    Slider {
        value: f64,
        min: f64,
        max: f64,
        step: f64,
        suffix: String,
    },
    Choice {
        options: Vec<String>,
        index: usize,
    },
    Input {
        editor: LineEditor,
        placeholder: String,
        size: f32,
        action: Option<String>,
    },
    Bar {
        value: f64,
        max: f64,
        color: Color,
        text: bool,
        /// Valeur dessinée, qui rejoint `value` en douceur (`None` : jamais animée).
        shown: Option<f64>,
    },
    Gauge {
        value: f64,
        max: f64,
        look: Box<GaugeLook>,
        /// Valeur dessinée, comme pour une barre.
        shown: Option<f64>,
    },
    Map {
        /// Distance du centre au bord (m) ; 0 : le monde entier.
        range: f64,
        look: MapLook,
        view: Box<MapView>,
    },
    Slot {
        item: String,
        qty: u32,
        color: Color,
        label: Option<String>,
        selected: bool,
    },
}

impl Kind {
    fn name(&self) -> &'static str {
        match self {
            Self::Panel(_) => "Panel",
            Self::Text { .. } => "Text",
            Self::Image { .. } => "Image",
            Self::Button { .. } => "Button",
            Self::Toggle { .. } => "Toggle",
            Self::Slider { .. } => "Slider",
            Self::Choice { .. } => "Choice",
            Self::Input { .. } => "Input",
            Self::Bar { .. } => "ValueBar",
            Self::Map { .. } => "Map",
            Self::Gauge { .. } => "Gauge",
            Self::Slot { .. } => "Slot",
        }
    }

    fn focusable(&self) -> bool {
        matches!(
            self,
            Self::Button { .. }
                | Self::Toggle { .. }
                | Self::Slider { .. }
                | Self::Choice { .. }
                | Self::Input { .. }
                | Self::Slot { .. }
        )
    }

    /// Widget dont la valeur se règle avec gauche / droite.
    fn adjustable(&self) -> bool {
        matches!(self, Self::Slider { .. } | Self::Choice { .. })
    }
}

/// Valeur d'un widget, lue et écrite par le jeu, les scripts et l'IA (MCP `ui_get` / `ui_set`).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(untagged, try_from = "serde_json::Value")]
pub enum UiValue {
    /// Interrupteur.
    Bool(bool),
    /// Curseur, barre de valeur.
    Number(f64),
    /// Texte, libellé, option choisie (par son libellé).
    Text(String),
    /// Emplacement d'inventaire.
    Item {
        /// Objet (vide = emplacement libre).
        item: String,
        /// Quantité.
        qty: u32,
    },
    /// Pas de valeur (panneau, image).
    None,
}

/// Lue par `serde_json::Value` : avec les nombres exacts de `serde_json`, un choix sans étiquette
/// (`untagged`) lu directement dans un texte refuse les nombres.
impl TryFrom<serde_json::Value> for UiValue {
    type Error = String;

    fn try_from(value: serde_json::Value) -> Result<Self, String> {
        use serde_json::Value;
        let slot = |v: &Value| {
            let qty = u32::try_from(v.get("qty")?.as_u64()?).ok()?;
            Some((v.get("item")?.as_str()?.to_owned(), qty))
        };
        match value {
            Value::Null => Ok(Self::None),
            Value::Bool(b) => Ok(Self::Bool(b)),
            Value::Number(n) => Ok(Self::Number(n.as_f64().unwrap_or(f64::NAN))),
            Value::String(text) => Ok(Self::Text(text)),
            other => match slot(&other) {
                Some((item, qty)) => Ok(Self::Item { item, qty }),
                None => Err(format!(
                    "{other} : attendu vrai ou faux, un nombre, un texte ou {{\"item\": …, \"qty\": …}}"
                )),
            },
        }
    }
}

impl std::fmt::Display for UiValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Bool(b) => write!(f, "{b}"),
            Self::Number(n) => write!(f, "{n}"),
            Self::Text(t) => write!(f, "« {t} »"),
            Self::Item { item, qty } => write!(f, "{item} ×{qty}"),
            Self::None => write!(f, "aucune"),
        }
    }
}

/// Description d'un widget pour l'IA et l'éditeur (MCP `ui_list`).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct WidgetInfo {
    /// Identifiant stable (`ecran.groupe.nom`), s'il en a un.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// Type (`Button`, `Toggle`, `Slider`, `Choice`, `ValueBar`, `Slot`, `Text`…).
    #[serde(rename = "type")]
    pub kind: &'static str,
    /// Libellé ou texte affiché.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub label: String,
    /// Valeur actuelle.
    pub value: UiValue,
    /// Options d'un `Choice`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    /// Bornes et pas d'un `Slider` ou d'une `ValueBar`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range: Option<[f64; 3]>,
    /// Action d'un bouton (`open:options.audio`, `back`, `quit`…).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
    /// A le focus clavier / manette.
    pub focused: bool,
    /// Peut recevoir le focus.
    pub focusable: bool,
    /// Zone en unités virtuelles `[x, y, largeur, hauteur]`.
    pub rect: [f32; 4],
}

#[derive(Debug, Clone)]
struct Widget {
    node: NodeId,
    kind: Kind,
    children: Vec<WidgetId>,
    rect: Rect,
    /// Caché avec tout ce qu'il contient, sans prendre de place.
    hidden: bool,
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
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct UiResponse {
    /// Bouton activé (validation ou clic).
    pub activated: Option<WidgetId>,
    /// Le focus a changé (pour jouer un son de navigation).
    pub focus_changed: bool,
    /// Retour demandé.
    pub back: bool,
    /// Gauche/droite sans voisin dans cette direction : -1 ou +1 pour régler la valeur du widget focalisé.
    pub adjust: i32,
    /// Widget dont la valeur vient de changer (interrupteur, curseur, choix).
    pub changed: Option<WidgetId>,
    /// Carte cliquée et point du monde visé (m).
    pub map_click: Option<(WidgetId, Vec2)>,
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
    keys: HashMap<String, WidgetId>,
    /// Descriptions données par l'écran (`alt`), lues par un lecteur d'écran.
    alts: HashMap<usize, String>,
    theme: Theme,
    contrast: Theme,
    right_to_left: bool,
    /// Dessins ajoutés par-dessus les widgets.
    overlay: Vec<DrawCmd>,
    effect: Effect,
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
            keys: HashMap::new(),
            alts: HashMap::new(),
            theme: Theme::forge_doux(),
            contrast: Theme::forge_doux().high_contrast(),
            right_to_left: false,
            overlay: Vec::new(),
            effect: Effect::NONE,
        };
        ui.clear();
        ui
    }

    /// Supprime tous les widgets sauf la racine (changement d'écran).
    pub fn clear(&mut self) {
        self.taffy = TaffyTree::new();
        self.widgets.clear();
        self.keys.clear();
        self.alts.clear();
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
                kind: Kind::Panel(PanelLook {
                    background: None,
                    radius: 0.0,
                    border: None,
                    highlight_for: None,
                }),
                children: Vec::new(),
                rect: Rect::default(),
                hidden: false,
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

    /// Thème utilisé pour dessiner les interrupteurs, curseurs, choix et emplacements.
    #[must_use]
    pub fn theme(&self) -> &Theme {
        &self.theme
    }

    /// Change le thème.
    pub fn set_theme(&mut self, theme: Theme) {
        self.contrast = theme.high_contrast();
        self.theme = theme;
    }

    /// Transformation de l'écran entier au dessin (transition entre écrans).
    #[must_use]
    pub fn effect(&self) -> Effect {
        self.effect
    }

    /// Change la transformation de l'écran entier (la mise en page et les clics ne bougent pas).
    pub fn set_effect(&mut self, effect: Effect) {
        self.effect = effect;
    }

    /// Fait avancer les barres vers leur valeur (`dt` en secondes, infini : tout de suite).
    /// Sans appel à cette fonction, une barre saute à sa valeur.
    pub fn animate(&mut self, dt: f32) {
        let k = f64::from(1.0 - (-dt.max(0.0) * BAR_SPEED).exp());
        for w in &mut self.widgets {
            if let Kind::Bar {
                value, max, shown, ..
            }
            | Kind::Gauge {
                value, max, shown, ..
            } = &mut w.kind
            {
                let from = shown.unwrap_or(*value);
                let next = from + (*value - from) * k;
                *shown = Some(if (*value - next).abs() < *max * 0.001 {
                    *value
                } else {
                    next
                });
            }
        }
    }

    /// Hauteur d'un contrôle d'une ligne à la taille du texte choisie par le joueur.
    fn control_height(&self, base: f32) -> f32 {
        base * self.text_scale.max(1.0)
    }

    /// Échelle appliquée à tous les textes (accessibilité), bornée à [`TEXT_SCALE_RANGE`].
    pub fn set_text_scale(&mut self, scale: f32) {
        let scale = if scale.is_finite() {
            scale.clamp(TEXT_SCALE_RANGE.0, TEXT_SCALE_RANGE.1)
        } else {
            1.0
        };
        if (scale - self.text_scale).abs() > f32::EPSILON {
            // Les contrôles d'une ligne grandissent avec leur texte.
            let ratio = scale.max(1.0) / self.text_scale.max(1.0);
            for i in 0..self.widgets.len() {
                let id = WidgetId(i);
                if matches!(
                    self.widgets[i].kind,
                    Kind::Slider { .. } | Kind::Choice { .. } | Kind::Input { .. }
                ) {
                    let mut style = self.layout_of(id);
                    if let taffy::ExpandedDimension::Length(h) = style.size.height.expand() {
                        style.size.height = length(h * ratio);
                        self.set_layout(id, style);
                    }
                }
            }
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

    /// Met l'interface en miroir pour les langues qui se lisent de droite à gauche (arabe,
    /// hébreu) : colonnes, alignements, curseurs et flèches sont inversés, les images non.
    pub fn set_right_to_left(&mut self, on: bool) {
        self.right_to_left = on;
    }

    /// Interface en miroir.
    #[must_use]
    pub fn right_to_left(&self) -> bool {
        self.right_to_left
    }

    /// Zone telle qu'elle est affichée (en miroir si besoin).
    fn shown(&self, r: Rect) -> Rect {
        if self.right_to_left {
            Rect {
                x: self.size.x - r.x - r.w,
                ..r
            }
        } else {
            r
        }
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
            hidden: false,
        });
        self.dirty = true;
        id
    }

    /// Remplace la mise en page taffy d'un widget (tailles, marges, flex…).
    pub fn set_layout(&mut self, id: WidgetId, style: Style) {
        if let Some(widget) = self.widgets.get(id.0) {
            let _ = self.taffy.set_style(widget.node, style);
            self.dirty = true;
        }
    }

    /// Mise en page taffy actuelle d'un widget (style par défaut si l'identifiant est inconnu).
    #[must_use]
    pub fn layout_of(&self, id: WidgetId) -> Style {
        self.widgets
            .get(id.0)
            .and_then(|w| self.taffy.style(w.node).ok().cloned())
            .unwrap_or_default()
    }

    /// Ajoute un panneau (conteneur).
    pub fn panel(&mut self, parent: WidgetId, style: PanelStyle) -> WidgetId {
        self.add(
            parent,
            style.layout,
            Kind::Panel(PanelLook {
                background: style.background,
                radius: style.radius,
                border: style.border,
                highlight_for: None,
            }),
        )
    }

    /// Surligne le panneau `row` (fond de sélection + barre d'accent) quand `target` a le focus.
    pub fn highlight_row(&mut self, row: WidgetId, target: WidgetId) {
        if let Some(Widget {
            kind: Kind::Panel(look),
            ..
        }) = self.widgets.get_mut(row.0)
        {
            look.highlight_for = Some(target);
        }
    }

    /// Ajoute un interrupteur (focalisable ; Valider le bascule).
    pub fn toggle(&mut self, parent: WidgetId, on: bool) -> WidgetId {
        let layout = Style {
            size: Size {
                width: length(44.0),
                height: length(24.0),
            },
            flex_shrink: 0.0,
            ..Style::default()
        };
        self.add(parent, layout, Kind::Toggle { on })
    }

    /// Ajoute un curseur `min..=max` par pas de `step` ; `suffix` suit la valeur affichée (« % », « m »…).
    pub fn slider(
        &mut self,
        parent: WidgetId,
        value: f64,
        (min, max, step): (f64, f64, f64),
        suffix: impl Into<String>,
    ) -> WidgetId {
        let layout = Style {
            size: Size {
                width: auto(),
                height: length(self.control_height(24.0)),
            },
            flex_grow: 1.0,
            min_size: Size {
                width: length(120.0),
                height: auto(),
            },
            ..Style::default()
        };
        let (lo, hi) = if min <= max { (min, max) } else { (max, min) };
        self.add(
            parent,
            layout,
            Kind::Slider {
                value: value.clamp(lo, hi),
                min: lo,
                max: hi,
                step: step.abs(),
                suffix: suffix.into(),
            },
        )
    }

    /// Ajoute un sélecteur ‹ valeur › (gauche / droite ou Valider pour changer).
    pub fn choice(&mut self, parent: WidgetId, options: Vec<String>, index: usize) -> WidgetId {
        let layout = Style {
            size: Size {
                width: auto(),
                height: length(self.control_height(36.0)),
            },
            flex_grow: 1.0,
            ..Style::default()
        };
        let index = index.min(options.len().saturating_sub(1));
        self.add(parent, layout, Kind::Choice { options, index })
    }

    /// Ajoute un champ de texte d'une ligne (nom du joueur, chat, recherche). `placeholder`
    /// s'affiche en grisé tant qu'il est vide ; `size` : taille du texte.
    pub fn input(
        &mut self,
        parent: WidgetId,
        editor: LineEditor,
        placeholder: impl Into<String>,
        size: f32,
    ) -> WidgetId {
        let layout = Style {
            size: Size {
                width: auto(),
                height: length(self.control_height(size * 2.4)),
            },
            min_size: Size {
                width: length(120.0),
                height: auto(),
            },
            // S'étire en largeur, jamais en hauteur dans une colonne.
            max_size: Size {
                width: auto(),
                height: length(size * 2.4),
            },
            flex_grow: 1.0,
            ..Style::default()
        };
        self.add(
            parent,
            layout,
            Kind::Input {
                editor,
                placeholder: placeholder.into(),
                size,
                action: None,
            },
        )
    }

    /// Ligne en cours de saisie d'un champ de texte.
    pub fn editor_mut(&mut self, id: WidgetId) -> Option<&mut LineEditor> {
        match &mut self.widgets.get_mut(id.0)?.kind {
            Kind::Input { editor, .. } => Some(editor),
            _ => None,
        }
    }

    /// Champ de texte qui a le focus et sa ligne : les touches du clavier lui reviennent.
    #[must_use]
    pub fn focused_input(&self) -> Option<(WidgetId, &LineEditor)> {
        let id = self.focus?;
        match &self.widgets.get(id.0)?.kind {
            Kind::Input { editor, .. } => Some((id, editor)),
            _ => None,
        }
    }

    /// Curseur du champ de texte qui a le focus, tel qu'affiché : l'IME place sa liste de mots
    /// à côté.
    #[must_use]
    pub fn caret_rect(&self) -> Option<Rect> {
        let (id, editor) = self.focused_input()?;
        let widget = self.widgets.get(id.0)?;
        let Kind::Input { size, .. } = &widget.kind else {
            return None;
        };
        let size = size * self.text_scale;
        let (text, caret) = editor.visible(&self.font, size, input_width(&widget.rect));
        Some(self.input_text(&widget.rect, &text, size, caret).1)
    }

    /// Zones du texte et du curseur d'un champ, telles qu'affichées. En miroir, la ligne est
    /// collée à droite mais le curseur suit le texte, qui garde son propre sens de lecture.
    fn input_text(&self, rect: &Rect, text: &RichText, size: f32, caret: f32) -> (Rect, Rect) {
        let (w, h) = self.font.measure_rich(text, size, None);
        let shown = self.shown(*rect);
        let zone = Rect {
            x: if self.right_to_left {
                shown.x + shown.w - INPUT_PADDING - w
            } else {
                shown.x + INPUT_PADDING
            },
            y: rect.y + (rect.h - self.font.line_height(size)) * 0.5,
            w,
            h,
        };
        let caret = Rect {
            x: zone.x + caret,
            y: rect.y + (rect.h - size) * 0.5,
            w: 2.0,
            h: size,
        };
        (zone, caret)
    }

    /// Ajoute une barre de valeur (vie, endurance, progression) de la couleur donnée.
    pub fn value_bar(
        &mut self,
        parent: WidgetId,
        value: f64,
        max: f64,
        color: Color,
        size: Vec2,
        text: bool,
    ) -> WidgetId {
        let layout = Style {
            size: Size {
                width: if size.x > 0.0 { length(size.x) } else { auto() },
                height: length(size.y),
            },
            flex_grow: if size.x > 0.0 { 0.0 } else { 1.0 },
            flex_shrink: 0.0,
            ..Style::default()
        };
        self.add(
            parent,
            layout,
            Kind::Bar {
                value,
                max,
                color,
                text,
                shown: None,
            },
        )
    }

    /// Ajoute un cadran rond de `size` unités de côté.
    pub fn gauge(
        &mut self,
        parent: WidgetId,
        (value, max): (f64, f64),
        look: GaugeLook,
        size: f32,
    ) -> WidgetId {
        let layout = Style {
            size: Size {
                width: length(size),
                height: length(size),
            },
            flex_shrink: 0.0,
            ..Style::default()
        };
        let kind = Kind::Gauge {
            value,
            max,
            look: Box::new(look),
            shown: None,
        };
        self.add(parent, layout, kind)
    }

    /// Change le début de la zone rouge d'un cadran (liaison `bind_red`).
    pub fn set_gauge_red(&mut self, id: WidgetId, red: f64) {
        if let Some(Widget {
            kind: Kind::Gauge { look, .. },
            ..
        }) = self.widgets.get_mut(id.0)
        {
            look.red = Some(red);
        }
    }

    /// Cache ou montre un widget et tout ce qu'il contient ; caché, il ne prend pas de place, ne
    /// reçoit ni clic ni focus et n'est pas lu. `true` si cela a changé : refaire la mise en page.
    pub fn set_hidden(&mut self, id: WidgetId, hidden: bool) -> bool {
        let Some(widget) = self.widgets.get_mut(id.0) else {
            return false;
        };
        if widget.hidden == hidden {
            return false;
        }
        widget.hidden = hidden;
        let mut style = self.layout_of(id);
        style.display = if hidden { Display::None } else { Display::Flex };
        self.set_layout(id, style);
        if let Some(focus) = self.focus {
            // Le focus quitte un contrôle caché et revient à l'écran qui en retrouve un.
            self.focus = self.focusables().contains(&focus).then_some(focus);
        }
        true
    }

    /// Ajoute une carte de `size` unités (0 : place laissée par le parent). `range` : mètres du
    /// centre au bord le plus proche, 0 pour le monde entier. Son contenu est donné par
    /// [`Ui::set_map`].
    pub fn map(&mut self, parent: WidgetId, range: f64, look: MapLook, size: Vec2) -> WidgetId {
        let side = |v: f32| if v > 0.0 { length(v) } else { auto() };
        let layout = Style {
            size: Size {
                width: side(size.x),
                height: side(size.y),
            },
            flex_grow: if size.x > 0.0 { 0.0 } else { 1.0 },
            flex_shrink: 0.0,
            ..Style::default()
        };
        self.add(
            parent,
            layout,
            Kind::Map {
                range: map_range(range),
                look,
                view: Box::default(),
            },
        )
    }

    /// Contenu d'une carte pour cette image.
    pub fn set_map(&mut self, id: WidgetId, new: MapView) {
        if let Some(Widget {
            kind: Kind::Map { view, .. },
            ..
        }) = self.widgets.get_mut(id.0)
        {
            **view = new;
        }
    }

    /// Contenu affiché par une carte.
    #[must_use]
    pub fn map_view(&self, id: WidgetId) -> Option<&MapView> {
        match &self.widgets.get(id.0)?.kind {
            Kind::Map { view, .. } => Some(view),
            _ => None,
        }
    }

    /// Point du monde sous un point de l'écran (unités virtuelles), et la carte touchée.
    #[must_use]
    pub fn map_at(&self, point: Vec2) -> Option<(WidgetId, Vec2)> {
        self.widgets.iter().enumerate().rev().find_map(|(i, w)| {
            let Kind::Map { view, look, .. } = &w.kind else {
                return None;
            };
            let rect = self.shown(w.rect);
            let half = rect.w.min(rect.h) * 0.5;
            if !rect.contains(point) || half <= 0.0 {
                return None;
            }
            let local = (point - rect.center()) / half;
            (!look.round || local.length() <= 1.0).then(|| (WidgetId(i), view.unproject(local)))
        })
    }

    /// Ajoute un emplacement d'inventaire carré (`item` vide = libre ; `color` teinte l'icône).
    pub fn slot(
        &mut self,
        parent: WidgetId,
        item: impl Into<String>,
        qty: u32,
        color: Color,
        size: f32,
    ) -> WidgetId {
        let layout = Style {
            size: Size {
                width: length(size),
                height: length(size),
            },
            flex_shrink: 0.0,
            ..Style::default()
        };
        self.add(
            parent,
            layout,
            Kind::Slot {
                item: item.into(),
                qty,
                color,
                label: None,
                selected: false,
            },
        )
    }

    /// Petit texte en haut à gauche d'un emplacement (touche de la barre d'objets).
    pub fn set_slot_label(&mut self, id: WidgetId, label: impl Into<String>) {
        if let Some(Widget {
            kind: Kind::Slot { label: l, .. },
            ..
        }) = self.widgets.get_mut(id.0)
        {
            *l = Some(label.into());
        }
    }

    /// Marque un emplacement comme sélectionné (objet en main).
    pub fn set_slot_selected(&mut self, id: WidgetId, selected: bool) {
        if let Some(Widget {
            kind: Kind::Slot { selected: s, .. },
            ..
        }) = self.widgets.get_mut(id.0)
        {
            *s = selected;
        }
    }

    /// Donne une action à un bouton (`back`, `quit`, `open:options.audio`…) et un texte à droite.
    pub fn set_button_extra(&mut self, id: WidgetId, action: Option<String>, hint: Option<String>) {
        if let Some(Widget {
            kind: Kind::Button {
                action: a, hint: h, ..
            },
            ..
        }) = self.widgets.get_mut(id.0)
        {
            *a = action;
            *h = hint;
        }
    }

    /// Donne à un champ de texte l'action lancée par Entrée.
    pub fn set_input_action(&mut self, id: WidgetId, new: Option<String>) {
        if let Some(Widget {
            kind: Kind::Input { action, .. },
            ..
        }) = self.widgets.get_mut(id.0)
        {
            *action = new;
        }
    }

    /// Action d'un bouton ou d'un champ de texte, s'il en a une.
    #[must_use]
    pub fn action_of(&self, id: WidgetId) -> Option<&str> {
        match &self.widgets.get(id.0)?.kind {
            Kind::Button { action, .. } | Kind::Input { action, .. } => action.as_deref(),
            _ => None,
        }
    }

    /// Donne un identifiant stable à un widget (`options.audio.master`), pour le jeu et l'IA.
    pub fn set_key(&mut self, id: WidgetId, key: impl Into<String>) {
        if id.0 < self.widgets.len() {
            self.keys.insert(key.into(), id);
        }
    }

    /// Donne une description à un widget qui n'a pas de texte (image, bouton à icône) : c'est
    /// elle que lit un lecteur d'écran. Vide : élément décoratif, à passer.
    pub fn set_alt(&mut self, id: WidgetId, alt: impl Into<String>) {
        self.alts.insert(id.0, alt.into());
    }

    /// Textes et contrôles dans l'ordre de lecture, tels qu'un lecteur d'écran les dit (après
    /// [`Ui::layout`]).
    #[must_use]
    pub fn access_nodes(&self) -> Vec<AccessNode> {
        // Libellé des lignes d'option, pour nommer leur contrôle.
        let mut rows: HashMap<usize, String> = HashMap::new();
        for w in &self.widgets {
            if let Kind::Panel(PanelLook {
                highlight_for: Some(target),
                ..
            }) = &w.kind
                && let Some(text) = self.first_text(w)
            {
                self.name_controls(target.0, &text, &mut rows);
            }
        }
        let mut out = Vec::new();
        self.collect_access(self.root(), &rows, None, &mut out);
        // Une ligne d'option est dite une fois, avec son contrôle.
        let labels: Vec<&String> = rows.values().collect();
        out.retain(|n: &AccessNode| n.role != AccessRole::Text || !labels.contains(&&n.name));
        out
    }

    /// Une ligne nomme son contrôle, ou tous ceux du groupe qu'elle contient (touche et bouton
    /// de manette d'une action).
    fn name_controls(&self, id: usize, row: &str, rows: &mut HashMap<usize, String>) {
        let Some(w) = self.widgets.get(id) else {
            return;
        };
        if w.kind.focusable() || w.children.is_empty() {
            rows.insert(id, row.to_owned());
        }
        for child in &w.children {
            self.name_controls(child.0, row, rows);
        }
    }

    /// Taille d'un texte (`None` : ce n'en est pas un).
    #[must_use]
    pub fn text_size(&self, id: WidgetId) -> Option<f32> {
        match &self.widgets.get(id.0)?.kind {
            Kind::Text { style, .. } => Some(style.size),
            _ => None,
        }
    }

    fn first_text(&self, w: &Widget) -> Option<String> {
        w.children.iter().find_map(|c| {
            let child = self.widgets.get(c.0)?;
            match &child.kind {
                Kind::Text { text, style } if !text.trim().is_empty() => {
                    Some(style.content(text).to_plain())
                }
                _ => self.first_text(child),
            }
        })
    }

    /// `before` : dernier texte lu dans le même groupe, qui nomme un contrôle sans libellé.
    fn collect_access(
        &self,
        id: WidgetId,
        rows: &HashMap<usize, String>,
        before: Option<&str>,
        out: &mut Vec<AccessNode>,
    ) {
        let Some(w) = self.widgets.get(id.0) else {
            return;
        };
        let alt = self.alts.get(&id.0);
        if w.hidden || alt.is_some_and(|a| a.trim().is_empty()) {
            return;
        }
        let near = || {
            rows.get(&id.0)
                .cloned()
                .or_else(|| before.map(str::to_owned))
                .unwrap_or_default()
        };
        let percent = |v: f64, max: f64| {
            if max > 0.0 {
                format!("{} %", (v / max * 100.0).round())
            } else {
                String::new()
            }
        };
        let mut on = None;
        let mut number = None;
        let (role, name, value) = match &w.kind {
            Kind::Panel(_) => (None, String::new(), String::new()),
            Kind::Text { text, style } => (
                (!text.trim().is_empty()).then_some(AccessRole::Text),
                style.content(text).to_plain(),
                String::new(),
            ),
            // Une image sans description est décorative : le contrôle du projet la signale.
            Kind::Image { .. } => (
                alt.is_some().then_some(AccessRole::Image),
                String::new(),
                String::new(),
            ),
            Kind::Button { label, hint, .. } => {
                let hint = hint.clone().unwrap_or_default();
                match rows.get(&id.0) {
                    // « Commandes adaptées : Régler » : la ligne dit de quoi il s'agit.
                    Some(row) => (Some(AccessRole::Button), row.clone(), label.clone()),
                    None => (Some(AccessRole::Button), label.clone(), hint),
                }
            }
            Kind::Toggle { on: state } => {
                on = Some(*state);
                (Some(AccessRole::Toggle), near(), String::new())
            }
            Kind::Slider {
                value,
                min,
                max,
                step,
                suffix,
            } => {
                number = Some([*value, *min, *max, *step]);
                let digits = usize::from(value.fract().abs() > 1e-6);
                (
                    Some(AccessRole::Slider),
                    near(),
                    format!("{value:.digits$}{suffix}"),
                )
            }
            Kind::Choice { options, index } => (
                Some(AccessRole::Choice),
                near(),
                options.get(*index).cloned().unwrap_or_default(),
            ),
            Kind::Input {
                editor,
                placeholder,
                ..
            } => {
                let row = near();
                let name = if row.is_empty() {
                    placeholder.clone()
                } else {
                    row
                };
                (Some(AccessRole::Input), name, editor.text().to_owned())
            }
            Kind::Bar { value, max, .. } => {
                number = Some([*value, 0.0, *max, 0.0]);
                (Some(AccessRole::Progress), near(), percent(*value, *max))
            }
            Kind::Gauge { value, max, .. } => {
                number = Some([*value, 0.0, *max, 0.0]);
                let value = format!("{}", value.round());
                (Some(AccessRole::Progress), near(), value)
            }
            Kind::Map { .. } => (Some(AccessRole::Map), String::new(), String::new()),
            Kind::Slot {
                item, qty, label, ..
            } => {
                let name = label.clone().unwrap_or_else(|| item.clone());
                let value = if item.is_empty() {
                    "vide".to_owned()
                } else if *qty > 1 {
                    format!("{qty}")
                } else {
                    String::new()
                };
                (Some(AccessRole::Slot), name, value)
            }
        };
        if let Some(role) = role {
            out.push(AccessNode {
                id,
                key: self.key_of(id).map(str::to_owned),
                role,
                name: alt.cloned().unwrap_or(name),
                value,
                on,
                number,
                focusable: w.kind.focusable(),
                focused: self.focus == Some(id),
                rect: self.shown(w.rect),
            });
        }
        let mut last: Option<String> = None;
        for child in &w.children {
            self.collect_access(*child, rows, last.as_deref(), out);
            // Un texte nomme le contrôle qui le suit, pas ceux d'après.
            last = match self.widgets.get(child.0) {
                Some(c) => match &c.kind {
                    Kind::Text { text, style } if !text.trim().is_empty() => {
                        Some(style.content(text).to_plain())
                    }
                    Kind::Panel(_) if c.children.len() == 1 => self.first_text(c),
                    _ => None,
                },
                None => None,
            };
        }
    }

    /// Widget portant cet identifiant.
    #[must_use]
    pub fn find(&self, key: &str) -> Option<WidgetId> {
        self.keys.get(key).copied()
    }

    /// Identifiant d'un widget.
    #[must_use]
    pub fn key_of(&self, id: WidgetId) -> Option<&str> {
        self.keys
            .iter()
            .find(|(_, w)| **w == id)
            .map(|(k, _)| k.as_str())
    }

    /// Identifiants existants, triés (messages d'erreur).
    #[must_use]
    pub fn keys(&self) -> Vec<&str> {
        let mut k: Vec<&str> = self.keys.keys().map(String::as_str).collect();
        k.sort_unstable();
        k
    }

    /// Widget par identifiant, avec une erreur qui liste les identifiants existants.
    ///
    /// # Errors
    /// [`UiError::UnknownKey`].
    pub fn require(&self, key: &str) -> Result<WidgetId, UiError> {
        self.find(key).ok_or_else(|| UiError::UnknownKey {
            key: key.to_owned(),
            existing: list_or_none(&self.keys()),
        })
    }

    /// Valeur d'un widget.
    #[must_use]
    pub fn value(&self, id: WidgetId) -> UiValue {
        let Some(w) = self.widgets.get(id.0) else {
            return UiValue::None;
        };
        match &w.kind {
            Kind::Toggle { on } => UiValue::Bool(*on),
            Kind::Slider { value, .. } | Kind::Bar { value, .. } | Kind::Gauge { value, .. } => {
                UiValue::Number(*value)
            }
            Kind::Map { range, .. } => UiValue::Number(*range),
            Kind::Choice { options, index } => {
                UiValue::Text(options.get(*index).cloned().unwrap_or_default())
            }
            Kind::Text { text, .. } | Kind::Button { label: text, .. } => {
                UiValue::Text(text.clone())
            }
            Kind::Input { editor, .. } => UiValue::Text(editor.text().to_owned()),
            Kind::Slot { item, qty, .. } => UiValue::Item {
                item: item.clone(),
                qty: *qty,
            },
            Kind::Panel(_) | Kind::Image { .. } => UiValue::None,
        }
    }

    /// Change la valeur d'un widget (même règles que [`UiValue`]) ; un curseur est borné et arrondi au pas.
    ///
    /// # Errors
    /// [`UiError::BadValue`] si le type ne convient pas ou si l'option n'existe pas.
    pub fn set_value(&mut self, id: WidgetId, value: UiValue) -> Result<(), UiError> {
        let key = self
            .key_of(id)
            .map_or_else(|| id.to_string(), str::to_owned);
        let unknown = self.unknown(id);
        let widget = self.widgets.get_mut(id.0).ok_or(unknown)?;
        let bad = |expected: &str| UiError::BadValue {
            key: key.clone(),
            expected: expected.to_owned(),
            got: value.to_string(),
        };
        match (&mut widget.kind, &value) {
            (Kind::Toggle { on }, UiValue::Bool(b)) => *on = *b,
            (
                Kind::Slider {
                    value: v,
                    min,
                    max,
                    step,
                    ..
                },
                UiValue::Number(n),
            ) => *v = snap(*n, *min, *max, *step),
            (Kind::Bar { value: v, .. } | Kind::Gauge { value: v, .. }, UiValue::Number(n)) => {
                *v = *n
            }
            (Kind::Map { range, .. }, UiValue::Number(n)) => *range = map_range(*n),
            (Kind::Choice { options, index }, UiValue::Text(t)) => {
                *index = options
                    .iter()
                    .position(|o| o == t)
                    .ok_or_else(|| UiError::BadValue {
                        key: key.clone(),
                        expected: format!("une option parmi : {}", options.join(", ")),
                        got: value.to_string(),
                    })?;
            }
            (Kind::Choice { options, index }, UiValue::Number(n)) => {
                let i = *n as usize;
                if n.fract() != 0.0 || *n < 0.0 || i >= options.len() {
                    return Err(bad(&format!(
                        "un index de 0 à {}",
                        options.len().saturating_sub(1)
                    )));
                }
                *index = i;
            }
            (Kind::Slot { item, qty, .. }, UiValue::Item { item: i, qty: q }) => {
                item.clone_from(i);
                *qty = *q;
            }
            (Kind::Text { text, .. } | Kind::Button { label: text, .. }, UiValue::Text(t)) => {
                // Un texte lié à l'ECS revient à chaque image : pas de mise en page s'il n'a
                // pas changé.
                if text != t {
                    text.clone_from(t);
                    let _ = self.taffy.mark_dirty(widget.node);
                    self.dirty = true;
                }
            }
            (Kind::Input { editor, .. }, UiValue::Text(t)) => {
                if editor.text() != t {
                    editor.set_text(t);
                }
            }
            (Kind::Toggle { .. }, _) => return Err(bad("true ou false")),
            (Kind::Slider { min, max, .. }, _) => {
                return Err(bad(&format!("un nombre de {min} à {max}")));
            }
            (Kind::Bar { .. } | Kind::Gauge { .. }, _) => return Err(bad("un nombre")),
            (Kind::Map { .. }, _) => {
                return Err(bad("une distance en mètres (0 : le monde entier)"));
            }
            (Kind::Choice { options, .. }, _) => {
                return Err(bad(&format!("une option parmi : {}", options.join(", "))));
            }
            (Kind::Slot { .. }, _) => return Err(bad("{\"item\": \"…\", \"qty\": n}")),
            (Kind::Text { .. } | Kind::Button { .. } | Kind::Input { .. }, _) => {
                return Err(bad("un texte"));
            }
            (Kind::Panel(_) | Kind::Image { .. }, _) => {
                return Err(bad("rien : ce widget n'a pas de valeur"));
            }
        }
        Ok(())
    }

    /// Description de chaque widget qui a un identifiant ou qui est focalisable (ordre de création).
    #[must_use]
    pub fn widgets_info(&self) -> Vec<WidgetInfo> {
        self.widgets
            .iter()
            .enumerate()
            .filter_map(|(i, w)| {
                let id = WidgetId(i);
                let key = self.key_of(id).map(str::to_owned);
                if key.is_none() && !w.kind.focusable() {
                    return None;
                }
                Some(self.info(id, w, key))
            })
            .collect()
    }

    fn info(&self, id: WidgetId, w: &Widget, key: Option<String>) -> WidgetInfo {
        let (label, options, range, action) = match &w.kind {
            Kind::Button { label, action, .. } => (label.clone(), Vec::new(), None, action.clone()),
            Kind::Text { text, .. } => (text.clone(), Vec::new(), None, None),
            Kind::Input {
                placeholder,
                action,
                ..
            } => (placeholder.clone(), Vec::new(), None, action.clone()),
            Kind::Choice { options, .. } => (String::new(), options.clone(), None, None),
            Kind::Slider { min, max, step, .. } => {
                (String::new(), Vec::new(), Some([*min, *max, *step]), None)
            }
            Kind::Bar { max, .. } | Kind::Gauge { max, .. } => {
                (String::new(), Vec::new(), Some([0.0, *max, 0.0]), None)
            }
            Kind::Map { .. } => (
                String::new(),
                Vec::new(),
                Some([0.0, MAP_RANGE.1, 0.0]),
                None,
            ),
            _ => (String::new(), Vec::new(), None, None),
        };
        let rect = self.shown(w.rect);
        WidgetInfo {
            key,
            kind: w.kind.name(),
            label,
            value: self.value(id),
            options,
            range,
            action,
            focused: self.focus == Some(id),
            focusable: w.kind.focusable(),
            rect: [rect.x, rect.y, rect.w, rect.h],
        }
    }

    /// Règle d'un cran la valeur d'un curseur ou d'un choix (`delta` = -1 ou +1). Renvoie `true` si elle a changé.
    pub fn adjust(&mut self, id: WidgetId, delta: i32) -> bool {
        let Some(w) = self.widgets.get_mut(id.0) else {
            return false;
        };
        match &mut w.kind {
            Kind::Slider {
                value,
                min,
                max,
                step,
                ..
            } => {
                let inc = if *step > 0.0 {
                    *step
                } else {
                    (*max - *min) / 20.0
                };
                let new = snap(*value + inc * f64::from(delta), *min, *max, *step);
                let changed = (new - *value).abs() > f64::EPSILON;
                *value = new;
                changed
            }
            Kind::Choice { options, index } if !options.is_empty() => {
                let n = options.len() as i64;
                *index = ((*index as i64 + i64::from(delta)).rem_euclid(n)) as usize;
                n > 1
            }
            Kind::Toggle { on } => {
                *on = !*on;
                true
            }
            _ => false,
        }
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
                fit: Fit::Stretch,
            },
        )
    }

    /// Place d'une image dans son cadre.
    pub fn set_fit(&mut self, id: WidgetId, new: Fit) {
        if let Some(Widget {
            kind: Kind::Image { fit, .. },
            ..
        }) = self.widgets.get_mut(id.0)
        {
            *fit = new;
        }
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
                hint: None,
                action: None,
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

    /// Change le maximum d'une barre ou d'un cadran (liaison `bind_max`).
    pub fn set_bar_max(&mut self, id: WidgetId, new_max: f64) {
        if let Some(Widget {
            kind: Kind::Bar { max, .. } | Kind::Gauge { max, .. },
            ..
        }) = self.widgets.get_mut(id.0)
        {
            *max = new_max;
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
        if let Kind::Text { text, .. } | Kind::Button { label: text, .. } = &mut widget.kind
            && *text != new_text
        {
            *text = new_text;
            let _ = self.taffy.mark_dirty(widget.node);
            self.dirty = true;
        }
        Ok(())
    }

    /// Texte d'un texte ou libellé d'un bouton.
    #[must_use]
    pub fn text_of(&self, id: WidgetId) -> Option<&str> {
        match &self.widgets.get(id.0)?.kind {
            Kind::Text { text, .. } | Kind::Button { label: text, .. } => Some(text),
            _ => None,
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
                    let widget = context.and_then(|i| widgets.get(*i));
                    taffy::compute_leaf_layout(
                        inputs,
                        style,
                        |_, _| 0.0,
                        |known, available| {
                            let avail = known.width.or(match available.width {
                                AvailableSpace::Definite(w) => Some(w),
                                _ => None,
                            });
                            let content = widget
                                .map(|w| match &w.kind {
                                    Kind::Text { text, style } if style.wrap || style.rich => {
                                        let max = avail.filter(|_| style.wrap);
                                        font.measure_rich(
                                            &style.content(text),
                                            style.size * scale,
                                            max.map(|w| w + 0.5),
                                        )
                                    }
                                    Kind::Text { text, style } => {
                                        font.measure(text, style.size * scale)
                                    }
                                    Kind::Button {
                                        label, style, hint, ..
                                    } => {
                                        let (w, h) = font.measure(label, style.text_size * scale);
                                        let extra = hint.as_ref().map_or(0.0, |t| {
                                            font.measure(t, style.text_size * scale * 0.8).0 + 24.0
                                        });
                                        (w + extra, h)
                                    }
                                    _ => (0.0, 0.0),
                                })
                                .unwrap_or((0.0, 0.0));
                            Size {
                                // Une marge plus grande que le cadre laisse une place négative.
                                width: known.width.unwrap_or(content.0).max(0.0),
                                height: known.height.unwrap_or(content.1).max(0.0),
                            }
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
        self.widgets.get(id.0).map(|w| self.shown(w.rect))
    }

    /// Widgets focalisables (boutons, interrupteurs, curseurs, choix, emplacements), dans l'ordre de création.
    #[must_use]
    pub fn focusables(&self) -> Vec<WidgetId> {
        // Un parent est toujours créé avant ses enfants : un seul passage suffit.
        let mut inside: Vec<bool> = self.widgets.iter().map(|w| w.hidden).collect();
        if inside.contains(&true) {
            for (i, w) in self.widgets.iter().enumerate() {
                if inside[i] {
                    for child in &w.children {
                        inside[child.0] = true;
                    }
                }
            }
        }
        self.widgets
            .iter()
            .enumerate()
            .filter(|(i, w)| w.kind.focusable() && !inside.get(*i).copied().unwrap_or(false))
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
        // Écart latéral entre les bords (0 si les widgets se chevauchent dans l'autre axe) :
        // un curseur large décalé à droite reste « juste en dessous » d'un bouton étroit.
        let gap = |a0: f32, a1: f32, b0: f32, b1: f32| (b0 - a1).max(a0 - b1).max(0.0);
        let others: Vec<(WidgetId, f32, f32)> = focusables
            .iter()
            .filter(|id| Some(**id) != self.focus)
            .filter_map(|id| {
                let r = self.rect(*id)?;
                let d = r.center() - from;
                let primary = d.dot(dir);
                let lateral = if dir.x == 0.0 {
                    gap(current.x, current.x + current.w, r.x, r.x + r.w)
                } else {
                    gap(current.y, current.y + current.h, r.y, r.y + r.h)
                };
                let center_lateral = (d - dir * primary).length();
                Some((*id, primary, lateral + 0.01 * center_lateral))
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
                if self.click_value(hit, pointer) {
                    response.changed = Some(hit);
                } else if !matches!(
                    self.widgets.get(hit.0).map(|w| &w.kind),
                    Some(Kind::Input { .. })
                ) {
                    // Toucher un champ, c'est vouloir y écrire : seule Entrée le valide.
                    response.activated = Some(hit);
                }
            }
        } else if input.click
            && let Some(pointer) = input.pointer
        {
            response.map_click = self.map_at(pointer);
        }
        let adjustable = self
            .focus
            .and_then(|f| self.widgets.get(f.0))
            .is_some_and(|w| w.kind.adjustable());
        for (pressed, nav) in [
            (input.up, Nav::Up),
            (input.down, Nav::Down),
            (input.left, Nav::Left),
            (input.right, Nav::Right),
        ] {
            if !pressed {
                continue;
            }
            // Gauche / droite règlent d'abord la valeur d'un curseur ou d'un choix.
            let horizontal = matches!(nav, Nav::Left | Nav::Right);
            if (horizontal && adjustable) || !self.navigate(nav) {
                match nav {
                    // En miroir, un curseur se remplit vers la gauche.
                    Nav::Left => response.adjust -= if self.right_to_left { -1 } else { 1 },
                    Nav::Right => response.adjust += if self.right_to_left { -1 } else { 1 },
                    Nav::Up | Nav::Down => {}
                }
            }
        }
        if response.adjust != 0
            && let Some(f) = self.focus
            && self.widgets.get(f.0).is_some_and(|w| w.kind.adjustable())
            && self.adjust(f, response.adjust.signum())
        {
            response.changed = Some(f);
        }
        if input.accept && response.activated.is_none() && response.changed.is_none() {
            match self
                .focus
                .and_then(|f| self.widgets.get(f.0).map(|w| (f, &w.kind)))
            {
                Some((f, Kind::Toggle { .. } | Kind::Choice { .. })) => {
                    if self.adjust(f, 1) {
                        response.changed = Some(f);
                    }
                }
                Some((f, _)) => response.activated = Some(f),
                None => {}
            }
        }
        response.focus_changed = self.focus != before;
        response
    }

    /// Clic sur un widget à valeur : bascule, place le curseur, choix précédent / suivant.
    fn click_value(&mut self, id: WidgetId, mut pointer: Vec2) -> bool {
        if self.right_to_left {
            pointer.x = self.size.x - pointer.x;
        }
        let Some(w) = self.widgets.get_mut(id.0) else {
            return false;
        };
        let rect = w.rect;
        match &mut w.kind {
            Kind::Toggle { on } => {
                *on = !*on;
                true
            }
            Kind::Slider {
                value,
                min,
                max,
                step,
                ..
            } => {
                let track = slider_track(&rect, self.text_scale);
                let t = f64::from(((pointer.x - track.x) / track.w.max(1.0)).clamp(0.0, 1.0));
                *value = snap(*min + (*max - *min) * t, *min, *max, *step);
                true
            }
            Kind::Choice { .. } => {
                let delta = if pointer.x < rect.x + rect.w * 0.5 {
                    -1
                } else {
                    1
                };
                self.adjust(id, delta)
            }
            _ => false,
        }
    }

    /// Dessins ajoutés par-dessus les widgets, en unités de l'écran virtuel (repères de sons,
    /// flèches…). Remplace les précédents.
    pub fn set_overlay(&mut self, commands: Vec<DrawCmd>) {
        self.overlay = commands;
    }

    /// Primitives de dessin, du fond vers l'avant (après [`Ui::layout`]).
    #[must_use]
    pub fn draw_list(&self) -> Vec<DrawCmd> {
        let mut out = Vec::new();
        self.draw_widget(self.root(), &mut out);
        if self.right_to_left {
            for cmd in &mut out {
                if let Some(rect) = cmd.rect_mut() {
                    *rect = self.shown(*rect);
                }
            }
        }
        // Jamais en miroir : une flèche à droite reste à droite.
        out.extend(self.overlay.iter().cloned());
        out
    }

    fn draw_widget(&self, id: WidgetId, out: &mut Vec<DrawCmd>) {
        let Some(widget) = self.widgets.get(id.0) else {
            return;
        };
        if widget.hidden {
            return;
        }
        let rect = widget.rect;
        let hc = self.high_contrast;
        let scale = self.text_scale;
        let focused = self.focus == Some(id);
        let t = if hc { &self.contrast } else { &self.theme };
        match &widget.kind {
            Kind::Panel(look) => {
                if let Some((width, color)) = look.border {
                    let color = if hc { t.border } else { color };
                    if let Some(bg) = look.background {
                        let bg = if hc { contrast::panel() } else { bg };
                        round(out, rect, color, look.radius);
                        round(out, rect.inset(width), bg, (look.radius - width).max(0.0));
                    } else {
                        // Contour seul : quatre traits (raccourcis de l'arrondi aux coins).
                        let r = look.radius;
                        for line in [
                            Rect {
                                x: rect.x + r,
                                y: rect.y,
                                w: rect.w - 2.0 * r,
                                h: width,
                            },
                            Rect {
                                x: rect.x + r,
                                y: rect.y + rect.h - width,
                                w: rect.w - 2.0 * r,
                                h: width,
                            },
                            Rect {
                                x: rect.x,
                                y: rect.y + r,
                                w: width,
                                h: rect.h - 2.0 * r,
                            },
                            Rect {
                                x: rect.x + rect.w - width,
                                y: rect.y + r,
                                w: width,
                                h: rect.h - 2.0 * r,
                            },
                        ] {
                            out.push(DrawCmd::Rect { rect: line, color });
                        }
                    }
                } else if let Some(color) = look.background {
                    let color = if hc { contrast::panel() } else { color };
                    round(out, rect, color, look.radius);
                }
                if let Some(target) = look.highlight_for
                    && self.focus == Some(target)
                {
                    round(out, rect, t.selection, look.radius.max(10.0));
                    out.push(DrawCmd::Rect {
                        rect: Rect {
                            x: rect.x,
                            y: rect.y + 6.0,
                            w: 3.0,
                            h: (rect.h - 12.0).max(0.0),
                        },
                        color: t.accent,
                    });
                }
            }
            Kind::Text { text, style } => {
                let size = style.size * scale;
                let color = if hc {
                    let mut c = contrast::text();
                    c[3] = style.color[3].max(0.9);
                    c
                } else {
                    style.color
                };
                if style.wrap || style.rich {
                    let mut text = style.content(text);
                    if hc {
                        // Contraste élevé : une couleur choisie par le jeu pourrait être illisible.
                        for span in &mut text.spans {
                            span.color = None;
                        }
                    }
                    let mut zone = rect;
                    if !style.wrap {
                        let (w, h) = self.font.measure_rich(&text, size, None);
                        zone = Rect {
                            y: rect.y + (rect.h - h) * 0.5,
                            w,
                            h,
                            ..rect
                        };
                    }
                    out.push(DrawCmd::Paragraph {
                        rect: zone,
                        text,
                        size,
                        color,
                        wrap: style.wrap,
                        right: self.right_to_left,
                    });
                } else {
                    // Aligné à gauche et centré verticalement dans sa zone (comme en CSS).
                    let (w, h) = self.font.measure(text, size);
                    out.push(DrawCmd::Text {
                        rect: Rect {
                            x: rect.x,
                            y: rect.y + (rect.h - h) * 0.5,
                            w,
                            h,
                        },
                        text: text.clone(),
                        size,
                        color,
                    });
                }
            }
            Kind::Image { path, tint, fit } => out.push(DrawCmd::Image {
                rect,
                path: path.clone(),
                tint: *tint,
                fit: *fit,
            }),
            Kind::Button {
                label, style, hint, ..
            } => {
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
                if focused && style.radius > 0.0 && !hc {
                    // Anneau de focus décalé (thème Forge).
                    round(out, expand(rect, 5.0), t.accent, style.radius + 5.0);
                    round(out, expand(rect, 3.0), t.bg, style.radius + 3.0);
                }
                if thickness > 0.0 {
                    round(out, rect, border, style.radius);
                }
                round(
                    out,
                    rect.inset(thickness),
                    bg,
                    (style.radius - thickness).max(0.0),
                );
                let text_size = style.text_size * scale;
                let (tw, th) = self.font.measure(label, text_size);
                let x = if style.align_left {
                    rect.x + style.padding.0
                } else {
                    rect.x + (rect.w - tw) * 0.5
                };
                out.push(DrawCmd::Text {
                    rect: Rect {
                        x,
                        y: rect.y + (rect.h - th) * 0.5,
                        w: tw,
                        h: th,
                    },
                    text: label.clone(),
                    size: text_size,
                    color: fg,
                });
                if let Some(hint) = hint {
                    let size = style.text_size * 0.8 * scale;
                    let (hw, hh) = self.font.measure(hint, size);
                    let mut c = fg;
                    // Un texte sombre sur un bouton de couleur ne supporte pas d'être pâli.
                    if c[0].max(c[1]).max(c[2]) > 0.5 {
                        c[3] *= 0.75;
                    }
                    out.push(DrawCmd::Text {
                        rect: Rect {
                            x: rect.x + rect.w - style.padding.0 - hw,
                            y: rect.y + (rect.h - hh) * 0.5,
                            w: hw,
                            h: hh,
                        },
                        text: hint.clone(),
                        size,
                        color: c,
                    });
                }
            }
            Kind::Toggle { on } => {
                if focused {
                    round(out, expand(rect, 4.0), t.accent, 16.0);
                    round(out, expand(rect, 2.0), t.bg, 14.0);
                }
                let track = if *on { t.accent } else { t.border };
                round(out, rect, track, rect.h * 0.5);
                let knob = rect.h - 6.0;
                let x = if *on {
                    rect.x + rect.w - 3.0 - knob
                } else {
                    rect.x + 3.0
                };
                round(
                    out,
                    Rect {
                        x,
                        y: rect.y + 3.0,
                        w: knob,
                        h: knob,
                    },
                    if *on { t.on_accent } else { t.text },
                    knob * 0.5,
                );
            }
            Kind::Slider {
                value,
                min,
                max,
                suffix,
                step,
            } => {
                let track = slider_track(&rect, scale);
                let frac = if max > min {
                    ((value - min) / (max - min)).clamp(0.0, 1.0) as f32
                } else {
                    0.0
                };
                round(out, track, t.border, 3.0);
                round(
                    out,
                    Rect {
                        w: track.w * frac,
                        ..track
                    },
                    t.accent,
                    3.0,
                );
                let cx = track.x + track.w * frac;
                let cy = track.y + track.h * 0.5;
                if focused {
                    round(out, centered(cx, cy, 30.0), t.selection, 15.0);
                }
                round(out, centered(cx, cy, 20.0), t.accent, 10.0);
                round(out, centered(cx, cy, 12.0), t.text, 6.0);
                let text = format_value(*value, *step, suffix);
                let size = 14.0 * scale;
                let (w, h) = self.font.measure(&text, size);
                out.push(DrawCmd::Text {
                    rect: Rect {
                        x: rect.x + rect.w - w,
                        y: cy - h * 0.5,
                        w,
                        h,
                    },
                    text,
                    size,
                    color: t.text,
                });
            }
            Kind::Choice { options, index } => {
                let border = if focused { t.accent } else { t.border };
                round(out, rect, border, 10.0);
                round(out, rect.inset(1.0), t.field, 9.0);
                let size = 15.0 * scale;
                let label = options.get(*index).cloned().unwrap_or_default();
                let (w, h) = self.font.measure(&label, size);
                out.push(DrawCmd::Text {
                    rect: Rect {
                        x: rect.x + (rect.w - w) * 0.5,
                        y: rect.y + (rect.h - h) * 0.5,
                        w,
                        h,
                    },
                    text: label,
                    size,
                    color: t.text,
                });
                let arrows = if self.right_to_left {
                    ["›", "‹"]
                } else {
                    ["‹", "›"]
                };
                for (glyph, left) in arrows.into_iter().zip([true, false]) {
                    let (gw, gh) = self.font.measure(glyph, 22.0 * scale);
                    let x = if left {
                        rect.x + 14.0
                    } else {
                        rect.x + rect.w - 14.0 - gw
                    };
                    out.push(DrawCmd::Text {
                        rect: Rect {
                            x,
                            y: rect.y + (rect.h - gh) * 0.5 - 2.0,
                            w: gw,
                            h: gh,
                        },
                        text: glyph.to_owned(),
                        size: 22.0 * scale,
                        color: t.accent,
                    });
                }
                // Points de position (au plus 8 options).
                if (2..=8).contains(&options.len()) {
                    let n = options.len() as f32;
                    let start = rect.x + (rect.w + w) * 0.5 + 10.0;
                    if start + n * 10.0 < rect.x + rect.w - 34.0 {
                        for i in 0..options.len() {
                            let c = if i == *index { t.accent } else { t.border };
                            round(
                                out,
                                Rect {
                                    x: start + i as f32 * 10.0,
                                    y: rect.y + rect.h * 0.5 - 3.0,
                                    w: 6.0,
                                    h: 6.0,
                                },
                                c,
                                3.0,
                            );
                        }
                    }
                }
            }
            Kind::Input {
                editor,
                placeholder,
                size,
                ..
            } => {
                let (field, border, ink) = match (hc, focused) {
                    (true, true) => (contrast::panel(), contrast::focus(), contrast::text()),
                    (true, false) => (contrast::panel(), contrast::text(), contrast::text()),
                    (false, true) => (t.field, t.accent, t.text),
                    (false, false) => (t.field, t.border, t.text),
                };
                let width = if focused { 2.0 } else { 1.0 };
                round(out, rect, border, 10.0);
                round(out, rect.inset(width), field, 10.0 - width);
                let size = size * scale;
                let (mut text, caret) = editor.visible(&self.font, size, input_width(&rect));
                let empty = text.spans.is_empty();
                if empty {
                    text = RichText::plain(placeholder.clone());
                }
                let (zone, caret) = self.input_text(&rect, &text, size, caret);
                out.push(DrawCmd::Paragraph {
                    // Déjà en miroir : `draw_list` refait le même calcul.
                    rect: self.shown(zone),
                    text,
                    size,
                    color: if empty && !hc { t.text_muted } else { ink },
                    wrap: false,
                    right: self.right_to_left,
                });
                if focused {
                    out.push(DrawCmd::Rect {
                        rect: self.shown(caret),
                        color: border,
                    });
                }
            }
            Kind::Bar {
                value,
                max,
                color,
                text,
                shown,
            } => {
                let r = rect.h.min(rect.w) * 0.5;
                if hc {
                    // Contour blanc : la longueur totale se voit même quand la barre est vide.
                    round(out, expand(rect, 1.5), t.border, r + 1.5);
                    round(out, rect, t.bg, r);
                } else {
                    round(out, rect, hex(0x000000, 0.5), r);
                }
                let frac = if *max > 0.0 {
                    (shown.unwrap_or(*value) / max).clamp(0.0, 1.0) as f32
                } else {
                    0.0
                };
                if frac > 0.0 {
                    // Plus haute que large, elle se remplit de bas en haut.
                    let filled = if rect.h > rect.w {
                        let h = rect.h * frac;
                        Rect {
                            y: rect.y + rect.h - h,
                            h,
                            ..rect
                        }
                    } else {
                        Rect {
                            w: (rect.w * frac).max(rect.h.min(rect.w * frac * 4.0)),
                            ..rect
                        }
                    };
                    round(out, filled, *color, r);
                }
                if *text {
                    let label = format!("{}", value.round());
                    let size = (rect.h * 0.9).clamp(10.0, 14.0) * scale;
                    let (w, h) = self.font.measure(&label, size);
                    out.push(DrawCmd::Text {
                        rect: Rect {
                            x: rect.x + rect.w + 8.0,
                            y: rect.y + (rect.h - h) * 0.5,
                            w,
                            h,
                        },
                        text: label,
                        size,
                        color: t.text,
                    });
                }
            }
            Kind::Gauge {
                value,
                max,
                look,
                shown,
            } => {
                let start = out.len();
                let mut look = **look;
                if hc {
                    look.color = contrast::text();
                    look.track = t.border;
                    look.track[3] = 0.45;
                }
                let value = (shown.unwrap_or(*value), *max);
                let font = (&self.font, 12.0 * scale);
                gauge::draw(out, self.shown(rect), value, &look, t, font);
                // Un cadran garde son sens de lecture, comme une carte.
                for cmd in &mut out[start..] {
                    if let Some(rect) = cmd.rect_mut() {
                        *rect = self.shown(*rect);
                    }
                }
            }
            Kind::Map { view, look, .. } => {
                let start = out.len();
                let font = (&self.font, 12.0 * scale);
                map::draw(out, self.shown(rect), view, *look, t, font);
                // Une carte ne se lit pas à l'envers : `draw_list` refait le même miroir.
                for cmd in &mut out[start..] {
                    if let Some(rect) = cmd.rect_mut() {
                        *rect = self.shown(*rect);
                    }
                }
            }
            Kind::Slot {
                item,
                qty,
                color,
                label,
                selected,
            } => {
                let border = if focused || *selected {
                    t.accent
                } else {
                    t.border
                };
                let bw = if focused || *selected { 2.0 } else { 1.0 };
                round(out, rect, border, 10.0);
                let mut fill = t.bg;
                if !hc {
                    fill[3] = 0.85;
                }
                round(out, rect.inset(bw), fill, 10.0 - bw);
                if !item.is_empty() {
                    let s = rect.w * 0.48;
                    round(
                        out,
                        centered(rect.center().x, rect.center().y, s),
                        *color,
                        s * 0.3,
                    );
                    let mut shade = hex(0x000000, 0.22);
                    shade[3] = 0.22;
                    round(
                        out,
                        Rect {
                            x: rect.center().x - s * 0.5,
                            y: rect.center().y + s * 0.15,
                            w: s,
                            h: s * 0.35,
                        },
                        shade,
                        s * 0.15,
                    );
                }
                if *qty > 1 {
                    let q = qty.to_string();
                    let (w, h) = self.font.measure(&q, 12.0 * scale);
                    out.push(DrawCmd::Text {
                        rect: Rect {
                            x: rect.x + rect.w - w - 5.0,
                            y: rect.y + rect.h - h - 3.0,
                            w,
                            h,
                        },
                        text: q,
                        size: 12.0 * scale,
                        color: t.text,
                    });
                }
                if let Some(l) = label {
                    let (w, h) = self.font.measure(l, 12.0 * scale);
                    out.push(DrawCmd::Text {
                        rect: Rect {
                            x: rect.x + 3.0,
                            y: rect.y + 3.0,
                            w,
                            h,
                        },
                        text: l.clone(),
                        size: 12.0 * scale,
                        color: t.text_muted,
                    });
                }
            }
        }
        for child in &widget.children {
            self.draw_widget(*child, out);
        }
    }
}

/// Marge intérieure d'un champ de texte.
const INPUT_PADDING: f32 = 12.0;

/// Place laissée au texte d'un champ.
fn input_width(rect: &Rect) -> f32 {
    (rect.w - 2.0 * INPUT_PADDING).max(1.0)
}

fn round(out: &mut Vec<DrawCmd>, rect: Rect, color: Color, radius: f32) {
    if color[3] <= 0.0 || rect.w <= 0.0 || rect.h <= 0.0 {
        return;
    }
    if radius <= 0.0 {
        out.push(DrawCmd::Rect { rect, color });
    } else {
        out.push(DrawCmd::RoundRect {
            rect,
            color,
            radius,
        });
    }
}

fn expand(r: Rect, d: f32) -> Rect {
    Rect {
        x: r.x - d,
        y: r.y - d,
        w: r.w + 2.0 * d,
        h: r.h + 2.0 * d,
    }
}

fn centered(cx: f32, cy: f32, size: f32) -> Rect {
    Rect {
        x: cx - size * 0.5,
        y: cy - size * 0.5,
        w: size,
        h: size,
    }
}

/// Vitesse à laquelle une barre rejoint sa valeur (1/s) : 95 % du trajet en 0,3 s.
const BAR_SPEED: f32 = 10.0;

/// Bornes de la portée d'une carte (m), hors 0 (monde entier).
const MAP_RANGE: (f64, f64) = (5.0, 20_000.0);

fn map_range(v: f64) -> f64 {
    if v.is_finite() && v > 0.0 {
        v.clamp(MAP_RANGE.0, MAP_RANGE.1)
    } else {
        0.0
    }
}

/// Piste d'un curseur : laisse 72 unités à droite pour la valeur, plus si le texte est agrandi.
fn slider_track(rect: &Rect, text_scale: f32) -> Rect {
    Rect {
        x: rect.x + 10.0,
        y: rect.y + rect.h * 0.5 - 3.0,
        w: (rect.w - 20.0 - 72.0 * text_scale.max(1.0)).max(10.0),
        h: 6.0,
    }
}

/// Borne et arrondit au pas.
fn snap(v: f64, min: f64, max: f64, step: f64) -> f64 {
    // Un curseur écrit à l'envers (min > max) ne doit pas fermer le jeu.
    let v = v.max(min).min(max);
    if step > 0.0 {
        (min + ((v - min) / step).round() * step).clamp(min, max)
    } else {
        v
    }
}

/// Valeur affichée d'un curseur : entier si le pas est entier, sinon une décimale (virgule française).
fn format_value(v: f64, step: f64, suffix: &str) -> String {
    let n = if step >= 1.0 || step == 0.0 && v.fract() == 0.0 {
        format!("{}", v.round())
    } else {
        format!("{v:.1}").replace('.', ",")
    };
    if suffix.is_empty() {
        n
    } else {
        format!("{n} {suffix}")
    }
}

fn list_or_none(items: &[&str]) -> String {
    if items.is_empty() {
        "aucun".to_owned()
    } else {
        items.join(", ")
    }
}
