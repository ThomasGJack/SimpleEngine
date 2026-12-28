//! Recherche d'outils avec les mots de tous les jours, en français ou en anglais.
//!
//! Chaque mot d'une demande est cherché avec ses équivalents ([`SYNONYMS`]) dans le nom de
//! l'outil, ses mots-clés anglais ([`crate::reach`]), son groupe et sa description. Un mot rare
//! (« minicarte ») compte plus qu'un mot que des dizaines d'outils partagent (« jeu »,
//! « joueur »). `crates/editor/tests/recherche.rs` mesure le résultat sur des demandes réelles.

use std::collections::HashSet;

use super::{singular, summary, tokens, tool_group};
use crate::ToolDef;

/// Mots sans information dans une demande (sans accents).
const EMPTY_WORDS: &[&str] = &[
    "a", "add", "ajoute", "ajouter", "an", "and", "as", "at", "au", "aux", "avec", "between",
    "can", "ce", "change", "changer", "comme", "comment", "create", "cree", "creer", "d", "dans",
    "de", "des", "do", "du", "elle", "en", "entre", "est", "et", "faire", "fais", "fait", "faut",
    "for", "from", "how", "i", "il", "in", "is", "it", "je", "l", "la", "le", "les", "ma", "make",
    "me", "mes", "mettre", "mon", "my", "n", "ne", "nouveau", "nouvelle", "of", "on", "ou", "par",
    "pas", "peut", "peux", "plus", "pour", "pourquoi", "qu", "quand", "que", "qui", "s", "s'il",
    "se", "ses", "son_", "sur", "that", "the", "this", "to", "tout", "toute", "un", "une", "use",
    "vers", "veux", "want", "when", "why", "with", "you", "your",
];

