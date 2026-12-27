// Page d'une démo, pour quelqu'un qui n'a ni compte ni SimpleEngine : lire, jouer, signaler un
// bug. Tout texte passe par textContent.

const here = new URL("./", location.href);
const home = document.getElementById("accueil");
const game = document.getElementById("partie");
const hud = document.getElementById("hud");
const wait = (ms) => new Promise((r) => setTimeout(r, ms));

function h(tag, attributes, ...children) {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(attributes || {})) {
    if (v === undefined || v === null || v === false) continue;
    if (k.startsWith("on")) e.addEventListener(k.slice(2), v);
    else if (k === "value") e.value = v;
    else e.setAttribute(k, v === true ? "" : v);
  }
  return fill(e, children);
}
function fill(e, ...children) {
  e.replaceChildren(...children.flat(9).filter((c) => c !== null && c !== undefined && c !== false));
  return e;
}
const sentence = (t) => t.charAt(0).toUpperCase() + t.slice(1);
const size = (b) => b < 1e9 ? Math.max(1, Math.round(b / 1e6)) + " Mo" : (b / 1e9).toFixed(1).replace(".", ",") + " Go";

async function call(method, path, body) {
  let r;
  try {
    r = await fetch(new URL(path, here), { method, body });
  } catch {
    throw new Error("Le serveur ne répond pas. Vérifiez votre connexion, puis réessayez.");
  }
  const data = await r.json().catch(() => ({}));
  if (r.ok) return data;
  const e = new Error(sentence(data.error || "Réponse " + r.status + " du serveur") + ".");
  e.status = r.status;
  throw e;
}

// Le nom est gardé pour la prochaine partie.
const memory = {
  get: () => { try { return localStorage.getItem("se-nom") || ""; } catch { return ""; } },
  set: (v) => { try { localStorage.setItem("se-nom", v); } catch { /* navigation privée */ } },
};
const device = () => {
  const u = navigator.userAgent;
  const os = /Windows/.test(u) ? "Windows" : /Android/.test(u) ? "Android" : /iPhone|iPad/.test(u) ? "iOS" : /Mac/.test(u) ? "macOS" : "Linux";
  const browser = /Edg\//.test(u) ? "Edge" : /Firefox/.test(u) ? "Firefox" : /Chrome/.test(u) ? "Chrome" : /Safari/.test(u) ? "Safari" : "Navigateur";
  return `${browser} sur ${os}, ${innerWidth} × ${innerHeight}`;
};

let demo;
try {
  demo = await call("GET", "fiche");
  welcome();
} catch (e) {
  fill(home, h("h1", {}, "Démo introuvable"), h("p", {}, e.message));
}

function welcome() {
  document.title = demo.title;
  const error = h("p", { class: "error", role: "alert" });
  const status = h("p", { class: "muted", role: "status" });
  const name = h("input", { maxlength: 24, autocomplete: "nickname", value: memory.get(), placeholder: "Testeur" });
  const go = h("button", { class: "primary", type: "submit" }, "Jouer");
  const form = h("form", { class: "play" }, h("label", {}, "Votre nom dans le jeu", name), go);
  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    error.textContent = "";
    go.disabled = true;
    memory.set(name.value.trim());
    try {
      await play(name.value.trim() || "Testeur", (t) => { status.textContent = t; });
    } catch (e) {
      status.textContent = "";
      error.textContent = e.message;
      go.disabled = false;
    }
  });
  fill(home,
    h("h1", {}, demo.title),
    demo.text && h("p", { class: "text" }, demo.text),
    demo.download
      ? h("div", { class: "play" },
        h("a", { class: "button primary", href: new URL("telecharger", here), download: demo.download.name }, `Télécharger le jeu (${size(demo.download.bytes)})`),
        h("button", { onclick: () => report(null) }, "Signaler un bug"))
      : [form, status, error,
        h("p", { class: "muted small" }, "Le jeu s'ouvre dans cette page, sans rien installer. Pendant la partie, « Signaler un bug » envoie une capture et l'endroit où vous êtes.")],
    demo.download && h("p", { class: "muted small" }, demo.download.name.endsWith(".apk") ? "Jeu pour Android." : "Décompressez l'archive, puis lancez le jeu."),
    demo.media.length > 0 && h("div", { class: "media" }, demo.media.map((m) => {
      const src = new URL("media/" + m.id, here);
      return h("figure", {}, m.kind.startsWith("video") ? h("video", { src, controls: true, preload: "metadata", "aria-label": m.title })
        : h("img", { src, alt: m.title, loading: "lazy" }), m.title && h("figcaption", {}, m.title));
    })),
    h("footer", { class: "muted small" }, `Version ${demo.version} du jeu. Fait avec SimpleEngine.`));
}

