//! Phase 177 : un débutant invente une créature dans l'éditeur, d'une phrase puis d'un croquis,
//! et la fait marcher, sans code.
#![allow(clippy::unwrap_used)]

mod commun;

use std::time::Duration;

use commun::Bench;
use editor::panels::{EditorUi, Tab};
use editor::viewport::Viewport;
use egui::{Event, Modifiers, PointerButton, Pos2, Rect, Vec2};
use se_command::entity_by_id;
use se_creature::{CreatureBody, CreatureLife};
use se_ecs::Transform3d;
use se_render::GpuContext;

/// Fenêtre de l'éditeur sans écran : on y clique sur ce qui est écrit.
struct Desk {
    bench: Bench,
    ui: EditorUi,
    viewport: Viewport,
    ctx: egui::Context,
    events: Vec<Event>,
    texts: Vec<(String, Rect)>,
}

fn texts_of(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
    match shape {
        egui::Shape::Text(t) => out.push((
            t.galley.text().to_owned(),
            t.galley.rect.translate(t.pos.to_vec2()),
        )),
        egui::Shape::Vec(v) => v.iter().for_each(|s| texts_of(s, out)),
        _ => {}
    }
}

impl Desk {
    fn new(gpu: &GpuContext) -> Self {
        let bench = Bench::empty("creatures");
        let mut desk = Self {
            viewport: Viewport::new(gpu, &bench.state.assets_root),
            bench,
            ui: EditorUi::default(),
            ctx: egui::Context::default(),
            events: Vec::new(),
            texts: Vec::new(),
        };
        // La disposition de départ est posée à la première image.
        desk.frame();
        desk.ui.dock = egui_dock::DockState::new(vec![Tab::Creatures]);
        desk.frame();
        desk
    }

    fn frame(&mut self) {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 1600.0))),
            events: std::mem::take(&mut self.events),
            ..egui::RawInput::default()
        };
        let (ui, state, viewport) = (&mut self.ui, &mut self.bench.state, &mut self.viewport);
        let mut output = self
            .ctx
            .run_ui(input, |root| ui.show(root, state, viewport));
        output.textures_delta.clear();
        self.texts.clear();
        for s in &output.shapes {
            texts_of(&s.shape, &mut self.texts);
        }
    }

    fn place_of(&self, label: &str) -> Rect {
        self.texts
            .iter()
            .find(|(t, _)| t.contains(label))
            .unwrap_or_else(|| {
                let seen: Vec<&str> = self.texts.iter().map(|(t, _)| t.as_str()).collect();
                panic!("« {label} » absent de l'écran : {seen:?}")
            })
            .1
    }

    fn button(&mut self, pos: Pos2, pressed: bool) {
        self.events.push(Event::PointerMoved(pos));
        self.events.push(Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
        self.frame();
    }

    fn click(&mut self, label: &str) {
        self.frame();
        let at = self.place_of(label).center();
        self.button(at, true);
        self.button(at, false);
        self.frame();
    }

    /// Trace un trait à la souris.
    fn stroke(&mut self, points: &[Pos2]) {
        self.button(points[0], true);
        for p in points {
            self.events.push(Event::PointerMoved(*p));
            self.frame();
        }
        self.button(points[points.len() - 1], false);
    }

    fn creature(&mut self) -> (CreatureBody, Transform3d, CreatureLife) {
        let id = self.ui.creatures.shown.unwrap_or_else(|| {
            panic!("aucune créature : {}", self.ui.creatures.message);
        });
        let world = &mut self.bench.state.engine.world;
        let e = entity_by_id(world, id).unwrap();
        (
            world.get::<CreatureBody>(e).unwrap().clone(),
            *world.get::<Transform3d>(e).unwrap(),
            world.get::<CreatureLife>(e).copied().unwrap_or_default(),
        )
    }
}

#[test]
fn a_beginner_invents_a_creature_and_makes_it_walk() {
    let Ok(gpu) = GpuContext::new_headless() else {
        assert!(std::env::var("SE_REQUIRE_GPU").is_err(), "pas de GPU");
        return;
    };
    let mut desk = Desk::new(&gpu);

    // La phrase proposée au départ suffit ; elle s'exerce aussitôt.
    desk.click("Créer");
    let (body, start, _) = desk.creature();
    assert_eq!(body.plan.legs.len(), 6);
    desk.click("Arrêter la leçon");
    desk.click("Tout droit");
    for _ in 0..80 {
        desk.frame();
        desk.bench.state.update(Duration::from_millis(50));
    }
    let (_, at, life) = desk.creature();
    let gone = (at.translation - start.translation).with_y(0.0).length();
    assert!(gone > 0.5 && life.falls == 0, "{gone} m, {life:?}");
    desk.click("Bousculer");
    assert!(
        desk.ui.creatures.message.is_empty(),
        "{}",
        desk.ui.creatures.message
    );

    // Un croquis à la souris : un ovale et trois traits de pattes font six pattes.
    desk.click("La dessiner");
    let sheet = desk.place_of("De profil").left_bottom() + Vec2::new(200.0, 80.0);
    let oval: Vec<Pos2> = (0..=16)
        .map(|i| {
            let (s, c) = (i as f32 / 16.0 * std::f32::consts::TAU).sin_cos();
            sheet + Vec2::new(90.0 * c, 28.0 * s)
        })
        .collect();
    desk.stroke(&oval);
    for x in [-60.0, 0.0, 60.0] {
        let leg = [[0.0, 20.0], [8.0, 50.0], [0.0, 85.0]];
        desk.stroke(&leg.map(|[dx, y]| sheet + Vec2::new(x + dx, y)));
    }
    let first = desk.ui.creatures.shown;
    desk.click("Créer");
    assert_ne!(
        desk.ui.creatures.shown, first,
        "{}",
        desk.ui.creatures.message
    );
    assert_eq!(desk.creature().0.plan.legs.len(), 6);
}
