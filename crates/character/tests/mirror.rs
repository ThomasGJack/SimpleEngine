//! Phase 78 — Miroir. Validation : une vidéo d'un visage qui parle (images + son, fabriqués
//! ici avec une vérité terrain connue) anime une Figure avec un lip sync juste, et la voix
//! seule suffit en mode dégradé.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use se_character::{
    Catalog, Character, FaceCapture, FaceClip, FaceTracker, Figure, LipSync, VideoFrame, Viseme,
    advance_face_capture, analyze_voice, combine,
};
use se_core::FixedStep;
use se_ecs::system::RunSystemOnce;
use se_ecs::world::World;

const TEXT: &str = "bonjour je m'appelle Paul et j'aime beaucoup la musique du matin";
const FPS: f32 = 25.0;
const RATE: u32 = 16_000;

fn catalog() -> Catalog {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    Catalog::load(&root).unwrap()
}

/// Visage de face : peau, deux yeux (clignement), bouche dont la forme suit `w`
/// (poids de la bouche dans l'ordre de `MOUTH_MORPHS`).
fn draw_face(w: [f32; 5], blink: bool) -> VideoFrame {
    draw((w, 0.0), blink)
}

/// Le même, sourcils levés de `brows` pixels.
fn draw((w, brows): ([f32; 5], f32), blink: bool) -> VideoFrame {
    let (width, height) = (160u32, 160u32);
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    let rx_lip = 18.0 * (1.0 + 0.4 * w[2] - 0.35 * w[1]);
    let ry_lip = 3.0 + w[0] * 12.0;
    let ry_in = w[0] * 11.0;
    for y in 0..height {
        for x in 0..width {
            let (fx, fy) = (x as f32, y as f32);
            let in_ellipse = |cx: f32, cy: f32, rx: f32, ry: f32| {
                rx > 0.0 && ry > 0.0 && ((fx - cx) / rx).powi(2) + ((fy - cy) / ry).powi(2) <= 1.0
            };
            let mut c = [64u8, 80, 112];
            if in_ellipse(80.0, 80.0, 50.0, 65.0) {
                c = [216, 160, 122];
            }
            let eye_ry = if blink { 0.0 } else { 5.0 };
            if in_ellipse(60.0, 62.0, 8.0, eye_ry) || in_ellipse(100.0, 62.0, 8.0, eye_ry) {
                c = [26, 18, 16];
            }
            if in_ellipse(60.0, 48.0 - brows, 10.0, 2.0)
                || in_ellipse(100.0, 48.0 - brows, 10.0, 2.0)
            {
                c = [40, 26, 20];
            }
            if in_ellipse(80.0, 120.0, rx_lip, ry_lip) {
                c = [192, 74, 85];
            }
            if in_ellipse(80.0, 120.0, rx_lip * 0.8, ry_in) {
                c = [32, 8, 8];
            }
            if w[4] > 0.5 && (fy - 118.0).abs() < 1.6 && (fx - 80.0).abs() < rx_lip * 0.6 {
                c = [240, 240, 236];
            }
            rgba.extend([c[0], c[1], c[2], 255]);
        }
    }
    VideoFrame {
        width,
        height,
        rgba,
    }
}

/// Visème prononcé à l'instant `t`.
fn viseme_at(lip: &LipSync, t: f32) -> Viseme {
    lip.viseme_at(t)
}

