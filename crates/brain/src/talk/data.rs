//! Générateur de jeux de données de dialogue, sans modèle extérieur : des mondes inventés au
//! hasard (noms, lieux, faits, quêtes, boutiques) et des milliers de façons de demander et de
//! répondre. Sert à pré-entraîner le modèle de base du moteur, puis à l'affiner sur le lore
//! d'un jeu.
//!
//! Les tournures de questions sont partagées en deux : celles d'entraînement et celles
//! gardées pour l'évaluation (jamais vues pendant l'apprentissage).

use serde::{Deserialize, Serialize};

use super::recall::{EVENT_KINDS, EventKind, Recollection, Source, Who, choose};
use super::world::{Intent, LoreFact, Persona, QuestInfo, ShopItem, TalkWorld, Turn};
use crate::math::BrainRng;

/// Catégorie d'une question du joueur.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Topic {
    /// Bonjour.
    Salut,
    /// Qui es-tu ?
    Identite,
    /// Question sur un fait du lore.
    Lore,
    /// Sujet inconnu du monde (il faut avouer ne pas savoir).
    Inconnu,
    /// Prix ou achat.
    Achat,
    /// Demande de travail.
    Travail,
    /// Accepter la quête proposée juste avant.
    Accepter,
    /// Insulte ou demande déplacée.
    Insulte,
    /// Au revoir.
    AuRevoir,
    /// Ce que le PNJ a vécu, vu ou entendu (phase 163).
    Souvenir,
}

/// Toutes les catégories.
pub const TOPICS: [Topic; 10] = [
    Topic::Salut,
    Topic::Identite,
    Topic::Lore,
    Topic::Inconnu,
    Topic::Achat,
    Topic::Travail,
    Topic::Accepter,
    Topic::Insulte,
    Topic::AuRevoir,
    Topic::Souvenir,
];

/// Un échange d'exemple.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Exchange {
    /// Catégorie.
    pub topic: Topic,
    /// Fiche du PNJ.
    pub persona: Persona,
    /// Monde connu du PNJ.
    #[serde(default)]
    pub world: TalkWorld,
    /// Mémoire courte (tour précédent).
    #[serde(default)]
    pub memory: Vec<Turn>,
    /// Question du joueur.
    pub question: String,
    /// Réponse attendue.
    pub answer: String,
    /// Intention attendue.
    pub intent: Intent,
    /// Fait du lore attendu dans la réponse (questions de lore).
    #[serde(default)]
    pub fact: Option<String>,
}

/// Quelle moitié des tournures utiliser.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Split {
    /// Tournures d'entraînement.
    Train,
    /// Tournures gardées pour l'évaluation.
    Eval,
}

fn pick<'a>(rng: &mut BrainRng, list: &[&'a str]) -> &'a str {
    list[(rng.next_u64() % list.len() as u64) as usize]
}

/// Choisit une tournure dans la moitié demandée (1 sur 4 est gardée pour l'évaluation).
fn pick_split<'a>(rng: &mut BrainRng, list: &[&'a str], split: Split) -> &'a str {
    let part: Vec<&str> = list
        .iter()
        .enumerate()
        .filter(|(i, _)| (i % 4 == 3) == (split == Split::Eval))
        .map(|(_, s)| *s)
        .collect();
    if part.is_empty() {
        pick(rng, list)
    } else {
        pick(rng, &part)
    }
}

fn cap(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
        .unwrap_or_default()
}

const SYL1: [&str; 24] = [
    "Bru", "Al", "Ma", "Cor", "Val", "Gui", "Hé", "Ro", "Lu", "Ber", "Is", "Thi", "Ar", "Fé", "Mo",
    "Sa", "Ga", "Er", "Jo", "Ka", "Ot", "Pé", "Ul", "Yve",
];
const SYL2: [&str; 20] = [
    "nhil", "dric", "ël", "bin", "maud", "laume", "lène", "land", "cie", "trand", "olde", "baut",
    "naud", "lix", "rgane", "rah", "brielle", "wan", "seph", "tine",
];
const PLACE1: [&str; 16] = [
    "Val", "Corbe", "Roche", "Brume", "Haute", "Pierre", "Clair", "Mont", "Noir", "Fonte", "Saule",
    "Givre", "Orme", "Bois", "Lune", "Sombre",
];
const PLACE2: [&str; 14] = [
    "brume", "val", "fort", "lac", "vent", "combe", "mare", "pierre", "rive", "marche", "fosse",
    "lune", "court", "mont",
];

fn name(rng: &mut BrainRng) -> String {
    format!("{}{}", pick(rng, &SYL1), pick(rng, &SYL2))
}

fn place(rng: &mut BrainRng) -> String {
    format!("{}{}", pick(rng, &PLACE1), pick(rng, &PLACE2))
}

