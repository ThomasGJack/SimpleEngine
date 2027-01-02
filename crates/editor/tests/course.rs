//! Phase 171 dans l'éditeur : le modèle « Jeu de voiture » s'ouvre, son menu répond à la souris
//! pendant la lecture, la course part ; un point du circuit déplacé à la main refait la route,
//! et une seule annulation remet les deux.

#![allow(clippy::unwrap_used)]

use std::time::Duration;

use editor::state::{EditorState, Severity};
use glam::{Vec2, Vec3Swizzles};
use se_command::{Command, EntityId};
use se_ecs::{Name, Transform3d};
use se_race::state::{Phase, PieceKind};
use se_race::{RacePiece, RaceState, TrackPoint};
use se_ui::UiFlow;

fn phase(s: &mut EditorState) -> Phase {
    let world = &mut s.engine.world;
    let mut q = world.query::<&RaceState>();
    q.iter(world).next().unwrap().phase
}

fn road(s: &mut EditorState) -> String {
    let world = &mut s.engine.world;
    let mut q = world.query::<&RacePiece>();
    let mut roads = q.iter(world).filter(|p| p.kind == PieceKind::Route);
    let digest = roads.next().unwrap().digest.clone();
    assert!(roads.next().is_none(), "une seule route");
    digest
}

fn screen(s: &EditorState) -> Option<String> {
    let flow = s.engine.world.get_non_send::<UiFlow>()?;
    flow.current().map(str::to_owned)
}

fn frames(s: &mut EditorState, count: usize) {
    for _ in 0..count {
        s.update(Duration::from_millis(50));
    }
}

#[test]
fn car_game_template_plays_and_its_road_follows_the_points() {
    let dir = std::env::temp_dir().join(format!("se_editor_course_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut s = EditorState::new(dir.join("brouillon"), dir.join("mcp.toml")).unwrap();
    s.recent_file = dir.join("projets.json");
    s.create_project("Grand Prix", &dir, "jeu-de-voiture")
        .unwrap();
    assert!(screen(&s).is_none(), "pas d'écran hors lecture");

    // Lecture : le menu, puis « Jouer » à la souris.
    s.play();
    frames(&mut s, 3);
    assert_eq!(screen(&s).as_deref(), Some("course_menu"));
    let button = {
        let flow = s.engine.world.get_non_send::<UiFlow>().unwrap();
        let widgets = flow.snapshot().widgets;
        let play = widgets
            .iter()
            .find(|w| w.key.as_deref() == Some("race.play"))
            .unwrap();
        let [x, y, w, h] = play.rect;
        Vec2::new(x + w * 0.5, y + h * 0.5)
    };
    s.game.size = (1280, 720);
    s.game.pointer = Some(button);
    s.game.click = true;
    frames(&mut s, 2);
    assert_eq!(phase(&mut s), Phase::Countdown);
    frames(&mut s, 100);
    assert_eq!(phase(&mut s), Phase::Racing);
    assert_eq!(screen(&s).as_deref(), Some("course_hud"));
    s.stop();
    assert!(screen(&s).is_none());
    assert_eq!(phase(&mut s), Phase::Menu);
    assert!(!s.has_unsaved_changes());

    // Un point du circuit déplacé à la main : la route suit, puis tout s'annule d'un coup.
    let before = road(&mut s);
    let (id, mut transform) = {
        let world = &mut s.engine.world;
        let mut q = world.query::<(&EntityId, &TrackPoint, &Transform3d)>();
        let point = q.iter(world).find(|(_, p, _)| p.index == 2).unwrap();
        (*point.0, *point.2)
    };
    let start = transform.translation;
    transform.translation += (Vec2::new(start.x, start.z).normalize() * 6.0)
        .extend(0.0)
        .xzy();
    s.execute(Command::SetComponent {
        id,
        name: "Transform3d".to_owned(),
        value: serde_json::to_value(transform).unwrap(),
    })
    .unwrap();
    frames(&mut s, 1);
    assert_eq!(road(&mut s), before, "pas pendant le mouvement");
    std::thread::sleep(Duration::from_millis(450));
    frames(&mut s, 2);
    let moved = road(&mut s);
    assert_ne!(moved, before);
    let undo = s.history.undo_len();
    s.undo();
    assert_eq!(s.history.undo_len(), undo - 1);
    assert_eq!(road(&mut s), before);
    std::thread::sleep(Duration::from_millis(450));
    frames(&mut s, 3);
    assert_eq!(road(&mut s), before, "rien à refaire après l'annulation");
    s.redo();
    assert_eq!(road(&mut s), moved);

    // Un fichier écrit par un ancien générateur : sa route se refait à l'ouverture, et le projet
    // n'est pas « modifié » pour autant.
    s.save_scene();
    let project = s.project_file().unwrap();
    let scene = s.scene_path.clone().unwrap();
    let text = std::fs::read_to_string(&scene).unwrap();
    assert!(text.contains(&moved));
    std::fs::write(&scene, text.replace(&moved, "ancien")).unwrap();
    s.open_project(&project).unwrap();
    assert_eq!(road(&mut s), "ancien");
    frames(&mut s, 1);
    std::thread::sleep(Duration::from_millis(450));
    frames(&mut s, 2);
    assert_eq!(road(&mut s), moved);
    assert!(!s.has_unsaved_changes(), "ouvert sans rien changer");

    let errors: Vec<_> = s
        .console
        .iter()
        .filter(|l| l.severity == Severity::Error)
        .collect();
    assert!(errors.is_empty(), "{errors:?}");
    let world = &mut s.engine.world;
    let mut names = world.query::<&Name>();
    assert!(names.iter(world).any(|n| n.0 == "Course"));
    std::fs::remove_dir_all(dir).unwrap();
}
