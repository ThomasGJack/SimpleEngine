use super::*;
use crate::speech::{Language, Speech};

fn ask(expression: &Expression, now: f64) -> FaceAsk<'_> {
    FaceAsk {
        now,
        seed: 7,
        expression: Some(expression),
        ..FaceAsk::default()
    }
}

#[test]
fn blinks_follow_the_activity() {
    // Une heure par activité ; à 20 % près demandé, 10 % vérifié.
    for (activity, wanted) in [
        (Activity::Rest, 17.0),
        (Activity::Reading, 4.5),
        (Activity::Speaking, 26.0),
    ] {
        for seed in 0..20 {
            let count =
                count_blinks(seed, activity.blinks_per_minute(), 100.0, 3700.0) as f32 / 60.0;
            assert!(
                (count / wanted - 1.0).abs() < 0.1,
                "{activity:?}, {seed} : {count} pour {wanted}"
            );
        }
    }
}

#[test]
fn a_blink_closes_the_eye_completely() {
    let closed = (0..6000)
        .map(|i| blink_at(3, 17.0, 1.0, f64::from(i) * 0.01))
        .fold(0.0, f32::max);
    assert!(closed > 0.99);
}

#[test]
fn feelings_rise_and_fall() {
    let mut e = Expression::default();
    e.feel(Feeling::new(Emotion::Joy, 1.0, 10.0), 10.0);
    let smile = |t| FacePose::at(&ask(&e, t)).get(Muscle::SmileL);
    assert_eq!(smile(9.9), 0.0);
    assert!(smile(10.2) > 0.1 && smile(10.2) < smile(11.0));
    assert!(smile(11.0) > 0.8 && smile(16.0) < 0.01);
}

#[test]
fn the_same_feeling_twice_does_not_jump() {
    let mut e = Expression::default();
    e.feel(Feeling::new(Emotion::Anger, 0.8, 0.0).lasting(), 0.0);
    let before = e.levels(5.0)[Emotion::Anger as usize];
    e.feel(Feeling::new(Emotion::Anger, 0.8, 5.0), 5.0);
    let after = e.levels(5.001)[Emotion::Anger as usize];
    assert!((before - after).abs() < 0.02, "{before} {after}");
}

#[test]
fn blood_comes_and_goes_slowly() {
    let mut e = Expression::default();
    e.feel(Feeling::new(Emotion::Shame, 1.0, 0.0), 0.0);
    assert!(e.blood(0.5) < 0.3 && e.blood(4.0) > 0.7);
    assert!(
        e.blood(8.0) > 0.25,
        "la rougeur reste après l'expression : {}",
        e.blood(8.0)
    );
    e.feel(Feeling::new(Emotion::Fear, 1.0, 40.0), 40.0);
    assert!(e.blood(43.0) < -0.4);
}

#[test]
fn emotions_mix_without_leaving_their_range() {
    let mut e = Expression::default();
    for emotion in Emotion::ALL {
        e.feel(Feeling::new(emotion, 1.0, 0.0).lasting(), 0.0);
    }
    let pose = FacePose::at(&ask(&e, 5.0));
    assert!(pose.weights.iter().all(|w| (0.0..=1.0).contains(w)));
}

#[test]
fn lips_meet_even_when_smiling_or_astonished() {
    let text = "Papa m'a apporté une pomme.";
    let speech = Speech::of(text, Some(Language::French), 1.0);
    for emotion in Emotion::ALL {
        let mut e = Expression::default();
        e.feel(Feeling::new(emotion, 1.0, 0.0).lasting(), 0.0);
        for (s, a, b) in speech.timed().filter(|(s, ..)| s.phone.closes_lips()) {
            let t = (a + b) * 0.5;
            let pose = FacePose::at(&FaceAsk {
                speech: Some((&speech, t)),
                ..ask(&e, 5.0 + f64::from(t))
            });
            assert!(pose.get(Muscle::Press) > 0.99, "{emotion:?} {:?}", s.phone);
            assert!(pose.get(Muscle::Part) < 0.01 && pose.get(Muscle::LowerLip) < 0.01);
        }
    }
}