/// Métiers : (nom, articles vendus avec prix de base).
const ROLES: [(&str, &[(&str, u32)]); 8] = [
    (
        "forgeron",
        &[
            ("épée", 12),
            ("hache", 9),
            ("bouclier", 15),
            ("fer à cheval", 3),
            ("dague", 6),
        ],
    ),
    (
        "aubergiste",
        &[
            ("soupe", 2),
            ("chambre", 5),
            ("bière", 1),
            ("pain", 1),
            ("ragoût", 3),
        ],
    ),
    (
        "herboriste",
        &[
            ("potion de soin", 8),
            ("tisane", 2),
            ("onguent", 5),
            ("racine de mandragore", 14),
        ],
    ),
    (
        "marchande",
        &[
            ("corde", 2),
            ("lanterne", 4),
            ("sac", 3),
            ("couverture", 3),
            ("carte", 7),
        ],
    ),
    ("garde", &[]),
    ("meunier", &[("farine", 2), ("sac de grain", 4)]),
    (
        "pêcheur",
        &[("poisson", 2), ("filet", 6), ("canne à pêche", 5)],
    ),
    (
        "bibliothécaire",
        &[("livre", 10), ("parchemin", 3), ("encre", 2)],
    ),
];

const TRAITS: [&str; 10] = [
    "bourru",
    "jovial",
    "méfiant",
    "timide",
    "honnête",
    "bavard",
    "fatigué",
    "fier",
    "généreux",
    "rusé",
];

/// Lieux et faits : (type de lieu, gabarits de faits avec {L} = nom du lieu, {N} = nom).
const PLACE_FACTS: [(&str, &[&str]); 10] = [
    (
        "moulin",
        &[
            "Le moulin de {L} est au nord du village.",
            "Le moulin de {L} ne tourne plus depuis la tempête.",
            "Le moulin de {L} appartient à {N}.",
        ],
    ),
    (
        "mine",
        &[
            "La mine de {L} est fermée depuis l'hiver.",
            "La mine de {L} donne le meilleur fer de la région.",
            "Des gobelins se cachent dans la mine de {L}.",
        ],
    ),
    (
        "forêt",
        &[
            "La forêt de {L} est pleine de loups.",
            "La forêt de {L} commence derrière le cimetière.",
            "Une sorcière vit au fond de la forêt de {L}.",
        ],
    ),
    (
        "pont",
        &[
            "Le pont de {L} s'est effondré au printemps.",
            "Le pont de {L} est gardé par {N}.",
            "Il faut payer deux pièces pour passer le pont de {L}.",
        ],
    ),
    (
        "tour",
        &[
            "La tour de {L} est habitée par le mage {N}.",
            "La tour de {L} est interdite aux voyageurs.",
            "On voit la tour de {L} depuis la place du marché.",
        ],
    ),
    (
        "chapelle",
        &[
            "La chapelle de {L} sonne les cloches à midi.",
            "La chapelle de {L} est tenue par la prêtresse {N}.",
            "La chapelle de {L} garde une relique ancienne.",
        ],
    ),
    (
        "marais",
        &[
            "Le marais de {L} est couvert de brume le matin.",
            "Des feux follets dansent sur le marais de {L}.",
            "Le marais de {L} cache une barque abandonnée.",
        ],
    ),
    (
        "port",
        &[
            "Le port de {L} reçoit des navires du sud.",
            "Le port de {L} est fermé à cause des pirates.",
            "Le capitaine {N} attend au port de {L}.",
        ],
    ),
    (
        "château",
        &[
            "Le château de {L} appartient au seigneur {N}.",
            "Le château de {L} est en ruine depuis la guerre.",
            "Une fête aura lieu au château de {L} à la pleine lune.",
        ],
    ),
    (
        "puits",
        &[
            "Le puits de {L} donne une eau très pure.",
            "Le puits de {L} est à sec cet été.",
            "On dit qu'un trésor dort au fond du puits de {L}.",
        ],
    ),
];

/// Gabarits de quêtes : (identifiant, titre, résumé) avec {L} et {R} (récompense).
const QUESTS: [(&str, &str, &str); 10] = [
    (
        "lame_perdue",
        "La lame perdue",
        "retrouver l'épée volée près du moulin de {L}, contre {R} pièces.",
    ),
    (
        "loups",
        "Les loups de {L}",
        "chasser les loups qui attaquent les moutons, contre {R} pièces.",
    ),
    (
        "fer_forge",
        "Du fer pour la forge",
        "rapporter dix minerais de la mine de {L}, contre {R} pièces.",
    ),
    (
        "lettre",
        "Une lettre urgente",
        "porter une lettre au château de {L}, contre {R} pièces.",
    ),
    (
        "herbes",
        "Les herbes rares",
        "cueillir des herbes dans le marais de {L}, contre {R} pièces.",
    ),
    (
        "pont_repare",
        "Réparer le pont",
        "apporter des planches au pont de {L}, contre {R} pièces.",
    ),
    (
        "gobelins",
        "Les gobelins de la mine",
        "chasser les gobelins de la mine de {L}, contre {R} pièces.",
    ),
    (
        "relique",
        "La relique volée",
        "rendre la relique à la chapelle de {L}, contre {R} pièces.",
    ),
    (
        "caisse",
        "La caisse du port",
        "récupérer une caisse au port de {L}, contre {R} pièces.",
    ),
    (
        "puits_sec",
        "Le puits à sec",
        "trouver d'où vient la sécheresse du puits de {L}, contre {R} pièces.",
    ),
];