// ----- Partie -------------------------------------------------------------------------------

// Demande le serveur du jeu et attend qu'il soit ouvert.
async function ready(say) {
  for (let i = 0; i < 90; i++) {
    const r = await call("POST", "jouer");
    if (r.phase === "open") return;
    if (r.phase === "full") throw new Error("La démo est pleine. Réessayez dans quelques minutes.");
    say(r.phase === "down" ? `Le jeu s'est arrêté, il repart dans ${r.seconds} s…` : "Le jeu démarre…");
    await wait(1000);
  }
  throw new Error("Le jeu ne démarre pas. Prévenez la personne qui vous a envoyé le lien.");
}

let playing = "";
async function play(name, say) {
  playing = name;
  say("Le jeu démarre…");
  const version = "?v=" + encodeURIComponent(demo.engine);
  // Le serveur du jeu démarre pendant que le navigateur télécharge le moteur.
  const module = import(new URL("client/se_web.js" + version, here));
  const code = fetch(new URL("client/se_web_bg.wasm" + version, here));
  await Promise.all([ready(say), code]);
  const response = await code;
  if (!response.ok) throw new Error("Le moteur du jeu n'est pas disponible sur ce serveur.");
  // Le client lit sa connexion dans l'adresse de la page.
  const partie = new URL("partie", here);
  partie.protocol = partie.protocol === "https:" ? "wss:" : "ws:";
  history.replaceState(null, "", "?" + new URLSearchParams({ ws: partie.href, ws_socket: 1, name }));
  home.hidden = true;
  game.hidden = false;
  fill(document.getElementById("barre"),
    h("button", { class: "primary", onclick: openReport }, "Signaler un bug"),
    h("button", { onclick: () => { location.href = here.href; } }, "Quitter"));
  hud.textContent = "Chargement du jeu…";
  try {
    const { default: init } = await module;
    await init({ module_or_path: response });
  } catch (e) {
    hud.textContent = "Le jeu n'a pas pu s'ouvrir dans ce navigateur : " + (e.message ?? e);
    throw e;
  }
  document.getElementById("toile").focus();
  watch();
}

const state = () => { try { return JSON.parse(window.__toile || "{}"); } catch { return {}; } };

// Le serveur s'arrête quand personne ne joue : s'il manque, il est relancé, et le jeu reprend
// sa connexion tout seul.
let last = {};
async function watch() {
  let lost = 0;
  for (;;) {
    await wait(2000);
    const now = state();
    if (now.place) last = { place: now.place, view: now.view };
    // Plantage : le testeur peut le signaler, avec le dernier endroit connu.
    if (now.state === "error") {
      last.crash = String(now.reason ?? "").split(" at http")[0].slice(0, 500);
      hud.textContent = "Le jeu s'est arrêté à cause d'une erreur. Signalez-la à l'équipe, puis rechargez la page pour rejouer.";
      return;
    }
    lost = now.state === "connected" ? 0 : lost + 1;
    if (lost >= 3) await ready(() => {}).catch((e) => { hud.textContent = e.message; });
  }
}

// ----- Bug ----------------------------------------------------------------------------------

// Image de la partie, réduite avant l'envoi. Un canvas ne se lit que dans l'image où il vient
// d'être dessiné : cette demande passe juste après celle du jeu. En WebGPU, le jeu lit lui-même
// son image. Sur une machine lente, le bug part sans capture au lieu de faire attendre.
async function capture() {
  const source = document.getElementById("toile");
  const end = performance.now() + 5000;
  window.__toile_capture = null;
  window.__toile_want_capture = true;
  while (performance.now() < end) {
    const c = await new Promise((r) => requestAnimationFrame(() => r(reduced(source))));
    const { data } = c.getContext("2d").getImageData(0, c.height >> 1, c.width, 1);
    if (data.some((v, k) => k % 4 !== 3 && v > 0)) return jpeg(c);
    if (window.__toile_capture) return shrink(new Blob([window.__toile_capture], { type: "image/png" }));
  }
  return null;
}
function reduced(image) {
  const k = Math.min(1, 1920 / Math.max(image.width, image.height));
  const c = h("canvas", { width: Math.round(image.width * k), height: Math.round(image.height * k) });
  c.getContext("2d").drawImage(image, 0, 0, c.width, c.height);
  return c;
}
const jpeg = (c) => new Promise((r) => c.toBlob(r, "image/jpeg", 0.88));
const shrink = async (file) => jpeg(reduced(await createImageBitmap(file)));

