//! Tests du chat : canaux, /me /do, filtre, débit, file de traduction, bulles.

use glam::Vec2;
use se_chat::{
    BubbleBoard, ChatChannel, ChatConfig, ChatError, ChatFilter, ChatHub, ChatKind, ChatLine,
    GlossaryTranslator, VoiceAction, parse_line,
};

/// 1 Alice (0,0) ; 2 Bob (5,0) ; 3 Carl (100,0) ; 4 Dana (-300, 40).
fn hub() -> ChatHub {
    let mut hub = ChatHub::new(ChatConfig::default(), 20.0);
    sync(&mut hub, 0);
    hub
}

fn sync(hub: &mut ChatHub, tick: u64) {
    hub.sync_members(
        tick,
        [
            (1, "Alice", Some(10), Vec2::ZERO),
            (2, "Bob", Some(11), Vec2::new(5.0, 0.0)),
            (3, "Carl", Some(12), Vec2::new(100.0, 0.0)),
            (4, "Dana", None, Vec2::new(-300.0, 40.0)),
        ],
    );
}

#[test]
fn parse_commands() {
    assert_eq!(parse_line("salut").unwrap(), ChatLine::Say("salut".into()));
    assert_eq!(
        parse_line("/me danse").unwrap(),
        ChatLine::Me("danse".into())
    );
    assert_eq!(
        parse_line("/DO il pleut").unwrap(),
        ChatLine::Do("il pleut".into())
    );
    assert_eq!(
        parse_line("/w Bob  ça va ?").unwrap(),
        ChatLine::Whisper {
            to: "Bob".into(),
            text: "ça va ?".into()
        }
    );
    assert_eq!(parse_line("/radio off").unwrap(), ChatLine::Radio(None));
    assert!(matches!(
        parse_line("/me"),
        Err(ChatError::MissingArgument { .. })
    ));
    let err = parse_line("/dance").unwrap_err().to_string();
    assert!(err.contains("/dance") && err.contains("/me"), "{err}");
    assert_eq!(parse_line("   "), Err(ChatError::Empty));
}

#[test]
fn channels_reach_the_right_people() {
    let mut hub = hub();
    hub.set_guild(1, Some("Marchands".into())).unwrap();
    hub.set_guild(4, Some("Marchands".into())).unwrap();
    hub.submit(1, "bonjour").unwrap();
    hub.submit(1, "/g annonce").unwrap();
    hub.submit(1, "/guild au port").unwrap();
    hub.submit(1, "/w carl secret").unwrap();
    let out = hub.drain_outbox();
    let got: Vec<(ChatChannel, Vec<u32>)> = out
        .iter()
        .map(|o| (o.message.channel, o.recipients.clone()))
        .collect();
    assert_eq!(
        got,
        vec![
            (ChatChannel::Proximity, vec![1, 2]),
            (ChatChannel::Global, vec![1, 2, 3, 4]),
            (ChatChannel::Guild, vec![1, 4]),
            (ChatChannel::Private, vec![1, 3]),
        ]
    );
    assert_eq!(out[0].message.bubble_seconds, Some(6.0));
    assert_eq!(out[1].message.bubble_seconds, None);
    assert_eq!(
        out[2].message.display(),
        "[Guilde Marchands] Alice : au port"
    );
    // Bob n'a pas de guilde : refus + message système pour lui.
    let err = hub.submit(2, "/guild coucou").unwrap_err();
    assert_eq!(err, ChatError::NoGuild);
    let out = hub.drain_outbox();
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].recipients, vec![2]);
    assert_eq!(out[0].message.kind, ChatKind::System);
    // Destinataire inconnu : la liste des joueurs est donnée.
    let err = hub.submit(1, "/w Zoé hey").unwrap_err().to_string();
    assert!(err.contains("Zoé") && err.contains("Bob"), "{err}");
    assert_eq!(hub.history(10, Some(ChatChannel::Global)).len(), 1);
    // Ces réponses à un seul joueur ne chassent pas les messages de tous.
    for _ in 0..1000 {
        hub.system(Some(1), "commande inconnue");
    }
    assert_eq!(hub.history(10, Some(ChatChannel::Global)).len(), 1);
    hub.system(None, "redémarrage dans 5 minutes");
    assert_eq!(hub.history(10, Some(ChatChannel::System)).len(), 1);
}

#[test]
fn me_and_do_are_proximity_emotes_with_bubbles() {
    let mut hub = hub();
    let me = hub.submit(2, "/me sort son téléphone").unwrap().unwrap();
    let doo = hub
        .submit(2, "/do la porte est verrouillée")
        .unwrap()
        .unwrap();
    assert_eq!(me.kind, ChatKind::Me);
    assert_eq!(me.display(), "* Bob sort son téléphone");
    assert_eq!(doo.display(), "* la porte est verrouillée (( Bob ))");
    assert_eq!(me.bubble_text().unwrap(), "* sort son téléphone *");
    let out = hub.drain_outbox();
    assert!(out.iter().all(|o| o.recipients == vec![1, 2]));
    let mut board = BubbleBoard::new();
    board.push(&me, 10.0);
    board.push(&doo, 10.5);
    let active = board.active(11.0);
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].entity, 2);
    assert_eq!(active[0].text, "(( la porte est verrouillée ))");
    assert!(board.active(17.0).is_empty());
    // Le JSON réseau relit le même message.
    let back = se_chat::ChatMessage::from_json(&me.to_json()).unwrap();
    assert_eq!(back, me);
}