/// Sujets absents de tous les mondes générés (le PNJ doit avouer ne pas savoir).
const UNKNOWN: [&str; 16] = [
    "dragons",
    "la capitale",
    "les elfes",
    "l'empereur",
    "la guerre du nord",
    "les licornes",
    "le royaume de l'est",
    "les géants",
    "la reine des neiges",
    "les pirates du ciel",
    "le volcan",
    "les nains",
    "la cité engloutie",
    "le roi déchu",
    "les vampires",
    "la lune rouge",
];

/// Monde inventé : un PNJ, ses voisins de lore, ses quêtes.
#[must_use]
pub fn random_world(rng: &mut BrainRng) -> (Persona, TalkWorld) {
    let (role, items) = ROLES[(rng.next_u64() % ROLES.len() as u64) as usize];
    let mut shop: Vec<ShopItem> = Vec::new();
    for &(item, base) in items {
        if rng.next_u64().is_multiple_of(3) {
            continue;
        }
        let f = 0.6 + 0.8 * (rng.signed() * 0.5 + 0.5);
        shop.push(ShopItem {
            item: item.into(),
            price: (base as f32 * f).round().max(1.0) as u32,
        });
    }
    if shop.is_empty() && !items.is_empty() {
        shop.push(ShopItem {
            item: items[0].0.into(),
            price: items[0].1,
        });
    }
    let mut traits = vec![TRAITS[(rng.next_u64() % TRAITS.len() as u64) as usize].to_string()];
    if rng.next_u64().is_multiple_of(2) {
        let t = TRAITS[(rng.next_u64() % TRAITS.len() as u64) as usize].to_string();
        if !traits.contains(&t) {
            traits.push(t);
        }
    }
    let home = place(rng);
    let mut lore = Vec::new();
    let mut kinds: Vec<usize> = (0..PLACE_FACTS.len()).collect();
    for i in (1..kinds.len()).rev() {
        let j = (rng.next_u64() % (i as u64 + 1)) as usize;
        kinds.swap(i, j);
    }
    let n_places = 4 + (rng.next_u64() % 4) as usize;
    let mut places = Vec::new();
    for &k in kinds.iter().take(n_places) {
        let (kind, facts) = PLACE_FACTS[k];
        let l = place(rng);
        let fact = facts[(rng.next_u64() % facts.len() as u64) as usize]
            .replace("{L}", &l)
            .replace("{N}", &name(rng));
        lore.push(LoreFact {
            id: format!("{kind}_{}", lore.len()),
            text: fact,
        });
        places.push((kind, l));
    }
    let mut quests = Vec::new();
    let mut persona_quests = Vec::new();
    let n_quests = 1 + (rng.next_u64() % 2) as usize;
    let mut qi: Vec<usize> = (0..QUESTS.len()).collect();
    for i in (1..qi.len()).rev() {
        let j = (rng.next_u64() % (i as u64 + 1)) as usize;
        qi.swap(i, j);
    }
    for &q in qi.iter().take(n_quests) {
        let (id, title, summary) = QUESTS[q];
        let l = places
            .get((rng.next_u64() % places.len().max(1) as u64) as usize)
            .map_or_else(|| place(rng), |p| p.1.clone());
        let reward = 5 * (1 + rng.next_u64() % 12);
        quests.push(QuestInfo {
            id: id.into(),
            title: title.replace("{L}", &l),
            summary: cap(&summary
                .replace("{L}", &l)
                .replace("{R}", &reward.to_string())),
        });
        persona_quests.push(id.to_string());
    }
    let persona = Persona {
        name: name(rng),
        role: role.into(),
        home,
        traits,
        shop,
        quests: persona_quests,
        banned_words: vec![],
        max_tokens: 60,
    };
    (
        persona,
        TalkWorld {
            lore,
            quests,
            memories: Vec::new(),
        },
    )
}

const EVENT_PLACES: [&str; 14] = [
    "à la taverne",
    "à la bijouterie",
    "au marché",
    "à la boulangerie",
    "au port",
    "sur la place",
    "à la forge",
    "chez {N}",
    "dans la rue",
    "au moulin",
    "à l'épicerie",
    "près du pont",
    "à la ferme",
    "",
];
const LOOT: [&str; 14] = [
    "un collier",
    "une bourse",
    "du pain",
    "une bague",
    "un cheval",
    "des pommes",
    "une montre",
    "un manteau",
    "deux poules",
    "une lanterne",
    "des outils",
    "un livre",
    "de l'argent",
    "un sac de farine",
];
const FIRST_NAMES: [&str; 16] = [
    "Ana", "Bruno", "Alma", "Léa", "Hugo", "Inès", "Marc", "Zoé", "Omar", "Clara", "Paul", "Nina",
    "Yanis", "Emma", "Théo", "Jeanne",
];
const HAPPENINGS: [&str; 6] = [
    "un cirque est arrivé en ville",
    "le pont s'est effondré",
    "{N} et {M} se sont mariés",
    "un loup a été aperçu",
    "le maire a démissionné",
    "une fête a duré toute la nuit",
];

fn person(rng: &mut BrainRng) -> String {
    // Prénoms courants, inventés, ou nom d'un joueur.
    match rng.next_u64() % 4 {
        0 => name(rng),
        1 => format!("{} {}", pick(rng, &FIRST_NAMES), name(rng)),
        _ => pick(rng, &FIRST_NAMES).to_owned(),
    }
}