/// Mots courants → ceux des outils et de leurs mots-clés anglais.
const SYNONYMS: &[(&str, &[&str])] = &[
    ("accessible", &["accessibility"]),
    ("acheter", &["buy", "shop"]),
    ("afficher", &["show", "ui"]),
    ("aimant", &["magnet"]),
    ("airplane", &["plane"]),
    ("ami", &["multiplayer", "multijoueur", "friend"]),
    ("ancien", &["previous", "restore"]),
    ("anglais", &["language", "translation"]),
    ("animal", &["animals"]),
    ("animaux", &["animals"]),
    ("annuler", &["undo"]),
    ("araignee", &["creature"]),
    ("arbre", &["tree", "foret", "vegetation", "scatter"]),
    ("argent", &["wallet", "economie", "money"]),
    ("ascenseur", &["elevator"]),
    ("attaquer", &["attack"]),
    ("attrape", &["grab", "pick", "hand"]),
    ("attraper", &["grab", "pick", "hand"]),
    ("automne", &["autumn"]),
    ("avant", &["previous", "restore"]),
    ("aveugle", &["accessibility"]),
    ("avion", &["plane"]),
    ("ballon", &["balloon"]),
    ("bannir", &["ban", "kick"]),
    ("barre", &["bar"]),
    ("bateau", &["boat"]),
    ("batiment", &["building"]),
    ("bois", &["wood"]),
    ("bombe", &["bomb", "explosion"]),
    ("boss", &["raid", "dungeon"]),
    ("bouche", &["mouth", "lipsync"]),
    ("boue", &["mud"]),
    ("bouger", &["move"]),
    ("boutique", &["shop", "store"]),
    ("bouton", &["input", "ui", "button"]),
    ("briser", &["break", "shatter"]),
    ("brouillard", &["fog"]),
    ("bruit", &["audio", "sound"]),
    ("bruler", &["burn", "fire"]),
    ("bug", &["errors", "bugs"]),
    ("bulle", &["dialogue"]),
    ("cable", &["cable", "rope"]),
    ("camera", &["camera", "view"]),
    ("camion", &["truck"]),
    ("casser", &["break", "shatter", "fracture"]),
    ("chaine", &["chain", "rope"]),
    ("chaleur", &["heat", "temperature"]),
    ("champ", &["field", "crops"]),
    ("charger", &["load"]),
    ("charniere", &["hinge"]),
    ("chemin", &["path", "navigation"]),
    ("chercher", &["search", "find"]),
    ("cheval", &["animals"]),
    ("cheveu", &["hair"]),
    ("chien", &["animals"]),
    ("chute", &["fall", "ragdoll"]),
    ("cinematique", &["cutscene", "cinematic"]),
    ("circuit", &["track", "race"]),
    ("clavier", &["input", "keyboard", "key"]),
    ("clic", &["script", "ui"]),
    ("cliquer", &["script", "ui"]),
    ("coeur", &["health"]),
    ("colline", &["hill", "terrain", "landscape"]),
    ("collision", &["collision", "physics"]),
    ("combat", &["attack", "combat"]),
    ("competence", &["skill"]),
    ("compiler", &["build"]),
    ("compresse", &["compress"]),
    ("compresser", &["compress"]),
    ("conduire", &["drive"]),
    ("conduite", &["drive"]),
    ("controle", &["controls", "input"]),
    ("copier", &["duplicate"]),
    ("corde", &["rope"]),
    ("couleur", &["color"]),
    ("courir", &["run", "animation"]),
    ("course", &["race", "racing"]),
    ("crash", &["crash"]),
    ("crue", &["flood"]),
    ("cube", &["model3d", "component", "entity"]),
    ("daltonien", &["colorblind", "accessibility"]),
    ("demarrer", &["start", "run"]),
    ("depart", &["start"]),
    ("deplacer", &["move"]),
    ("deployer", &["deploy"]),
    ("dessin", &["sprite"]),
    ("dessiner", &["sprite"]),
    ("detruire", &["destruction", "break", "demolition"]),
    ("deux", &["multiplayer"]),
    ("donjon", &["dungeon"]),
    ("dragon", &["creature"]),
    ("drapeau", &["flag"]),
    ("dupliquer", &["duplicate"]),
    ("eau", &["water"]),
    ("echange", &["trade", "exchange"]),
    ("echanger", &["trade", "exchange"]),
    ("eclair", &["lightning", "strike"]),
    ("eclairage", &["lighting", "light"]),
    ("eclater", &["burst", "explosion"]),
    ("ecran", &["screen"]),
    ("ecrouler", &["collapse"]),
    ("effacer", &["delete", "remove"]),
    ("effet", &["effect"]),
    ("effondrer", &["collapse"]),
    ("electricite", &["electricity"]),
    ("enemy", &["npc", "pnj"]),
    ("engrenage", &["gears"]),
    ("enlever", &["remove", "delete"]),
    ("ennemi", &["enemy", "npc", "pnj"]),
    ("enregistrer", &["save", "sauvegarde", "record"]),
    ("entrainement", &["train"]),
    ("entrainer", &["train"]),
    ("equipe", &["party", "team"]),
    ("erreur", &["errors", "logs"]),
    ("escalader", &["climb"]),
    ("escalier", &["stairs"]),
    ("ete", &["summer"]),
    ("etoile", &["stars"]),
    ("evacuer", &["evacuation"]),
    ("experience", &["experience", "skill"]),
    ("exploser", &["explosion", "blast", "burst"]),
    ("explosion", &["explosion", "blast"]),
    ("exporter", &["build", "export"]),
    ("expulser", &["kick"]),
    ("fabrication", &["craft", "crafting"]),
    ("fabriquer", &["craft", "crafting"]),
    ("faim", &["hunger", "survival"]),
    ("fantome", &["ghost"]),
    ("fenetre", &["window", "glass"]),
    ("ferme", &["farming", "crops"]),
    ("feu", &["fire"]),
    ("file", &["queue"]),
    ("film", &["cinematic", "video"]),
    ("fissure", &["fracture"]),
    ("flamme", &["fire", "flames"]),
    ("fleur", &["plants"]),
    ("fleuve", &["river"]),
    ("flou", &["blur"]),
    ("fluide", &["performance", "fps"]),
    ("fondre", &["melting", "heat"]),
    ("foret", &["forest"]),
    ("foudre", &["lightning", "strike"]),
    ("foule", &["crowd"]),
    ("fps", &["performance"]),
    ("frein", &["brake"]),
    ("fumee", &["smoke"]),
    ("fusee", &["spaceship"]),
    ("garde", &["guard", "senses"]),
    ("gonfler", &["gas", "pressure"]),
    ("gravite", &["gravity", "physics"]),
    ("grimper", &["climb"]),
    ("grotte", &["cave"]),
    ("grue", &["crane"]),
    ("habiller", &["dress", "clothes"]),
    ("habit", &["clothes", "clothing"]),
    ("heberger", &["host", "deploy"]),
    ("helicoptere", &["helicopter"]),
    ("herbe", &["grass"]),
    ("heure", &["time", "hour"]),
    ("hiver", &["winter"]),
    ("huile", &["oil"]),
    ("ia", &["brain", "ai"]),
    ("image", &["sprite"]),
    ("immeuble", &["building"]),
    ("importer", &["import"]),
    ("incendie", &["fire", "burn"]),
    ("inonder", &["flood"]),
    ("intelligence", &["brain", "ai"]),
    ("interrupteur", &["switch"]),
    ("inutilise", &["unused"]),
    ("inventaire", &["inventory"]),
    ("jeter", &["throw"]),
    ("jeu", &["project", "game"]),
    ("jouer", &["run", "press", "play"]),
    ("jour", &["day"]),
    ("labyrinthe", &["maze"]),
    ("lampe", &["lamp", "light"]),
    ("lance", &["throw"]),
    ("lancer", &["run", "throw"]),
    ("langue", &["language", "translation"]),
    ("lent", &["slow", "profile", "performance"]),
    ("lenteur", &["slow", "profile", "performance"]),
    ("levre", &["lipsync", "mouth"]),
    ("ligne", &["multiplayer", "online"]),
    ("lip", &["lipsync"]),
    ("lumiere", &["light", "lighting"]),
    ("lune", &["moon"]),
    ("magasin", &["shop", "store"]),
    ("magie", &["magic", "effect"]),
    ("magique", &["magic", "effect"]),
    ("maison", &["house", "building"]),
    ("maladie", &["medic"]),
    ("manette", &["input", "gamepad"]),
    ("map", &["terrain", "carte"]),
    ("marchand", &["shop", "merchant"]),
    ("marchander", &["trade"]),
    ("marche", &["walk"]),
    ("marcher", &["walk"]),
    ("matiere", &["material"]),
    ("memoire", &["memory", "remember"]),
    ("menu", &["ui", "ecran"]),
    ("mer", &["sea", "ocean"]),
    ("metal", &["metal", "steel"]),
    ("metallique", &["metal"]),
    ("miel", &["honey", "liquid"]),
    ("minicarte", &["minimap"]),
    ("minimap", &["map"]),
    ("miroir", &["reflections", "mirror"]),
    ("mission", &["quest"]),
    ("modele", &["model"]),
    ("modifier", &["set", "edit"]),
    ("monstre", &["npc", "creature"]),
    ("montagne", &["mountain"]),
    ("montrer", &["show"]),
    ("moteur", &["engine", "motor"]),
    ("moto", &["bike", "vehicle"]),
    ("mouton", &["animals", "herd"]),
    ("multijoueur", &["multiplayer"]),
    ("mur", &["wall"]),
    ("musique", &["music", "audio"]),
    ("nager", &["swim"]),
    ("navire", &["boat"]),
    ("neige", &["snow"]),
    ("niveau", &["scene", "level"]),
    ("nuage", &["clouds"]),
    ("nuit", &["night"]),
    ("objet", &["entity", "entite", "object"]),
    ("ocean", &["sea"]),
    ("oiseau", &["animals", "flock"]),
    ("ombre", &["shadow"]),
    ("or", &["gold", "money"]),
    ("orage", &["storm", "thunder"]),
    ("ouvrir", &["open", "ouvre"]),
    ("panique", &["panic", "evacuation"]),
    ("parle", &["talking", "speech", "dialogue"]),
    ("parler", &["talking", "speech", "dialogue"]),
    ("partage", &["split", "share"]),
    ("partager", &["share", "publish", "invite"]),
    ("particule", &["particles"]),
    ("passant", &["pedestrians", "crowd"]),
    ("personnage", &["character"]),
    ("photo", &["screenshot", "photo"]),
    ("piece", &["coins", "money"]),
    ("pieton", &["pedestrians", "crowd"]),
    ("plage", &["beach"]),
    ("planete", &["planet"]),
    ("plante", &["crash"]),
    ("planter", &["crash"]),
    ("plateforme", &["platformer", "platform"]),
    ("pluie", &["rain"]),
    ("poisson", &["animals", "fish"]),
    ("police", &["police"]),
    ("pont", &["bridge"]),
    ("porte", &["door"]),
    ("porter", &["carry", "hand"]),
    ("printemps", &["spring", "season"]),
    ("projet", &["project"]),
    ("publier", &["publish"]),
    ("quete", &["quest"]),
    ("ralentir", &["slow", "profile", "performance"]),
    ("ramasser", &["pick", "grab"]),
    ("rame", &["slow", "profile", "performance"]),
    ("rayon", &["ray"]),
    ("rebond", &["bounce", "physics"]),
    ("recette", &["recipe", "craft"]),
    ("refaire", &["redo"]),
    ("reflet", &["reflections"]),
    ("reglage", &["set", "config"]),
    ("remap", &["binding", "input"]),
    ("remapper", &["binding", "remap"]),
    ("ressort", &["spring", "joint"]),
    ("restaurer", &["restore"]),
    ("retablir", &["redo"]),
    ("retirer", &["remove"]),
    ("riviere", &["river"]),
    ("robe", &["clothes", "dress"]),
    ("robot", &["creature"]),
    ("roue", &["wheel"]),
    ("rouille", &["rust"]),
    ("route", &["road"]),
    ("rue", &["street", "road"]),
    ("sable", &["sand"]),
    ("sac", &["bag", "inventory"]),
    ("saccade", &["frame", "pacing", "performance"]),
    ("saison", &["season"]),
    ("sale", &["dirt"]),
    ("salete", &["dirt"]),
    ("saut", &["jump"]),
    ("sauter", &["jump"]),
    ("sauvegarde", &["save"]),
    ("sauvegarder", &["save"]),
    ("score", &["hud", "ui"]),
    ("serveur", &["server"]),
    ("soif", &["thirst", "survival"]),
    ("soleil", &["sun"]),
    ("son", &["audio", "sound"]),
    ("sound", &["audio"]),
    ("sourire", &["smile", "face"]),
    ("sous", &["subtitle"]),
    ("souvenir", &["remember", "memories"]),
    ("souvient", &["remember", "memories"]),
    ("spanish", &["language"]),
    ("squelette", &["animation", "skeleton"]),
    ("supprimer", &["delete", "remove"]),
    ("tactile", &["touch"]),
    ("telephone", &["phone", "mobile"]),
    ("tester", &["run", "press", "playtest"]),
    ("texte", &["text"]),
    ("texture", &["material"]),
    ("tirer", &["shoot", "tir"]),
    ("tissu", &["cloth"]),
    ("titre", &["title"]),
    ("titres", &["subtitle"]),
    ("tomber", &["fall", "falling"]),
    ("torche", &["torch", "light"]),
    ("touche", &["input", "key"]),
    ("tourner", &["rotate", "turn"]),
    ("trace", &["tracks", "footprints"]),
    ("traduction", &["translation", "language"]),
    ("traduire", &["translate", "language", "translation"]),
    ("train", &["rail"]),
    ("trajet", &["path", "trail"]),
    ("trouver", &["find", "search"]),
    ("tuile", &["tiles", "tilemap"]),
    ("tunnel", &["cave"]),
    ("vache", &["animals", "herd"]),
    ("vague", &["waves"]),
    ("vaisseau", &["spaceship", "ship"]),
    ("vallee", &["valley", "terrain", "river"]),
    ("vapeur", &["gas", "pressure"]),
    ("velo", &["bike", "vehicle"]),
    ("vendre", &["sell", "shop"]),
    ("vent", &["wind"]),
    ("verre", &["glass"]),
    ("version", &["version", "restore", "history"]),
    ("vetement", &["clothes", "clothing"]),
    ("vibration", &["vibration", "haptic"]),
    ("video", &["video", "record"]),
    ("vie", &["health"]),
    ("village", &["town"]),
    ("ville", &["city", "town"]),
    ("visage", &["face"]),
    ("vitre", &["glass", "window"]),
    ("voilier", &["boat", "sail"]),
    ("voiture", &["vehicle", "car", "vehicule"]),
    ("voix", &["voice", "speech"]),
];

