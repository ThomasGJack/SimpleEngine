//! Paramètres d'une capture d'écran (outil MCP `screenshot`, tests, banc de perf).
//!
//! Le type vit ici, et non dans `se_mcp`, pour que le runtime distribué (sans MCP) puisse
//! capturer sans compiler le serveur MCP (phase 103).

/// Paramètres d'une capture d'écran.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScreenshotRequest {
    /// Largeur en pixels.
    pub width: u32,
    /// Hauteur en pixels.
    pub height: u32,
    /// Centre de la vue en mètres ; `None` = cadrer toute la scène.
    pub center: Option<[f32; 2]>,
    /// Hauteur visible en mètres ; `None` = cadrer toute la scène.
    pub view_height: Option<f32>,
    /// 3D : position de l'œil ; `None` = caméra de la scène.
    pub eye: Option<[f32; 3]>,
    /// 3D : point regardé (avec `eye`) ; `None` = centre de la scène.
    pub look_at: Option<[f32; 3]>,
}
