//! Lecteur d'écran du système (phase 165) : menus, textes du jeu et écrans du décor.
//!
//! Le système prévient quand un lecteur est allumé (Narrateur, NVDA, JAWS, VoiceOver, Orca) :
//! rien à régler, et rien à calculer tant qu'il est éteint. L'arbre vient de
//! [`se_access::screen_reader`] ; les demandes du lecteur passent par [`ReaderActions`], que
//! l'interface du jeu exécute comme un appui du joueur.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use accesskit::{ActionHandler, ActionRequest, ActivationHandler, DeactivationHandler, TreeUpdate};
use accesskit_winit::Adapter;
use bevy_ecs::world::World;
use se_access::screen_reader::{self, ReaderView};
use se_access::{ReaderAction, ReaderActions, SpokenHud};
use se_script::ScriptI18n;
use se_ui::{AccessibilitySettings, Subtitles, UiFlow};
use winit::event::WindowEvent;
use winit::event_loop::ActiveEventLoop;
use winit::window::Window;

use crate::split_view::PlacedLabel;

/// Durée entre deux lectures de l'écran.
const INTERVAL: Duration = Duration::from_millis(50);

#[derive(Default)]
struct Shared {
    /// Un lecteur d'écran est allumé.
    active: bool,
    /// Il vient de s'allumer : il lui faut l'arbre complet.
    fresh: bool,
    actions: Vec<ActionRequest>,
}

#[derive(Clone, Default)]
struct Handler(Arc<Mutex<Shared>>);

