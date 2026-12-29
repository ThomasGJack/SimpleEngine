//! Phase 217 : le testeur joue seul à de vrais jeux, trouve les défauts cachés et n'en invente
//! pas.
#![allow(clippy::unwrap_used)]

mod commun;

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use commun::Bench;
use editor::headless::HeadlessEditor;
use editor::state::EditorState;
use egui::PointerButton;
use se_mcp::ToolContent;
use se_tester::{Defect, Kind, Options, Report};
use serde_json::{Value, json};

/// Teste le jeu du banc et attend le rapport.
fn tested(bench: &mut Bench, seconds: u64) -> Arc<Report> {
    let options = Options {
        budget: Duration::from_secs(seconds),
        ..Options::default()
    };
    tested_with(bench, options)
}

fn tested_with(bench: &mut Bench, options: Options) -> Arc<Report> {
    bench.state.test_my_game(options).unwrap();
    let desk = bench.state.tester();
    let assets = bench.state.assets_root.clone();
    let started = Instant::now();
    let mut shown = String::new();
    while let Some((status, _)) = desk.progress(&assets).running {
        let line = format!(
            "{} : {:.0} s de jeu, {} parties, {} zones, {} soupçons {:?}",
            status.stage, status.played, status.games, status.zones, status.suspects, status.doing
        );
        if line != shown {
            println!("{:4} s {line}", started.elapsed().as_secs());
            shown = line;
        }
        std::thread::sleep(Duration::from_secs(2));
    }
    let progress = desk.progress(&assets);
    assert_eq!(progress.error, None);
    progress.report.unwrap()
}

/// Essai à la main : `SE_JEU=plateforme-2d SE_SECONDES=60 cargo test -p editor --test testeur
/// un_jeu -- --ignored --nocapture`.
#[test]
#[ignore = "essai à la main"]
fn un_jeu() {
    let game = std::env::var("SE_JEU").unwrap_or_else(|_| "plateforme-2d".to_owned());
    let seconds = std::env::var("SE_SECONDES").map_or(60, |s| s.parse().unwrap());
    let mut bench = if game == "circuit" {
        Bench::example(&game)
    } else {
        Bench::new(&game)
    };
    let report = tested(&mut bench, seconds);
    println!("{}", report.text());
    println!("vitesse ×{:.0}", report.speed());
    println!("{}", Report::folder(&bench.state.assets_root).display());
}

/// Un défaut caché dans un jeu, et comment le reconnaître dans le rapport.
struct Hidden {
    name: &'static str,
    is: fn(&Defect) -> bool,
}

/// Jeu dont on change la scène et les scripts, comme le ferait une personne distraite.
struct Trapped {
    bench: Bench,
    scene: Value,
    hidden: Vec<Hidden>,
}

impl Trapped {
    fn new(bench: Bench) -> Self {
        let path = bench.state.scene_path.clone().unwrap();
        let scene = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        Self {
            bench,
            scene,
            hidden: Vec::new(),
        }
    }

    fn hide(&mut self, name: &'static str, is: fn(&Defect) -> bool) {
        self.hidden.push(Hidden { name, is });
    }

