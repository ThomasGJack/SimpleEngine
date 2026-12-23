//! Annotations MCP des outils : lecture seule, destructif, rejouable, tourné vers l'extérieur.
//!
//! Une IA ou son logiciel s'en sert pour demander confirmation avant une action risquée. Le
//! champ [`ToolDef::hints`](crate::ToolDef::hints) est obligatoire : un outil sans annotations
//! ne compile pas. En cas d'hésitation, ou quand un outil a plusieurs modes, c'est le plus
//! risqué qui compte.

use rmcp::model::ToolAnnotations;

/// Ce qu'un outil fait à son environnement (annotations de la norme MCP).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToolHints {
    /// Ne change ni la scène, ni la partie, ni les fichiers du projet (les images et les
    /// caches recalculables ne comptent pas).
    pub read_only: bool,
    /// Peut supprimer ou écraser un contenu entier (entité, fichier, scène), ou agir sans
    /// retour possible. Ajouter ou régler une valeur ne compte pas.
    pub destructive: bool,
    /// Rejoué avec les mêmes arguments, il ne change rien de plus.
    pub idempotent: bool,
    /// Atteint un service, une machine ou des personnes hors du projet : internet, Steam,
    /// serveur distant, joueurs connectés.
    pub open_world: bool,
}

impl ToolHints {
    /// Lit sans rien changer.
    pub const READ: Self = Self::new(true, false, true);
    /// Ajoute ou fait avancer quelque chose : un deuxième appel agit encore.
    pub const CHANGE: Self = Self::new(false, false, false);
    /// Règle une valeur : un deuxième appel identique ne change rien.
    pub const SET: Self = Self::new(false, false, true);
    /// Remplace ou supprime un contenu désigné : un deuxième appel identique ne change rien.
    pub const OVERWRITE: Self = Self::new(false, true, true);
    /// Peut faire perdre quelque chose à chaque appel.
    pub const DESTROY: Self = Self::new(false, true, false);

    const fn new(read_only: bool, destructive: bool, idempotent: bool) -> Self {
        Self {
            read_only,
            destructive,
            idempotent,
            open_world: false,
        }
    }

    /// Le même outil, tourné vers l'extérieur du projet.
    #[must_use]
    pub const fn online(mut self) -> Self {
        self.open_world = true;
        self
    }

    /// Annotations envoyées au client, toutes les quatre écrites.
    pub(crate) fn annotations(self) -> ToolAnnotations {
        ToolAnnotations::new()
            .read_only(self.read_only)
            .destructive(self.destructive)
            .idempotent(self.idempotent)
            .open_world(self.open_world)
    }
}
