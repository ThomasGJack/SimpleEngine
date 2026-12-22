//! Lecteur d'écran dans l'éditeur (phase 165).
//!
//! egui décrit déjà ses panneaux à AccessKit ; il manquait le lien avec la fenêtre. Le système
//! prévient quand un lecteur (Narrateur, NVDA, VoiceOver, Orca) est allumé : rien n'est calculé
//! avant.

use std::sync::{Arc, Mutex, PoisonError};

use egui::accesskit::{
    ActionHandler, ActionRequest, ActivationHandler, DeactivationHandler, TreeUpdate,
};
use egui_winit::accesskit_winit::Adapter;
use winit::event_loop::ActiveEventLoop;
use winit::window::Window;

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
