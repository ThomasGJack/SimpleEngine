//! Écrans d'UI décrits en JSON (`.seui`), écrits par l'IA, l'éditeur visuel d'UI ou à la main.
//!
//! ```json
//! { "version": 1, "name": "pause", "focus": "pause.resume", "back": "back",
//!   "root": { "type": "panel", "direction": "column", "align": "center", "justify": "center",
//!             "background": "#0c0d10@0.6", "children": [
//!       { "type": "button", "id": "pause.resume", "label": "Reprendre", "action": "back", "variant": "primary" }
//!   ] } }
//! ```
//!
//! Couleurs : `#rrggbb`, `#rrggbbaa`, un jeton du thème (`accent`, `text_muted`…), avec une opacité
//! facultative après `@` (`accent@0.16`). Dimensions : nombre (unités virtuelles, écran de 1280 × 720)
//! ou pourcentage (`"50%"`).

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use taffy::prelude::*;

use crate::LineEditor;
use crate::UiError;
use crate::draw::{Color, hex};
use crate::gauge::GaugeLook;
use crate::map::MapLook;
use crate::theme::Theme;
use crate::transition::Transition;
use crate::tree::{ButtonStyle, PanelStyle, TextStyle, Ui, UiValue, WidgetId};

/// Version actuelle du format `.seui`.
pub const SEUI_VERSION: u32 = 1;
/// Extension des fichiers d'écran.
pub const SEUI_EXTENSION: &str = "seui";

/// Côté d'une minimap sans taille écrite (unités virtuelles).
const MINIMAP_SIZE: f32 = 180.0;
/// Côté d'un cadran sans taille écrite (unités virtuelles).
const GAUGE_SIZE: f32 = 180.0;
/// Portée d'une minimap sans valeur écrite (m).
const MINIMAP_RANGE: f64 = 60.0;

/// Un écran d'UI.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScreenDoc {
    /// Version du format (1).
    pub version: u32,
    /// Nom de l'écran (`options.audio`) ; doit correspondre au nom du fichier.
    pub name: String,
    /// Widget qui a le focus à l'ouverture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus: Option<String>,
    /// Action de la touche Retour (Échap, B) : `back` par défaut.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub back: Option<String>,
    /// Écran dessiné par-dessus le précédent (pause sur le HUD) au lieu de le remplacer.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub overlay: bool,
    /// Affichage de jeu (score, vie, boutons à toucher) : ses boutons se cliquent, mais le
    /// clavier et la manette restent au jeu.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hud: bool,
    /// Le jeu solo s'arrête tant que cet écran est ouvert (menu de pause).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pause: bool,
    /// Apparition et disparition : `fade` (défaut), `none`, `slide_up`, `slide_down`,
    /// `slide_left`, `slide_right`, `zoom`, ou `{ "kind": …, "seconds": … }`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transition: Option<Transition>,
    /// Préréglages : quand le choix `clé` prend la valeur `libellé`, les widgets listés reçoivent
    /// leur valeur d'un coup (ex. `options.graphics.preset` = « Bas » → ombres, distance…).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub presets: BTreeMap<String, BTreeMap<String, BTreeMap<String, UiValue>>>,
    /// Racine.
    pub root: Node,
}

/// Type d'un nœud.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum NodeType {
    /// Conteneur flexbox.
    #[default]
    Panel,
    /// Texte.
    Text,
    /// Bouton.
    Button,
    /// Interrupteur.
    Toggle,
    /// Curseur.
    Slider,
    /// Sélecteur ‹ valeur ›.
    Choice,
    /// Champ de texte d'une ligne (`text` : indication grisée, `value` : texte de départ,
    /// `max` : nombre de lettres, `action` : lancée par Entrée).
    Input,
    /// Barre de valeur (vie, progression) ; plus haute que large, elle se remplit vers le haut.
    Bar,
    /// Cadran rond : compteur de vitesse, compte-tours (`value`, `max`, `bind`, `bind_max`,
    /// `start`, `sweep`, `thickness`, `step`, `unit`, `red`, `bind_red`, `needle`).
    Gauge,
    /// Emplacement d'inventaire.
    Slot,
    /// Grille d'emplacements.
    Slots,
    /// Petite carte ronde qui suit le joueur (`value` : mètres du centre au bord, 60 par défaut).
    Minimap,
    /// Carte rectangulaire avec les noms des repères (`value` : mètres du centre au bord ;
    /// absent ou 0 : le monde entier).
    Map,
    /// Image PNG.
    Image,
    /// Ligne d'option : libellé + contrôle (`control`), surlignée au focus.
    Setting,
    /// Barre d'aide des touches (`items` : `[["A", "Valider"], …]`).
    Hints,
    /// Menu radial (`items` : boutons placés en cercle).
    Radial,
}

/// Place d'une image dans son cadre.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Fit {
    /// Étirée aux dimensions du cadre.
    #[default]
    Stretch,
    /// Entière et sans déformation, centrée dans le cadre.
    Contain,
    /// Remplit le cadre sans déformation ; ce qui dépasse est coupé.
    Cover,
}