/// Mot à deux sens, cherché seulement par ses équivalents (« son » : bruit, ou possessif).
const TWO_MEANINGS: &str = "son";

/// Où un mot est trouvé, et ce que cela vaut.
const NAME: f64 = 12.0;
const KEYWORD: f64 = 9.0;
const GROUP: f64 = 5.0;
const SUMMARY: f64 = 4.0;
const DESCRIPTION: f64 = 1.0;
/// Ce qu'un mot trouvé rapporte où qu'il soit : couvrir toute la demande passe avant.
const COVERED: f64 = 8.0;
/// Un équivalent vaut un peu moins que le mot lui-même.
const SYNONYM: f64 = 0.8;
/// Un début de mot (« break » dans « breakpoint ») vaut moins qu'un mot entier.
const BEGINNING: f64 = 0.6;

/// Verbes d'une demande qui départagent les outils en faveur de ceux qui créent.
const CREATING: &[&str] = &[
    "add",
    "ajouter",
    "build",
    "construire",
    "create",
    "cree",
    "creer",
    "generate",
    "generer",
    "new",
    "nouveau",
    "nouvelle",
];

/// Mots d'une demande, chacun avec ses équivalents et leur valeur. Une demande faite seulement
/// de mots vides est gardée telle quelle.
fn search_words(query: &str) -> Vec<Vec<(String, f64)>> {
    let all = tokens(query);
    let useful: Vec<&String> = all
        .iter()
        .filter(|w| !EMPTY_WORDS.contains(&w.as_str()))
        .collect();
    let kept = if useful.is_empty() {
        all.iter().collect()
    } else {
        useful
    };
    kept.into_iter()
        .map(|word| {
            let single = singular(word);
            let (own, worth) = if single == TWO_MEANINGS {
                (None, 1.0)
            } else {
                (Some((single.to_owned(), 1.0)), SYNONYM)
            };
            let others = SYNONYMS
                .iter()
                .filter(|(w, _)| singular(w) == single)
                .flat_map(|(_, others)| others.iter().map(|o| (singular(o).to_owned(), worth)));
            own.into_iter().chain(others).collect()
        })
        .collect()
}

