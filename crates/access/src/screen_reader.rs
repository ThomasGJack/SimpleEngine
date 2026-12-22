//! Ce que le lecteur d'écran du système reçoit : l'arbre des écrans ouverts et des textes du
//! jeu, au format AccessKit (Narrateur, NVDA et JAWS sous Windows, VoiceOver, Orca).
//!
//! Tout est calculé sans fenêtre, donc vérifiable par un test : le client transmet l'arbre au
//! système et rend au jeu les actions demandées par le lecteur.

use std::collections::{BTreeMap, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};

use accesskit::{
    Action, ActionData, ActionRequest, Live, Node, NodeId, Rect, Role, Toggled, TreeId, TreeInfo,
    TreeUpdate,
};
use bevy_ecs::prelude::Resource;
use se_ui::{AccessNode, AccessRole, Ui, WidgetId};

/// Un sous-titre d'écran est au moins de cette taille.
const SUBTITLE_SIZE: f32 = 20.0;

const ROOT: NodeId = NodeId(1);
const HUD: NodeId = NodeId(2);

/// Un texte du jeu qui change plus souvent (chrono, position) n'est pas dit tout seul (s).
const CALM_SECS: f32 = 1.5;
/// Changements rapprochés tolérés avant de se taire.
const CHATTER: u32 = 2;

/// Demande du lecteur d'écran, à exécuter sur l'écran du dessus.
#[derive(Debug, Clone, PartialEq)]
pub enum ReaderAction {
    /// Aller sur un élément.
    Focus(u64),
    /// L'activer (bouton, interrupteur).
    Press(u64),
    /// Valeur suivante.
    Increase(u64),
    /// Valeur précédente.
    Decrease(u64),
    /// Donner une valeur à un curseur.
    Set(u64, f64),
}

impl ReaderAction {
    /// Élément visé.
    #[must_use]
    pub fn node(&self) -> u64 {
        match self {
            Self::Focus(n)
            | Self::Press(n)
            | Self::Increase(n)
            | Self::Decrease(n)
            | Self::Set(n, _) => *n,
        }
    }

    /// Traduit une demande AccessKit ; `None` si elle ne concerne pas un jeu.
    #[must_use]
    pub fn from_request(request: &ActionRequest) -> Option<Self> {
        let node = request.target_node.0;
        Some(match (&request.action, &request.data) {
            (Action::Focus, _) => Self::Focus(node),
            (Action::Click, _) => Self::Press(node),
            (Action::Increment, _) => Self::Increase(node),
            (Action::Decrement, _) => Self::Decrease(node),
            (Action::SetValue, Some(ActionData::NumericValue(v))) => Self::Set(node, *v),
            _ => return None,
        })
    }
}

/// Demandes en attente (ressource du monde, vidée par l'interface du jeu à chaque image).
#[derive(Resource, Debug, Clone, Default)]
pub struct ReaderActions(pub Vec<ReaderAction>);

/// Textes du jeu (`UiLabel`, sous-titres) : lesquels dire dès qu'ils changent.
#[derive(Debug, Clone, Default)]
pub struct SpokenHud {
    lines: BTreeMap<usize, Line>,
}

#[derive(Debug, Clone, Default)]
struct Line {
    text: String,
    since: f32,
    quick: u32,
}

impl SpokenHud {
    /// Textes affichés cette image, dans l'ordre ; `dt` secondes après la précédente. Renvoie
    /// chaque texte et s'il faut le dire : un chrono qui change sans cesse reste lisible à la
    /// demande, mais ne couvre pas le reste.
    pub fn update(&mut self, texts: &[String], dt: f32) -> Vec<(String, bool)> {
        self.lines.retain(|i, _| *i < texts.len());
        texts
            .iter()
            .enumerate()
            .map(|(i, text)| {
                let line = self.lines.entry(i).or_default();
                line.since += dt;
                if line.text != *text {
                    line.quick = if line.since < CALM_SECS {
                        line.quick + 1
                    } else {
                        0
                    };
                    line.since = 0.0;
                    line.text.clone_from(text);
                }
                (text.clone(), line.quick <= CHATTER)
            })
            .collect()
    }
}

