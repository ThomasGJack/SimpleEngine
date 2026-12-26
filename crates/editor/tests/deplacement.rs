//! Se déplacer dans la vue de la scène avec une vraie souris et un vrai clavier simulés : 3D et 2D.
#![allow(clippy::unwrap_used)]

use editor::headless::HeadlessEditor;
use editor::orbit::Orbit;
use editor::state::EditorState;
use egui::{Key, Modifiers, PointerButton, Pos2, vec2};
use se_command::EntityId;

fn open(name: &str, template: &str) -> (HeadlessEditor, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("se_deplacement_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut state = EditorState::new(dir.join("brouillon"), dir.join("mcp.toml")).unwrap();
    state.recent_file = dir.join("projets.json");
    state.projects_dir.clone_from(&dir);
    state.create_project("Balade", &dir, template).unwrap();
    let mut editor = HeadlessEditor::new(state, (1280, 800)).unwrap();
    editor.frames(4).unwrap();
    editor.state.selected = None;
    (editor, dir)
}

fn orbit(editor: &HeadlessEditor) -> Orbit {
    editor.viewport.orbit.unwrap()
}

fn settle(editor: &mut HeadlessEditor) {
    editor.frame().unwrap();
    while editor.ui.view_gliding() {
        editor.frame().unwrap();
    }
    editor.frame().unwrap();
}

/// Objet dont le milieu se voit le mieux, et sa place à l'écran.
fn visible_object(editor: &mut HeadlessEditor) -> (EntityId, Pos2) {
    let rect = editor.ui.viewport_rect;
    let boxes = editor.viewport.last_models.clone();
    for (id, model) in &boxes {
        let corners = model.corners();
        let size = (corners[7] - corners[0]).length();
        let Some(at) = editor
            .viewport
            .project(rect, (corners[0] + corners[7]) * 0.5)
        else {
            continue;
        };
        let inside = rect.shrink2(vec2(150.0, 60.0)).contains(at);
        let ray = editor.viewport.ray(rect, at);
        let first = editor.state.pick_solid(&boxes, ray).map(|(id, _)| id);
        if inside && size < 4.0 && first == Some(*id) {
            return (*id, at);
        }
    }
    panic!("aucun objet visible");
}

#[test]
fn walking_through_a_3d_scene() {
    let (mut editor, dir) = open("3d", "collecte-3d");
    let center = editor.ui.viewport_rect.center();

    // Regarder : l'œil reste en place, le regard tourne.
    let start = orbit(&editor);
    editor
        .look(center, center + vec2(80.0, 0.0), &[], 0)
        .unwrap();
    let looked = orbit(&editor);
    assert!((looked.eye() - start.eye()).length() < 1e-3);
    assert!(looked.axes()[2].dot(start.axes()[0]) > 0.2);

    // Avancer, reculer, monter ; l'outil choisi ne change pas.
    let badge = editor.ui.tool;
    for (key, axis, sign) in [
        (Key::W, 2, 1.0),
        (Key::S, 2, -1.0),
        (Key::D, 0, 1.0),
        (Key::A, 0, -1.0),
        (Key::E, 1, 1.0),
        (Key::Q, 1, -1.0),
    ] {
        let before = orbit(&editor);
        editor.look(center, center, &[key], 20).unwrap();
        let way = (orbit(&editor).eye() - before.eye()).as_vec3() * sign;
        let along = way.dot(before.axes()[axis]);
        assert!(
            along > 0.2 && along > way.length() * 0.99,
            "{key:?} : {way}"
        );
    }
    assert_eq!(editor.ui.tool, badge);

    // Relâcher arrête vite.
    editor.frames(30).unwrap();
    let rest = orbit(&editor);
    editor.frames(10).unwrap();
    assert_eq!(orbit(&editor), rest);

    // Flèches sans objet choisi : la vue avance à plat.
    editor.move_to(center).unwrap();
    editor.press(Key::ArrowUp, true).unwrap();
    editor.frames(15).unwrap();
    editor.press(Key::ArrowUp, false).unwrap();
    let way = orbit(&editor).eye() - rest.eye();
    assert!(way.length() > 0.2 && way.y.abs() < 1e-4, "{way}");

    // Molette : ce qui est sous la souris y reste.
    editor.frames(30).unwrap();
    editor.key(Key::F, Modifiers::SHIFT).unwrap();
    settle(&mut editor);
    let (id, at) = visible_object(&mut editor);
    let far = orbit(&editor);
    editor.scroll(at, 100.0).unwrap();
    editor.frames(20).unwrap();
    let near = orbit(&editor);
    assert!((near.eye() - far.eye()).length() > 0.5);
    let rect = editor.ui.viewport_rect;
    let ray = editor.viewport.ray(rect, at);
    let boxes = editor.viewport.last_models.clone();
    let under = editor.state.pick_solid(&boxes, ray).map(|(id, _)| id);
    assert_eq!(under, Some(id));

    // Deux clics sur l'objet : il est choisi et la vue y va.
    editor.click_at(at, PointerButton::Primary, 2).unwrap();
    assert!(editor.ui.view_gliding());
    settle(&mut editor);
    assert_eq!(editor.state.selected, Some(id));
    let close = orbit(&editor);
    assert!(close.distance < near.distance.max(far.distance));

    // Objet choisi : les flèches le déplacent, la vue ne bouge pas.
    let place = editor.state.point_of(id);
    editor.key(Key::ArrowRight, Modifiers::NONE).unwrap();
    editor.frames(5).unwrap();
    assert_eq!(orbit(&editor), close);
    assert_ne!(editor.state.point_of(id), place);
    editor.state.undo();

    // Espace + glisser sur l'objet choisi : la vue glisse, pas l'objet.
    let place = editor.state.point_of(id);
    let middle = rect.center();
    editor.press(Key::Space, true).unwrap();
    editor.drag(middle, middle + vec2(60.0, 30.0), 4).unwrap();
    editor.press(Key::Space, false).unwrap();
    assert_eq!(editor.state.point_of(id), place);
    let slid = orbit(&editor);
    assert!((slid.target - close.target).length() > 0.05);
    assert_eq!((slid.yaw, slid.pitch), (close.yaw, close.pitch));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn moving_a_2d_view() {
    let (mut editor, dir) = open("2d", "plateforme-2d");
    let center = editor.ui.viewport_rect.center();
    let shifted = |editor: &HeadlessEditor, before: se_render::Camera2d| {
        (editor.viewport.camera.position - before.position).length()
    };
    settle(&mut editor);

    // Clic droit : la vue suit la souris.
    let before = editor.viewport.camera;
    editor
        .look(center, center + vec2(100.0, 0.0), &[], 0)
        .unwrap();
    let scale = before.view_height / editor.ui.viewport_rect.height();
    let moved = editor.viewport.camera.position.x - before.position.x;
    assert!((moved + 100.0 * scale).abs() < 0.01, "{moved}");

    // Espace + glisser : pareil, sans cadre de sélection.
    let before = editor.viewport.camera;
    editor.press(Key::Space, true).unwrap();
    editor.drag(center, center + vec2(0.0, 80.0), 4).unwrap();
    editor.press(Key::Space, false).unwrap();
    assert!(shifted(&editor, before) > 0.1);
    assert_eq!(editor.state.selection_len(), 0);

    // Flèches sans objet choisi.
    let before = editor.viewport.camera;
    editor.press(Key::ArrowLeft, true).unwrap();
    editor.frames(15).unwrap();
    editor.press(Key::ArrowLeft, false).unwrap();
    assert!(editor.viewport.camera.position.x < before.position.x - 0.1);

    // Touche F : l'objet choisi se retrouve au milieu.
    editor.frames(30).unwrap();
    let (id, place) = {
        let (id, sprite) = &editor.viewport.last_sprites[0];
        (*id, sprite.position)
    };
    editor.state.selected = Some(id);
    editor.key(Key::F, Modifiers::NONE).unwrap();
    settle(&mut editor);
    assert!((editor.viewport.camera.position - place).length() < 0.05);

    let _ = std::fs::remove_dir_all(&dir);
}