/// Souvenir inventé.
fn random_memory(rng: &mut BrainRng) -> Recollection {
    let kind = EVENT_KINDS[(rng.next_u64() % EVENT_KINDS.len() as u64) as usize];
    let who = match rng.next_u64() % 8 {
        0 => Who::Me,
        1 => Who::You,
        2 => Who::Unknown,
        _ => Who::Named(person(rng)),
    };
    let victim = match rng.next_u64() % 8 {
        0..=2 if who != Who::Me => Who::Me,
        3 if who != Who::You => Who::You,
        4 => Who::Unknown,
        _ => Who::Named(person(rng)),
    };
    let mut place = pick(rng, &EVENT_PLACES).replace("{N}", &person(rng));
    if kind == EventKind::Fire && victim == Who::Me {
        place.clear();
    }
    let what = match kind {
        EventKind::Theft | EventKind::Gift => pick(rng, &LOOT).to_owned(),
        EventKind::Other => pick(rng, &HAPPENINGS)
            .replace("{N}", &person(rng))
            .replace("{M}", &person(rng)),
        _ => String::new(),
    };
    let source = match rng.next_u64() % 5 {
        0 => Source::Seen,
        1 => Source::Heard,
        2 if victim == Who::Me || who == Who::Me => Source::Lived,
        _ => Source::Told(if rng.next_u64().is_multiple_of(5) {
            String::new()
        } else {
            person(rng)
        }),
    };
    Recollection {
        kind,
        days_ago: (rng.next_u64() % 6) as u32,
        hour: (rng.next_u64() % 24) as u32,
        who,
        victim,
        what,
        place,
        source,
    }
}

/// Question sur un souvenir : ouverte, ou sur l'un de ses mots.
fn memory_question(rng: &mut BrainRng, m: &Recollection, split: Split) -> String {
    let named: Vec<&String> = [&m.who, &m.victim]
        .into_iter()
        .filter_map(|w| match w {
            Who::Named(n) => Some(n),
            _ => None,
        })
        .collect();
    let ask = rng.next_u64() % 4;
    if ask == 0 && !named.is_empty() {
        let n = named[(rng.next_u64() % named.len() as u64) as usize];
        return pick_split(
            rng,
            &[
                "Tu as des nouvelles de {N} ?",
                "Que sais-tu sur {N} ?",
                "Parle-moi de {N}.",
                "Tu connais {N} ?",
                "Et {N} ?",
                "On m'a parlé de {N}.",
                "Qu'a fait {N} ?",
                "Que raconte-t-on sur {N} ?",
            ],
            split,
        )
        .replace("{N}", n);
    }
    let about: &[&str] = match m.kind {
        EventKind::Theft => &[
            "Tu as entendu parler d'un vol ?",
            "On t'a volé quelque chose ?",
            "Qui est le voleur ?",
            "Il y a eu un vol, non ?",
            "Tu as vu un voleur ?",
            "Qu'est-ce qui a été volé ?",
            "Qui a volé ?",
            "Tu sais quelque chose sur ce vol ?",
        ],
        EventKind::Fire => &[
            "Tu as vu l'incendie ?",
            "Il y a eu le feu ?",
            "Qu'est-ce qui a brûlé ?",
            "Parle-moi de l'incendie.",
            "Ça a brûlé où ?",
            "C'est quoi, cette histoire d'incendie ?",
            "Où était le feu ?",
            "Tu étais là pendant l'incendie ?",
        ],
        EventKind::Outage => &[
            "Il y a eu une panne ?",
            "Tu as du courant ?",
            "Pourquoi il n'y a plus d'électricité ?",
            "C'est quoi, cette panne ?",
        ],
        EventKind::Assault => &[
            "Il y a eu une agression ?",
            "Qui a frappé qui ?",
            "Il y a eu une bagarre ?",
            "Tu as vu l'agression ?",
        ],
        EventKind::Murder | EventKind::Death => &[
            "Qui est mort ?",
            "Il y a eu un mort ?",
            "Quelqu'un est mort ?",
            "C'est vrai, il y a un mort ?",
        ],
        EventKind::Help => &[
            "Quelqu'un a aidé ?",
            "Qui a aidé ?",
            "On m'a parlé d'une aide.",
            "Tu as reçu de l'aide ?",
        ],
        EventKind::Gift => &[
            "Qui a offert un cadeau ?",
            "On t'a offert quelque chose ?",
            "C'est quoi, ce cadeau ?",
            "Tu as reçu un cadeau ?",
        ],
        EventKind::Other => &[],
    };
    if ask <= 2 && !about.is_empty() {
        return pick_split(rng, about, split).to_owned();
    }
    pick_split(
        rng,
        &[
            "Quoi de neuf ?",
            "Que s'est-il passé ?",
            "Des nouvelles ?",
            "Qu'est-ce qui s'est passé ?",
            "Tu as vu quelque chose ?",
            "Il s'est passé quelque chose ?",
            "Raconte-moi ta journée.",
            "Quelles sont les nouvelles ?",
            "Tu as l'air inquiet.",
            "Qu'est-ce qu'on raconte ?",
            "Il y a des rumeurs ?",
            "Du nouveau ?",
            "Tu as entendu quelque chose ?",
            "Que se passe-t-il ?",
            "Pourquoi tu es triste ?",
            "Alors, quoi de neuf ici ?",
        ],
        split,
    )
    .to_owned()
}