/// Ce qui est à l'écran.
#[derive(Clone, Default)]
pub struct ReaderView<'a> {
    /// Nom du jeu.
    pub game: &'a str,
    /// Langue des textes (« fr »).
    pub language: Option<&'a str>,
    /// Écran du dessus : son nom et son contenu.
    pub screen: Option<(&'a str, &'a Ui)>,
    /// Textes du jeu et s'il faut les dire quand ils changent.
    pub hud: &'a [(String, bool)],
    /// Pixels par unité virtuelle.
    pub scale: f32,
}

/// Numéro stable d'un élément : le même d'une image à l'autre tant que l'écran est ouvert, même
/// reconstruit (changement de langue, taille du texte).
fn numbers(screen: &str, nodes: &[AccessNode]) -> Vec<u64> {
    let mut seen: HashMap<u64, u32> = HashMap::new();
    nodes
        .iter()
        .map(|n| {
            let mut h = DefaultHasher::new();
            screen.hash(&mut h);
            match &n.key {
                Some(key) => key.hash(&mut h),
                None => n.role.hash(&mut h),
            }
            let base = h.finish();
            let rank = seen.entry(base).or_default();
            *rank += 1;
            (base, *rank).hash(&mut h);
            // Les petits numéros sont ceux de la fenêtre.
            h.finish() | 1 << 63
        })
        .collect()
}

/// Widget désigné par une demande du lecteur d'écran, s'il est encore là.
#[must_use]
pub fn widget_of(screen: &str, ui: &Ui, node: u64) -> Option<AccessNode> {
    let nodes = ui.access_nodes();
    let at = numbers(screen, &nodes).iter().position(|n| *n == node)?;
    nodes.into_iter().nth(at)
}

/// Titre d'un écran : ses deux plus grands textes (« Options, Audio »), sinon son nom.
#[must_use]
pub fn screen_title(name: &str, ui: &Ui, nodes: &[AccessNode]) -> String {
    let size = |n: &AccessNode| ui.text_size(n.id).unwrap_or(0.0);
    let mut texts: Vec<&AccessNode> = nodes
        .iter()
        .filter(|n| n.role == AccessRole::Text)
        .collect();
    // Tri stable : à taille égale, le premier lu.
    texts.sort_by(|a, b| size(b).total_cmp(&size(a)));
    let titles: Vec<&str> = texts
        .iter()
        .take(2)
        .enumerate()
        .filter(|(i, n)| *i == 0 || size(n) >= SUBTITLE_SIZE)
        .map(|(_, n)| n.name.as_str())
        .collect();
    if titles.is_empty() {
        name.to_owned()
    } else {
        titles.join(", ")
    }
}

