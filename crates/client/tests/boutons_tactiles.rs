//! Boutons tactiles d'un jeu sans `touch.toml` : un nom lisible, et rien de caché derrière.
//!
//! `SE_CAPTURES=dossier cargo test -p client --test boutons_tactiles` en garde des images.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use client::game_ui::GameUi;
use client::touch_view::{TouchInput, TouchOverlay};
use glam::Vec2;
use se_ecs::ComponentRegistry;
use se_ecs::world::World;
use se_input::{InputMap, TouchShape};
use se_render::{Camera2d, OffscreenRenderer, Sprite};
use se_ui::UiFlow;
use winit::event::TouchPhase;

/// Rectangle d'un élément à l'écran, en pixels : gauche, haut, droite, bas.
fn pixels(sprite: &Sprite, size: (u32, u32)) -> [f32; 4] {
    let half = sprite.size.abs() * 0.5;
    let (x, y) = (
        sprite.position.x + size.0 as f32 * 0.5,
        size.1 as f32 * 0.5 - sprite.position.y,
    );
    [x - half.x, y - half.y, x + half.x, y + half.y]
}

/// Le jeu de course, sur un téléphone large et sur un écran 16:9 : aucun bouton ne touche le
/// classement, le chronomètre ni le compteur de vitesse.
#[test]
fn race_buttons_are_readable_and_hide_nothing() {
    let race = Path::new(env!("CARGO_MANIFEST_DIR")).join("../race");
    let map = InputMap::load(race.join("src/input.toml")).unwrap();
    for size in [(1560, 720), (1280, 720)] {
        let Ok(mut renderer) = OffscreenRenderer::new(size.0, size.1) else {
            eprintln!("aucun GPU : essai sauté");
            return;
        };
        let mut world = World::new();
        let registry = ComponentRegistry::with_base_components();
        let (ui, problems) = GameUi::attach(&mut world, &race);
        let mut ui = ui.unwrap_or_else(|| panic!("{problems:?}"));
        world
            .get_non_send_mut::<UiFlow>()
            .unwrap()
            .into_inner()
            .open("course_hud")
            .unwrap();
        for _ in 0..2 {
            ui.frame(&mut world, &registry, size, None, false);
        }
        let camera = Camera2d::new(Vec2::ZERO, size.1 as f32);
        let mut sprites = ui.sprites(&world, &mut renderer, &camera, size).unwrap();
        assert!(!sprites.is_empty());
        let mut touch = TouchInput::default();
        touch
            .load(&race, Some(&map), &|a| se_input::action_name(a, true))
            .unwrap();
        // Le premier doigt montre les commandes.
        touch.handle(1, TouchPhase::Started, Vec2::new(700.0, 5.0), size, false);
        touch.handle(1, TouchPhase::Ended, Vec2::new(700.0, 5.0), size, false);
        touch.avoid(&sprites, &camera, size);
        let shapes = touch.shapes(size);
        let height = size.1 as f32;
        let mut hidden = Vec::new();
        for shape in &shapes {
            let TouchShape::Button {
                at, size: d, label, ..
            } = shape
            else {
                continue;
            };
            assert!(!label.contains('_') && !label.is_empty(), "{label}");
            let center = Vec2::new(at[0] * size.0 as f32, at[1] * height);
            for [left, top, right, bottom] in sprites.iter().map(|s| pixels(s, size)) {
                let big = (right - left) * (bottom - top) > 0.35 * size.0 as f32 * height;
                let nearest = center.clamp(Vec2::new(left, top), Vec2::new(right, bottom));
                // Une case de l'écran fait 16 pixels : un bord peut dépasser d'une demi-case.
                if !big && nearest.distance(center) < d * height * 0.5 - 12.0 {
                    hidden.push(label.clone());
                }
            }
        }
        let drawn =
            TouchOverlay::new(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets"))
                .sprites((shapes, 1.0), &mut renderer, &camera, size)
                .unwrap();
        sprites.extend(drawn);
        if let Some(dir) = std::env::var_os("SE_CAPTURES") {
            renderer.sprites_mut().clear_color = [0.09, 0.16, 0.12, 1.0];
            let image = renderer.render(&camera, &sprites).unwrap();
            let file = format!("boutons-course-{}.png", size.0);
            std::fs::write(PathBuf::from(dir).join(file), image.to_png().unwrap()).unwrap();
        }
        assert!(hidden.is_empty(), "boutons sur l'affichage : {hidden:?}");
    }
}
