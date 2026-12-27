// Démarrage de Toile. Fichier à part (pas de script dans index.html) pour que la page marche
// sous une politique de sécurité stricte (CSP « script-src 'self' 'wasm-unsafe-eval' »).
import init from "./se_web.js";

// Serveur par défaut du build, si l'adresse de la page n'en donne pas.
// {host} : la machine qui sert la page.
const fallback = (document.querySelector('meta[name="se-server"]')?.content ?? "")
  .replaceAll("{host}", location.hostname || "127.0.0.1");
const given = new URLSearchParams(location.search);
// Parties entre amis : relais et nom du jeu, si l'adresse de la page porte un code.
const meta = (name) => document.querySelector(`meta[name="${name}"]`)?.content ?? "";
const relay = given.get("relay") || meta("se-relay");
const code = given.get("code");
if (code) {
  if (relay) given.set("relay", relay);
  if (!given.has("app")) given.set("app", meta("se-app"));
  // Le secret du lien suit le « # » : il reste en place.
  history.replaceState(null, "", "?" + given + location.hash);
} else if (fallback && !["ws", "wt", "ws_token", "wt_token"].some((key) => given.has(key))) {
  const rest = given.toString();
  history.replaceState(null, "", "?" + fallback + (rest ? "&" + rest : ""));
}

// Ni code ni serveur : la page demande le code.
const asks = !code && relay && !["ws", "wt", "ws_token", "wt_token"].some((key) => new URLSearchParams(location.search).has(key));
document.getElementById("code").hidden = !asks;

// Avancement du téléchargement, puis démarrage du jeu.
const hud = document.getElementById("hud");
async function client() {
  const response = await fetch(new URL("./se_web_bg.wasm", import.meta.url));
  if (!response.ok || !response.body) throw new Error(`se_web_bg.wasm : HTTP ${response.status}`);
  // Compressé, la taille annoncée n'est pas celle des octets lus : on affiche les Mo.
  const packed = response.headers.has("content-encoding");
  const total = packed ? 0 : Number(response.headers.get("content-length") ?? 0);
  let read = 0;
  const count = new TransformStream({
    transform(chunk, out) {
      read += chunk.byteLength;
      hud.textContent = total
        ? `Chargement du jeu… ${Math.min(100, Math.round((100 * read) / total))} %`
        : `Chargement du jeu… ${(read / 1e6).toFixed(0)} Mo`;
      out.enqueue(chunk);
    },
  });
  // Compilé pendant le téléchargement (le type est exigé par WebAssembly).
  return new Response(response.body.pipeThrough(count), { headers: { "content-type": "application/wasm" } });
}
try {
  if (asks) hud.textContent = "";
  else await init({ module_or_path: client() });
} catch (e) {
  hud.textContent = `Le jeu n'a pas pu démarrer : ${e.message ?? e}`;
  throw e;
}