/// Voix de synthèse : voyelles = harmoniques de 120 Hz filtrées par deux formants, m/b/p =
/// presque silence, fricatives = bruit aigu.
fn synth_voice(lip: &LipSync) -> Vec<f32> {
    let n = (lip.duration() * RATE as f32) as usize;
    let mut out = Vec::with_capacity(n);
    let mut seed: u32 = 12345;
    let mut last_noise = 0.0f32;
    for i in 0..n {
        let t = i as f32 / RATE as f32;
        let formants = match viseme_at(lip, t) {
            Viseme::A => Some((800.0, 1300.0)),
            Viseme::E => Some((480.0, 2000.0)),
            Viseme::I => Some((300.0, 2400.0)),
            Viseme::O => Some((480.0, 900.0)),
            Viseme::U => Some((320.0, 800.0)),
            Viseme::L => Some((400.0, 1500.0)),
            _ => None,
        };
        let v = viseme_at(lip, t);
        let sample = if let Some((f1, f2)) = formants {
            let mut s = 0.0f32;
            let mut k = 1.0f32;
            while k * 120.0 < 4000.0 {
                let f = k * 120.0;
                let res = |c: f32| 1.0 / (1.0 + ((f - c) / 90.0).powi(2));
                s += (res(f1) + 0.6 * res(f2)) * (std::f32::consts::TAU * f * t).sin();
                k += 1.0;
            }
            s * 0.12
        } else if matches!(v, Viseme::F | Viseme::Ch) {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let x = (seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5;
            let hp = x - last_noise;
            last_noise = x;
            hp * 0.4
        } else if v == Viseme::M {
            0.004 * (std::f32::consts::TAU * 150.0 * t).sin()
        } else {
            0.0
        };
        out.push(sample);
    }
    out
}

fn correlation(a: &[f32], b: &[f32]) -> f32 {
    let n = a.len().min(b.len()) as f32;
    let ma = a.iter().sum::<f32>() / n;
    let mb = b.iter().sum::<f32>() / n;
    let (mut c, mut va, mut vb) = (0.0, 0.0, 0.0);
    for (x, y) in a.iter().zip(b) {
        c += (x - ma) * (y - mb);
        va += (x - ma).powi(2);
        vb += (y - mb).powi(2);
    }
    c / (va * vb).sqrt().max(1e-9)
}

struct Take {
    lip: LipSync,
    video: FaceClip,
    voice: FaceClip,
    truth: Vec<[f32; 5]>,
}

fn record() -> Take {
    let lip = LipSync::from_text(TEXT, 1.0);
    let frames = (lip.duration() * FPS) as usize;
    let mut tracker = FaceTracker::new();
    let mut truth = Vec::new();
    for i in 0..frames {
        let t = i as f32 / FPS;
        let w = lip.weights_at(t);
        truth.push(w);
        tracker.push(&draw_face(w, i % 40 == 20));
    }
    let video = tracker.finish(FPS);
    let voice = analyze_voice(&synth_voice(&lip), RATE);
    Take {
        lip,
        video,
        voice,
        truth,
    }
}

fn jaw_score(clip: &FaceClip, truth: &[[f32; 5]]) -> f32 {
    let est: Vec<f32> = (0..truth.len())
        .map(|i| clip.mouth_at(i as f32 / FPS)[0])
        .collect();
    let gt: Vec<f32> = truth.iter().map(|w| w[0]).collect();
    correlation(&est, &gt)
}

#[test]
fn une_video_qui_parle_anime_une_figure() {
    let take = record();
    let catalog = catalog();
    assert!(take.video.confidence > 0.99, "visage trouvé partout");
    take.video.validate().unwrap();

    // Ouverture de la bouche : la vidéo suit la vérité terrain de près.
    let video = jaw_score(&take.video, &take.truth);
    assert!(video > 0.9, "corrélation vidéo {video}");
    // Lèvres fermées (m, b, p) et étirées (i) reconnues.
    let mut closed_ok = 0;
    let mut closed_total = 0;
    let mut wide = (Vec::new(), Vec::new());
    for (i, w) in take.truth.iter().enumerate() {
        let est = take.video.mouth_at(i as f32 / FPS);
        if w[3] > 0.9 {
            closed_total += 1;
            closed_ok += usize::from(est[3] > 0.5);
        }
        wide.0.push(est[2]);
        wide.1.push(w[2]);
    }
    assert!(
        closed_total > 0 && closed_ok * 10 >= closed_total * 8,
        "fermées {closed_ok}/{closed_total}"
    );
    let wide = correlation(&wide.0, &wide.1);
    assert!(wide > 0.6, "lèvres étirées {wide}");
    // Clignements vus.
    let blink = take.video.sample(20.0 / FPS)[6];
    assert!(blink > 0.8, "clignement {blink}");
    assert!(take.video.sample(10.0 / FPS)[6] < 0.2);

    // Vidéo + voix : au moins aussi juste que la vidéo seule (à 2 % près).
    let both = combine(&take.video, &take.voice);
    let both_score = jaw_score(&both, &take.truth);
    assert!(both_score > 0.88, "corrélation vidéo+voix {both_score}");

    // Appliqué à une Figure : sa bouche s'ouvre quand le visage filmé l'ouvre.
    let figure = Figure::random(&catalog, 5);
    let (open_i, _) = take
        .truth
        .iter()
        .enumerate()
        .max_by(|a, b| a.1[0].total_cmp(&b.1[0]))
        .unwrap();
    let ch = take
        .video
        .apply_to_figure(&figure, &catalog, open_i as f32 / FPS);
    assert!(ch.morphs["bouche_ouverte"] > 0.7, "{:?}", ch.morphs);
    ch.validate(&catalog).unwrap();

    // Le clip s'enregistre en .seface et se relit à l'identique.
    let path = std::env::temp_dir().join(format!("se_miroir_{}.seface", std::process::id()));
    std::fs::write(&path, take.video.to_pretty_json()).unwrap();
    assert_eq!(FaceClip::from_file(&path).unwrap(), take.video);
    let _ = std::fs::remove_file(&path);
    let _ = take.lip;
}

#[test]
fn la_voix_seule_suffit_en_mode_degrade() {
    let take = record();
    let voice = jaw_score(&take.voice, &take.truth);
    assert!(voice > 0.6, "corrélation voix {voice}");
    // Voyelles : arrondies (o, ou) et étirées (i) bien séparées.
    let (mut ok, mut total) = (0, 0);
    for (i, w) in take.truth.iter().enumerate() {
        let est = take.voice.mouth_at(i as f32 / FPS + 0.02);
        if w[1] > 0.7 {
            total += 1;
            ok += usize::from(est[1] > est[2]);
        } else if w[2] > 0.9 {
            total += 1;
            ok += usize::from(est[2] > est[1]);
        }
    }
    assert!(total > 5 && ok * 10 >= total * 7, "formes {ok}/{total}");
}

#[test]
fn capture_en_jeu_par_l_ecs() {
    let take = record();
    let catalog = catalog();
    let character: Character = Figure::random(&catalog, 2).to_character(&catalog);
    let before = character.clone();
    let mut world = World::new();
    world.insert_resource(FixedStep(1.0 / 20.0));
    let e = world
        .spawn((
            character,
            FaceCapture {
                path: "visages/paul.seface".into(),
                clip: Some(take.video.clone()),
                time: 0.0,
                looping: true,
                live: None,
            },
        ))
        .id();
    let mut max_open = 0.0f32;
    for _ in 0..(take.video.duration() * 20.0) as usize {
        world.run_system_once(advance_face_capture).unwrap();
        max_open = max_open.max(world.get::<FaceCapture>(e).unwrap().current()[0]);
    }
    assert!(max_open > 0.8, "{max_open}");
    // En direct : les poids poussés par la webcam gagnent.
    world.get_mut::<FaceCapture>(e).unwrap().live = Some(vec![0.0, 0.0, 0.0, 1.0]);
    world.run_system_once(advance_face_capture).unwrap();
    let capture = world.get::<FaceCapture>(e).unwrap();
    assert_eq!(capture.current()[..5], [0.0, 0.0, 0.0, 1.0, 0.0]);
    // Le visage de la personne filmée ne part ni dans le personnage (répliqué), ni dans une scène.
    assert_eq!(*world.get::<Character>(e).unwrap(), before);
    let written = serde_json::to_string(capture).unwrap();
    assert!(!written.contains("live"), "{written}");
}

#[test]
fn les_sourcils_filmes_se_retrouvent() {
    let mut tracker = FaceTracker::new();
    // Au repos, puis levés, puis froncés.
    for i in 0..60 {
        let brows = match i {
            20..30 => 4.0,
            40..50 => -3.0,
            _ => 0.0,
        };
        tracker.push(&draw(([0.2, 0.0, 0.0, 0.0, 0.0], brows), false));
    }
    let clip = tracker.finish(FPS);
    let at = |name: &str, i: usize| {
        clip.frames[i][clip.channels.iter().position(|c| c == name).unwrap()]
    };
    for side in ["g", "d"] {
        let [inner, outer, low] =
            ["interieur", "exterieur", "bas"].map(|n| format!("sourcil_{n}_{side}"));
        for i in [5, 35, 55] {
            assert!(at(&inner, i) < 0.1 && at(&low, i) < 0.1, "repos {i}");
        }
        assert!(at(&inner, 25) > 0.4 && at(&outer, 25) > 0.4, "levés");
        assert!(at(&low, 45) > 0.4 && at(&inner, 45) < 0.1, "froncés");
    }
}