#[test]
fn directions_are_read() {
    let steps = read_emotions("avec colère puis regrette").unwrap();
    assert_eq!(steps.len(), 2);
    assert_eq!(steps[0], [(Emotion::Anger, 0.9)]);
    assert_eq!(steps[1], [(Emotion::Sadness, 0.6), (Emotion::Shame, 0.6)]);
    assert!(read_emotions("un peu triste").unwrap()[0][0].1 < 0.5);
    assert!(read_emotions("zigzag").unwrap_err().contains("colere"));
}

#[test]
fn a_line_gives_its_own_tone() {
    let first = |text: &str| {
        let language = Language::detect(text);
        tone_of(text, language)
            .first()
            .and_then(|t| t.step.first().map(|s| s.0))
    };
    for (text, emotion) in [
        ("Merci, c'est magnifique !", Some(Emotion::Joy)),
        ("Je suis désolé, il est mort.", Some(Emotion::Sadness)),
        ("Attention, fuyez !", Some(Emotion::Fear)),
        ("Sors d'ici, menteur !", Some(Emotion::Anger)),
        ("Quoi ?!", Some(Emotion::Surprise)),
        ("Beurk, c'est dégoûtant.", Some(Emotion::Disgust)),
        ("Je suis épuisé, je vais dormir.", Some(Emotion::Tired)),
        ("Je ne suis pas content.", Some(Emotion::Sadness)),
        ("La porte est au nord.", None),
        ("I hate you, liar!", Some(Emotion::Anger)),
        ("Vielen Dank, das ist wunderbar!", Some(Emotion::Joy)),
        ("ありがとう！", Some(Emotion::Joy)),
        ("对不起，我很难过。", Some(Emotion::Sadness)),
        ("Я боюсь!", Some(Emotion::Fear)),
    ] {
        assert_eq!(first(text), emotion, "{text}");
    }
    let two = tone_of("Je te déteste ! Pardon, je regrette.", Language::French);
    assert_eq!(two.len(), 2);
    assert_eq!(two[1].at, 15);
}

#[test]
fn far_faces_keep_four_movements() {
    let mut e = Expression::default();
    e.feel(Feeling::new(Emotion::Joy, 1.0, 0.0).lasting(), 0.0);
    e.feel(Feeling::new(Emotion::Fear, 1.0, 0.0).lasting(), 0.0);
    let full = FacePose::at(&ask(&e, 3.0));
    let moving = |d: f32| {
        let mut p = full;
        p.simplify(d);
        p.weights.iter().filter(|w| **w > 0.0).count()
    };
    assert!(moving(2.0) > 12 && moving(10.0) <= 9 && moving(30.0) == 0);
}

#[test]
fn eyes_jump_and_the_head_follows() {
    let mut gaze = GazeKeeper::default();
    gaze.step([0.0, 0.0], 0.0);
    let mut reached = (None, None);
    for i in 1..200 {
        let t = f64::from(i) * 0.005;
        let (head, eyes) = gaze.step([40.0, 0.0], t);
        if reached.0.is_none() && head[0] + eyes[0] > 34.0 {
            reached.0 = Some(t);
        }
        if reached.1.is_none() && head[0] > 15.0 {
            reached.1 = Some(t);
        }
    }
    let (eyes, head) = (reached.0.unwrap(), reached.1.unwrap());
    assert!(eyes < 0.15 && head > eyes, "yeux {eyes} s, tête {head} s");
}

#[test]
fn unknown_muscles_are_refused_with_the_list() {
    let e = Expression {
        muscles: [("oreille".to_owned(), 0.5)].into(),
        ..Expression::default()
    };
    assert!(e.validate().unwrap_err().to_string().contains("sourire"));
}