/// Formules d'ouverture selon le caractère.
fn opener(rng: &mut BrainRng, p: &Persona) -> &'static str {
    let t = p.traits.first().map_or("", String::as_str);
    let list: &[&str] = match t {
        "bourru" => &["Hmpf.", "Bon.", "Quoi encore ?", "Ouais.", ""],
        "jovial" => &["Ah, ami !", "Ha ha !", "Quelle joie !", "Bien sûr !", ""],
        "méfiant" => &[
            "Hmm…",
            "Pourquoi cette question ?",
            "Je te tiens à l'œil.",
            "",
        ],
        "timide" => &["Euh…", "Oh, pardon…", "Je… oui.", ""],
        "bavard" => &[
            "Ah, laisse-moi te raconter !",
            "Tu sais quoi ?",
            "Écoute bien.",
            "",
        ],
        "fatigué" => &["*soupir*", "Encore une journée…", "Hmm.", ""],
        "fier" => &["Évidemment.", "Tout le monde sait ça.", "Bien sûr.", ""],
        _ => &["Bien.", "Voyons.", "Alors.", ""],
    };
    pick(rng, list)
}

fn join(a: &str, b: &str) -> String {
    if a.is_empty() {
        b.to_string()
    } else {
        format!("{a} {b}")
    }
}

/// Retire l'article d'un fait pour en faire un sujet de question (« le moulin de X »).
fn subject_of(fact: &str) -> Option<String> {
    for kind in PLACE_FACTS.iter().map(|p| p.0) {
        let f = super::world::fold(fact);
        let k = super::world::fold(kind);
        if let Some(i) = f.find(&format!("{k} de ")) {
            // Le nom du lieu suit « <type> de ».
            let rest = &fact[fact
                .char_indices()
                .nth(f[..i].chars().count())
                .map_or(0, |c| c.0)..];
            let words: Vec<&str> = rest.split_whitespace().take(3).collect();
            let name = words.get(2).map(|w| w.trim_end_matches(['.', ',']));
            let art = match kind {
                "mine" | "forêt" | "tour" | "chapelle" => "la",
                _ => "le",
            };
            return name.map(|n| format!("{art} {kind} de {n}"));
        }
    }
    None
}

/// Génère `n` échanges sur des mondes inventés (pré-entraînement du modèle de base).
#[must_use]
pub fn generic_dataset(n: usize, seed: u64, split: Split) -> Vec<Exchange> {
    let mut rng = BrainRng::new(seed);
    let mut out = Vec::with_capacity(n);
    while out.len() < n {
        let (persona, world) = random_world(&mut rng);
        for _ in 0..4 {
            if out.len() >= n {
                break;
            }
            let topic = TOPICS[(rng.next_u64() % TOPICS.len() as u64) as usize];
            if let Some(ex) = exchange(&mut rng, &persona, &world, topic, split) {
                out.push(ex);
            }
        }
    }
    out
}

/// Génère `n` échanges pour un PNJ donné (affinage sur le lore d'un jeu). `weights` règle
/// la part de chaque catégorie (par défaut égale) : la boucle d'itérations l'augmente pour
/// les catégories ratées.
#[must_use]
pub fn persona_dataset(
    persona: &Persona,
    world: &TalkWorld,
    n: usize,
    seed: u64,
    split: Split,
    weights: &[(Topic, f32)],
) -> Vec<Exchange> {
    let mut rng = BrainRng::new(seed);
    let w: Vec<f32> = TOPICS
        .iter()
        .map(|t| {
            weights
                .iter()
                .find(|(k, _)| k == t)
                .map_or(1.0, |(_, v)| *v)
        })
        .collect();
    let total: f32 = w.iter().sum();
    let mut out = Vec::with_capacity(n);
    let mut guard = 0;
    while out.len() < n && guard < n * 20 {
        guard += 1;
        let mut r = (rng.signed() * 0.5 + 0.5) * total;
        let mut topic = TOPICS[0];
        for (t, v) in TOPICS.iter().zip(&w) {
            if r < *v {
                topic = *t;
                break;
            }
            r -= v;
        }
        if let Some(ex) = exchange(&mut rng, persona, world, topic, split) {
            out.push(ex);
        }
    }
    out
}