/// Nœud d'un écran. Tous les champs sont facultatifs sauf `type`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
pub struct Node {
    /// Type.
    #[serde(rename = "type")]
    pub kind: NodeType,
    /// Identifiant stable (`options.audio.master`) : lu et piloté par le jeu et l'IA.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Texte d'un `text`, libellé d'un `button` ou d'un `setting`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Description lue par un lecteur d'écran quand l'élément n'a pas de texte (image, icône,
    /// carte) ; vide : décoratif, à passer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alt: Option<String>,
    /// Action d'un bouton : `back`, `open:<écran>`, `replace:<écran>`, ou une action du jeu (`quit`, `play`…).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
    /// Texte à droite d'un bouton (« Village · jour 12 »).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    /// Variante d'un bouton : `primary`, `secondary` (défaut), `ghost`, `tab`, `danger`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub variant: Option<String>,
    /// Onglet actif (variante `tab`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub active: bool,
    /// Valeur initiale : booléen (`toggle`), nombre (`slider`, `bar`), libellé d'option (`choice`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
    /// Minimum d'un curseur.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    /// Maximum d'un curseur ou d'une barre.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    /// Pas d'un curseur ; écart entre deux graduations d'un cadran.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step: Option<f64>,
    /// Unité affichée après la valeur d'un curseur.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suffix: Option<String>,
    /// Options d'un `choice`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    /// Liaison ECS d'une barre ou d'un texte : `<Nom de l'entité>.<Composant>.<champ>` (ex. `Joueur.Data.health`).
    /// `@joueur` à la place du nom : le joueur devant cet écran, même en ligne.
    /// Dans un texte, la valeur remplace `{}` (« Vies : {} »), ou tout le texte s'il n'en a pas.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bind: Option<String>,
    /// Maximum lié (barre, cadran), même syntaxe que `bind`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bind_max: Option<String>,
    /// Début de la zone rouge lié (cadran), même syntaxe que `bind`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bind_red: Option<String>,
    /// Montre le nœud et ce qu'il contient seulement si la condition est vraie. Chemin comme
    /// `bind` (`Joueur local.PlayerHud.driving` : vrai, non nul ou non vide), `!chemin`
    /// (l'inverse), ou comparaison : `chemin == valeur`, `!=`, `<`, `<=`, `>`, `>=`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub visible_if: Option<String>,
    /// Départ d'un cadran, en degrés depuis le haut, sens horaire (défaut −135).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start: Option<f32>,
    /// Ouverture d'un cadran, en degrés (défaut 270).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sweep: Option<f32>,
    /// Épaisseur de l'arc d'un cadran (défaut 10).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thickness: Option<f32>,
    /// Cadran : écrit à chaque graduation la valeur divisée par ce nombre (1000 : « 6 » pour
    /// 6000 tr/min) ; absent : pas de nombre.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unit: Option<f64>,
    /// Début de la zone rouge d'un cadran.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub red: Option<f64>,
    /// Cadran à aiguille au lieu d'un arc rempli.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub needle: bool,
    /// Objet d'un `slot` ; `items` d'un `slots` : `[["pomme", 12, "#d94a3a"], …]` ; `hints` / `radial` : voir le type.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item: Option<String>,
    /// Quantité d'un `slot`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub qty: Option<u32>,
    /// Éléments d'un `slots`, `hints` ou `radial`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<Value>,
    /// Nombre d'emplacements d'un `slots` (au moins le nombre d'`items`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub count: Option<usize>,
    /// Colonnes d'un `slots`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub columns: Option<usize>,
    /// Chemin d'une image (relatif aux assets).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Place d'une image dans son cadre : étirée (absent), `contain` (entière, sans la
    /// déformer) ou `cover` (remplit le cadre, ce qui dépasse est coupé).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fit: Option<Fit>,
    /// Entité au centre d'une carte (par son nom) ; absent : le joueur, sinon la caméra.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub follow: Option<String>,
    /// Carte qui tourne pour garder le cap du joueur en haut (`minimap` : oui par défaut en
    /// 3D ; `map` : nord en haut par défaut).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rotate: Option<bool>,
    /// Cadre d'une carte : `round` ou `square`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shape: Option<String>,
    /// Contrôle d'un `setting`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub control: Option<Box<Node>>,
    /// Enfants d'un `panel`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<Node>,

    // --- Style du texte ---
    /// Taille de police.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<f32>,
    /// Couleur du texte ou de la barre.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Retour à la ligne automatique.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub wrap: bool,
    /// Texte enrichi : `[b]gras[/b]`, `[u]souligné[/u]`, `[color=#f2782a]…[/color]`,
    /// `[icon=ui/piece.png]` ; un crochet s'écrit `[[`.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub rich: bool,

    // --- Mise en page (taffy) ---
    /// Largeur (nombre ou « 50% »).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<Value>,
    /// Hauteur.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<Value>,
    /// Largeur minimale.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_width: Option<Value>,
    /// Facteur d'étirement.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grow: Option<f32>,
    /// `row` ou `column` (défaut).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub direction: Option<String>,
    /// Espacement entre enfants.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gap: Option<f32>,
    /// Marge intérieure : nombre ou `[haut, droite, bas, gauche]`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub padding: Option<Value>,
    /// Alignement transversal : `start`, `center`, `end`, `stretch`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub align: Option<String>,
    /// Répartition : `start`, `center`, `end`, `between`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub justify: Option<String>,
    /// Passage à la ligne des enfants.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub flex_wrap: bool,
    /// Position absolue (`left`, `top`, `right`, `bottom`) par rapport au parent.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub absolute: bool,
    /// Bord gauche (position absolue).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub left: Option<Value>,
    /// Bord haut.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub top: Option<Value>,
    /// Bord droit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub right: Option<Value>,
    /// Bord bas.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bottom: Option<Value>,

    // --- Apparence d'un panneau ---
    /// Couleur de fond.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
    /// Rayon des coins.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub radius: Option<f32>,
    /// Couleur de bordure (1 unité).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub border: Option<String>,
}

impl ScreenDoc {
    /// Lit et valide un `.seui`.
    ///
    /// # Errors
    /// [`UiError::Screen`] avec le chemin et la raison (JSON, version, nom).
    pub fn load(path: &Path) -> Result<Self, UiError> {
        let text = std::fs::read_to_string(path).map_err(|e| UiError::Screen {
            path: path.display().to_string(),
            reason: e.to_string(),
        })?;
        Self::parse(&text, &path.display().to_string())
    }

    /// Lit et valide un écran depuis du texte JSON (`origin` pour les messages).
    ///
    /// # Errors
    /// [`UiError::Screen`].
    pub fn parse(text: &str, origin: &str) -> Result<Self, UiError> {
        let text = text.trim_start_matches('\u{feff}');
        let doc: Self = serde_json::from_str(text).map_err(|e| UiError::Screen {
            path: origin.to_owned(),
            reason: format!(
                "{e} (types de nœud : panel, text, button, toggle, slider, choice, input, bar, gauge, slot, slots, minimap, map, image, setting, hints, radial)"
            ),
        })?;
        doc.validate(origin)?;
        Ok(doc)
    }

