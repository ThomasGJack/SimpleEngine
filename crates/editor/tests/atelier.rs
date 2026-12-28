//! Phase 166 : un débutant crée une voiture dans l'atelier de l'éditeur, la règle, l'essaie
//! et la conduit, à la souris et au clavier, sans code.
#![allow(clippy::unwrap_used)]

mod commun;

use std::time::Duration;

use commun::Bench;
use editor::panels::{EditorUi, Tab};
use editor::viewport::Viewport;
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect, Vec2};
use se_command::entity_by_id;
use se_render::GpuContext;
use se_vehicle::{Vehicle, VehicleState};

/// Fenêtre de l'éditeur sans écran : on y clique sur ce qui est écrit.
struct Desk {
    bench: Bench,
    ui: EditorUi,
    viewport: Viewport,
    ctx: egui::Context,
    events: Vec<Event>,
    /// Textes affichés à la dernière image, et leur place.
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
        let bench = Bench::empty("atelier");
        let ui = EditorUi::default();
        let mut desk = Self {
            viewport: Viewport::new(gpu, &bench.state.assets_root),
            bench,
            ui,
            ctx: egui::Context::default(),
            events: Vec::new(),
            texts: Vec::new(),
        };
        // La disposition de départ est posée à la première image.
        desk.frame();
        desk.ui.dock = egui_dock::DockState::new(vec![Tab::Workshop]);
        desk
    }

    fn frame(&mut self) {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 4000.0))),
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

    fn sees(&self, text: &str) -> bool {
        self.texts.iter().any(|(t, _)| t.contains(text))
    }

    fn click(&mut self, label: &str) {
        self.frame();
        let at = self
            .texts
            .iter()
            .find(|(t, _)| t == label)
            .unwrap_or_else(|| {
                let seen: Vec<&str> = self.texts.iter().map(|(t, _)| t.as_str()).collect();
                panic!("« {label} » absent de l'écran : {seen:?}")
            })
            .1
            .center();
        for pressed in [true, false] {
            self.events.push(Event::PointerMoved(at));
            self.events.push(Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            });
            self.frame();
        }
        self.frame();
    }

    fn key(&mut self, key: Key, pressed: bool) {
        self.events.push(Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        });
    }

    fn play(&mut self, ticks: u32) {
        for _ in 0..ticks {
            self.frame();
            self.bench.state.update(Duration::from_millis(50));
        }
    }

    fn vehicle(&mut self) -> (Vehicle, VehicleState) {
        let id = self.ui.workshop.shown.unwrap();
        let world = &mut self.bench.state.engine.world;
        let e = entity_by_id(world, id).unwrap();
        (
            world.get::<Vehicle>(e).unwrap().clone(),
            *world.get::<VehicleState>(e).unwrap(),
        )
    }
}

