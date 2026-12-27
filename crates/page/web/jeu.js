// Page d'un jeu publié : fiche, téléchargement, parties gardées et cadre isolé du jeu.
// Elle marche depuis n'importe quel hébergeur : tous les chemins sont relatifs.

const $ = (id) => document.getElementById(id);
const info = await (await fetch("./jeu.json")).json();
const megabytes = (n) => `${(n / 1e6).toLocaleString("fr", { maximumFractionDigits: 1 })} Mo`;
const total = info.files.reduce((sum, file) => sum + file.bytes, 0);
$("poids").textContent = megabytes(total);

// ── Parties du joueur : gardées par son navigateur, une armoire par jeu ─────────────────

const STORE = "parties";
const database = new Promise((resolve) => {
  const request = indexedDB.open(`simpleengine-${info.id}`, 1);
  request.onupgradeneeded = () => request.result.createObjectStore(STORE);
  request.onsuccess = () => resolve(request.result);
  // Navigation privée stricte : on joue quand même, sans rien garder.
  request.onerror = () => resolve(null);
});
async function store(mode, work) {
  const db = await database;
  if (!db) return undefined;
  return new Promise((resolve) => {
    const step = db.transaction(STORE, mode);
    const request = work(step.objectStore(STORE));
    step.oncomplete = () => resolve(request?.result);
    step.onerror = step.onabort = () => resolve(undefined);
  });
}
async function saves() {
  const paths = (await store("readonly", (s) => s.getAllKeys())) ?? [];
  const contents = (await store("readonly", (s) => s.getAll())) ?? [];
  return paths.map((path, i) => [path, contents[i]]);
}
const keep = ([path, content]) =>
  store("readwrite", (s) => (content ? s.put(content, path) : s.delete(path)));

// ── Téléchargement ──────────────────────────────────────────────────────────────────────

let received = 0;
function show(text, part) {
  $("etat").textContent = text;
  $("barre").firstElementChild.style.width = `${part * 100}%`;
  $("barre").setAttribute("aria-valuenow", Math.round(part * 100));
}
async function download({ url, bytes, gzip, unpacked }, pass) {
  const cut = () => { throw new Error("Le téléchargement a été coupé. Vérifiez votre connexion, puis réessayez."); };
  const answer = await fetch(url).catch(cut);
  if (!answer.ok) throw new Error(`« ${url} » ne répond pas (erreur ${answer.status}).`);
  // Le service, ou l'hébergeur, peut décompresser en route : seul le contenu passe alors ici.
  const open = Boolean(answer.headers.get("content-encoding"));
  const share = open && unpacked ? bytes / unpacked : 1;
  let got = 0;
  const count = new TransformStream({
    transform(chunk, out) {
      got += chunk.length;
      received += chunk.length * share;
      show(`Téléchargement : ${megabytes(Math.min(received, total))} sur ${megabytes(total)}`, Math.min(received / total, 1));
      out.enqueue(chunk);
    },
  });
  let body = answer.body.pipeThrough(count);
  if (gzip && !open) body = body.pipeThrough(new DecompressionStream("gzip"));
  const content = await (pass ? body.pipeTo(new WritableStream({ write: pass })) : new Response(body).arrayBuffer()).catch(cut);
  if (got === 0 && bytes > 0) throw new Error(`« ${url} » est vide.`);
  return content;
}
// Le programme part vers `pass` à mesure qu'il arrive ; le reste attend d'être complet.
const files = (pass) => Promise.all(info.files.map(async (file) =>
  [file.role, await download(file, file.role === "wasm" ? pass : null)]));

// ── Jeu ─────────────────────────────────────────────────────────────────────────────────

const narrow = matchMedia("(pointer: coarse)");
let frame = null;

function problem(text) {
  $("probleme").textContent = text;
  $("probleme").hidden = false;
  $("attente").hidden = true;
}

async function missing() {
  if (typeof globalThis.WebAssembly?.compileStreaming !== "function" || typeof DecompressionStream !== "function")
    return "Ce navigateur est trop ancien. Mettez-le à jour, puis rechargez la page.";
  if (info.webgpu && !(await navigator.gpu?.requestAdapter()))
    return "Ce jeu en 3D a besoin de WebGPU. Il marche avec Chrome ou Edge à jour, sur ordinateur et sur Android, et avec Safari 26 ou plus récent.";
  return null;
}