    /// Vérifie la version, le nom, l'unicité des identifiants et les couleurs.
    ///
    /// # Errors
    /// [`UiError::Screen`].
    pub fn validate(&self, origin: &str) -> Result<(), UiError> {
        let err = |reason: String| UiError::Screen {
            path: origin.to_owned(),
            reason,
        };
        if self.version != SEUI_VERSION {
            return Err(err(format!(
                "version {} non prise en charge (attendu {SEUI_VERSION})",
                self.version
            )));
        }
        if self.name.is_empty()
            || !self
                .name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        {
            return Err(err(format!(
                "nom « {} » invalide : lettres, chiffres, « . », « _ », « - »",
                self.name
            )));
        }
        if let Some(t) = &self.transition {
            t.validate().map_err(err)?;
        }
        let theme = Theme::forge_doux();
        let mut ids = std::collections::HashSet::new();
        let mut stack = vec![&self.root];
        while let Some(node) = stack.pop() {
            if let Some(id) = &node.id
                && !ids.insert(id.clone())
            {
                return Err(err(format!("identifiant « {id} » en double")));
            }
            for c in [&node.color, &node.background, &node.border]
                .into_iter()
                .flatten()
            {
                parse_color(c, &theme).map_err(err)?;
            }
            if node.kind == NodeType::Setting && node.control.is_none() {
                return Err(err(format!(
                    "le setting « {} » n'a pas de `control`",
                    node.text.as_deref().unwrap_or("?")
                )));
            }
            if node.kind == NodeType::Choice && node.options.is_empty() {
                return Err(err(format!(
                    "le choice « {} » n'a pas d'`options`",
                    node.id.as_deref().unwrap_or("?")
                )));
            }
            if let Some(text) = &node.visible_if {
                Condition::parse(text).map_err(err)?;
            }
            if node.kind == NodeType::Gauge {
                check_gauge(node).map_err(err)?;
            }
            check_sizes(node).map_err(err)?;
            stack.extend(node.children.iter());
            stack.extend(node.control.as_deref());
        }
        Ok(())
    }

    /// Identifiants de tous les nœuds, dans l'ordre du fichier.
    #[must_use]
    pub fn ids(&self) -> Vec<String> {
        let mut out = Vec::new();
        collect_ids(&self.root, &mut out);
        out
    }

    /// Nœud qui porte cet identifiant.
    #[must_use]
    pub fn node(&self, id: &str) -> Option<&Node> {
        fn find<'a>(node: &'a Node, id: &str) -> Option<&'a Node> {
            if node.id.as_deref() == Some(id) {
                return Some(node);
            }
            let control = node.control.as_deref().and_then(|c| find(c, id));
            control.or_else(|| node.children.iter().find_map(|c| find(c, id)))
        }
        find(&self.root, id)
    }
}

/// Refuse les angles et grandeurs d'un cadran impossible à dessiner.
fn check_gauge(node: &Node) -> Result<(), String> {
    let who = node.id.as_deref().unwrap_or("sans identifiant");
    let bad = |what: String| Err(format!("cadran « {who} » : {what}"));
    if let Some(v) = node.sweep.filter(|v| !(*v > 0.0 && *v <= 360.0)) {
        return bad(format!(
            "`sweep` = {v}, attendu entre 0 (exclu) et 360 degrés"
        ));
    }
    if let Some(v) = node.start.filter(|v| !(-360.0..=360.0).contains(v)) {
        return bad(format!("`start` = {v}, attendu entre -360 et 360 degrés"));
    }
    if let Some(v) = node.thickness.filter(|v| !(*v > 0.0 && *v <= 1000.0)) {
        return bad(format!(
            "`thickness` = {v}, attendu entre 0 (exclu) et 1000"
        ));
    }
    for (name, value) in [("step", node.step), ("unit", node.unit), ("max", node.max)] {
        if let Some(v) = value.filter(|v| !(v.is_finite() && *v > 0.0)) {
            return bad(format!("`{name}` = {v}, attendu plus grand que 0"));
        }
    }
    Ok(())
}

/// Condition d'affichage (`visible_if`).
#[derive(Debug, Clone, PartialEq)]
pub struct Condition {
    /// Chemin lu, comme `bind`.
    pub path: String,
    test: Test,
}

#[derive(Debug, Clone, PartialEq)]
enum Test {
    True,
    False,
    Compare(&'static str, String),
}

impl Condition {
    /// Lit `chemin`, `!chemin` ou `chemin == valeur` (`!=`, `<`, `<=`, `>`, `>=`).
    ///
    /// # Errors
    /// Message lisible avec les formes acceptées.
    pub fn parse(text: &str) -> Result<Self, String> {
        let (path, test) = ["==", "!=", "<=", ">=", "<", ">"]
            .into_iter()
            .find_map(|op| {
                let (path, value) = text.split_once(op)?;
                Some((path, Test::Compare(op, value.trim().to_owned())))
            })
            .or_else(|| Some((text.trim().strip_prefix('!')?, Test::False)))
            .unwrap_or((text, Test::True));
        let path = path.trim();
        if path.split('.').count() < 2 || path.split('.').any(str::is_empty) {
            return Err(format!(
                "visible_if « {text} » illisible : attendu « Entité.Composant.champ », \
                 « !Entité.Composant.champ » ou « Entité.Composant.champ == valeur »"
            ));
        }
        Ok(Self {
            path: path.to_owned(),
            test,
        })
    }