#[test]
fn a_beginner_builds_tunes_and_drives_a_car() {
    let Ok(gpu) = GpuContext::new_headless() else {
        assert!(std::env::var("SE_REQUIRE_GPU").is_err(), "pas de GPU");
        return;
    };
    let mut desk = Desk::new(&gpu);

    // La phrase proposée au départ suffit.
    desk.click("Construire");
    assert!(desk.sees("Voiture de 1500 kg"), "{:?}", desk.texts);
    let (car, start) = desk.vehicle();
    assert!(desk.sees("moteur"), "{:?}", desk.texts);

    // Le banc dit si elle marche, avec ses courbes.
    desk.click("Essayer au banc");
    assert!(desk.ui.workshop.trial.as_ref().unwrap().passed());
    assert!(!desk.ui.workshop.trial.as_ref().unwrap().curves.is_empty());

    // Un moteur d'une phrase : celle proposée suffit.
    let quiet = car.clone();
    desk.click("Poser le moteur");
    assert!(desk.sees("V8 6,2 L"), "{}", desk.ui.workshop.message);
    let strong = desk.vehicle().0;
    assert_ne!(strong, quiet, "{}", desk.ui.workshop.message);
    desk.click("Double sortie");
    assert!(desk.sees("V8 6,2 L"), "{}", desk.ui.workshop.message);
    let car = desk.vehicle().0;

    // Un klaxon d'une phrase : celle proposée suffit.
    let horn = |desk: &mut Desk| {
        let id = desk.ui.workshop.shown.unwrap();
        let world = &mut desk.bench.state.engine.world;
        let car = entity_by_id(world, id).unwrap();
        world.get::<se_audio::Horn>(car).cloned()
    };
    desk.click("Poser l'avertisseur");
    let fitted = horn(&mut desk).expect("avertisseur posé");
    assert_eq!(fitted.kind, se_audio::HornKind::Air);
    assert!(desk.sees("Sur mesure"), "{:?}", desk.texts);
    desk.click("Remettre celui d'usine");
    assert_eq!(horn(&mut desk), None);

    // Une pièce de plus, puis de moins.
    desk.click("Ajouter la pièce");
    assert_ne!(desk.vehicle().0, car, "{}", desk.ui.workshop.message);
    desk.click("Retirer la pièce");
    assert_eq!(
        desk.vehicle().0.params.built().unwrap().masses.mass,
        car.params.built().unwrap().masses.mass
    );

    // On la conduit au clavier ; la caméra suit.
    desk.click("Conduire");
    desk.key(Key::ArrowUp, true);
    desk.play(100);
    let (_, state) = desk.vehicle();
    let far = (state.position - start.position).length();
    assert!(far > 20.0, "{far} m parcourus");
    let chase = desk.viewport.chase.unwrap();
    assert!((chase.target - state.exact()).length() < 5.0);
    desk.key(Key::ArrowUp, false);
    desk.key(Key::Space, true);
    desk.play(100);
    let slow = desk.vehicle().1.ground_speed();
    assert!(desk.ui.workshop.driving);
    assert!(
        slow < 0.4 * state.ground_speed(),
        "{} puis {slow} m/s",
        state.ground_speed()
    );
    desk.bench.state.stop();
    desk.frame();
    assert!(desk.viewport.chase.is_none() && !desk.ui.workshop.driving);
    assert_eq!(desk.vehicle().1.position, start.position);

    // Un exemple d'une autre famille, enregistré comme modèle.
    desk.click("hélicoptère");
    assert!(desk.sees("Hélicoptère de"), "{:?}", desk.texts);
    desk.click("Enregistrer le véhicule");
    let saved = desk
        .bench
        .state
        .assets_root
        .join("vehicles/helicoptere.sevehicle");
    assert!(saved.exists(), "{}", desk.ui.workshop.message);

    // Un ancien véhicule s'ouvre et se traduit.
    let id = {
        let made = desk
            .bench
            .state
            .run_tool("vehicle_spawn", serde_json::json!({ "kind": "boat" }))
            .unwrap();
        let se_mcp::ToolContent::Text(t) = &made[0] else {
            panic!("{made:?}")
        };
        serde_json::from_str::<serde_json::Value>(t).unwrap()["id"]
            .as_u64()
            .unwrap()
    };
    desk.bench.state.selected = Some(se_command::EntityId(id));
    desk.click("Traduire en pièces");
    assert!(desk.sees("Bateau de"), "{:?}", desk.texts);
}

#[test]
fn a_beginner_sees_how_a_submarine_floats_and_pierces_it() {
    let Ok(gpu) = GpuContext::new_headless() else {
        assert!(std::env::var("SE_REQUIRE_GPU").is_err(), "pas de GPU");
        return;
    };
    let mut desk = Desk::new(&gpu);
    desk.click("sous-marin");
    assert!(desk.sees("La coque cède à"), "{:?}", desk.texts);
    assert!(desk.sees("Compartiment 3"), "{:?}", desk.texts);
    desk.click("Percer");
    assert!(desk.vehicle().1.machine.breach[0] > 0);
    assert!(desk.sees("Boucher"));
    desk.click("Vider l'eau");
    assert_eq!(desk.vehicle().1.machine.breach, [0; 6]);
}

/// Phase 187 : sans aucun réglage, une voiture construite d'une phrase passe un essai de choc,
/// montre ses courbes, se cabosse et se répare.
#[test]
fn a_beginner_throws_a_car_at_a_wall_and_reads_the_curves() {
    let Ok(gpu) = GpuContext::new_headless() else {
        assert!(std::env::var("SE_REQUIRE_GPU").is_err(), "pas de GPU");
        return;
    };
    let mut desk = Desk::new(&gpu);
    desk.click("Construire");
    desk.frame();
    desk.click("Mur à 50 km/h");
    assert!(desk.sees("comme de vraies voitures"));
    assert!(desk.sees("Décélération (g)"));
    assert!(desk.sees("Enfoncement (cm)"));
    // L'essai n'a rien abîmé.
    assert!(!desk.sees("Boîte noire"));

    desk.click("Cabosser la voiture");
    desk.frame();
    assert!(desk.sees("Boîte noire (1)"));
    let shown: Vec<&str> = desk.texts.iter().map(|(t, _)| t.as_str()).collect();
    println!("{shown:?}");

    desk.click("Réparer");
    desk.frame();
    assert!(!desk.sees("Boîte noire"));
}