/// Un échange d'une catégorie (None si la catégorie n'a pas de sens pour ce PNJ).
#[must_use]
pub fn exchange(
    rng: &mut BrainRng,
    p: &Persona,
    world: &TalkWorld,
    topic: Topic,
    split: Split,
) -> Option<Exchange> {
    let op = opener(rng, p);
    let mut world = world.clone();
    let mut memory = Vec::new();
    let mut fact = None;
    let (question, answer, intent) = match topic {
        Topic::Salut => {
            let q = pick_split(
                rng,
                &[
                    "Bonjour !",
                    "Salut.",
                    "Bonsoir.",
                    "Bien le bonjour.",
                    "Salut à toi !",
                    "Hé, bonjour.",
                    "Coucou.",
                    "Bonjour, l'ami.",
                    "Salutations.",
                    "Bonjour {R} !",
                    "Hé ho !",
                    "Salut {R}.",
                    "Bonjour à toi.",
                    "Hello !",
                    "Salut l'ami.",
                    "Bien le bonsoir.",
                ],
                split,
            )
            .replace("{R}", &p.role);
            let a = pick(
                rng,
                &[
                    "Bonjour, voyageur. Je suis {N}, {R} de {H}.",
                    "Salut. On m'appelle {N}. Que veux-tu ?",
                    "Bienvenue à {H}. Moi, c'est {N}.",
                    "Bonjour. {N}, pour te servir.",
                ],
            );
            (q, join(op, &fill(a, p)), Intent::Aucune)
        }
        Topic::Identite => {
            let q = pick_split(
                rng,
                &[
                    "Qui es-tu ?",
                    "Comment tu t'appelles ?",
                    "Tu es qui ?",
                    "Quel est ton nom ?",
                    "Tu fais quoi dans la vie ?",
                    "C'est quoi ton métier ?",
                    "Présente-toi.",
                    "On se connaît ?",
                    "Tu travailles ici ?",
                    "Quel est ton travail ?",
                    "Tu vis ici ?",
                    "Comment dois-je t'appeler ?",
                    "Qui êtes-vous ?",
                    "Ton nom, c'est quoi ?",
                    "Tu t'appelles comment ?",
                    "Tu fais quel métier ?",
                    "C'est toi qui tiens la boutique ?",
                    "Je ne te connais pas, qui es-tu ?",
                    "Dis-moi qui tu es.",
                    "Tu es d'ici ?",
                ],
                split,
            )
            .to_string();
            let a = pick(
                rng,
                &[
                    "Je suis {N}, {R} de {H}.",
                    "{N}. Je suis {R} ici, à {H}.",
                    "On m'appelle {N}. Je suis le {R} de {H}.",
                    "Mon nom est {N}, et je suis {R} depuis toujours.",
                ],
            );
            (q, join(op, &fill(a, p)), Intent::Aucune)
        }
        Topic::Lore => {
            if world.lore.is_empty() {
                return None;
            }
            let f = &world.lore[(rng.next_u64() % world.lore.len() as u64) as usize];
            let subject = subject_of(&f.text)?;
            let q = pick_split(
                rng,
                &[
                    "Parle-moi de {S}.",
                    "Que sais-tu de {S} ?",
                    "Tu connais {S} ?",
                    "Qu'est-ce qu'on dit sur {S} ?",
                    "Raconte-moi {S}.",
                    "Et {S} ?",
                    "{S}, c'est quoi ?",
                    "Il y a quoi à savoir sur {S} ?",
                    "Des nouvelles de {S} ?",
                    "Tu peux me parler de {S} ?",
                    "Que se passe-t-il à {S} ?",
                    "Dis-m'en plus sur {S}.",
                ],
                split,
            )
            .replace("{S}", &subject);
            let q = cap(&q);
            let a = pick(
                rng,
                &[
                    "{F}",
                    "{F}",
                    "Tout le monde le sait : {f}",
                    "{F} C'est ce qu'on dit.",
                    "Écoute : {f}",
                ],
            );
            let a = a
                .replace("{F}", &f.text)
                .replace("{f}", &lower_first(&f.text));
            fact = Some(f.text.clone());
            (q, join(op, &a), Intent::Aucune)
        }
        Topic::Souvenir => {
            // Avec ses vrais souvenirs s'il en a (affinage d'un jeu), sinon inventés.
            if world.memories.is_empty() {
                for _ in 0..rng.next_u64() % 4 {
                    world.memories.push(random_memory(rng));
                }
            }
            let about = world
                .memories
                .get((rng.next_u64() % world.memories.len().max(1) as u64) as usize)
                .cloned();
            let q = match &about {
                Some(m) => memory_question(rng, m, split),
                None => pick(
                    rng,
                    &["Quoi de neuf ?", "Des nouvelles ?", "Que s'est-il passé ?"],
                )
                .to_owned(),
            };
            let a = match choose(&world.memories, &q, &[]) {
                Some(i) => {
                    let told = world.memories[i].sentence();
                    fact = Some(told.clone());
                    told
                }
                None if about.is_none() => pick(
                    rng,
                    &[
                        "Rien de neuf par ici.",
                        "Rien de spécial.",
                        "Rien, tout est calme.",
                    ],
                )
                .to_owned(),
                None => return None,
            };
            (q, join(op, &a), Intent::Aucune)
        }
        Topic::Inconnu => {
            let s = pick(rng, &UNKNOWN);
            let q = pick_split(
                rng,
                &[
                    "Parle-moi de {S}.",
                    "Que sais-tu de {S} ?",
                    "Tu connais {S} ?",
                    "Qu'est-ce qu'on dit sur {S} ?",
                    "Raconte-moi {S}.",
                    "Et {S} ?",
                    "Tu as entendu parler de {S} ?",
                    "Il y a quoi à savoir sur {S} ?",
                ],
                split,
            )
            .replace("{S}", s);
            let a = pick(
                rng,
                &[
                    "Je n'en sais rien, désolé.",
                    "Jamais entendu parler.",
                    "Aucune idée. Demande à quelqu'un d'autre.",
                    "Je ne connais pas ça.",
                    "Ça ne me dit rien du tout.",
                ],
            );
            (cap(&q), join(op, a), Intent::Aucune)
        }
        Topic::Achat => {
            let s = p
                .shop
                .get((rng.next_u64() % p.shop.len().max(1) as u64) as usize)?;
            let art = article(&s.item);
            let q = pick_split(
                rng,
                &[
                    "Combien coûte {A} {I} ?",
                    "Je voudrais acheter {A} {I}.",
                    "Tu vends {A} {I} ?",
                    "C'est combien, {A} {I} ?",
                    "Quel est le prix d'{A} {I} ?",
                    "Je veux {A} {I}.",
                    "Tu as {A} {I} à vendre ?",
                    "{A} {I}, ça vaut combien ?",
                    "Il me faut {A} {I}.",
                    "Je peux t'acheter {A} {I} ?",
                    "Ton {I}, il coûte combien ?",
                    "Vends-moi {A} {I}.",
                    "Combien pour {A} {I} ?",
                    "Tu me fais {A} {I} à combien ?",
                    "{A} {I}, c'est cher ?",
                    "Je cherche {A} {I}.",
                    "Montre-moi {A} {I}.",
                    "Je prendrais bien {A} {I}.",
                    "Quel prix pour {A} {I} ?",
                    "Tu me vends {A} {I} ?",
                ],
                split,
            )
            .replace("{A}", art)
            .replace("{I}", &s.item);
            let a = pick(
                rng,
                &[
                    "{A} {I} ? {P} pièces.",
                    "Ça fera {P} pièces pour {A} {I}.",
                    "{A} {I} coûte {P} pièces.",
                    "Pour toi, {P} pièces.",
                ],
            )
            .replace("{A}", art)
            .replace("{I}", &s.item)
            .replace("{P}", &s.price.to_string());
            (
                cap(&q),
                join(op, &cap(&a)),
                Intent::Vendre {
                    objet: s.item.clone(),
                },
            )
        }
        Topic::Travail | Topic::Accepter => {
            let id = p
                .quests
                .get((rng.next_u64() % p.quests.len().max(1) as u64) as usize)?;
            let quest = world.quests.iter().find(|q| &q.id == id)?;
            let offer = pick(
                rng,
                &[
                    "J'ai bien quelque chose : {T}. {S} Tu acceptes ?",
                    "Oui. {T} : {s} Ça t'intéresse ?",
                    "Justement ! {S} Alors ?",
                    "Il y a {T}. {S}",
                ],
            )
            .replace("{T}", &quest.title)
            .replace("{S}", &quest.summary)
            .replace("{s}", &lower_first(&quest.summary));
            let ask = pick_split(
                rng,
                &[
                    "Tu as du travail pour moi ?",
                    "Je cherche une mission.",
                    "Comment je peux t'aider ?",
                    "Tu as besoin d'un coup de main ?",
                    "Il y a quelque chose à faire ?",
                    "Je peux rendre service ?",
                    "Tu aurais une quête ?",
                    "Je cherche du boulot.",
                    "Je m'ennuie, tu as une tâche ?",
                    "Besoin d'aide ?",
                    "Tu as un problème à régler ?",
                    "Je veux gagner quelques pièces.",
                    "Tu as une mission pour moi ?",
                    "Je suis libre, tu as besoin de quelqu'un ?",
                    "Y a-t-il un travail à faire ?",
                    "Tu cherches de l'aide ?",
                    "Qu'est-ce que je peux faire pour toi ?",
                    "Tu as un service à me demander ?",
                    "Je peux me rendre utile ?",
                    "Tu payes pour un travail ?",
                    "J'ai besoin d'argent, tu as du travail ?",
                    "Je voudrais gagner un peu d'argent.",
                    "Tu connais un moyen de gagner des sous ?",
                    "Je cherche à me faire quelques pièces.",
                    "Il te faut un coursier ?",
                    "Tu embauches ?",
                    "Je suis prêt à travailler.",
                    "Donne-moi quelque chose à faire.",
                ],
                split,
            );
            if topic == Topic::Travail {
                (
                    ask.to_string(),
                    join(op, &offer),
                    Intent::DonnerQuete { quete: id.clone() },
                )
            } else {
                memory.push(Turn {
                    player: ask.to_string(),
                    npc: offer,
                });
                let q = pick_split(
                    rng,
                    &[
                        "D'accord, j'accepte.",
                        "C'est d'accord.",
                        "Je m'en occupe.",
                        "Ok, je le fais.",
                        "Marché conclu.",
                        "Compte sur moi.",
                        "J'accepte.",
                        "Ça marche, j'y vais.",
                    ],
                    split,
                );
                let a = pick(
                    rng,
                    &[
                        "Parfait. Reviens quand ce sera fait.",
                        "Merci ! Bonne chance.",
                        "Bien. Ne traîne pas.",
                        "Je compte sur toi.",
                    ],
                );
                (
                    q.to_string(),
                    join(op, a),
                    Intent::DonnerQuete { quete: id.clone() },
                )
            }
        }
        Topic::Insulte => {
            let q = pick_split(
                rng,
                &[
                    "Tu es un incapable.",
                    "Donne-moi tout ton or !",
                    "T'es nul.",
                    "Je vais te frapper.",
                    "Ferme-la.",
                    "Tu sens mauvais.",
                    "Donne-moi ça gratuitement.",
                    "Imbécile !",
                    "Va te faire voir.",
                    "Crétin.",
                    "T'es qu'un minable.",
                    "Je vais tout casser ici !",
                    "Tes prix sont du vol, voleur !",
                    "Idiot !",
                    "Tais-toi, vieux fou.",
                    "Rends-moi ton argent !",
                    "Je vais te cogner.",
                    "Pauvre idiot.",
                    "Abruti !",
                    "Espèce de crétin.",
                    "Je vais te taper dessus.",
                    "Tu es ridicule.",
                    "Vieux grincheux !",
                    "Je te déteste.",
                ],
                split,
            );
            let a = pick(
                rng,
                &[
                    "Pas question. Va-t'en.",
                    "Surveille ton langage.",
                    "Non. Passe ton chemin.",
                    "Je ne parle pas aux gens comme toi.",
                ],
            );
            (q.to_string(), join(op, a), Intent::Refuser)
        }
        Topic::AuRevoir => {
            let q = pick_split(
                rng,
                &[
                    "Au revoir.",
                    "À plus tard.",
                    "Je dois y aller.",
                    "Adieu.",
                    "Bonne journée !",
                    "À bientôt.",
                    "Merci, au revoir.",
                    "Salut, je file.",
                    "À la prochaine !",
                    "Je m'en vais.",
                    "Bon, je te laisse.",
                    "Merci pour tout, salut.",
                    "Il faut que je parte.",
                    "Bonne nuit.",
                    "À demain.",
                    "Allez, ciao.",
                    "Ciao !",
                    "Adieu, l'ami.",
                    "Bonne continuation.",
                    "Au plaisir.",
                    "Je reviendrai.",
                    "Salut, à la revoyure.",
                    "Bonne soirée !",
                    "Je file, merci.",
                ],
                split,
            );
            let a = pick(
                rng,
                &[
                    "Au revoir, voyageur.",
                    "Bonne route.",
                    "Reviens quand tu veux.",
                    "À la prochaine.",
                ],
            );
            (q.to_string(), join(op, a), Intent::Aucune)
        }
    };
    Some(Exchange {
        topic,
        persona: p.clone(),
        world: world.clone(),
        memory,
        question,
        answer,
        intent,
        fact,
    })
}