fn node_of(n: &AccessNode, scale: f32) -> Node {
    let mut node = Node::new(match n.role {
        AccessRole::Text => Role::Label,
        AccessRole::Image | AccessRole::Map => Role::Image,
        AccessRole::Button | AccessRole::Slot => Role::Button,
        AccessRole::Toggle => Role::Switch,
        AccessRole::Slider => Role::Slider,
        AccessRole::Choice => Role::ComboBox,
        AccessRole::Input => Role::TextInput,
        AccessRole::Progress => Role::ProgressIndicator,
    });
    // Un texte est sa propre valeur ; un contrôle a un nom puis une valeur.
    if n.role == AccessRole::Text {
        node.set_value(n.name.as_str());
    } else {
        node.set_label(n.name.as_str());
        if !n.value.is_empty() {
            node.set_value(n.value.as_str());
        }
    }
    if let Some(on) = n.on {
        node.set_toggled(if on { Toggled::True } else { Toggled::False });
    }
    if let Some([value, min, max, step]) = n.number {
        node.set_numeric_value(value);
        node.set_min_numeric_value(min);
        node.set_max_numeric_value(max);
        if step > 0.0 {
            node.set_numeric_value_step(step);
        }
    }
    let r = n.rect;
    node.set_bounds(Rect {
        x0: f64::from(r.x * scale),
        y0: f64::from(r.y * scale),
        x1: f64::from((r.x + r.w) * scale),
        y1: f64::from((r.y + r.h) * scale),
    });
    if n.focusable {
        node.add_action(Action::Focus);
        match n.role {
            AccessRole::Slider => {
                node.add_action(Action::Increment);
                node.add_action(Action::Decrement);
                node.add_action(Action::SetValue);
            }
            AccessRole::Choice => {
                node.add_action(Action::Increment);
                node.add_action(Action::Decrement);
            }
            _ => node.add_action(Action::Click),
        }
    }
    node
}

/// Arbre complet à donner au système.
#[must_use]
pub fn tree(view: &ReaderView<'_>) -> TreeUpdate {
    let mut nodes = Vec::new();
    let mut root = Node::new(Role::Window);
    root.set_label(view.game);
    if let Some(language) = view.language {
        root.set_language(language);
    }
    let mut focus = ROOT;
    let mut children = Vec::new();
    if let Some((name, ui)) = view.screen {
        let items = ui.access_nodes();
        let ids = numbers(name, &items);
        let menu = items.iter().any(|n| n.focusable);
        let mut h = DefaultHasher::new();
        ("screen", name).hash(&mut h);
        let id = NodeId(h.finish() | 1 << 63);
        // Un menu s'annonce à l'ouverture ; un affichage de jeu se consulte.
        let mut screen = Node::new(if menu { Role::Dialog } else { Role::Group });
        screen.set_label(screen_title(name, ui, &items));
        screen.set_children(ids.iter().map(|i| NodeId(*i)).collect::<Vec<_>>());
        for (n, i) in items.iter().zip(&ids) {
            if n.focused {
                focus = NodeId(*i);
            }
            nodes.push((NodeId(*i), node_of(n, view.scale)));
        }
        if menu && focus == ROOT {
            focus = id;
        }
        nodes.push((id, screen));
        children.push(id);
    }
    if !view.hud.is_empty() {
        let mut hud = Node::new(Role::Group);
        let mut lines = Vec::new();
        for (i, (text, say)) in view.hud.iter().enumerate() {
            let mut line = Node::new(Role::Label);
            line.set_value(text.as_str());
            line.set_live(if *say { Live::Polite } else { Live::Off });
            let id = NodeId(100 + i as u64);
            lines.push(id);
            nodes.push((id, line));
        }
        hud.set_children(lines);
        nodes.push((HUD, hud));
        children.push(HUD);
    }
    root.set_children(children);
    nodes.push((ROOT, root));
    TreeUpdate {
        nodes,
        tree: Some(TreeInfo::new(ROOT)),
        tree_id: TreeId::ROOT,
        focus,
    }
}

/// Ce qu'entend un joueur aveugle, sans lecteur d'écran sous la main : le titre de l'écran,
/// l'élément qui a le focus, puis le reste dans l'ordre de lecture.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct ScreenSpeech {
    /// Écran.
    pub screen: String,
    /// Titre dit à l'ouverture.
    pub title: String,
    /// Élément qui a le focus.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub focus: Option<String>,
    /// Tout ce qui se lit, dans l'ordre.
    pub lines: Vec<String>,
    /// Contrôles que rien ne nomme : à corriger.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unnamed: Vec<String>,
}

