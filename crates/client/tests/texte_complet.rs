//! Phase 143 : toutes les écritures. « Traduis le menu de mon jeu en arabe et en hindi » et « le
//! chat accepte le japonais », uniquement par les outils MCP, puis dans la ligne de chat du
//! client. `SE_TEXTE_PNG=<dossier>` garde les captures.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use client::capture::Capturer;
use client::chat_overlay::ChatOverlay;
use client::game_io::GameIo;
use client::text_entry::{Entry, translate};
use glam::Vec2;
use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_render::{Camera2d, ImageData, OffscreenRenderer, TextureFilter};
use se_ui::RichText;
use serde_json::{Value, json};
use winit::event::{Ime, WindowEvent};

const SIZE: (u32, u32) = (1280, 720);

fn keep(name: &str, png: &[u8]) {
    if let Ok(dir) = std::env::var("SE_TEXTE_PNG") {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(Path::new(&dir).join(name), png).unwrap();
    }
}

/// Nombre de pixels proches de cette couleur (sRGB) dans une zone de l'image.
fn count(image: &ImageData, color: [u8; 3], x: std::ops::Range<u32>) -> usize {
    let w = image.width() as usize;
    image
        .rgba()
        .chunks(4)
        .enumerate()
        .filter(|(i, p)| {
            x.contains(&((i % w) as u32)) && (0..3).all(|c| p[c].abs_diff(color[c]) < 40)
        })
        .count()
}

struct Rig {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    root: PathBuf,
    capturer: Capturer,
    png: Vec<u8>,
}

