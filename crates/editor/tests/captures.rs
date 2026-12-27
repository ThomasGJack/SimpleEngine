//! Phase 220 : la capture d'écran en un clic, depuis la scène et pendant l'essai du jeu.
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use editor::headless::HeadlessEditor;
use editor::prefs::Prefs;
use editor::shot::{Shortcut, ShotSize, Taken, Wanted};
use editor::state::{EditorState, PlayMode};
use egui::{Key, Modifiers, PointerButton, Rect};
use se_mcp::{McpRequest, ToolContent};
use se_render::ImageData;
use serde_json::{Value, json};

const WINDOW: (u32, u32) = (1280, 800);

fn open(name: &str, template: &str) -> (HeadlessEditor, PathBuf) {
    let dir = std::env::temp_dir().join(format!("se_captures_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut state = EditorState::new(dir.join("brouillon"), dir.join("mcp.toml")).unwrap();
    state.recent_file = dir.join("projets.json");
    state.projects_dir.clone_from(&dir);
    state.create_project("Photos", &dir, template).unwrap();
    // Sans carte graphique, les grandes images 3D sont lentes : la qualité ne change rien ici.
    state
        .run_tool("set_render_quality", json!({ "quality": "low" }))
        .unwrap();
    let mut editor = HeadlessEditor::new(state, WINDOW).unwrap();
    editor.frames(4).unwrap();
    (editor, dir)
}

/// Images jusqu'à ce que la capture `count` soit sur le disque.
fn wait(editor: &mut HeadlessEditor, count: u64) -> Taken {
    let start = Instant::now();
    while editor.state.shots.count < count {
        assert!(start.elapsed() < Duration::from_secs(120), "trop long");
        editor.frame().unwrap();
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(!editor.state.shots.busy());
    editor.state.shots.last.clone().unwrap()
}

fn read(path: &Path) -> image::RgbaImage {
    image::open(path).unwrap().into_rgba8()
}

fn button(editor: &HeadlessEditor, label: &str) -> Option<Rect> {
    editor
        .widgets()
        .iter()
        .find(|w| w.label == label && w.role != egui::accesskit::Role::Label)
        .map(|w| w.rect)
}

fn click(editor: &mut HeadlessEditor, label: &str) {
    let at = button(editor, label).unwrap_or_else(|| panic!("« {label} » absent"));
    editor
        .click_at(at.center(), PointerButton::Primary, 1)
        .unwrap();
    editor.frames(2).unwrap();
}

/// Mêmes couleurs partout ; la capture est toujours opaque.
fn same_picture(taken: &image::RgbaImage, shown: &ImageData) {
    assert_eq!(taken.dimensions(), (shown.width(), shown.height()));
    let differs = taken
        .as_raw()
        .as_chunks::<4>()
        .0
        .iter()
        .zip(shown.rgba().as_chunks::<4>().0)
        .filter(|(a, b)| a[..3] != b[..3] || a[3] != 255)
        .count();
    assert_eq!(differs, 0, "pixels différents");
}

/// Capture de la fenêtre pour la documentation, dans `SE_SHOT_DIR` s'il est donné.
fn shoot(editor: &mut HeadlessEditor, name: &str) {
    if let Some(dir) = std::env::var_os("SE_SHOT_DIR") {
        editor
            .save_screenshot(&Path::new(&dir).join(format!("{name}.png")))
            .unwrap();
    }
}

#[test]
fn the_button_gives_exactly_the_view_in_2d_and_3d() {
    for template in ["plateforme-2d", "collecte-3d"] {
        let (mut editor, dir) = open(template, template);
        editor.set_render_scale(1.0);
        editor.frames(3).unwrap();
        // Rien ne bouge : l'image demandée est celle de la vue, au pixel près.
        editor.state.take_shot(ShotSize::View);
        editor.frame().unwrap();
        let shown = editor.view_image().unwrap();
        let taken = wait(&mut editor, 1);
        assert_eq!(taken.path.parent().unwrap(), editor.state.shots_dir());
        assert_eq!(taken.held, Duration::ZERO);
        same_picture(&read(&taken.path), &shown);
        // Le bouton de la vue en fait autant.
        let at = button(&editor, "Capture d'écran").unwrap().center();
        let view = editor.ui.viewport_rect;
        assert!(view.contains(at), "{template} : le bouton est sur la vue");
        editor.click_at(at, PointerButton::Primary, 1).unwrap();
        assert_eq!(wait(&mut editor, 2).size, taken.size);
        editor.frames(20).unwrap();
        shoot(&mut editor, &format!("apercu-{template}"));
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn a_shot_of_the_scene_is_what_the_window_shows() {
    let (mut editor, dir) = open("fenetre", "plateforme-2d");
    editor.set_render_scale(1.0);
    editor.state.play();
    editor.frames(20).unwrap();
    editor.state.pause();
    editor.frames(8).unwrap();
    let view = editor.ui.viewport_rect;
    let window = editor.screenshot().unwrap();
    editor.state.take_shot(ShotSize::View);
    let picture = read(&wait(&mut editor, 1).path);
    // Le milieu de la vue, loin des boutons et du cadre lumineux.
    let mut compared = 0;
    let shift = view.min.round();
    let (dx, dy) = (shift.x as u32, shift.y as u32);
    for y in picture.height() / 4..picture.height() * 3 / 4 {
        for x in picture.width() / 4..picture.width() * 3 / 4 {
            let at = (((y + dy) * window.width() + x + dx) * 4) as usize;
            let seen = &window.rgba()[at..at + 3];
            // La fenêtre redessine la vue par-dessus les panneaux : selon la carte graphique,
            // l'arrondi change d'un niveau. L'égalité exacte avec la vue est testée plus haut.
            let taken = &picture.get_pixel(x, y).0[..3];
            assert!(
                taken.iter().zip(seen).all(|(a, b)| a.abs_diff(*b) <= 1),
                "pixel {x}, {y} : {taken:?} au lieu de {seen:?}"
            );
            compared += 1;
        }
    }
    assert!(compared > 50_000);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_4k_shot_leaves_the_game_running() {
    let (mut editor, dir) = open("jeu", "plateforme-2d");
    // Les écrans livrés avec le moteur : le jeu a une interface à lui.
    let screens = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/ui");
    let own = editor.state.assets_root.join("ui");
    std::fs::create_dir_all(&own).unwrap();
    for entry in std::fs::read_dir(screens).unwrap().flatten() {
        if entry.path().is_file() {
            std::fs::copy(entry.path(), own.join(entry.file_name())).unwrap();
        }
    }
    click(&mut editor, "Jouer");
    editor.frames(10).unwrap();
    assert!(button(&editor, "Capture d'écran").is_some());
    let before = editor.state.engine.tick_count();
    editor.frames(60).unwrap();
    let usual = editor.state.engine.tick_count() - before;
    let before = editor.state.engine.tick_count();
    editor.state.take_shot(ShotSize::UltraHd);
    editor.frames(60).unwrap();
    assert_eq!(editor.state.engine.tick_count() - before, usual);
    let taken = wait(&mut editor, 1);
    assert_eq!(taken.size, (3840, 2160));
    assert_eq!(read(&taken.path).dimensions(), taken.size);
    assert_eq!(editor.state.mode(), PlayMode::Playing);

    // L'interface du jeu est dessus : sans elle, l'image change.
    editor
        .state
        .run_tool("ui_open", json!({ "screen": "inventory" }))
        .unwrap();
    editor.frames(30).unwrap();
    editor.state.pause();
    editor.frames(2).unwrap();
    editor.state.take_shot(ShotSize::FullHd);
    let with = read(&wait(&mut editor, 2).path);
    assert_eq!(with.dimensions(), (1920, 1080));
    let ui = editor.state.game.ui.take();
    assert!(ui.is_some(), "le jeu a une interface");
    editor.state.take_shot(ShotSize::FullHd);
    let without = read(&wait(&mut editor, 3).path);
    assert!(with != without, "l'interface du jeu manque sur la capture");
    if let Some(dir) = std::env::var_os("SE_SHOT_DIR") {
        with.save(Path::new(&dir).join("jeu-1080p.png")).unwrap();
    }
    editor.state.game.ui = ui;
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_3d_shot_refines_while_the_view_waits() {
    let (mut editor, dir) = open("fin", "collecte-3d");
    editor.set_render_scale(0.1);
    editor.state.take_shot(ShotSize::FullHd);
    let taken = wait(&mut editor, 1);
    assert_eq!(taken.size, (1920, 1080));
    assert!(taken.held > Duration::ZERO);
    let picture = read(&taken.path);
    let first = *picture.get_pixel(0, 0);
    assert!(picture.pixels().any(|p| *p != first), "image vide");
    assert_eq!(taken.scale, 1.0, "hors d'une partie, tous les pixels");
    // Pendant une partie, une carte lente calcule moins de pixels : la taille reste la même, et
    // la vue suivante retrouve la sienne.
    editor.state.play();
    editor.frames(8).unwrap();
    editor.state.take_shot(ShotSize::FullHd);
    let taken = wait(&mut editor, 2);
    assert_eq!(taken.size, (1920, 1080));
    assert!((0.33..=1.0).contains(&taken.scale), "{}", taken.scale);
    if let Some(dir) = std::env::var_os("SE_SHOT_DIR") {
        std::fs::copy(&taken.path, Path::new(&dir).join("partie-1080p.png")).unwrap();
        println!("échelle {}", taken.scale);
    }
    editor.frames(2).unwrap();
    let shown = editor.view_image().unwrap();
    // Tous les pixels, si la personne le demande.
    editor.state.take_shot(Wanted {
        size: ShotSize::FullHd,
        all_pixels: true,
        ..Wanted::default()
    });
    assert_eq!(wait(&mut editor, 3).scale, 1.0);
    editor.state.pause();
    assert!(shown.width() < 1000, "{}", shown.width());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_menu_keeps_the_choices_and_the_whole_window() {
    let (mut editor, dir) = open("menu", "plateforme-2d");
    click(&mut editor, "Captures d'écran");
    editor.frames(12).unwrap();
    shoot(&mut editor, "menu");
    click(&mut editor, "1080p");
    click(&mut editor, "Changer le raccourci");
    editor.key(Key::F5, Modifiers::NONE).unwrap();
    assert_eq!(editor.state.mode(), PlayMode::Edit, "F5 reste à « Jouer »");
    assert!(
        editor
            .widgets()
            .iter()
            .any(|w| w.label.contains("sert déjà"))
    );
    editor.key(Key::J, Modifiers::COMMAND).unwrap();
    editor.frames(2).unwrap();
    let prefs = Prefs::load(&Prefs::file(&editor.state.recent_file)).shot;
    assert_eq!(prefs.size, ShotSize::FullHd);
    assert_eq!(prefs.shortcut, Shortcut::parse("Ctrl+J").unwrap());
    editor.key(Key::Escape, Modifiers::NONE).unwrap();
    editor.frames(4).unwrap();

    // Le nouveau raccourci marche, l'ancien ne fait plus rien.
    editor.key(Key::F12, Modifiers::NONE).unwrap();
    assert!(!editor.state.shots.busy());
    editor.key(Key::J, Modifiers::COMMAND).unwrap();
    assert_eq!(wait(&mut editor, 1).size, (1920, 1080));

    // Toute la fenêtre : le menu qui demande la capture n'est pas dessus.
    click(&mut editor, "Captures d'écran");
    click(
        &mut editor,
        "Garder la grille, les poignées et les panneaux",
    );
    click(&mut editor, "Prendre la capture");
    let taken = wait(&mut editor, 2);
    assert_eq!(taken.size, WINDOW);
    if let Some(dir) = std::env::var_os("SE_SHOT_DIR") {
        std::fs::copy(&taken.path, Path::new(&dir).join("fenetre.png")).unwrap();
    }
    editor.frames(20).unwrap();
    assert!(button(&editor, "Ouvrir le dossier").is_some());
    assert!(button(&editor, "Copier l'image").is_some());
    editor.frames(700).unwrap();
    assert!(button(&editor, "Copier l'image").is_none(), "elle s'efface");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn an_ai_gets_the_same_file_and_the_picture() {
    let (mut editor, dir) = open("ia", "plateforme-2d");
    let ask = |editor: &mut HeadlessEditor, args: Value| {
        let (request, mut reply) = McpRequest::new("test", "capture_view", args);
        editor.state.ask_tool(request);
        let start = Instant::now();
        loop {
            if let Ok(answer) = reply.try_recv() {
                return answer;
            }
            assert!(start.elapsed() < Duration::from_secs(60));
            editor.frame().unwrap();
        }
    };
    editor.state.play();
    editor.frames(4).unwrap();
    let answer = ask(&mut editor, json!({ "size": "4k" })).unwrap();
    let [ToolContent::Text(text), ToolContent::Png(png)] = answer.as_slice() else {
        panic!("texte et image attendus");
    };
    let text: Value = serde_json::from_str(text).unwrap();
    let file = PathBuf::from(text["file"].as_str().unwrap());
    let folder = editor.state.shots_dir();
    assert_eq!(file.parent().unwrap(), folder);
    assert_eq!(read(&file).dimensions(), (3840, 2160));
    let sent = image::load_from_memory(png).unwrap();
    assert_eq!((sent.width(), sent.height()), (1920, 1080));
    assert_eq!(editor.state.mode(), PlayMode::Playing);

    let error = ask(&mut editor, json!({ "size": "8k" })).unwrap_err();
    assert!(error.contains("1080p"), "{error}");
    let both = json!({ "size": "4k", "with_editor": true });
    let error = ask(&mut editor, both).unwrap_err();
    assert!(error.contains("with_editor"), "{error}");
    ask(&mut editor, json!({ "with_editor": true })).unwrap();
    editor.state.stop();

    // Rien de tout cela ne part dans le jeu exporté.
    let project = editor.state.project.as_ref().unwrap();
    assert_eq!(folder, project.dir.join("captures"));
    let assets = project.dir.join(&project.settings.assets);
    assert!(!folder.starts_with(&assets));
    let ignored = std::fs::read_to_string(project.dir.join(".gitignore")).unwrap();
    assert!(ignored.lines().any(|l| l == "captures/"), "{ignored}");
    // Un projet dont les assets sont à la racine : dans un dossier caché, que l'export saute.
    editor.state.project.as_mut().unwrap().settings.assets = ".".to_owned();
    ask(&mut editor, json!({})).unwrap();
    let hidden = editor.state.shots.last.clone().unwrap().path;
    let root = editor.state.project.as_ref().unwrap().dir.clone();
    let name = hidden.file_name().unwrap().to_string_lossy().into_owned();
    assert!(hidden.starts_with(root.join(".simpleengine")));
    let mut settings = editor.state.project.as_ref().unwrap().settings.clone();
    settings.start_scene = format!("assets/{}", settings.start_scene);
    let archive = dir.join("jeu.sepak");
    se_build::write_pak(&settings, &root, &archive).unwrap();
    let archive = std::fs::read(&archive).unwrap();
    let holds = |name: &str| archive.windows(name.len()).any(|w| w == name.as_bytes());
    assert!(holds("start") || holds(".sescene"), "archive lisible");
    assert!(!holds(&format!(".simpleengine/captures/{name}")) && !holds(".simpleengine"));
    let _ = std::fs::remove_dir_all(dir);
}

/// Critère de la phase 220 sur le PC fixe : `SE_PROJET` donne un autre projet que le modèle 3D.
#[test]
#[ignore = "mesure : carte graphique et mode release nécessaires"]
fn a_4k_shot_holds_the_game_less_than_100_ms() {
    let (mut editor, dir) = open("mesure", "collecte-3d");
    if let Some(project) = std::env::var_os("SE_PROJET") {
        let project = Path::new(&project).to_owned();
        editor.state.open_project(&project).unwrap();
        editor.frames(60).unwrap();
    }
    editor.set_render_scale(1.0);
    let timed = |editor: &mut HeadlessEditor, frames: u32| {
        let mut longest = Duration::ZERO;
        for _ in 0..frames {
            let start = Instant::now();
            editor.frame().unwrap();
            editor.wait_gpu().unwrap();
            longest = longest.max(start.elapsed());
        }
        longest
    };
    let folder = editor.state.shots_dir();
    let mut worst = Duration::ZERO;
    let mut count = 0;
    // La qualité par défaut d'un jeu, puis la plus lourde.
    for quality in ["high", "ultra"] {
        editor
            .state
            .run_tool("set_render_quality", json!({ "quality": quality }))
            .unwrap();
        editor.state.play();
        timed(&mut editor, 120);
        let usual = timed(&mut editor, 120);
        for _ in 0..5 {
            count += 1;
            let before = editor.state.engine.tick_count();
            editor.state.take_shot(ShotSize::UltraHd);
            // Jusqu'à l'image suivante de la vue, carte graphique comprise.
            let start = Instant::now();
            timed(&mut editor, 1);
            while editor.state.shots.holds_view() {
                timed(&mut editor, 1);
            }
            timed(&mut editor, 1);
            let whole = start.elapsed();
            let longest = timed(&mut editor, 110);
            let ticks = editor.state.engine.tick_count() - before;
            let taken = wait(&mut editor, count);
            println!(
                "4K, qualité {quality} : vue figée {:?}, {whole:?} jusqu'à la vue suivante, échelle {}, puis {longest:?} au plus (d'habitude {usual:?}, GPU {:?} ms), {ticks} ticks",
                taken.held,
                taken.scale,
                editor.viewport.image_cost_ms()
            );
            // Au-delà de 250 ms, la boucle de la fenêtre laisse tomber des ticks.
            worst = worst.max(taken.held).max(whole).max(longest);
            std::fs::remove_file(&taken.path).unwrap();
        }
        // Pour information : tous les pixels, sans limite de temps.
        count += 1;
        editor.state.take_shot(Wanted {
            size: ShotSize::UltraHd,
            all_pixels: true,
            ..Wanted::default()
        });
        let taken = wait(&mut editor, count);
        println!(
            "4K, qualité {quality}, tous les pixels : vue figée {:?}",
            taken.held
        );
        std::fs::remove_file(&taken.path).unwrap();
        editor.state.stop();
        editor.frames(4).unwrap();
    }
    assert!(worst < Duration::from_millis(100), "{worst:?}");
    assert!(folder.is_dir());
    let _ = std::fs::remove_dir_all(dir);
}
