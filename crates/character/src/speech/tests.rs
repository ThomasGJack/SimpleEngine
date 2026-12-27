use super::*;

fn spoken(text: &str, language: Language) -> String {
    let said = read_aloud(text, language, 1.0).said;
    write_phones(&said)
        .replace("_ ", "")
        .replace(" _", "")
        .replace(' ', "")
}

#[test]
fn every_rule_file_reads() {
    for l in Language::ALL {
        assert!(
            l.rules().is_ok(),
            "{} : {:?}",
            l.code(),
            l.rules().as_ref().err()
        );
    }
}

#[test]
fn thirteen_languages_say_hello() {
    for (language, text, sounds) in [
        (Language::French, "Bonjour madame", "bo~Zurmadam"),
        (Language::English, "Hello my friend", "hElowmajfREnd"),
        (Language::Spanish, "Buenos días", "bwenosdias"),
        (Language::Italian, "Buongiorno", "bwondZorno"),
        (Language::German, "Guten Morgen", "gut@nmOag@n"),
        (Language::Polish, "Dzień dobry", "dZEnjdObrI"),
        (Language::Russian, "Мама", "mama"),
        (Language::Japanese, "こんにちは", "konitSiwa"),
        (Language::Chinese, "你好", "nixaw"),
        (Language::Hindi, "नमस्ते", "n@m@ste"),
    ] {
        assert_eq!(spoken(text, language), sounds, "{}", language.code());
    }
}

#[test]
fn the_language_is_recognised() {
    for (text, code) in [
        ("Je ne sais pas où il est.", "fr"),
        ("Where are you going?", "en"),
        ("¿Dónde está mi casa?", "es"),
        ("Non so dove sono, grazie", "it"),
        ("Eu não sei onde você está", "pt"),
        ("Ich weiß nicht, wo du bist", "de"),
        ("Nie wiem, gdzie jesteś", "pl"),
        ("Привет", "ru"),
        ("مرحبا", "ar"),
        ("שלום", "he"),
        ("नमस्ते", "hi"),
        ("ありがとう", "ja"),
        ("谢谢你", "zh"),
    ] {
        assert_eq!(Language::detect(text).code(), code, "{text}");
    }
}

#[test]
fn kanji_take_the_reading_that_fits() {
    assert_eq!(
        spoken("食べる", Language::Japanese),
        spoken("たべる", Language::Japanese)
    );
    assert_eq!(
        spoken("東京(とうきょう)", Language::Japanese),
        spoken("とうきょう", Language::Japanese)
    );
}

#[test]
fn the_sentence_accent_falls_on_its_last_full_word() {
    let said = read_aloud("Le petit chat dort.", Language::French, 1.0).said;
    let strongest = said
        .iter()
        .max_by(|a, b| a.accent.total_cmp(&b.accent))
        .map(|s| (s.phone, s.at));
    assert_eq!(strongest, Some((Phone::Oh, 15)));
}

#[test]
fn lips_close_on_every_p_b_m() {
    for text in [
        "Papa a mis un beau bonnet.",
        "Maman, tu m'apportes ma pomme ?",
        "Un bain, puis au lit",
    ] {
        let speech = Speech::of(text, Some(Language::French), 1.0);
        for (s, a, b) in speech.timed() {
            let mid = (a + b) * 0.5;
            if s.phone.closes_lips() {
                assert_eq!(
                    speech.mouth_at(mid).0[Mouth::CLOSED],
                    1.0,
                    "{text} : {:?} à {mid}",
                    s.phone
                );
            } else if s.phone.is_vowel() {
                assert!(
                    speech.mouth_at(mid).0[Mouth::CLOSED] < 0.2,
                    "{text} : {:?} à {mid}",
                    s.phone
                );
            }
        }
    }
}