fn found_in(place: &HashSet<String>, word: &str) -> f64 {
    if place.contains(word) {
        1.0
    } else if word.len() >= 4 && place.iter().any(|token| token.starts_with(word)) {
        BEGINNING
    } else {
        0.0
    }
}

/// Outils qui répondent à `query`, le plus proche d'abord.
pub(super) fn rank<'a>(defs: &[&'a ToolDef], query: &str) -> Vec<&'a ToolDef> {
    let bag = |text: &str| -> HashSet<String> {
        tokens(text)
            .iter()
            .map(|w| singular(w).to_owned())
            .collect()
    };
    let places: Vec<[(f64, HashSet<String>); 5]> = defs
        .iter()
        .map(|d| {
            [
                (NAME, bag(d.name)),
                (KEYWORD, bag(crate::reach::keywords(d.name))),
                (GROUP, bag(tool_group(d.name))),
                (SUMMARY, bag(summary(d.description))),
                (DESCRIPTION, bag(d.description)),
            ]
        })
        .collect();
    let mut scores = vec![0.0_f64; defs.len()];
    for same in search_words(query) {
        let row: Vec<f64> = places
            .iter()
            .map(|places| {
                places
                    .iter()
                    .map(|(points, place)| {
                        let best = same
                            .iter()
                            .map(|(word, worth)| worth * found_in(place, word))
                            .fold(0.0, f64::max);
                        points * best
                    })
                    .sum()
            })
            .collect();
        // Rareté du mot, comptée là où il désigne vraiment l'outil.
        #[allow(clippy::cast_precision_loss)]
        let share = defs.len() as f64 / (1 + row.iter().filter(|r| **r >= SUMMARY).count()) as f64;
        let rarity = (1.0 + share).ln();
        for (score, found) in scores.iter_mut().zip(&row) {
            if *found > 0.0 {
                *score += rarity * (found + COVERED);
            }
        }
    }
    let creating = tokens(query).iter().any(|w| CREATING.contains(&w.as_str()));
    let mut ranked: Vec<(f64, &ToolDef)> = scores
        .into_iter()
        .zip(defs.iter().copied())
        .filter(|(score, _)| *score > 0.0)
        .map(|(score, d)| {
            let creates = creating
                && d.name
                    .split('_')
                    .any(|w| ["create", "generate", "add", "spawn", "design"].contains(&w));
            (if creates { score + COVERED } else { score }, d)
        })
        .collect();
    ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
    ranked.into_iter().map(|(_, d)| d).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tables_are_sorted_and_searchable() {
        assert!(EMPTY_WORDS.is_sorted());
        assert!(SYNONYMS.is_sorted_by_key(|(word, _)| *word));
        for (word, _) in SYNONYMS {
            assert_eq!(tokens(word), [*word], "un seul mot, sans accent");
            assert!(!EMPTY_WORDS.contains(word), "« {word} » est écarté avant");
        }
    }
}
