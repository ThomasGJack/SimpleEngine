//! Messages entre le fil du serveur MCP et le fil du moteur.

use serde_json::{Map, Value};
use tokio::sync::oneshot;

/// Morceau de réponse d'un outil.
#[derive(Debug, Clone, PartialEq)]
pub enum ToolContent {
    /// Texte lisible.
    Text(String),
    /// Résultat structuré.
    Json(Value),
    /// Image PNG (capture d'écran, aperçu).
    Png(Vec<u8>),
}

/// Réponse d'un outil : contenu, ou message d'erreur explicite.
pub type ToolReply = Result<Vec<ToolContent>, String>;

/// Appel d'outil à traiter par le moteur.
#[derive(Debug)]
pub struct McpRequest {
    /// Nom du client authentifié.
    pub client: String,
    /// Nom de l'outil.
    pub tool: String,
    /// Arguments JSON.
    pub args: Map<String, Value>,
    /// Où envoyer la réponse.
    pub reply: oneshot::Sender<ToolReply>,
}

impl McpRequest {
    /// Requête et récepteur de sa réponse (tests, appels internes).
    #[must_use]
    pub fn new(
        client: impl Into<String>,
        tool: impl Into<String>,
        args: Value,
    ) -> (Self, oneshot::Receiver<ToolReply>) {
        let (reply, rx) = oneshot::channel();
        let args = match args {
            Value::Object(map) => map,
            _ => Map::new(),
        };
        (
            Self {
                client: client.into(),
                tool: tool.into(),
                args,
                reply,
            },
            rx,
        )
    }
}
