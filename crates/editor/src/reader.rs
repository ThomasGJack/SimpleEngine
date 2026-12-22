//! Lecteur d'écran dans l'éditeur (phase 165).
//!
//! egui décrit déjà ses panneaux à AccessKit ; il manquait le lien avec la fenêtre. Le système
//! prévient quand un lecteur (Narrateur, NVDA, VoiceOver, Orca) est allumé : rien n'est calculé
//! avant.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use egui::accesskit::{
    ActionHandler, ActionRequest, ActivationHandler, DeactivationHandler, Node, NodeId, Role,
    TreeUpdate,
};
use egui_winit::accesskit_winit::Adapter;
use winit::event_loop::ActiveEventLoop;
use winit::window::Window;

/// Champs et symboles que rien ne nomme : ils prennent le nom du texte qui les précède, comme
/// l'œil le fait. Un champ vide dit d'abord son texte d'exemple, une croix dit ce qu'elle retire.
/// Vaut pour tous les panneaux, présents et à venir.
pub fn name_controls(update: &mut TreeUpdate) {
    let index: HashMap<NodeId, usize> = update
        .nodes
        .iter()
        .enumerate()
        .map(|(i, (id, _))| (*id, i))
        .collect();
    let Some(root) = update.tree.as_ref().map(|t| t.root) else {
        return;
    };
    let mut order = Vec::new();
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        let Some(i) = index.get(&id) else { continue };
        order.push(*i);
        stack.extend(update.nodes[*i].1.children().iter().rev());
    }
    let mut before: Option<String> = None;
    for i in order {
        let node = &update.nodes[i].1;
        let label = node.label().filter(|t| readable(t)).map(str::to_owned);
        let name = match node.role() {
            Role::Label => {
                let text = node.value().filter(|t| readable(t)).map(str::to_owned);
                before = label.or(text).or(before);
                continue;
            }
            Role::TextInput | Role::MultilineTextInput if label.is_none() => node
                .placeholder()
                .filter(|t| readable(t))
                .map(str::to_owned)
                .or_else(|| before.clone())
                .unwrap_or_else(|| "Texte".to_owned()),
            Role::SpinButton | Role::Slider | Role::ColorWell | Role::ComboBox | Role::CheckBox
                if label.is_none() && !labelled(node, update, &index) =>
            {
                before.clone().unwrap_or_else(|| "Valeur".to_owned())
            }
            Role::Button if label.is_none() => match (node.label(), &before) {
                (Some("×" | "✕"), Some(what)) => format!("Retirer {what}"),
                (Some("×" | "✕"), None) => "Fermer".to_owned(),
                (Some("…"), Some(what)) => format!("Parcourir {what}"),
                (_, Some(what)) => what.clone(),
                (_, None) => continue,
            },
            _ => continue,
        };
        update.nodes[i].1.set_label(name);
    }
}

fn readable(text: &str) -> bool {
    text.chars().any(char::is_alphanumeric)
}

fn labelled(node: &Node, update: &TreeUpdate, index: &HashMap<NodeId, usize>) -> bool {
    node.labelled_by().iter().any(|id| {
        index.get(id).is_some_and(|i| {
            let label = &update.nodes[*i].1;
            label.label().or(label.value()).is_some_and(readable)
        })
    })
}

/// Demandes du lecteur d'écran d'une fenêtre.
#[derive(Clone)]
pub struct ReaderLink {
    egui: egui::Context,
    actions: Arc<Mutex<Vec<ActionRequest>>>,
}

impl ReaderLink {
    /// Relie une fenêtre encore cachée au lecteur d'écran, puis la montre.
    #[must_use]
    pub fn attach(
        event_loop: &ActiveEventLoop,
        window: &Window,
        egui: &egui::Context,
        state: &mut egui_winit::State,
    ) -> Self {
        let link = Self {
            egui: egui.clone(),
            actions: Arc::default(),
        };
        state.accesskit = Some(Adapter::with_direct_handlers(
            event_loop,
            window,
            link.clone(),
            link.clone(),
            link.clone(),
        ));
        window.set_visible(true);
        link
    }

    /// Transmet à l'interface ce que le lecteur a demandé.
    pub fn obey(&self, state: &mut egui_winit::State) {
        let requests = std::mem::take(
            &mut *self
                .actions
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        );
        for request in requests {
            state.on_accesskit_action_request(request);
        }
    }
}

impl ActivationHandler for ReaderLink {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        // L'image suivante donne l'arbre complet.
        self.egui.enable_accesskit();
        self.egui.request_repaint();
        None
    }
}

impl ActionHandler for ReaderLink {
    fn do_action(&mut self, request: ActionRequest) {
        self.actions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(request);
        self.egui.request_repaint();
    }
}

impl DeactivationHandler for ReaderLink {
    fn deactivate_accessibility(&mut self) {
        self.egui.disable_accesskit();
    }
}