    /// Résultat pour la valeur trouvée au bout du chemin (`None` : chemin sans valeur, comme
    /// vide).
    #[must_use]
    pub fn holds(&self, value: Option<&Value>) -> bool {
        let truthy = match value {
            None | Some(Value::Null) => false,
            Some(Value::Bool(b)) => *b,
            Some(Value::Number(n)) => n.as_f64().is_some_and(|n| n != 0.0),
            Some(Value::String(s)) => !s.is_empty(),
            Some(Value::Array(a)) => !a.is_empty(),
            Some(Value::Object(_)) => true,
        };
        let (op, wanted) = match &self.test {
            Test::True => return truthy,
            Test::False => return !truthy,
            Test::Compare(op, wanted) => (*op, wanted),
        };
        let number = value
            .and_then(Value::as_f64)
            .zip(wanted.parse::<f64>().ok());
        let same = match (number, value) {
            (Some((a, b)), _) => (a - b).abs() < 1e-6,
            (None, Some(Value::String(s))) => s == wanted,
            (None, Some(Value::Bool(b))) => wanted == if *b { "true" } else { "false" },
            (None, Some(_)) => false,
            (None, None) => wanted.is_empty(),
        };
        match op {
            "==" => same,
            "!=" => !same,
            "<" => number.is_some_and(|(a, b)| a < b),
            "<=" => number.is_some_and(|(a, b)| a <= b),
            ">" => number.is_some_and(|(a, b)| a > b),
            _ => number.is_some_and(|(a, b)| a >= b),
        }
    }
}

/// Plus grande longueur d'un écran, en pixels d'interface (l'écran en fait 1280 × 720).
const MAX_LENGTH: f64 = 100_000.0;
/// Cases d'une grille d'emplacements, au plus.
const MAX_SLOTS: usize = 4_096;

/// Refuse les dimensions que la mise en page ne sait pas traiter : négatives, infinies, démesurées.
fn check_sizes(node: &Node) -> Result<(), String> {
    let who = node.id.as_deref().unwrap_or("sans identifiant");
    let check = |name: &str, value: f64, min: f64| {
        if (min..=MAX_LENGTH).contains(&value) {
            Ok(())
        } else {
            Err(format!(
                "`{name}` = {value} sur le nœud « {who} » : attendu entre {min} et {MAX_LENGTH}"
            ))
        }
    };
    let number = |value: &Value| match value {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim_end_matches('%').trim().parse().ok(),
        _ => None,
    };
    for (name, value) in [
        ("size", node.size),
        ("gap", node.gap),
        ("grow", node.grow),
        ("radius", node.radius),
    ] {
        if let Some(value) = value {
            check(name, f64::from(value), 0.0)?;
        }
    }
    for (name, value, min) in [
        ("width", &node.width, 0.0),
        ("height", &node.height, 0.0),
        ("min_width", &node.min_width, 0.0),
        ("left", &node.left, -MAX_LENGTH),
        ("top", &node.top, -MAX_LENGTH),
        ("right", &node.right, -MAX_LENGTH),
        ("bottom", &node.bottom, -MAX_LENGTH),
    ] {
        if let Some(value) = value.as_ref().and_then(number) {
            check(name, value, min)?;
        }
    }
    let sides = match &node.padding {
        Some(Value::Array(sides)) => sides.as_slice(),
        Some(side) => std::slice::from_ref(side),
        None => &[],
    };
    for side in sides.iter().filter_map(number) {
        check("padding", side, 0.0)?;
    }
    for (name, value) in [("count", node.count), ("columns", node.columns)] {
        if value.is_some_and(|v| v > MAX_SLOTS) {
            return Err(format!(
                "`{name}` trop grand sur le nœud « {who} » ({MAX_SLOTS} au plus)"
            ));
        }
    }
    Ok(())
}

fn collect_ids(node: &Node, out: &mut Vec<String>) {
    if let Some(id) = &node.id {
        out.push(id.clone());
    }
    if let Some(c) = &node.control {
        collect_ids(c, out);
    }
    for c in &node.children {
        collect_ids(c, out);
    }
}

/// Couleur d'un `.seui` : `#rrggbb`, `#rrggbbaa`, jeton du thème, `jeton@opacité`.
///
/// # Errors
/// Message lisible qui liste les jetons.
pub fn parse_color(text: &str, theme: &Theme) -> Result<Color, String> {
    let (base, alpha) = match text.split_once('@') {
        Some((b, a)) => (
            b,
            Some(
                a.trim()
                    .parse::<f32>()
                    .map_err(|_| format!("opacité « {a} » invalide dans « {text} » (0 à 1)"))?,
            ),
        ),
        None => (text, None),
    };
    let base = base.trim();
    let mut color = if let Some(h) = base.strip_prefix('#') {
        let v = u32::from_str_radix(h, 16).map_err(|_| format!("couleur « {text} » invalide"))?;
        match h.len() {
            6 => hex(v, 1.0),
            8 => hex(v >> 8, (v & 0xff) as f32 / 255.0),
            _ => {
                return Err(format!(
                    "couleur « {text} » invalide : #rrggbb ou #rrggbbaa"
                ));
            }
        }
    } else {
        theme.token(base).ok_or_else(|| {
            format!(
                "couleur « {text} » inconnue : #rrggbb, #rrggbbaa ou un jeton ({})",
                Theme::TOKENS.join(", ")
            )
        })?
    };
    if let Some(a) = alpha {
        color[3] = a.clamp(0.0, 1.0);
    }
    Ok(color)
}

fn dim(v: Option<&Value>) -> Option<Dimension> {
    match v? {
        Value::Number(n) => n.as_f64().map(|f| length(f as f32)),
        Value::String(s) => {
            if s == "auto" {
                Some(auto())
            } else {
                s.trim_end_matches('%')
                    .trim()
                    .parse::<f32>()
                    .ok()
                    .map(|p| percent(p / 100.0))
            }
        }
        _ => None,
    }
}

fn px(v: Option<&Value>) -> Option<f32> {
    v?.as_f64().map(|f| f as f32)
}

fn lpa(v: Option<&Value>) -> LengthPercentageAuto {
    match v {
        Some(Value::Number(n)) => length(n.as_f64().unwrap_or(0.0) as f32),
        Some(Value::String(s)) if s.ends_with('%') => {
            percent(s.trim_end_matches('%').trim().parse::<f32>().unwrap_or(0.0) / 100.0)
        }
        _ => auto(),
    }
}

fn padding(v: Option<&Value>) -> taffy::Rect<LengthPercentage> {
    let f = |x: &Value| length(x.as_f64().unwrap_or(0.0) as f32);
    match v {
        Some(Value::Number(_)) => {
            let p = f(v.unwrap_or(&Value::Null));
            taffy::Rect {
                left: p,
                right: p,
                top: p,
                bottom: p,
            }
        }
        Some(Value::Array(a)) if a.len() == 2 => taffy::Rect {
            top: f(&a[0]),
            bottom: f(&a[0]),
            left: f(&a[1]),
            right: f(&a[1]),
        },
        Some(Value::Array(a)) if a.len() == 4 => taffy::Rect {
            top: f(&a[0]),
            right: f(&a[1]),
            bottom: f(&a[2]),
            left: f(&a[3]),
        },
        _ => taffy::Rect {
            left: length(0.0),
            right: length(0.0),
            top: length(0.0),
            bottom: length(0.0),
        },
    }
}

fn align(v: Option<&str>) -> Option<AlignItems> {
    Some(match v? {
        "start" => AlignItems::FLEX_START,
        "center" => AlignItems::CENTER,
        "end" => AlignItems::FLEX_END,
        _ => AlignItems::STRETCH,
    })
}

fn justify(v: Option<&str>) -> Option<JustifyContent> {
    Some(match v? {
        "center" => JustifyContent::CENTER,
        "end" => JustifyContent::FLEX_END,
        "between" => JustifyContent::SPACE_BETWEEN,
        "around" => JustifyContent::SPACE_AROUND,
        _ => JustifyContent::FLEX_START,
    })
}

impl Node {
    /// Style taffy du nœud (taille, flexbox, position).
    fn layout(&self) -> Style {
        let mut s = Style {
            flex_direction: if self.direction.as_deref() == Some("row") {
                FlexDirection::Row
            } else {
                FlexDirection::Column
            },
            ..Style::default()
        };
        if let Some(w) = dim(self.width.as_ref()) {
            s.size.width = w;
        }
        if let Some(h) = dim(self.height.as_ref()) {
            s.size.height = h;
        }
        if self.min_width.is_some() {
            s.min_size.width = lpa(self.min_width.as_ref());
        }
        if let Some(g) = self.grow {
            s.flex_grow = g;
        }
        if let Some(g) = self.gap {
            s.gap = Size {
                width: length(g),
                height: length(g),
            };
        }
        s.padding = padding(self.padding.as_ref());
        s.align_items = align(self.align.as_deref()).unwrap_or(AlignItems::NORMAL);
        s.justify_content = justify(self.justify.as_deref()).unwrap_or(JustifyContent::NORMAL);
        if self.flex_wrap {
            s.flex_wrap = FlexWrap::Wrap;
        }
        if self.absolute {
            s.position = Position::Absolute;
            s.inset = taffy::Rect {
                left: lpa(self.left.as_ref()),
                right: lpa(self.right.as_ref()),
                top: lpa(self.top.as_ref()),
                bottom: lpa(self.bottom.as_ref()),
            };
        }
        s
    }
}

/// Liaisons ECS d'un écran construit : widget → chemin (`Joueur.Data.health`) et maximum lié.
#[derive(Debug, Clone, Default)]
pub struct Bindings {
    /// (widget, valeur liée, maximum lié).
    pub entries: Vec<(WidgetId, String, Option<String>)>,
    /// Textes à trous : la valeur liée remplace `{}` (« Pains : {} »).
    pub templates: HashMap<WidgetId, String>,
    /// Débuts de zone rouge liés (cadrans).
    pub reds: Vec<(WidgetId, String)>,
    /// Nœuds montrés sous condition.
    pub conditions: Vec<(WidgetId, Condition)>,
    /// Cartes à remplir avec le monde.
    pub maps: Vec<(WidgetId, MapSource)>,
}

/// Ce qu'une carte montre du monde.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MapSource {
    /// Entité suivie, par son nom ; `None` : le joueur, sinon la caméra.
    pub follow: Option<String>,
    /// Tourne avec l'entité suivie ; `None` : oui dans un monde 3D.
    pub rotate: Option<bool>,
}

