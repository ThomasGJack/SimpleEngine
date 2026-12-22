// Version distribuée sur Windows (sans MCP, en release) : pas de fenêtre de console.
#![cfg_attr(
    all(windows, not(feature = "mcp"), not(debug_assertions)),
    windows_subsystem = "windows"
)]
//! Binaire du jeu : tout est dans [`client::app`], partagé avec l'application Android.

fn main() -> anyhow::Result<()> {
    client::app::run()
}