impl Rig {
    /// Jeu vide, comme un projet neuf : aucune police, aucun écran, aucune traduction.
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("se_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("ui")).unwrap();
        let mut engine = Engine::new(20.0).unwrap();
        let (loaded, messages) = client::game_ui::load_flow(&mut engine.world, &root, None);
        assert!(loaded, "{messages:?}");
        Self {
            engine,
            history: CommandHistory::default(),
            run: RunState { paused: true },
            log: McpLog::default(),
            capturer: Capturer::new(root.clone(), TextureFilter::Linear),
            root,
            png: Vec::new(),
        }
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Value, String> {
        let (request, mut rx) = McpRequest::new("test", tool, args);
        let capturer = &mut self.capturer;
        let mut capture =
            |engine: &mut Engine, r: &se_mcp::ScreenshotRequest| capturer.capture(engine, r);
        let mut ctx = ToolContext {
            engine: &mut self.engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut self.log,
            assets_root: &self.root,
            screenshot: Some(&mut capture),
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        let mut out = Value::Null;
        for c in rx.try_recv().unwrap()? {
            match c {
                ToolContent::Text(t) => out = serde_json::from_str(&t).unwrap_or(Value::String(t)),
                ToolContent::Json(v) => out = v,
                ToolContent::Png(p) => self.png = p,
            }
        }
        Ok(out)
    }

    fn ok(&mut self, tool: &str, args: Value) -> Value {
        self.call(tool, args.clone())
            .unwrap_or_else(|e| panic!("{tool} {args} : {e}"))
    }

    fn shot(&mut self, name: &str) -> ImageData {
        self.ok("screenshot", json!({"width": SIZE.0, "height": SIZE.1}));
        keep(name, &self.png);
        ImageData::from_png_bytes(&self.png, name).unwrap()
    }

    fn rect(&mut self, id: &str) -> [f64; 4] {
        let list = self.ok("ui_list", json!({}));
        let widget = list["widgets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|w| w["key"] == id)
            .unwrap_or_else(|| panic!("{id} absent : {list}"))
            .clone();
        serde_json::from_value(widget["rect"].clone()).unwrap()
    }
}

fn menu() -> Value {
    json!({ "version": 1, "name": "menu", "focus": "menu.play", "root": {
        "type": "panel", "background": "#18191c", "padding": 80, "gap": 18, "children": [
            {"type": "text", "id": "menu.title", "text": "@menu.title", "size": 54},
            {"type": "text", "id": "menu.help", "text": "@menu.help", "size": 22, "rich": true,
             "wrap": true, "width": 560},
            {"type": "button", "id": "menu.play", "text": "@menu.play", "action": "play", "width": 320},
            {"type": "input", "id": "menu.name", "text": "@menu.name", "action": "named", "width": 420, "size": 20}
        ]
    }})
}

#[test]
fn the_ai_translates_a_menu_into_arabic_and_hindi() {
    let mut rig = Rig::new("texte143_menu");
    rig.ok("ui_write_screen", json!({ "screen": menu() }));
    rig.ok("ui_open", json!({ "screen": "menu" }));
    for (language, name, strings) in [
        (
            "en",
            "English",
            json!({"menu.title": "The lost city", "menu.play": "Play", "menu.name": "Your name",
                "menu.help": "Find [b]three keys[/b] and open [color=#f2782a]the golden gate[/color] before night falls."}),
        ),
        (
            "ar",
            "العربية",
            json!({"menu.title": "المدينة المفقودة", "menu.play": "العب", "menu.name": "اسمك",
                "menu.help": "اعثر على [b]ثلاثة مفاتيح[/b] وافتح [color=#f2782a]البوابة الذهبية[/color] قبل حلول الليل."}),
        ),
        (
            "hi",
            "हिन्दी",
            json!({"menu.title": "खोया हुआ शहर", "menu.play": "खेलें", "menu.name": "आपका नाम",
                "menu.help": "[b]तीन चाबियाँ[/b] खोजें और रात होने से पहले [color=#f2782a]सुनहरा द्वार[/color] खोलें।"}),
        ),
    ] {
        rig.ok(
            "set_translations",
            json!({"dir": "i18n", "language": language, "name": name, "strings": strings}),
        );
    }
    // Le client relit le dossier `i18n` à chaud.
    let _io = GameIo::load(&mut rig.engine.world, &rig.root.clone());

    rig.ok("set_language", json!({"language": "en"}));
    let english = rig.shot("menu_en.png");
    let play = rig.rect("menu.play");
    assert!(play[0] < 100.0, "à gauche en anglais : {play:?}");
    assert!(count(&english, [0xf2, 0x78, 0x2a], 0..640) > 100);

    rig.ok("set_language", json!({"language": "ar"}));
    let arabic = rig.shot("menu_ar.png");
    // En miroir : la même marge, mais à droite, pour l'image comme pour la souris.
    let mirrored = rig.rect("menu.play");
    assert!(
        (mirrored[0] + mirrored[2] - (1280.0 - play[0])).abs() < 1.0,
        "{mirrored:?}"
    );
    assert_eq!(count(&arabic, [0xf2, 0x78, 0x2a], 0..500), 0);
    assert!(count(&arabic, [0xf2, 0x78, 0x2a], 640..1280) > 100);
    let list = rig.ok("ui_list", json!({})).to_string();
    assert!(list.contains("العب") && !list.contains("@menu"), "{list}");

    rig.ok("set_language", json!({"language": "hi"}));
    rig.shot("menu_hi.png");
    assert!((rig.rect("menu.play")[0] - play[0]).abs() < 1.0);

    // Saisie japonaise : le brouillon se voit, puis le mot validé le remplace.
    let draft = rig.ok(
        "ui_type",
        json!({"id": "menu.name", "text": "たなか", "composing": true}),
    );
    assert_eq!(draft["value"], "");
    rig.shot("menu_saisie.png");
    let done = rig.ok("ui_type", json!({"text": "田中", "submit": true}));
    assert_eq!(done["value"], "田中");
    assert!(done["events"].to_string().contains("named"), "{done}");
    let err = rig
        .call("ui_type", json!({"id": "menu.play", "text": "x"}))
        .unwrap_err();
    assert!(err.contains("menu.name"), "{err}");

    // Tout s'annule, du dernier geste au premier : les trois traductions, puis l'écran écrit.
    for language in ["hi", "ar", "en"] {
        let file = rig.root.join(format!("i18n/{language}.json"));
        assert!(file.exists(), "{language}");
        rig.ok("undo", json!({}));
        assert!(!file.exists(), "{language}");
    }
    rig.ok("undo", json!({}));
    assert!(!rig.root.join("ui/menu.seui").exists());
    let _ = std::fs::remove_dir_all(&rig.root);
}

#[test]
fn a_hud_sentence_mixes_bold_colors_and_an_icon() {
    let mut rig = Rig::new("texte143_hud");
    std::fs::create_dir_all(rig.root.join("ui/icones")).unwrap();
    let icon = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/test/smiley_16.png");
    std::fs::copy(icon, rig.root.join("ui/icones/ami.png")).unwrap();
    let text = "Suis [icon=ui/icones/ami.png] [b]Ana[/b] vers [color=#20c0ff]le port[/color]";
    rig.ok(
        "create_entity",
        json!({"components": {"UiLabel": {"text": text, "size": 40, "rich": true}}}),
    );
    let image = rig.shot("hud_riche.png");
    assert!(count(&image, [0x20, 0xc0, 0xff], 0..1280) > 100, "couleur");
    assert!(count(&image, [0xff, 0xd0, 0x40], 0..1280) > 50, "icône");
    let _ = std::fs::remove_dir_all(&rig.root);
}

#[test]
fn chat_accepts_japanese_typed_with_an_input_method() {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut chat = ChatOverlay::new(&assets);
    for (name, text) in [
        ("Ana", "[b]pas une balise[/b]"),
        ("سلمى", "مرحبا بالجميع 123"),
        ("अर्जुन", "नमस्ते दोस्तों"),
    ] {
        let message = se_chat::ChatMessage::from_json(&json!({
            "id": 1, "tick": 1, "channel": "global", "kind": "say",
            "from": 3, "from_name": name, "text": text,
        }))
        .unwrap();
        chat.push_message(&message);
    }
    chat.start_typing();
    let send = |chat: &mut ChatOverlay, ime: Ime| match translate(
        &WindowEvent::Ime(ime),
        chat.composing(),
    ) {
        Entry::Edit(edit) => chat.edit(&edit),
        other => assert_eq!(other, Entry::Taken),
    };
    send(&mut chat, Ime::Enabled);
    send(&mut chat, Ime::Preedit("こんにちは".into(), Some((0, 15))));
    send(&mut chat, Ime::Commit("こんにちは".into()));
    send(&mut chat, Ime::Preedit("せかい".into(), Some((0, 9))));
    assert!(chat.composing());

    let mut renderer = OffscreenRenderer::new(SIZE.0, SIZE.1).unwrap();
    let camera = Camera2d::new(Vec2::ZERO, 10.0);
    let sprites = chat
        .sprites(&mut renderer, &camera, SIZE, &|_| None)
        .unwrap();
    let image = renderer.render(&camera, &sprites).unwrap();
    keep("chat_ja.png", &image.to_png().unwrap());
    // La liste de mots de l'IME s'ouvre au bout du texte, dans le champ.
    let caret = chat.typed_line().unwrap().caret;
    assert!(
        caret.x > 100.0 && caret.x < 300.0 && caret.y > 600.0,
        "{caret:?}"
    );

    send(&mut chat, Ime::Commit("世界".into()));
    assert_eq!(chat.submit().as_deref(), Some("こんにちは世界"));
    assert!(chat.typed_line().is_none());
}

#[test]
fn scripts_are_shaped_not_just_drawn_letter_by_letter() {
    let font = se_ui::Font::for_project("absent").unwrap();
    assert!(font.missing_glyphs("Aé Я שלום سلام नमस्ते 日本").is_empty());
    let sum = |t: &str| -> f32 {
        t.chars()
            .map(|c| font.measure(&c.to_string(), 40.0).0)
            .sum()
    };
    // Lettres liées ou réunies : le mot n'a pas la largeur de ses lettres isolées.
    for word in ["سلام", "क्षत्रिय"] {
        let (w, h) = font.measure(word, 40.0);
        assert!(w > 20.0 && (sum(word) - w).abs() > 4.0, "{word} : {w}");
        assert!((h - font.line_height(40.0)).abs() < 0.01);
    }
    // Un long texte arabe se coupe en lignes, une icône prend sa place.
    let text = RichText::parse("مرحبا [icon=x.png] بالجميع في المدينة المفقودة");
    let (one, line) = font.measure_rich(&text, 30.0, None);
    let (w, h) = font.measure_rich(&text, 30.0, Some(one * 0.6));
    assert!(w <= one * 0.6 + 0.5 && h > line * 1.9, "{w} × {h}");
}