#[test]
fn rounding_starts_before_the_vowel() {
    let round = |text| {
        let speech = Speech::of(text, Some(Language::French), 1.0);
        let (_, a, b) = speech.timed().find(|(s, ..)| s.phone == Phone::S).unwrap();
        speech.mouth_at((a + b) * 0.5).0[Mouth::ROUND]
    };
    assert!(
        round("sous") > round("si") + 0.2,
        "{} {}",
        round("sous"),
        round("si")
    );
}

#[test]
fn speech_is_written_and_read_back() {
    let speech = Speech::of("Bonjour, ça va ?", Some(Language::French), 1.0);
    let again = Speech::read(&speech.write()).unwrap();
    assert_eq!(speech.said().len(), again.said().len());
    assert!((speech.duration() - again.duration()).abs() < 0.03);
    assert!(Speech::read("a:110 kz:3").unwrap_err().contains("kz:3"));
}

#[test]
fn alignment_finds_the_sounds_of_the_trial_voice() {
    // La voix parle 30 % plus vite que prévu, avec d'autres silences.
    let text = "Bonjour madame, je voudrais une pomme et un beau citron.";
    let truth = Speech::of(text, Some(Language::French), 1.3);
    let samples = trial_voice(&truth, Voice::default(), 24_000);
    let planned = read_aloud(text, Language::French, 1.0).said;
    let found = align(&planned, &samples, 24_000).unwrap();
    let times = |s: &Speech| -> Vec<f32> {
        s.timed()
            .filter(|(s, ..)| s.phone != Phone::Pause)
            .map(|(_, a, _)| a)
            .collect()
    };
    let (a, b) = (times(&truth), times(&found.speech));
    assert_eq!(a.len(), b.len());
    let worst = a
        .iter()
        .zip(&b)
        .map(|(x, y)| (x - y).abs())
        .fold(0.0, f32::max);
    assert!(
        worst < 0.045,
        "écart {worst} s, confiance {}",
        found.confidence
    );
}

#[test]
fn a_late_voice_is_measured_late() {
    let speech = Speech::of(
        "Papa m'a promis une belle pomme et un bon pain.",
        Some(Language::French),
        1.0,
    );
    let rate = 24_000;
    let voice = trial_voice(&speech, Voice::default(), rate);
    let closed = |t: f32| speech.mouth_at(t).0[Mouth::CLOSED];
    let there = sync::offsets(&speech, &voice, rate, 60.0, closed);
    assert!(there.len() >= 6, "{there:?}");
    assert!(there.iter().all(sync::Offset::holds), "{there:?}");
    let mean = |all: &[sync::Offset]| {
        all.iter().map(sync::Offset::sound_late).sum::<f32>() / all.len() as f32
    };
    // La même voix, 100 ms plus tard.
    let late: Vec<f32> = std::iter::repeat_n(0.0, rate as usize / 10)
        .chain(voice)
        .collect();
    let moved = sync::offsets(&speech, &late, rate, 60.0, closed);
    let gap = mean(&moved) - mean(&there);
    assert!((gap - 0.1).abs() < 0.03, "{gap}");
}

#[test]
fn a_short_line_is_measured_even_at_twelve_images_a_second() {
    let speech = Speech::of("Pardon, maman.", Some(Language::French), 1.0);
    let voice = trial_voice(&speech, Voice::default(), 24_000);
    let closed = |t: f32| speech.mouth_at(t + sync::LIPS_LEAD).0[Mouth::CLOSED];
    for fps in [12.0, 25.0, 60.0] {
        let found = sync::offsets(&speech, &voice, 24_000, fps, closed);
        assert!(found.len() >= 2, "{fps} : {found:?}");
        // Une image dure 83 ms à 12 par seconde : les lèvres ne peuvent pas être plus justes.
        let most = sync::SOUND_AHEAD.max(1.0 / fps);
        assert!(
            found.iter().all(|o| o.sound_late().abs() < most),
            "{fps} : {found:?}"
        );
    }
}