async function openReport(event) {
  const button = event.currentTarget;
  button.disabled = true;
  // L'endroit et l'image datent du clic, pas de la fin de la phrase.
  const { place = last.place, view = last.view } = state();
  const { crash } = last;
  const shot = crash ? null : await capture().catch(() => null);
  button.disabled = false;
  report({ place, view, shot, crash });
}

function report(seen) {
  const d = h("dialog", { "aria-label": "Signaler un bug" });
  const text = h("textarea", { required: true, minlength: 5, maxlength: 2000, placeholder: "Exemple : la porte du garage se referme sur moi." });
  const error = h("p", { class: "error", role: "alert" });
  const send = h("button", { class: "primary", type: "submit" }, "Envoyer");
  const join = h("input", { type: "checkbox", checked: true });
  const spot = !seen && h("input", { maxlength: 200, placeholder: "Exemple : près du pont, niveau 2" });
  const file = !seen && h("input", { type: "file", accept: "image/*" });
  const who = !seen && h("input", { maxlength: 40, autocomplete: "nickname", value: memory.get() });
  const picture = seen?.shot && URL.createObjectURL(seen.shot);
  const form = h("form", {},
    h("h2", {}, "Signaler un bug"),
    picture && [h("img", { class: "shot", src: picture, alt: "Capture de la partie" }),
      h("label", { class: "check" }, join, "Joindre cette capture")],
    h("label", {}, "Que se passe-t-il ?", text),
    !seen && [h("label", {}, "À quel endroit ?", spot), h("label", {}, "Capture d'écran", h("span", { class: "help" }, "Facultative."), file), h("label", {}, "Votre nom", who)],
    h("p", { class: "muted small" }, seen ? "L'équipe reçoit votre texte, votre nom dans le jeu, l'endroit de la carte, la version et le type de votre navigateur." + (seen.crash ? " Le message d'erreur du jeu part avec." : "")
      : "L'équipe reçoit ce que vous écrivez ici, la version et le type de votre navigateur."),
    error,
    h("div", { class: "foot" }, h("button", { type: "button", onclick: () => d.close() }, "Annuler"), send));
  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    send.disabled = true;
    error.textContent = "";
    try {
      const picked = file && file.files[0];
      const shot = picked ? await shrink(picked) : seen?.shot && join.checked ? seen.shot : null;
      const said = seen?.crash ? `${text.value}\n\nErreur du jeu : ${seen.crash}` : text.value;
      const line = JSON.stringify({ text: said, name: who ? who.value : playing, spot: spot ? spot.value : "", place: seen?.place, view: seen?.view, device: device() });
      const { id } = await call("POST", "bug", new Blob(shot ? [line, "\n", shot] : [line, "\n"]));
      fill(form, h("h2", {}, "Bug envoyé"), h("p", {}, `Merci. L'équipe l'a reçu sous le numéro ${id}.`),
        h("div", { class: "foot" }, h("button", { type: "button", class: "primary", onclick: () => d.close() }, seen && !seen.crash ? "Reprendre la partie" : "Fermer")));
      form.querySelector("button").focus();
    } catch (e) {
      error.textContent = e.message;
      send.disabled = false;
    }
  });
  // Le jeu écoute la page entière : ce qui est tapé ici n'est pas pour lui.
  for (const kind of ["keydown", "keyup", "pointerdown", "pointermove", "pointerup"]) d.addEventListener(kind, (e) => e.stopPropagation());
  d.addEventListener("close", () => {
    if (picture) URL.revokeObjectURL(picture);
    d.remove();
    if (seen) document.getElementById("toile").focus();
  });
  d.append(form);
  document.body.append(d);
  window.dispatchEvent(new Event("blur"));
  d.showModal();
  text.focus();
}