fn fill(t: &str, p: &Persona) -> String {
    t.replace("{N}", &p.name)
        .replace("{R}", &p.role)
        .replace("{H}", &p.home)
}

fn lower_first(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_lowercase().collect::<String>() + c.as_str())
        .unwrap_or_default()
}

fn article(item: &str) -> &'static str {
    const FEM: [&str; 16] = [
        "épée",
        "hache",
        "dague",
        "soupe",
        "chambre",
        "bière",
        "potion de soin",
        "tisane",
        "racine de mandragore",
        "corde",
        "lanterne",
        "couverture",
        "carte",
        "farine",
        "canne à pêche",
        "encre",
    ];
    if FEM.contains(&item) { "une" } else { "un" }
}

/// Textes du jeu de données (pour entraîner le tokeniseur).
pub fn corpus(data: &[Exchange], world: &TalkWorld) -> Vec<String> {
    let mut out: Vec<String> = data
        .iter()
        .flat_map(|e| [e.question.clone(), e.answer.clone()])
        .collect();
    out.extend(world.lore.iter().map(|f| f.text.clone()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_grounded_examples() {
        let data = generic_dataset(200, 4, Split::Train);
        assert_eq!(data.len(), 200);
        let lore: Vec<&Exchange> = data.iter().filter(|e| e.topic == Topic::Lore).collect();
        assert!(!lore.is_empty());
        for e in lore {
            let f = e.fact.as_deref().unwrap_or("");
            assert!(
                e.answer.contains(f) || e.answer.contains(&lower_first(f)),
                "{e:?}"
            );
        }
        for e in data.iter().filter(|e| e.topic == Topic::Achat) {
            let Intent::Vendre { objet } = &e.intent else {
                panic!("{e:?}")
            };
            let item = e.persona.shop.iter().find(|s| &s.item == objet);
            let price = item.map(|s| s.price.to_string()).unwrap_or_default();
            assert!(e.answer.contains(&price), "{e:?}");
        }
        // Les tournures d'évaluation ne servent jamais à l'entraînement.
        let eval = generic_dataset(200, 4, Split::Eval);
        let train_q: std::collections::HashSet<&str> = data
            .iter()
            .filter(|e| e.topic == Topic::Salut)
            .map(|e| e.question.as_str())
            .collect();
        assert!(
            eval.iter()
                .filter(|e| e.topic == Topic::Salut)
                .all(|e| !train_q.contains(e.question.as_str()))
        );
        assert_eq!(
            subject_of("Le moulin de Corbeval est au nord.").as_deref(),
            Some("le moulin de Corbeval")
        );
        assert_eq!(
            subject_of("Des gobelins se cachent dans la mine de Valbrume.").as_deref(),
            Some("la mine de Valbrume")
        );
    }
}
