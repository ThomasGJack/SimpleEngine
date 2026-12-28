//! Écrans « Jouer entre amis » (phase 215) : un jeu sans menu à lui a le bouton « Inviter », et
//! l'écran du code dit tout ce qu'il faut.
//!
//! `SE_CAPTURES=dossier cargo test -p client --test entre_amis` en garde des images.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use client::friends::{self, Friends, FriendsSetup, HOME_SCREEN, INVITE_SCREEN};
use client::game_ui::GameUi;
use glam::Vec2;
use se_ecs::ComponentRegistry;
use se_ecs::world::World;
use se_render::{Camera2d, OffscreenRenderer};
use se_ui::{FlowEvent, UiFlow, UiInput, UiValue};

const SIZE: (u32, u32) = (1280, 720);

struct Screen {
    world: World,
    registry: ComponentRegistry,
    ui: GameUi,
}

impl Screen {
    /// Jeu sans aucun écran à lui.
    fn new() -> Self {
        let mut world = World::new();
        let (ui, _) = GameUi::attach(&mut world, Path::new("jeu-sans-ecran"));
        Self {
            world,
            registry: ComponentRegistry::with_base_components(),
            ui: ui.unwrap(),
        }
    }

    fn flow(&mut self) -> &mut UiFlow {
        self.world
            .get_non_send_mut::<UiFlow>()
            .unwrap()
            .into_inner()
    }

    fn click(&mut self, key: &str) -> Vec<FlowEvent> {
        self.flow().click(key).unwrap()
    }

    fn text(&mut self, key: &str) -> String {
        match self.flow().stored(key) {
            Some(UiValue::Text(text)) => text.clone(),
            other => panic!("{key} : {other:?}"),
        }
    }

    fn picture(&mut self, name: &str) {
        let Some(dir) = std::env::var_os("SE_CAPTURES") else {
            return;
        };
        for _ in 0..2 {
            self.ui
                .frame(&mut self.world, &self.registry, SIZE, None, false);
        }
        self.ui.gpu_lost();
        let mut renderer = OffscreenRenderer::new(SIZE.0, SIZE.1).unwrap();
        renderer.sprites_mut().clear_color = [0.09, 0.16, 0.12, 1.0];
        let camera = Camera2d::new(Vec2::ZERO, SIZE.1 as f32);
        let sprites = self
            .ui
            .sprites(&self.world, &mut renderer, &camera, SIZE)
            .unwrap();
        let png = renderer
            .render(&camera, &sprites)
            .unwrap()
            .to_png()
            .unwrap();
        std::fs::write(PathBuf::from(dir).join(format!("{name}.png")), png).unwrap();
    }
}

fn setup(name: &str) -> FriendsSetup {
    FriendsSetup {
        game: None,
        name: name.to_owned(),
        user_dir: std::env::temp_dir().join(format!("se_ecran_{name}_{}", std::process::id())),
        server: None,
        hide_address: false,
    }
}

#[test]
fn a_game_without_screens_has_the_invite_button() {
    let mut screen = Screen::new();
    assert!(friends::add_pause(&mut screen.world).is_empty());
    screen.flow().open("pause").unwrap();
    screen.picture("pause");
    let events = screen.click("pause.invite");
    let game = "127.0.0.1:9".parse().unwrap();
    let mut host = Friends::new(setup("Zoe"), game, false);
    let start = Instant::now();
    host.screens(&mut screen.world, &events);
    assert_eq!(screen.flow().current(), Some(INVITE_SCREEN));
    while host.invitation().is_none() {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "{}",
            host.status()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    let invitation = host.invitation().unwrap();
    let mut guest = Friends::join(setup("Ali"), invitation).unwrap();
    while host.guests().is_empty() {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "{}",
            guest.status()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    host.screens(&mut screen.world, &[]);
    assert_eq!(screen.text("invite.code"), invitation.code.spaced());
    assert!(
        screen
            .text("invite.link")
            .contains(&invitation.code.to_string())
    );
    assert_eq!(screen.text("invite.players"), "Ali");
    screen.picture("inviter");

    // « Changer le code » : l'ancien ne vaut plus rien.
    let events = screen.click("invite.renew");
    host.screens(&mut screen.world, &events);
    while host.invitation().is_none_or(|i| i.code == invitation.code) {
        assert!(start.elapsed() < Duration::from_secs(30), "code inchangé");
        std::thread::sleep(Duration::from_millis(20));
    }
    // « Retirer » : l'ami sort et le sait.
    let events = screen.click("invite.dismiss:1");
    host.screens(&mut screen.world, &events);
    while guest.failure().is_none() {
        assert!(
            start.elapsed() < Duration::from_secs(40),
            "{}",
            guest.status()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    guest.leave();
    host.leave();
}

#[test]
fn a_friends_game_opens_on_its_two_buttons() {
    let mut screen = Screen::new();
    assert!(friends::add_home(&mut screen.world, true, false).is_empty());
    assert_eq!(screen.flow().current(), Some(HOME_SCREEN));
    screen.picture("accueil");
    let asked = |events: &[FlowEvent], wanted: &str| {
        events
            .iter()
            .any(|e| matches!(e, FlowEvent::Action { action, .. } if action == wanted))
    };
    assert!(asked(&screen.click("friends.invite"), "invite"));
    assert!(asked(&screen.click("friends.join"), "join"));
    assert!(asked(&screen.click("friends.quit"), "quit"));
    // Depuis le menu d'un jeu, « Retour » y revient.
    let mut menu = Screen::new();
    assert!(friends::add_home(&mut menu.world, false, false).is_empty());
    assert_eq!(menu.flow().current(), None);
    menu.flow().open(HOME_SCREEN).unwrap();
    menu.click("friends.quit");
    assert_eq!(menu.flow().current(), None);
}

#[test]
fn a_game_with_its_own_server_offers_to_join_it() {
    let mut screen = Screen::new();
    assert!(friends::add_home(&mut screen.world, true, true).is_empty());
    screen.picture("accueil-serveur");
    let events = screen.click("friends.server");
    assert!(
        events
            .iter()
            .any(|e| matches!(e, FlowEvent::Action { action, .. } if action == "server"))
    );
    // Sans serveur ailleurs que sur cet ordinateur, le bouton ne mènerait nulle part.
    let mut alone = Screen::new();
    assert!(friends::add_home(&mut alone.world, true, false).is_empty());
    assert!(alone.flow().click("friends.server").is_err());
}

/// Un doigt sur « Code reçu d'un ami » ouvre la saisie ; seule Entrée rejoint la partie.
#[test]
fn touching_the_code_field_does_not_join_yet() {
    let mut screen = Screen::new();
    assert!(friends::add_home(&mut screen.world, true, true).is_empty());
    let size = client::game_ui::ui_size(SIZE);
    let flow = screen.flow();
    flow.frame(&UiInput::default(), size).unwrap();
    let ui = flow.top().unwrap();
    let field = ui.rect(ui.find("online.code").unwrap()).unwrap();
    let touch = UiInput {
        pointer: Some(Vec2::new(field.x + field.w * 0.5, field.y + field.h * 0.5)),
        click: true,
        ..UiInput::default()
    };
    let joins = |events: &[FlowEvent]| {
        events
            .iter()
            .any(|e| matches!(e, FlowEvent::Action { action, .. } if action == "join"))
    };
    assert!(!joins(&flow.frame(&touch, size).unwrap()));
    assert!(flow.top().unwrap().focused_input().is_some());
    let enter = UiInput {
        accept: true,
        ..UiInput::default()
    };
    assert!(joins(&flow.frame(&enter, size).unwrap()));
}
