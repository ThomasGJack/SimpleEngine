//! Phase 200 : visages qui ressentent et parlent, rendus par le moteur.
//!
//! `cargo run --release -p client --example emotions -- [--out dossier] [--who "une phrase"]
//! [--size L H] [--turn degrés] [--sheet] [--muscles] [--say "texte" [--lang fr] [--play "colère puis regret"]
//! [--fps 30]]`
//!
//! `--sheet` : les huit émotions ; `--muscles` : chaque muscle seul ; `--say` : une image par instant de
//! la réplique, et la voix d'essai du moteur dans `voix.wav`.

use anyhow::{Context, Result, anyhow};
use client::face_film::FaceStudio;
use se_character::face::{Muscle, read_emotions};
use se_character::speech::{Language, Speech, Voice, trial_voice};
use se_character::{Catalog, Character, Emotion, Expression, Feeling, Figure, FilmAsk, LipSync};

struct Studio {
    faces: FaceStudio,
    figure: Figure,
    character: Character,
    size: (u32, u32),
    turn: f32,
}

impl Studio {
    fn shoot(
        &mut self,
        speech: Option<LipSync>,
        expression: Expression,
        instants: Vec<f64>,
        path: impl Fn(usize) -> String,
    ) -> Result<()> {
        let ask = FilmAsk {
            speech,
            expression,
            size: self.size,
            turn: self.turn,
            instants,
        };
        self.faces
            .film(&self.character, Some(&self.figure), &ask, |k, image| {
                std::fs::write(path(k), image.to_png()?).with_context(|| path(k))
            })
    }
}

fn wav(samples: &[f32], rate: u32) -> Vec<u8> {
    let bytes = samples.len() as u32 * 2;
    let mut out = Vec::with_capacity(44 + bytes as usize);
    out.extend(b"RIFF");
    out.extend((36 + bytes).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend([1u16, 1].iter().flat_map(|v| v.to_le_bytes()));
    out.extend([rate, rate * 2].iter().flat_map(|v| v.to_le_bytes()));
    out.extend([2u16, 16].iter().flat_map(|v| v.to_le_bytes()));
    out.extend(b"data");
    out.extend(bytes.to_le_bytes());
    out.extend(
        samples
            .iter()
            .flat_map(|s| ((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()),
    );
    out
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let (mut out, mut who, mut size, mut turn) = (
        "/tmp/w/emotions".to_owned(),
        "femme de 30 ans aux cheveux bruns".to_owned(),
        (320, 400),
        12.0f32,
    );
    let (mut sheet, mut muscles, mut say, mut lang, mut play, mut fps) =
        (false, false, None, None, String::new(), 30.0f32);
    while let Some(a) = args.next() {
        let mut next = || args.next().with_context(|| format!("valeur après {a}"));
        match a.as_str() {
            "--out" => out = next()?,
            "--who" => who = next()?,
            "--size" => size = (next()?.parse()?, next()?.parse()?),
            "--turn" => turn = next()?.parse()?,
            "--fps" => fps = next()?.parse()?,
            "--sheet" => sheet = true,
            "--muscles" => muscles = true,
            "--say" => say = Some(next()?),
            "--lang" => lang = Some(next()?),
            "--play" => play = next()?,
            other => return Err(anyhow!("option {other} inconnue")),
        }
    }
    std::fs::create_dir_all(&out)?;
    let root = std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets"));
    let catalog = Catalog::load(&root)?;
    let (figure, _) = Figure::from_description(&who, 1, &catalog);
    let character = figure.to_character(&catalog);
    let faces = FaceStudio::new(&root);
    let mut studio = Studio {
        faces,
        figure,
        character,
        size,
        turn,
    };
    if sheet {
        studio.shoot(None, Expression::default(), vec![0.0], |_| {
            format!("{out}/neutre.png")
        })?;
        for emotion in Emotion::ALL {
            let feelings = vec![Feeling::new(emotion, 1.0, 0.0).lasting()];
            let expression = Expression {
                feelings,
                ..Expression::default()
            };
            studio.shoot(None, expression, vec![6.0], |_| {
                format!("{out}/{}.png", emotion.key())
            })?;
        }
    }
    if muscles {
        for name in Muscle::names() {
            let expression = Expression {
                muscles: [(name.to_owned(), 1.0)].into(),
                ..Expression::default()
            };
            studio.shoot(None, expression, vec![0.0], |_| {
                format!("{out}/m_{name}.png")
            })?;
        }
    }
    if let Some(text) = say {
        let mut lip = LipSync::from_text(&text, 1.0);
        if let Some(code) = lang {
            let known = Language::from_code(&code);
            lip =
                lip.in_language(known.with_context(|| format!("langues : {}", Language::codes()))?);
        }
        let speech: Speech = lip.speech().cloned().unwrap_or_default();
        std::fs::write(
            format!("{out}/voix.wav"),
            wav(
                &trial_voice(
                    &speech,
                    Voice {
                        pitch: 200.0,
                        tract: 0.87,
                    },
                    24_000,
                ),
                24_000,
            ),
        )?;
        let mut expression = Expression::default();
        // Le monde commence à dix secondes : l'émotion monte avec la première syllabe.
        if !play.is_empty() {
            expression.play(
                &read_emotions(&play).map_err(|e| anyhow!(e))?,
                10.0,
                speech.duration(),
            );
        }
        let count = ((speech.duration() + 1.0) * fps) as u32;
        lip.start = 10.0;
        let instants = (0..count)
            .map(|i| 10.0 + f64::from(i) / f64::from(fps))
            .collect();
        studio.shoot(Some(lip), expression, instants, |i| {
            format!("{out}/{i:04}.png")
        })?;
        println!(
            "{count} images, {:.2} s : {}",
            speech.duration(),
            speech.write()
        );
    }
    Ok(())
}
