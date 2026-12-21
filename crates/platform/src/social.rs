//! Fonctions Steam du jeu (phase 61) : présence enrichie, statistiques, classements, amis.
//!
//! Chaque fonction a une copie locale (fichiers texte dans le dossier du joueur), pour que
//! le jeu, les tests et l'IA les utilisent sans Steam ; avec Steam, les mêmes appels partent
//! aussi vers Steamworks (App 480 pour les tests).

use std::collections::BTreeMap;
use std::path::Path;

use serde::Serialize;

use crate::PlatformError;

/// Fichier local des statistiques (`nom=valeur` par ligne).
pub const STATS_FILE: &str = "stats.txt";
/// Fichier local des classements (`classement<TAB>joueur<TAB>score` par ligne).
pub const LEADERBOARDS_FILE: &str = "leaderboards.txt";
/// Nombre maximal de clés de présence (limite Steam).
pub const MAX_PRESENCE_KEYS: usize = 30;

/// Entrée d'un classement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LeaderboardEntry {
    /// Rang (1 = meilleur).
    pub rank: usize,
    /// Joueur.
    pub player: String,
    /// Score.
    pub score: i32,
}

/// Résultat d'un envoi de score.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScoreSubmitted {
    /// Classement.
    pub board: String,
    /// Meilleur score du joueur après l'envoi.
    pub best: i32,
    /// `true` si le score a amélioré le record du joueur.
    pub improved: bool,
    /// Rang du joueur dans la copie locale.
    pub rank: usize,
}

/// Ami Steam.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FriendInfo {
    /// Pseudo.
    pub name: String,
    /// Identifiant Steam 64 bits.
    pub steam_id: u64,
    /// État : `online`, `offline`, `away`, `busy`…
    pub state: String,
    /// `true` s'il joue à ce jeu en ce moment.
    pub in_this_game: bool,
}

/// Nom d'identifiant Steam : lettres, chiffres et `_`, 1 à 64 caractères.
pub(crate) fn check_id(kind: &str, id: &str) -> Result<(), PlatformError> {
    let ok = !id.is_empty()
        && id.len() <= 64
        && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if ok {
        Ok(())
    } else {
        Err(PlatformError::BadId {
            kind: kind.to_owned(),
            id: id.to_owned(),
        })
    }
}

/// Lit `stats.txt`.
pub(crate) fn read_stats(dir: &Path) -> BTreeMap<String, i32> {
    std::fs::read_to_string(dir.join(STATS_FILE))
        .map(|text| {
            text.lines()
                .filter_map(|l| l.split_once('='))
                .filter_map(|(k, v)| Some((k.trim().to_owned(), v.trim().parse().ok()?)))
                .collect()
        })
        .unwrap_or_default()
}

/// Texte de `stats.txt`.
pub(crate) fn stats_text(stats: &BTreeMap<String, i32>) -> String {
    stats.iter().map(|(k, v)| format!("{k}={v}\n")).collect()
}

/// Classements locaux : classement → (joueur → meilleur score).
pub(crate) type Boards = BTreeMap<String, BTreeMap<String, i32>>;

/// Lit `leaderboards.txt`.
pub(crate) fn read_boards(dir: &Path) -> Boards {
    let mut boards = Boards::new();
    if let Ok(text) = std::fs::read_to_string(dir.join(LEADERBOARDS_FILE)) {
        for line in text.lines() {
            let mut parts = line.split('\t');
            if let (Some(board), Some(player), Some(score)) =
                (parts.next(), parts.next(), parts.next())
                && let Ok(score) = score.trim().parse()
            {
                boards
                    .entry(board.to_owned())
                    .or_default()
                    .insert(player.to_owned(), score);
            }
        }
    }
    boards
}

/// Texte de `leaderboards.txt`.
pub(crate) fn boards_text(boards: &Boards) -> String {
    let mut s = String::new();
    for (board, players) in boards {
        for (player, score) in players {
            s.push_str(&format!("{board}\t{player}\t{score}\n"));
        }
    }
    s
}

/// Classement trié (score décroissant, puis nom).
pub(crate) fn ranked(players: &BTreeMap<String, i32>) -> Vec<LeaderboardEntry> {
    let mut list: Vec<(&String, &i32)> = players.iter().collect();
    list.sort_by(|a, b| b.1.cmp(a.1).then_with(|| a.0.cmp(b.0)));
    list.into_iter()
        .enumerate()
        .map(|(i, (player, score))| LeaderboardEntry {
            rank: i + 1,
            player: player.clone(),
            score: *score,
        })
        .collect()
}

/// Nom de joueur sûr pour le fichier local (sans tabulation ni retour à la ligne).
pub(crate) fn clean_player(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let cleaned = cleaned.trim();
    if cleaned.is_empty() {
        "joueur".to_owned()
    } else {
        cleaned.chars().take(32).collect()
    }
}
