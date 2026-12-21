// Démarrage de Toile. Fichier à part (pas de script dans index.html) pour que la page marche
// sous une politique de sécurité stricte (CSP « script-src 'self' 'wasm-unsafe-eval' »).
import init from "./se_web.js";

// Serveur par défaut du build, si l'adresse de la page n'en donne pas.
const fallback = document.querySelector('meta[name="se-server"]')?.content ?? "";
if (!location.search && fallback) {
  history.replaceState(null, "", "?" + fallback);
}
init();