async function play() {
  $("probleme").hidden = true;
  $("jouer").hidden = true;
  $("attente").hidden = false;
  const started = performance.now();
  received = 0;
  show("Téléchargement…", 0);
  const lacks = await missing();
  if (lacks) return problem(lacks);
  frame?.remove();
  frame = document.createElement("iframe");
  const mine = frame;
  frame.title = document.title;
  // Sans « allow-same-origin » : le jeu ne voit ni cette page, ni les autres jeux du site.
  frame.sandbox = "allow-scripts allow-pointer-lock allow-orientation-lock";
  frame.allow = "autoplay; fullscreen; gamepad; gyroscope; accelerometer";
  let open;
  const opened = new Promise((ready) => { open = ready; });
  addEventListener("message", function hear({ source, data }) {
    if (frame !== mine) return removeEventListener("message", hear);
    if (source !== mine.contentWindow) return;
    if (data.kind === "pret") {
      open();
    } else if (data.kind === "partie") {
      keep(data.value);
    } else if (data.kind === "image") {
      document.documentElement.dataset.image = Math.round(performance.now() - started);
    } else if (data.kind === "fin") {
      stop(data.value);
    }
  });
  try {
    // Le cadre s'ouvre pendant le téléchargement : le navigateur y compile le programme du jeu à
    // mesure qu'il arrive.
    const shell = await fetch(info.frame);
    if (!shell.ok) throw new Error(`« ${info.frame} » ne répond pas (erreur ${shell.status}).`);
    frame.srcdoc = await shell.text();
    $("ecran").prepend(frame);
    const say = async (data, given) => {
      await opened;
      mine.contentWindow?.postMessage(data, "*", given);
    };
    const pass = (chunk) => say({ kind: "programme", value: chunk }, [chunk.buffer]);
    const [content, kept] = await Promise.all([files(pass), saves()]);
    if (frame !== mine) return;
    show("Démarrage…", 1);
    const get = Object.fromEntries(content);
    const text = (data) => new TextDecoder().decode(data);
    await say({ kind: "jeu", pak: get.pak, engine: text(get.engine), wasi: text(get.wasi), saves: kept }, [get.pak]);
    document.documentElement.classList.add("joue");
    document.documentElement.classList.toggle("etroit", narrow.matches);
    frame.focus();
  } catch (error) {
    if (frame !== mine) return;
    frame.remove();
    frame = null;
    problem(`Le jeu n'a pas pu démarrer. ${error.message}`);
    $("jouer").hidden = false;
  }
}

function stop(error) {
  document.documentElement.classList.remove("joue", "etroit");
  if (document.fullscreenElement) document.exitFullscreen();
  frame?.remove();
  frame = null;
  $("attente").hidden = true;
  $("jouer").hidden = false;
  $("jouer").textContent = "Rejouer";
  if (error) problem(`Le jeu s'est arrêté : ${error}`);
}

$("jouer").addEventListener("click", play);
$("plein").addEventListener("click", async () => {
  await $("ecran").requestFullscreen?.();
  frame?.focus();
});
if (!document.fullscreenEnabled) $("plein").hidden = true;

// ── Partage, signalement, données ───────────────────────────────────────────────────────

const here = location.href.split(/[?#]/)[0];
$("adresse").value = here;
if (info.qr) Object.assign($("code"), { src: "./qr.svg", hidden: false });
$("partager").addEventListener("click", () => $("partage").showModal());
$("copier").addEventListener("click", async () => {
  $("adresse").select();
  await navigator.clipboard.writeText(here);
  $("copier").textContent = "Lien copié";
});
if (info.download) {
  $("telecharger").href = info.download;
  $("telecharger").hidden = false;
}
if (info.report) {
  $("signaler").hidden = false;
  $("signaler").addEventListener("click", () => $("signalement").showModal());
  $("annuler").addEventListener("click", () => $("signalement").close());
  $("formulaire").addEventListener("submit", async (event) => {
    event.preventDefault();
    const form = Object.fromEntries(new FormData(event.target));
    const body = JSON.stringify({ reason: form.motif, text: form.texte });
    const answer = await fetch(info.report, { method: "POST", headers: { "content-type": "application/json" }, body });
    $("reponse").textContent = answer.ok
      ? "Merci. Une personne va regarder ce jeu."
      : "Le signalement n'est pas parti. Réessayez dans un moment.";
  });
}
$("effacer").addEventListener("click", async () => {
  await store("readwrite", (s) => s.clear());
  $("effacer").textContent = "Parties effacées";
});