/// Construit un écran dans `ui` (vidé d'abord). `stored` donne les valeurs mémorisées par identifiant ;
/// `translate` traduit les textes écrits `@clé` (`@menu.play`).
///
/// # Errors
/// [`UiError::Screen`] si une couleur est invalide.
pub fn build_screen(
    ui: &mut Ui,
    doc: &ScreenDoc,
    stored: &dyn Fn(&str) -> Option<UiValue>,
    translate: &dyn Fn(&str) -> Option<String>,
) -> Result<Bindings, UiError> {
    ui.clear();
    let theme = ui.theme().clone();
    let mut b = Builder {
        ui,
        theme,
        stored,
        translate,
        bindings: Bindings::default(),
        origin: doc.name.clone(),
    };
    let root = b.ui.root();
    let mut top = doc.root.clone();
    if top.width.is_none() {
        top.width = Some(Value::String("100%".into()));
    }
    if top.height.is_none() {
        top.height = Some(Value::String("100%".into()));
    }
    b.node(root, &top)?;
    let focus = doc
        .focus
        .as_deref()
        .and_then(|k| b.ui.find(k))
        .or_else(|| b.ui.focusables().first().copied());
    // Un affichage de jeu n'a pas de bouton choisi d'avance : le clavier reste au jeu.
    b.ui.set_focus(focus.filter(|_| !doc.hud));
    Ok(b.bindings)
}

struct Builder<'a> {
    ui: &'a mut Ui,
    theme: Theme,
    stored: &'a dyn Fn(&str) -> Option<UiValue>,
    translate: &'a dyn Fn(&str) -> Option<String>,
    bindings: Bindings,
    origin: String,
}