impl Handler {
    fn with<R>(&self, f: impl FnOnce(&mut Shared) -> R) -> R {
        f(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

impl ActivationHandler for Handler {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        self.with(|s| (s.active, s.fresh) = (true, true));
        None
    }
}

impl ActionHandler for Handler {
    fn do_action(&mut self, request: ActionRequest) {
        self.with(|s| s.actions.push(request));
    }
}

impl DeactivationHandler for Handler {
    fn deactivate_accessibility(&mut self) {
        self.with(|s| s.active = false);
    }
}

/// Lien entre une fenêtre et le lecteur d'écran.
pub struct ScreenReader {
    adapter: Adapter,
    handler: Handler,
    hud: SpokenHud,
    last: Option<TreeUpdate>,
    last_time: Instant,
}

impl ScreenReader {
    /// À créer avant de montrer la fenêtre (`with_visible(false)`) : le système lit son contenu
    /// dès qu'elle apparaît.
    #[must_use]
    pub fn attach(event_loop: &ActiveEventLoop, window: &Window) -> Self {
        let handler = Handler::default();
        let adapter = Adapter::with_direct_handlers(
            event_loop,
            window,
            handler.clone(),
            handler.clone(),
            handler.clone(),
        );
        Self {
            adapter,
            handler,
            hud: SpokenHud::default(),
            last: None,
            last_time: Instant::now(),
        }
    }

    /// Événement de la fenêtre (taille, focus) : à transmettre toujours.
    pub fn window_event(&mut self, window: &Window, event: &WindowEvent) {
        self.adapter.process_event(window, event);
    }

    /// Une image : donne l'écran au lecteur et ses demandes au jeu. Ne coûte rien s'il est
    /// éteint. `labels` : textes du jeu à l'écran ; `chat` : dernier message reçu.
    pub fn frame(
        &mut self,
        world: &mut World,
        labels: &[PlacedLabel],
        chat: Option<&String>,
        window: &Window,
    ) {
        self.frame_over(world, None, labels, chat, window);
    }

    /// Comme [`Self::frame`], avec `cover` à la place des écrans du jeu : écran de chargement.
    pub fn frame_over(
        &mut self,
        world: &mut World,
        cover: Option<&UiFlow>,
        labels: &[PlacedLabel],
        chat: Option<&String>,
        window: &Window,
    ) {
        let (active, fresh, requests) = self.handler.with(|s| {
            (
                s.active,
                std::mem::take(&mut s.fresh),
                std::mem::take(&mut s.actions),
            )
        });
        if !active {
            self.last = None;
            return;
        }
        let actions: Vec<_> = requests
            .iter()
            .filter_map(ReaderAction::from_request)
            .collect();
        if !actions.is_empty() {
            world
                .get_resource_or_insert_with(ReaderActions::default)
                .0
                .extend(actions);
        }
        let elapsed = self.last_time.elapsed();
        if !fresh && elapsed < INTERVAL {
            return;
        }
        self.last_time = Instant::now();
        // Le chat d'abord : son rang ne change pas quand le jeu ajoute un texte.
        let mut texts = vec![chat.cloned().unwrap_or_default()];
        texts.extend(hud_texts(world, labels));
        let hud = self.hud.update(&texts, elapsed.as_secs_f32());
        let flow = cover.or_else(|| world.get_non_send::<UiFlow>());
        let title = window.title();
        let tree = screen_reader::tree(&ReaderView {
            game: &title,
            language: world.get_resource::<ScriptI18n>().map(|t| t.0.language()),
            screen: flow.and_then(|f| f.current().zip(f.top())),
            hud: &hud,
            scale: window.inner_size().height.max(1) as f32 / se_ui::DEFAULT_VIRTUAL_HEIGHT,
        });
        if !fresh && self.last.as_ref() == Some(&tree) {
            return;
        }
        self.last = Some(tree.clone());
        self.adapter.update_if_active(|| tree);
    }
}

/// Textes du jeu à lire : affichage, sous-titres, écran du décor visé.
#[must_use]
pub fn hud_texts(world: &World, labels: &[PlacedLabel]) -> Vec<String> {
    let mut texts: Vec<String> = labels
        .iter()
        .map(|(l, _)| {
            if l.rich {
                se_ui::RichText::parse(&l.text).to_plain()
            } else {
                l.text.clone()
            }
        })
        .collect();
    if let Some(subtitles) = world.get_resource::<Subtitles>() {
        // Les sons sont déjà entendus : seules les paroles sont dites.
        let spoken = AccessibilitySettings {
            subtitles: true,
            sound_captions: false,
            ..AccessibilitySettings::default()
        };
        texts.extend(subtitles.visible(&spoken).iter().map(|l| {
            l.speaker
                .as_ref()
                .map_or_else(|| l.text.clone(), |s| format!("{s} : {}", l.text))
        }));
    }
    if let Some(panels) = world.get_non_send::<crate::world_panels::WorldPanels>() {
        texts.extend(panels.spoken());
    }
    texts
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use glam::Vec2;
    use se_ecs::ComponentRegistry;
    use winit::keyboard::KeyCode;

    use super::*;
    use crate::game_ui::GameUi;

    /// Joueur aveugle : il n'utilise que ce qui est dit et les touches fléchées.
    struct Blind {
        world: World,
        registry: ComponentRegistry,
        ui: GameUi,
    }

    impl Blind {
        fn frame(&mut self) {
            let (world, registry) = (&mut self.world, &self.registry);
            self.ui
                .frame(world, registry, (1280, 720), None::<Vec2>, false);
        }

        fn key(&mut self, key: KeyCode) {
            self.ui.press_for_test(key, true);
            self.frame();
            self.ui.press_for_test(key, false);
            self.frame();
        }

        fn heard(&self) -> String {
            let flow = self.world.get_non_send::<UiFlow>().unwrap();
            screen_reader::speech(flow.current().unwrap(), flow.top().unwrap())
                .focus
                .unwrap()
        }

        fn go_to(&mut self, name: &str) {
            for _ in 0..40 {
                if self.heard().starts_with(name) {
                    return;
                }
                self.key(KeyCode::ArrowDown);
            }
            panic!("« {name} » jamais entendu ; dernier : {}", self.heard());
        }
    }

    #[test]
    fn a_blind_player_sets_the_options_by_ear() {
        let assets = std::env::temp_dir().join(format!("se_oreille_{}", std::process::id()));
        std::fs::create_dir_all(assets.join("ui")).unwrap();
        let menu = r#"{"version":1,"name":"menu","focus":"menu.play","root":{"type":"panel","children":[
            {"type":"text","text":"Mon jeu","size":30},
            {"type":"button","id":"menu.play","text":"Jouer","action":"play"},
            {"type":"button","id":"menu.access","text":"Accessibilité","action":"open:options.accessibility"}]}}"#;
        std::fs::write(assets.join("ui/menu.seui"), menu).unwrap();
        let mut world = World::new();
        crate::accessibility::load(&mut world, &assets);
        let (ui, _) = GameUi::load(&mut world, &assets, Some("menu"));
        let mut blind = Blind {
            world,
            registry: ComponentRegistry::default(),
            ui: ui.unwrap(),
        };
        blind.frame();
        assert_eq!(blind.heard(), "Jouer, bouton");
        blind.go_to("Accessibilité");
        blind.key(KeyCode::Enter);
        blind.go_to("Contraste élevé");
        assert!(blind.heard().contains("désactivé"), "{}", blind.heard());
        blind.key(KeyCode::Enter);
        assert!(blind.heard().ends_with("activé") && !blind.heard().contains("désactivé"));
        let settings = blind.world.resource::<AccessibilitySettings>();
        assert!(settings.high_contrast);
        // L'écran des commandes adaptées vient du moteur : le projet ne l'a pas.
        blind.go_to("Commandes adaptées");
        blind.key(KeyCode::Enter);
        blind.go_to("Vitesse du jeu");
        blind.key(KeyCode::ArrowLeft);
        let assist = blind.world.resource::<se_access::PlayerAssist>();
        assert!((assist.settings.game_speed - 0.9).abs() < 1e-4);
        blind.key(KeyCode::Escape);
        blind.key(KeyCode::Escape);
        blind.go_to("Jouer");
        std::fs::remove_dir_all(&assets).unwrap();
    }

    #[test]
    fn a_request_of_the_reader_acts_like_the_player() {
        let mut world = World::new();
        crate::accessibility::load(&mut world, Path::new("absent"));
        let (ui, _) = GameUi::with_screens(&mut world, Path::new("absent"), &[]).unwrap();
        world
            .get_non_send_mut::<UiFlow>()
            .unwrap()
            .open("options.accessibility")
            .unwrap();
        let mut blind = Blind {
            world,
            registry: ComponentRegistry::default(),
            ui,
        };
        blind.frame();
        let node = |b: &Blind, label: &str| {
            let flow = b.world.get_non_send::<UiFlow>().unwrap();
            let tree = screen_reader::tree(&ReaderView {
                screen: flow.current().zip(flow.top()),
                scale: 1.0,
                ..ReaderView::default()
            });
            let found = tree.nodes.iter().find(|(_, n)| n.label() == Some(label));
            found.unwrap().0.0
        };
        let text = node(&blind, "Taille du texte");
        let contrast = node(&blind, "Contraste élevé");
        blind.world.insert_resource(ReaderActions(vec![
            ReaderAction::Set(text, 150.0),
            ReaderAction::Press(contrast),
        ]));
        blind.frame();
        blind.frame();
        let settings = blind.world.resource::<AccessibilitySettings>();
        assert!((settings.text_scale - 1.5).abs() < 1e-4);
        assert!(settings.high_contrast);
        assert!(blind.heard().starts_with("Contraste élevé"));
    }
}