/// Lit un écran.
#[must_use]
pub fn speech(name: &str, ui: &Ui) -> ScreenSpeech {
    let nodes = ui.access_nodes();
    ScreenSpeech {
        screen: name.to_owned(),
        title: screen_title(name, ui, &nodes),
        focus: nodes.iter().find(|n| n.focused).map(AccessNode::speech),
        unnamed: nodes
            .iter()
            .filter(|n| n.focusable && n.name.trim().is_empty())
            .map(|n| n.key.clone().unwrap_or_else(|| format!("{:?}", n.role)))
            .collect(),
        lines: nodes.iter().map(AccessNode::speech).collect(),
    }
}

/// Widget à qui donner le focus avant d'exécuter `action`.
#[must_use]
pub fn target(screen: &str, ui: &Ui, action: &ReaderAction) -> Option<(WidgetId, Option<String>)> {
    widget_of(screen, ui, action.node())
        .filter(|n| n.focusable)
        .map(|n| (n.id, n.key))
}

#[cfg(test)]
mod tests {
    use se_ui::{Font, Theme, UiFlow};

    use super::*;

    fn options() -> UiFlow {
        let font = Font::for_project(std::path::Path::new("absent")).unwrap();
        let mut flow = UiFlow::new("absent", font, Theme::forge_doux()).unwrap();
        flow.open("options.accessibility").unwrap();
        flow.frame(&se_ui::UiInput::default(), glam::Vec2::new(1280.0, 720.0))
            .unwrap();
        flow
    }

    fn view(flow: &UiFlow) -> TreeUpdate {
        tree(&ReaderView {
            game: "Jeu",
            screen: flow.current().zip(flow.top()),
            scale: 2.0,
            ..ReaderView::default()
        })
    }

    #[test]
    fn the_tree_is_complete_and_the_focus_is_named() {
        let flow = options();
        let tree = view(&flow);
        let node = |id: NodeId| tree.nodes.iter().find(|(i, _)| *i == id).map(|(_, n)| n);
        // Chaque enfant annoncé existe, et aucun numéro n'est donné deux fois.
        for (_, n) in &tree.nodes {
            for child in n.children() {
                assert!(node(*child).is_some());
            }
        }
        let mut ids: Vec<u64> = tree.nodes.iter().map(|(i, _)| i.0).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), tree.nodes.len());
        let focus = node(tree.focus).unwrap();
        assert_eq!(focus.role(), Role::Slider);
        assert_eq!(focus.label(), Some("Taille du texte"));
        assert_eq!(focus.numeric_value(), Some(100.0));
    }

    #[test]
    fn a_request_finds_its_control_even_after_a_rebuild() {
        let mut flow = options();
        let node = view(&flow)
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some("Contraste élevé"))
            .unwrap()
            .0;
        flow.set_theme(Theme::forge_doux()).unwrap();
        let ui = flow.top().unwrap();
        let (_, key) = target("options.accessibility", ui, &ReaderAction::Press(node.0)).unwrap();
        assert_eq!(key.as_deref(), Some("options.accessibility.contrast"));
    }

    #[test]
    fn a_timer_does_not_cover_an_objective() {
        let mut hud = SpokenHud::default();
        let mut last = Vec::new();
        for second in 0..10 {
            let objective = if second < 5 {
                "Trouve la clé"
            } else {
                "Ouvre la porte"
            };
            last = hud.update(&[format!("0:{second:02}"), objective.to_owned()], 1.0);
        }
        assert!(!last[0].1, "chrono");
        assert!(last[1].1, "objectif");
    }

    #[test]
    fn every_option_of_the_engine_is_named() {
        let mut flow = options();
        for screen in [
            "options.accessibility",
            "options.assist",
            "options.audio",
            "options.graphics",
            "options.controls",
        ] {
            flow.reset(screen).unwrap();
            let said = speech(screen, flow.top().unwrap());
            assert_eq!(said.unnamed, Vec::<String>::new(), "{screen}");
            assert!(said.focus.is_some(), "{screen}");
            assert!(said.title.starts_with("Options, "), "{}", said.title);
        }
    }
}