    /// Composants d'un objet de la scène.
    fn object(&mut self, name: &str) -> &mut Value {
        self.scene["entities"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .map(|e| &mut e["components"])
            .find(|c| c["Name"] == name)
            .unwrap_or_else(|| panic!("objet « {name} » absent"))
    }

    fn remove(&mut self, name: &str, component: &str) {
        self.object(name)
            .as_object_mut()
            .unwrap()
            .remove(component)
            .unwrap();
    }

    fn add(&mut self, components: Value) {
        self.scene["entities"]
            .as_array_mut()
            .unwrap()
            .push(json!({ "components": components }));
    }

    fn script(&self, file: &str, from: &str, to: &str) {
        let path = self.bench.state.assets_root.join("scripts").join(file);
        let text = std::fs::read_to_string(&path)
            .unwrap()
            .replace("\r\n", "\n");
        assert!(text.contains(from), "« {from} » absent de {file}");
        std::fs::write(path, text.replace(from, to)).unwrap();
    }

    /// Lance le test et compare : défauts trouvés, manqués, fausses alertes.
    fn check(mut self, seconds: u64) -> (usize, usize, Self) {
        let path = self.bench.state.scene_path.clone().unwrap();
        std::fs::write(&path, self.scene.to_string()).unwrap();
        self.bench.state.open_scene(&path);
        let report = tested(&mut self.bench, seconds);
        println!("{}", report.text());
        let mut found = 0;
        for hidden in &self.hidden {
            let seen = report.defects.iter().any(hidden.is);
            println!("{} {}", if seen { "trouvé" } else { "MANQUÉ" }, hidden.name);
            found += usize::from(seen);
        }
        let mut wrong = 0;
        for defect in &report.defects {
            assert!(
                defect.replays,
                "la partie de « {} » ne se rejoue pas à l'identique",
                defect.what
            );
            if !self.hidden.iter().any(|h| (h.is)(defect)) {
                println!("FAUSSE ALERTE {:?} : {}", defect.kind, defect.what);
                wrong += 1;
            }
        }
        println!(
            "vitesse ×{:.0}, {} soupçons écartés, {found}/{} trouvés, {wrong} fausse(s) alerte(s)",
            report.speed(),
            report.dropped,
            self.hidden.len()
        );
        (found, wrong, self)
    }
}

fn about(defect: &Defect, name: &str) -> bool {
    defect.entity_name.as_deref() == Some(name)
}

/// Jeu de plateforme, sept défauts.
fn trapped_platformer() -> Trapped {
    let mut game = Trapped::new(Bench::new("plateforme-2d"));
    game.remove("plateforme 4", "Collider");
    game.remove("plateforme 4", "RigidBody");
    game.hide("plateforme que l'on traverse", |d| {
        d.kind == Kind::Hole && about(d, "plateforme 4")
    });
    game.object("piece 7")["Transform"]["translation"] = json!([-7, 7]);
    game.hide("pièce trop haute", |d| {
        d.kind == Kind::Impossible && about(d, "piece 7")
    });
    game.script(
        "pics.luau",
        "body.velocity = { 0, 0 }",
        "body.velocity = { 0, 0 }\n                local lives = entity.get(id, \"Data\").lives - 1",
    );
    game.hide("erreur de script sur les pics", |d| {
        d.kind == Kind::ScriptError && d.what.contains("pics.luau")
    });
    game.script("piece.luau", "audio/piece.ogg", "audio/pieces.ogg");
    game.hide("son de pièce absent", |d| d.kind == Kind::MissingSound);
    game.object("consigne")["UiLabel"]["position"] = json!([1100, 660]);
    game.hide("consigne coupée au bord", |d| d.kind == Kind::CutText);
    game.add(json!({
        "Name": "muret",
        "Transform": { "translation": [-12.3, -3] },
        "Sprite": { "image": "images/sol.png", "size": [0.5, 4] },
        "RigidBody": { "kind": "fixed" },
        "Collider": { "shape": { "box": { "half_extents": [0.25, 2] } } }
    }));
    game.hide("puits sans sortie derrière le muret", |d| {
        d.kind == Kind::Trap
    });
    game.script(
        "partie.luau",
        "data.taken = false",
        "data.taken = data.taken",
    );
    game.hide("recommencer garde les pièces prises", |d| {
        d.kind == Kind::BadRestart
    });
    game
}

/// Jeu en 3D, sept défauts.
fn trapped_island() -> Trapped {
    let mut game = Trapped::new(Bench::new("collecte-3d"));
    game.remove("arbre 4", "Collider3d");
    game.hide("arbre que l'on traverse", |d| {
        d.kind == Kind::Hole && about(d, "arbre 4")
    });
    game.script(
        "heros.luau",
        "p[2] < -20 or settings.respawn",
        "settings.respawn",
    );
    // Sans la mer, le héros ne nage plus : il tombe.
    game.remove("mer", "Water");
    game.hide("chute sans fin au bord de l'île", |d| {
        d.kind == Kind::EndlessFall
    });
    // Trop hauts pour s'y agripper.
    for (name, x, z, sx, sz) in [
        ("mur nord", 12.0, 5.5, 5.4, 0.4),
        ("mur sud", 12.0, 10.5, 5.4, 0.4),
        ("mur ouest", 9.5, 8.0, 0.4, 5.4),
        ("mur est", 14.5, 8.0, 0.4, 5.4),
    ] {
        game.add(json!({
            "Name": name,
            "Transform3d": { "translation": [x, 4, z], "scale": [sx, 8, sz] },
            "Model3d": { "model": "@cube" },
            "Collider3d": { "shape": { "box": { "half_extents": [0.5, 0.5, 0.5] } } }
        }));
    }
    game.hide("cristal enfermé entre quatre murs", |d| {
        d.kind == Kind::Impossible && about(d, "cristal 3")
    });
    game.script(
        "heros.luau",
        "    -- Direction demandée",
        "    if p[1] < -15 then\n        local x = 0\n        for i = 1, 2000000 do\n            x += math.sin(i)\n        end\n    end\n    -- Direction demandée",
    );
    game.hide("ralentissement à l'ouest", |d| d.kind == Kind::Slow);
    game.script("cristal.luau", "audio/cristal.ogg", "audio/cristaux.ogg");
    game.hide("son du cristal absent", |d| d.kind == Kind::MissingSound);
    game.object("caisse 3")["Model3d"]["model"] = json!("models/caise.glb");
    game.hide("modèle de caisse absent", |d| d.kind == Kind::MissingImage);
    game.script(
        "partie.luau",
        "    local label = entity.get(self, \"UiLabel\")",
        "    if crystals >= 2 then\n        text = text .. \" Bonus : \" .. tostring(data.bonus)\n    end\n    local label = entity.get(self, \"UiLabel\")",
    );
    game.hide("« nil » affiché au score", |d| {
        d.kind == Kind::BrokenText
    });
    game
}

/// Jeu de voiture, six défauts.
fn trapped_circuit() -> Trapped {
    let mut game = Trapped::new(Bench::example("circuit"));
    game.script(
        "voiture.luau",
        "input.just_pressed(\"restart\") or outside",
        "false",
    );
    game.script("course.luau", "input.just_pressed(\"restart\")", "false");
    game.hide("la voiture sort du terrain", |d| d.kind == Kind::OffMap);
    game.hide("la touche R ne fait rien", |d| d.kind == Kind::DeadButton);
    game.script(
        "voiture.luau",
        "data.speed = math.max(data.speed, -6)",
        "if data.speed < -5 then\n        data.speed += data.reverse_grip\n    end\n    data.speed = math.max(data.speed, -6)",
    );
    game.hide("erreur de script en marche arrière", |d| {
        d.kind == Kind::ScriptError
    });
    game.script("course.luau", "audio/tour.ogg", "audio/tours.ogg");
    game.hide("son du tour absent", |d| d.kind == Kind::MissingSound);
    game.object("arbre 7")["Model3d"]["model"] = json!("@arbr");
    game.hide("modèle d'arbre absent", |d| d.kind == Kind::MissingImage);
    game.script(
        "course.luau",
        "    race.time += dt\n",
        "    race.time += dt\n    if race.lap > 1 and race.time > 1.5 then\n        local t = entity.get(car, \"Transform3d\")\n        t.translation = entity.get(car, \"Data\").start\n        t.rotation = { 0, 0, 0 }\n        entity.set(car, \"Transform3d\", t)\n        race.next, race.time = 1, 0\n    end\n",
    );
    game.hide("deuxième tour infaisable", |d| {
        matches!(d.kind, Kind::TooHard | Kind::Impossible)
    });
    game
}

/// Durée de recherche d'un essai long (s) : dix minutes, le critère de la phase.
fn search_time() -> u64 {
    std::env::var("SE_SECONDES").map_or(600, |s| s.parse().unwrap())
}

/// Une petite partie du critère, à chaque passage des tests : le jeu de voiture.
#[test]
fn les_defauts_du_jeu_de_voiture_se_trouvent_vite() {
    let game = trapped_circuit();
    let (found, wrong, _) = game.check(60);
    assert!(found >= 3, "{found} défauts trouvés sur 6");
    assert!(wrong < 3, "{wrong} fausses alertes");
}

/// Critère : vingt défauts cachés dans trois jeux, au moins seize trouvés, moins de trois fausses
/// alertes par jeu, au moins dix fois plus vite que le temps réel. `SE_SECONDES` : recherche par
/// jeu.
#[test]
#[ignore = "dix minutes par jeu, en release : voir docs/testeur-ia.md"]
fn vingt_defauts() {
    let seconds = search_time();
    let mut total = 0;
    for game in [trapped_platformer(), trapped_island(), trapped_circuit()] {
        let (found, wrong, mut game) = game.check(seconds);
        assert!(wrong < 3, "{wrong} fausses alertes");
        let assets = game.bench.state.assets_root.clone();
        let report = game.bench.state.tester().report(&assets).unwrap();
        assert!(report.speed() >= 10.0, "vitesse ×{:.1}", report.speed());
        total += found;
    }
    println!("{total} défauts trouvés sur 20");
    assert!(total >= 16, "{total} défauts trouvés sur 20");
}

/// Un jeu qui marche ne reçoit presque aucun reproche.
#[test]
#[ignore = "dix minutes par jeu, en release : voir docs/testeur-ia.md"]
fn jeux_intacts() {
    let mut unfair = Vec::new();
    for id in [
        "plateforme-2d",
        "collecte-3d",
        "circuit",
        "attrape-etoiles",
        "survie",
    ] {
        if !chosen(id) {
            continue;
        }
        let report = tested(&mut open(id), search_time());
        println!("{id}\n{}", report.text());
        if report.defects.len() >= 3 {
            unfair.push(format!("{id} : {} reproches", report.defects.len()));
        }
    }
    assert!(unfair.is_empty(), "{unfair:?}");
}

/// `SE_JEU` limite un essai à un jeu.
fn chosen(id: &str) -> bool {
    std::env::var("SE_JEU").map_or(true, |only| only == id)
}

/// Un modèle de l'éditeur ou un exemple du moteur.
fn open(id: &str) -> Bench {
    if matches!(id, "plateforme-2d" | "collecte-3d") {
        Bench::new(id)
    } else {
        Bench::example(id)
    }
}

/// Endroits où un joueur peut poser les pieds, calculés d'après la scène et non d'après le
/// testeur : colonnes du sol en 3D, dessus des plateformes en 2D.
fn reachable(id: &str, size: f32) -> BTreeSet<[i32; 3]> {
    let cell = |v: f32| (v / size).floor() as i32;
    let mut out = BTreeSet::new();
    if id == "plateforme-2d" {
        // Dessus des sols : centre, demi-largeur, hauteur du héros posé dessus.
        for (x, wide, y) in [
            (0.0, 13.0, -4.5),
            (-6.0, 2.0, -2.025),
            (-1.0, 2.0, -0.125),
            (4.0, 2.0, 1.675),
            (9.5, 2.0, -0.025),
            (-6.5, 2.0, 2.475),
        ] {
            let steps = (wide * 4.0) as i32;
            for i in -steps..=steps {
                out.insert([cell(x + i as f32 * 0.25), cell(y), 0]);
            }
        }
        return out;
    }
    let (wide, deep) = if id == "circuit" {
        (65.0, 50.0)
    } else {
        (20.0, 20.0)
    };
    for x in cell(-wide)..=cell(wide) {
        for z in cell(-deep)..=cell(deep) {
            let center = |c: i32| (c as f32 + 0.5) * size;
            if center(x).abs() < wide && center(z).abs() < deep {
                out.insert([x, 0, z]);
            }
        }
    }
    out
}

/// Critère : au moins 90 % des endroits qu'un joueur peut atteindre sont visités.
#[test]
#[ignore = "jusqu'à une heure par jeu, en release : voir docs/testeur-ia.md"]
fn neuf_zones_sur_dix() {
    let mut missed = Vec::new();
    for id in ["plateforme-2d", "collecte-3d", "circuit"] {
        if !chosen(id) {
            continue;
        }
        let mut bench = open(id);
        let options = Options {
            budget: Duration::from_secs(search_time()),
            stop_when_quiet: false,
            ..Options::default()
        };
        let report = tested_with(&mut bench, options);
        let wanted = reachable(id, report.zone_size);
        let flat = id == "plateforme-2d";
        let seen: BTreeSet<[i32; 3]> = report
            .zones
            .iter()
            .map(|a| {
                if flat {
                    a.cell
                } else {
                    [a.cell[0], 0, a.cell[2]]
                }
            })
            .collect();
        let count = wanted.intersection(&seen).count();
        let share = count as f64 / wanted.len() as f64;
        println!(
            "{id} : {count} zones sur {} ({:.0} %), côté {:.1} m, vitesse ×{:.0}",
            wanted.len(),
            share * 100.0,
            report.zone_size,
            report.speed()
        );
        if share < 0.9 {
            missed.push(format!("{id} : {:.0} % des zones", share * 100.0));
        }
    }
    assert!(missed.is_empty(), "{missed:?}");
}

fn wait(bench: &mut Bench) -> Value {
    let started = Instant::now();
    loop {
        let status = json_of(&bench.tool("tester_status", json!({})));
        if status["running"].is_null() {
            assert!(status["error"].is_null(), "{status}");
            return status;
        }
        assert!(started.elapsed() < Duration::from_secs(300), "{status}");
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn json_of(parts: &[ToolContent]) -> Value {
    parts
        .iter()
        .find_map(|p| match p {
            ToolContent::Json(v) => Some(v.clone()),
            _ => None,
        })
        .unwrap()
}

/// « Joue à mon jeu et dis-moi ce qui ne va pas », puis « corrige » : tout par MCP.
#[test]
fn une_ia_teste_corrige_et_verifie() {
    let mut game = Trapped::new(Bench::new("plateforme-2d"));
    game.script("piece.luau", "audio/piece.ogg", "audio/pieces.ogg");
    game.object("consigne")["UiLabel"]["position"] = json!([1100, 660]);
    let path = game.bench.state.scene_path.clone().unwrap();
    std::fs::write(&path, game.scene.to_string()).unwrap();
    game.bench.state.open_scene(&path);
    let bench = &mut game.bench;
    let error = bench
        .state
        .run_tool("tester_report", json!({}))
        .unwrap_err();
    assert!(error.contains("tester_play"), "{error}");
    let scene =
        se_core::scene_to_string(&mut bench.state.engine.world, &bench.state.engine.registry)
            .unwrap();

    bench.tool("tester_play", json!({ "minutes": 0.4 }));
    let error = bench.state.run_tool("tester_play", json!({})).unwrap_err();
    assert!(error.contains("déjà en cours"), "{error}");
    wait(bench);

    // Le rapport : du texte simple, des faits et la carte.
    let parts = bench.tool("tester_report", json!({}));
    assert!(matches!(&parts[0], ToolContent::Text(t) if t.contains("amusant")));
    assert!(parts.iter().any(|p| matches!(p, ToolContent::Png(_))));
    let report = json_of(&parts);
    let find = |kind: &str, report: &Value| {
        report["defects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["kind"] == kind)
            .unwrap_or_else(|| panic!("{kind} absent : {report}"))
            .clone()
    };
    // Le jeu n'a pas été touché.
    let now = se_core::scene_to_string(&mut bench.state.engine.world, &bench.state.engine.registry)
        .unwrap();
    assert!(now == scene, "la scène a changé pendant le test");

    for kind in ["missing_sound", "cut_text"] {
        let defect = find(kind, &report);
        assert_eq!(defect["replays_identically"], true);
        assert!(std::path::Path::new(defect["session"].as_str().unwrap()).is_file());
        let number = json!({ "defect": defect["defect"] });
        bench.tool("tester_show", number.clone());
        bench.tool("tester_fix", number);
        wait(bench);
        let after = json_of(&bench.tool("tester_report", json!({})));
        assert_eq!(find(kind, &after)["state"], "fixed", "{kind}");
    }
    let script = bench.state.assets_root.join("scripts/piece.luau");
    assert!(
        std::fs::read_to_string(&script)
            .unwrap()
            .contains("audio/piece.ogg")
    );
    // Chaque correction s'annule d'un seul geste.
    bench.tool("undo", json!({}));
    bench.tool("undo", json!({}));
    assert!(
        std::fs::read_to_string(&script)
            .unwrap()
            .contains("audio/pieces.ogg")
    );
    let error = bench
        .state
        .run_tool("tester_show", json!({ "defect": 99 }))
        .unwrap_err();
    assert!(error.contains("99"), "{error}");
}

/// Un débutant clique une fois et lit la liste. `SE_SHOT_DIR` garde une capture.
#[test]
fn un_clic_puis_la_liste_des_defauts() {
    let mut game = trapped_platformer();
    let path = game.bench.state.scene_path.clone().unwrap();
    std::fs::write(&path, game.scene.to_string()).unwrap();
    game.bench.state.open_scene(&path);
    let spare = Bench::empty("testeur");
    let empty = EditorState::new(spare.dir.join("vide"), spare.dir.join("vide.toml")).unwrap();
    let state = std::mem::replace(&mut game.bench.state, empty);
    let mut editor = HeadlessEditor::new(state, (1600, 1000)).unwrap();
    editor.ui.welcome.open = false;
    editor.frames(5).unwrap();
    editor.ui.focus_tab(editor::panels::Tab::Tester);
    editor.frames(3).unwrap();
    let click = |editor: &mut HeadlessEditor, label: &str| {
        let widgets = editor.widgets();
        let at = widgets
            .iter()
            .find(|w| w.label == label)
            .unwrap_or_else(|| panic!("« {label} » absent"))
            .rect
            .center();
        editor.click_at(at, PointerButton::Primary, 1).unwrap();
        editor.frames(3).unwrap();
    };
    click(&mut editor, "Tester mon jeu");
    std::thread::sleep(Duration::from_secs(20));
    editor.frames(3).unwrap();
    click(&mut editor, "Arrêter le test");
    let started = Instant::now();
    let desk = editor.state.tester();
    let assets = editor.state.assets_root.clone();
    while desk.progress(&assets).running.is_some() {
        editor.frame().unwrap();
        assert!(started.elapsed() < Duration::from_secs(200));
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(desk.progress(&assets).error, None);
    editor.frames(3).unwrap();
    click(&mut editor, "Me montrer");
    let labels: Vec<String> = editor.widgets().iter().map(|w| w.label.clone()).collect();
    assert!(labels.iter().any(|l| l.contains("trouvé")), "{labels:?}");
    if let Ok(folder) = std::env::var("SE_SHOT_DIR") {
        editor
            .save_screenshot(&std::path::Path::new(&folder).join("panneau-testeur.png"))
            .unwrap();
    }
}

/// Le testeur reste dans l'éditeur : ni le jeu exporté ni le serveur ne l'embarquent.
#[test]
fn rien_dans_le_jeu_exporte() {
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap();
    for entry in std::fs::read_dir(crates).unwrap() {
        let path = entry.unwrap().path().join("Cargo.toml");
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let main = text.split("[dev-dependencies]").next().unwrap();
        let name = path.parent().unwrap().file_name().unwrap();
        assert_eq!(
            main.contains("se_tester.workspace") || main.contains("se_tester ="),
            name == "editor",
            "{}",
            path.display()
        );
    }
}

/// Essai à la main d'un jeu piégé : `SE_JEU=2d|3d|voiture`.
#[test]
#[ignore = "essai à la main"]
fn un_jeu_piege() {
    let seconds = std::env::var("SE_SECONDES").map_or(60, |s| s.parse().unwrap());
    let game = match std::env::var("SE_JEU").as_deref() {
        Ok("3d") => trapped_island(),
        Ok("voiture") => trapped_circuit(),
        _ => trapped_platformer(),
    };
    game.check(seconds);
}