#[test]
fn filter_masks_words_and_loads_from_versioned_json() {
    let mut hub = hub();
    let filter = ChatFilter::from_json(r#"{ "version": 1, "words": ["Zut", "crotte"] }"#).unwrap();
    hub.set_filter(filter.clone());
    let m = hub
        .submit(1, "zut alors, Crotte ! zutique")
        .unwrap()
        .unwrap();
    assert_eq!(m.text, "*** alors, ****** ! zutique");
    assert!(m.filtered);
    assert_eq!(hub.stats().filtered, 1);
    assert_eq!(ChatFilter::from_json(&filter.to_json()).unwrap(), filter);
    let err = ChatFilter::from_json(r#"{ "version": 9, "words": [] }"#)
        .unwrap_err()
        .to_string();
    assert!(err.contains("version 9"), "{err}");
}

#[test]
fn rate_limit_then_refill() {
    let mut hub = hub();
    for i in 0..5 {
        hub.submit(1, &format!("m{i}")).unwrap();
    }
    let err = hub.submit(1, "trop").unwrap_err();
    assert!(matches!(err, ChatError::RateLimited { .. }), "{err}");
    assert!(err.to_string().contains("attends"));
    // 2 s plus tard (40 ticks à 20 Hz) : 2 messages de plus.
    sync(&mut hub, 40);
    hub.submit(1, "a").unwrap();
    hub.submit(1, "b").unwrap();
    assert!(hub.submit(1, "c").is_err());
    let long = "x".repeat(300);
    assert!(matches!(
        hub.submit(2, &long),
        Err(ChatError::TooLong { len: 300, max: 256 })
    ));
}

#[test]
fn translation_queue_for_the_ai() {
    let mut hub = hub();
    hub.submit(2, "/lang en").unwrap();
    hub.submit(3, "/lang de").unwrap();
    hub.drain_outbox();
    let m = hub.submit(1, "/g bonjour à tous").unwrap().unwrap();
    let jobs = hub.pending_translations(10);
    assert_eq!(jobs.len(), 2);
    assert_eq!(jobs[0].to_language, "de");
    assert_eq!(jobs[0].recipients, vec![3]);
    assert_eq!(jobs[1].to_language, "en");
    assert_eq!(jobs[1].message_id, m.id);
    let job_en = jobs[1].job;
    hub.drain_outbox();
    // L'IA rend sa traduction (outil MCP chat_submit_translation).
    let t = hub.submit_translation(job_en, "hello everyone").unwrap();
    assert_eq!(t.kind, ChatKind::Translation);
    assert_eq!(t.translation_of, Some(m.id));
    let out = hub.drain_outbox();
    assert_eq!(out[0].recipients, vec![2]);
    assert_eq!(out[0].message.display(), "[en] Alice : hello everyone");
    let err = hub
        .submit_translation(job_en, "again")
        .unwrap_err()
        .to_string();
    assert!(err.contains("introuvable") && err.contains('1'), "{err}");
    // Traducteur automatique pour la tâche restante.
    let mut glossary = GlossaryTranslator::default();
    glossary.add("fr", "de", "bonjour", "hallo");
    assert_eq!(hub.run_translator(&mut glossary, 10), 1);
    assert!(hub.pending_translations(10).is_empty());
    assert_eq!(hub.drain_outbox()[0].message.text, "hallo à tous");
}

#[test]
fn voice_commands_become_actions() {
    let mut hub = hub();
    hub.submit(1, "/radio 101.5").unwrap();
    hub.submit(1, "/call bob").unwrap();
    hub.submit(1, "/vc police").unwrap();
    hub.submit(1, "/hangup").unwrap();
    assert_eq!(
        hub.drain_voice_actions(),
        vec![
            VoiceAction::Radio {
                who: 1,
                frequency: Some("101.5".into())
            },
            VoiceAction::Call { who: 1, target: 2 },
            VoiceAction::Channel {
                who: 1,
                name: Some("police".into())
            },
            VoiceAction::HangUp { who: 1 },
        ]
    );
    // Système : annonce globale par l'IA.
    let m = hub
        .announce(ChatChannel::Global, None, None, "redémarrage à 18 h")
        .unwrap();
    assert_eq!(m.display(), "[Global] redémarrage à 18 h");
    assert_eq!(hub.drain_outbox().last().unwrap().recipients.len(), 4);
}