impl Builder<'_> {
    fn color(&self, c: Option<&String>, default: Color) -> Result<Color, UiError> {
        c.map_or(Ok(default), |c| {
            parse_color(c, &self.theme).map_err(|reason| UiError::Screen {
                path: self.origin.clone(),
                reason,
            })
        })
    }

    /// Texte `@clé` traduit dans la langue du jeu ; une clé inconnue reste visible à l'écran.
    fn translated(&self, text: Option<&String>) -> Option<String> {
        text.map(|t| {
            t.strip_prefix('@')
                .and_then(|key| (self.translate)(key))
                .unwrap_or_else(|| t.clone())
        })
    }

    /// Dimensions en pourcentage et position absolue d'une barre ou d'une image, dont la taille
    /// est sinon un nombre.
    fn percent_size(&mut self, w: WidgetId, node: &Node) {
        let mut layout = self.ui.layout_of(w);
        let own = node.layout();
        if matches!(node.width, Some(Value::String(_))) {
            layout.size.width = own.size.width;
            layout.flex_grow = 0.0;
        }
        if matches!(node.height, Some(Value::String(_))) {
            layout.size.height = own.size.height;
        }
        if node.absolute {
            layout.position = own.position;
            layout.inset = own.inset;
        }
        self.ui.set_layout(w, layout);
    }

    fn keyed(&mut self, w: WidgetId, node: &Node) {
        if let Some(alt) = self.translated(node.alt.as_ref()) {
            self.ui.set_alt(w, alt);
        }
        if let Some(id) = &node.id {
            self.ui.set_key(w, id.clone());
            if let Some(v) = (self.stored)(id) {
                let _ = self.ui.set_value(w, v);
            }
        }
        if let Some(bind) = &node.bind {
            self.bindings
                .entries
                .push((w, bind.clone(), node.bind_max.clone()));
            if let Some(text) = self.translated(node.text.as_ref())
                && text.contains("{}")
            {
                self.bindings.templates.insert(w, text);
            }
        }
    }

    fn node(&mut self, parent: WidgetId, node: &Node) -> Result<WidgetId, UiError> {
        let w = self.build(parent, node)?;
        if let Some(text) = &node.visible_if {
            let condition = Condition::parse(text).map_err(|reason| UiError::Screen {
                path: self.origin.clone(),
                reason,
            })?;
            self.bindings.conditions.push((w, condition));
        }
        Ok(w)
    }

    #[allow(clippy::too_many_lines)]
    fn build(&mut self, parent: WidgetId, node: &Node) -> Result<WidgetId, UiError> {
        let t = self.theme.clone();
        let text = self.translated(node.text.as_ref()).unwrap_or_default();
        let w = match node.kind {
            NodeType::Panel => {
                let mut style = PanelStyle::plain(node.layout());
                style.background = node
                    .background
                    .as_ref()
                    .map(|c| self.color(Some(c), t.panel))
                    .transpose()?;
                style.radius = node.radius.unwrap_or(0.0);
                if let Some(b) = &node.border {
                    style.border = Some((1.0, self.color(Some(b), t.border)?));
                }
                let p = self.ui.panel(parent, style);
                for child in &node.children {
                    self.node(p, child)?;
                }
                p
            }
            NodeType::Text => {
                let mut style = TextStyle::new(node.size.unwrap_or(15.0))
                    .color(self.color(node.color.as_ref(), t.text)?);
                style.wrap = node.wrap;
                style.rich = node.rich;
                let w = self.ui.text(parent, text, style);
                if node.wrap {
                    self.ui.set_layout(w, node.layout());
                }
                w
            }
            NodeType::Button => {
                let mut style = ButtonStyle::forge(&t);
                match node.variant.as_deref() {
                    Some("primary") => style = ButtonStyle::forge_primary(&t),
                    Some("ghost") => {
                        style.background = [0.0; 4];
                        style.border_color = [0.0; 4];
                    }
                    Some("tab") => {
                        style.background = if node.active { t.accent } else { [0.0; 4] };
                        style.text_color = if node.active {
                            t.on_accent
                        } else {
                            t.text_muted
                        };
                        style.border_color = style.background;
                        style.radius = 12.0;
                    }
                    Some("danger") => {
                        style.text_color = t.error;
                        style.border_color = t.error;
                    }
                    _ => {}
                }
                if let Some(size) = node.size {
                    style.text_size = size;
                    style.padding.1 = (size * 0.8).max(6.0);
                }
                if [&node.justify, &node.align]
                    .iter()
                    .any(|v| v.as_deref() == Some("center"))
                {
                    style.align_left = false;
                }
                let b = self.ui.button(parent, text, style);
                let mut layout = self.ui.layout_of(b);
                let extra = node.layout();
                if node.width.is_some() {
                    layout.size.width = extra.size.width;
                }
                if node.height.is_some() {
                    layout.size.height = extra.size.height;
                }
                if node.grow.is_some() {
                    layout.flex_grow = extra.flex_grow;
                }
                if node.absolute {
                    layout.position = extra.position;
                    layout.inset = extra.inset;
                }
                self.ui.set_layout(b, layout);
                self.ui.set_button_extra(
                    b,
                    node.action.clone(),
                    self.translated(node.hint.as_ref()),
                );
                b
            }
            NodeType::Toggle => {
                let on = node
                    .value
                    .as_ref()
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                self.ui.toggle(parent, on)
            }
            NodeType::Slider => {
                let min = node.min.unwrap_or(0.0);
                let max = node.max.unwrap_or(100.0);
                let v = node.value.as_ref().and_then(Value::as_f64).unwrap_or(min);
                self.ui.slider(
                    parent,
                    v,
                    (min, max, node.step.unwrap_or(1.0)),
                    node.suffix.clone().unwrap_or_default(),
                )
            }
            NodeType::Choice => {
                let index = match &node.value {
                    Some(Value::String(s)) => node.options.iter().position(|o| o == s).unwrap_or(0),
                    Some(Value::Number(n)) => n.as_u64().unwrap_or(0) as usize,
                    _ => 0,
                };
                self.ui.choice(parent, node.options.clone(), index)
            }
            NodeType::Input => {
                let value = node.value.as_ref().and_then(Value::as_str).unwrap_or("");
                let max = node
                    .max
                    .map_or(crate::DEFAULT_MAX_CHARS, |m| m.max(1.0) as usize);
                let size = node.size.unwrap_or(15.0);
                let w = self
                    .ui
                    .input(parent, LineEditor::new(value, max), text, size);
                self.ui.set_input_action(w, node.action.clone());
                w
            }
            NodeType::Minimap | NodeType::Map => {
                let mini = node.kind == NodeType::Minimap;
                let round = match node.shape.as_deref() {
                    None => mini,
                    Some("round") => true,
                    Some("square") => false,
                    Some(other) => {
                        return Err(UiError::Screen {
                            path: self.origin.clone(),
                            reason: format!(
                                "cadre de carte « {other} » inconnu ; cadres : round, square"
                            ),
                        });
                    }
                };
                let range = node.value.as_ref().and_then(Value::as_f64);
                let side = if mini { MINIMAP_SIZE } else { 0.0 };
                let size = glam::Vec2::new(
                    px(node.width.as_ref()).unwrap_or(side),
                    px(node.height.as_ref()).unwrap_or(side),
                );
                let look = MapLook {
                    round,
                    labels: !mini,
                };
                let default = if mini { MINIMAP_RANGE } else { 0.0 };
                let w = self.ui.map(parent, range.unwrap_or(default), look, size);
                self.bindings.maps.push((
                    w,
                    MapSource {
                        follow: node.follow.clone(),
                        rotate: node.rotate.or((!mini).then_some(false)),
                    },
                ));
                w
            }
            NodeType::Bar => {
                let color = self.color(node.color.as_ref(), t.accent)?;
                let width = px(node.width.as_ref()).unwrap_or(0.0);
                let height = px(node.height.as_ref()).unwrap_or(10.0);
                let v = node.value.as_ref().and_then(Value::as_f64).unwrap_or(0.0);
                let bar = self.ui.value_bar(
                    parent,
                    v,
                    node.max.unwrap_or(100.0),
                    color,
                    glam::Vec2::new(width, height),
                    node.hint.as_deref() == Some("value"),
                );
                self.percent_size(bar, node);
                bar
            }
            NodeType::Gauge => {
                let color = self.color(node.color.as_ref(), t.accent)?;
                let look = GaugeLook {
                    start: node.start.unwrap_or(-135.0),
                    sweep: node.sweep.unwrap_or(270.0),
                    thickness: node.thickness.unwrap_or(10.0),
                    color,
                    track: self.color(node.background.as_ref(), hex(0xff_ff_ff, 0.18))?,
                    step: node.step.unwrap_or(0.0),
                    unit: node.unit.unwrap_or(0.0),
                    red: node.red,
                    needle: node.needle,
                };
                let side = px(node.width.as_ref()).or(px(node.height.as_ref()));
                let value = node.value.as_ref().and_then(Value::as_f64).unwrap_or(0.0);
                let max = node.max.unwrap_or(100.0);
                let side = side.unwrap_or(GAUGE_SIZE);
                let w = self.ui.gauge(parent, (value, max), look, side);
                if let Some(path) = &node.bind_red {
                    self.bindings.reds.push((w, path.clone()));
                }
                w
            }
            NodeType::Slot => {
                let color = self.color(node.color.as_ref(), t.accent)?;
                let s = self.ui.slot(
                    parent,
                    node.item.clone().unwrap_or_default(),
                    node.qty.unwrap_or(1),
                    color,
                    node.size.unwrap_or(56.0),
                );
                if let Some(h) = &node.hint {
                    self.ui.set_slot_label(s, h.clone());
                }
                if node.active {
                    self.ui.set_slot_selected(s, true);
                }
                s
            }
            NodeType::Slots => {
                let size = node.size.unwrap_or(56.0);
                let gap = node.gap.unwrap_or(8.0);
                let columns = node.columns.unwrap_or(6).max(1);
                let count = node.count.unwrap_or(node.items.len()).max(node.items.len());
                let mut layout = node.layout();
                layout.flex_direction = FlexDirection::Row;
                layout.flex_wrap = FlexWrap::Wrap;
                layout.gap = Size {
                    width: length(gap),
                    height: length(gap),
                };
                layout.size.width = length(columns as f32 * size + (columns - 1) as f32 * gap);
                let grid = self.ui.panel(parent, PanelStyle::plain(layout));
                let prefix = node.id.clone().unwrap_or_else(|| "slots".into());
                for i in 0..count {
                    let (item, qty, color) = match node.items.get(i) {
                        Some(Value::Array(a)) => (
                            a.first().and_then(Value::as_str).unwrap_or("").to_owned(),
                            a.get(1).and_then(Value::as_u64).unwrap_or(1) as u32,
                            a.get(2)
                                .and_then(Value::as_str)
                                .map(|c| self.color(Some(&c.to_owned()), t.accent))
                                .transpose()?
                                .unwrap_or(t.accent),
                        ),
                        _ => (String::new(), 0, t.accent),
                    };
                    let s = self.ui.slot(grid, item, qty, color, size);
                    let key = format!("{prefix}.{i}");
                    self.ui.set_key(s, key.clone());
                    if let Some(v) = (self.stored)(&key) {
                        let _ = self.ui.set_value(s, v);
                    }
                }
                return Ok(grid);
            }
            NodeType::Image => {
                let size = glam::Vec2::new(
                    node.width.as_ref().and_then(Value::as_f64).unwrap_or(64.0) as f32,
                    node.height.as_ref().and_then(Value::as_f64).unwrap_or(64.0) as f32,
                );
                let path = node.path.clone().unwrap_or_default();
                let image = self.ui.image(parent, path, size);
                self.ui.set_fit(image, node.fit.unwrap_or_default());
                self.percent_size(image, node);
                image
            }
            NodeType::Setting => {
                let mut layout = Style {
                    flex_direction: FlexDirection::Row,
                    align_items: AlignItems::CENTER,
                    min_size: Size {
                        width: auto(),
                        height: length(44.0),
                    },
                    padding: taffy::Rect {
                        left: length(14.0),
                        right: length(14.0),
                        top: length(0.0),
                        bottom: length(0.0),
                    },
                    gap: Size {
                        width: length(16.0),
                        height: length(0.0),
                    },
                    ..Style::default()
                };
                layout.size.width = percent(1.0);
                let row = self
                    .ui
                    .panel(parent, PanelStyle::plain(layout).rounded(10.0));
                let label_w = node.width.as_ref().and_then(Value::as_f64).unwrap_or(240.0) as f32;
                let label_box = self.ui.panel(
                    row,
                    PanelStyle::plain(Style {
                        size: Size {
                            width: length(label_w),
                            height: auto(),
                        },
                        flex_shrink: 0.0,
                        ..Style::default()
                    }),
                );
                self.ui.text(
                    label_box,
                    text,
                    TextStyle::new(node.size.unwrap_or(15.0)).color(t.text),
                );
                let control_box = self.ui.panel(
                    row,
                    PanelStyle::plain(Style {
                        flex_grow: 1.0,
                        flex_direction: FlexDirection::Row,
                        align_items: AlignItems::CENTER,
                        ..Style::default()
                    }),
                );
                if let Some(control) = &node.control {
                    let c = self.node(control_box, control)?;
                    self.ui.highlight_row(row, c);
                }
                return Ok(row);
            }
            NodeType::Hints => {
                let mut layout = node.layout();
                layout.flex_direction = FlexDirection::Row;
                layout.align_items = AlignItems::CENTER;
                layout.gap = Size {
                    width: length(node.gap.unwrap_or(20.0)),
                    height: length(0.0),
                };
                // Sur un fond à elles : le jeu, clair ou sombre, se voit derrière.
                if node.padding.is_none() {
                    layout.padding = taffy::Rect {
                        left: length(12.0),
                        right: length(12.0),
                        top: length(6.0),
                        bottom: length(6.0),
                    };
                }
                let mut back = t.panel_header;
                back[3] = 1.0;
                let row = self.ui.panel(
                    parent,
                    PanelStyle::plain(layout).with_fill(back).rounded(12.0),
                );
                for item in &node.items {
                    let Some(pair) = item.as_array() else {
                        continue;
                    };
                    let key = pair.first().and_then(Value::as_str).unwrap_or("");
                    let label = pair.get(1).and_then(Value::as_str).unwrap_or("");
                    let group = self.ui.panel(
                        row,
                        PanelStyle::plain(Style {
                            flex_direction: FlexDirection::Row,
                            align_items: AlignItems::CENTER,
                            gap: Size {
                                width: length(8.0),
                                height: length(0.0),
                            },
                            ..Style::default()
                        }),
                    );
                    let badge_color = match key {
                        "A" => t.ok,
                        "B" => t.error,
                        "X" => t.info,
                        "Y" => t.warn,
                        _ => t.text,
                    };
                    let badge = self.ui.panel(
                        group,
                        PanelStyle::plain(Style {
                            min_size: Size {
                                width: length(22.0),
                                height: length(22.0),
                            },
                            padding: taffy::Rect {
                                left: length(6.0),
                                right: length(6.0),
                                top: length(2.0),
                                bottom: length(2.0),
                            },
                            justify_content: JustifyContent::CENTER,
                            align_items: AlignItems::CENTER,
                            ..Style::default()
                        })
                        .with_fill(t.panel_header)
                        .rounded(11.0)
                        .bordered(1.0, hex(0x4a_4c_53, 1.0)),
                    );
                    self.ui
                        .text(badge, key, TextStyle::new(12.0).color(badge_color));
                    self.ui
                        .text(group, label, TextStyle::new(13.0).color(t.text_muted));
                }
                return Ok(row);
            }
            NodeType::Radial => {
                let item_size = node.size.unwrap_or(104.0);
                let radius = node.max.unwrap_or(190.0) as f32;
                let extent = 2.0 * radius + item_size;
                let mut layout = node.layout();
                layout.size = Size {
                    width: length(extent),
                    height: length(extent),
                };
                let ring = self.ui.panel(parent, PanelStyle::plain(layout));
                let n = node.items.len().max(1);
                let prefix = node.id.clone().unwrap_or_else(|| "radial".into());
                for (i, item) in node.items.iter().enumerate() {
                    let label = item
                        .get("label")
                        .and_then(Value::as_str)
                        .unwrap_or("?")
                        .to_owned();
                    let action = item
                        .get("action")
                        .and_then(Value::as_str)
                        .map(str::to_owned);
                    let a =
                        -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::TAU / n as f32;
                    let cx = extent * 0.5 + radius * a.cos();
                    let cy = extent * 0.5 + radius * a.sin();
                    let mut style = ButtonStyle::forge(&t);
                    style.radius = item_size * 0.5;
                    style.align_left = false;
                    style.text_size = 14.0;
                    style.padding = (4.0, 4.0);
                    let b = self.ui.button(ring, label, style);
                    self.ui.set_layout(
                        b,
                        Style {
                            position: Position::Absolute,
                            inset: taffy::Rect {
                                left: length(cx - item_size * 0.5),
                                top: length(cy - item_size * 0.5),
                                right: auto(),
                                bottom: auto(),
                            },
                            size: Size {
                                width: length(item_size),
                                height: length(item_size),
                            },
                            ..Style::default()
                        },
                    );
                    self.ui.set_button_extra(b, action, None);
                    let key = item
                        .get("id")
                        .and_then(Value::as_str)
                        .map_or_else(|| format!("{prefix}.{i}"), str::to_owned);
                    self.ui.set_key(b, key);
                }
                return Ok(ring);
            }
        };
        if !matches!(node.kind, NodeType::Panel | NodeType::Button) {
            let extra = node.layout();
            let mut layout = self.ui.layout_of(w);
            if node.absolute {
                layout.position = extra.position;
                layout.inset = extra.inset;
            }
            if node.grow.is_some() {
                layout.flex_grow = extra.flex_grow;
            }
            if node.kind != NodeType::Bar {
                if node.width.is_some() {
                    layout.size.width = extra.size.width;
                }
                if node.height.is_some() && node.kind != NodeType::Image {
                    layout.size.height = extra.size.height;
                    layout.max_size.height = px(node.height.as_ref()).map_or_else(auto, length);
                }
            }
            self.ui.set_layout(w, layout);
        }
        self.keyed(w, node);
        Ok(w)
    }
}

/// Champ d'un composant lu en suivant `path` ; un nombre désigne la case d'une liste
/// (`standings.0`).
#[must_use]
pub fn field_at<'a>(
    value: &'a Value,
    path: impl IntoIterator<Item = &'a str>,
) -> Option<&'a Value> {
    path.into_iter()
        .try_fold(value, |value, field| match field.parse::<usize>() {
            Ok(index) if value.is_array() => value.get(index),
            _ => value.get(field),
        })
}
