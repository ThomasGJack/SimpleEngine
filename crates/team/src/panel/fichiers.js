"use strict";
// Fichiers d'un projet : import d'un dossier ou d'un .zip, liste, historique.
// Le serveur vérifie tout ; ici, on n'envoie que ce qu'il n'a pas, et on reprend après une coupure.

const PIECE = 8 << 20;      // même taille que `share::CHUNK`
const SMALL = 1 << 20;      // même taille que `share::SMALL_FILE`
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const hex = (buffer) => [...new Uint8Array(buffer)].map((b) => b.toString(16).padStart(2, "0")).join("");
const sha256 = async (bytes) => hex(await crypto.subtle.digest("SHA-256", bytes));
const count = (n, word) => n.toLocaleString("fr-FR") + " " + word + (n > 1 ? "s" : "");

let importing = false;
window.addEventListener("beforeunload", (e) => { if (importing) e.preventDefault(); });

function filesCard(p, state, can) {
  const here = url(p.id);
  const empty = state.version === 0;
  // Même règle que `share::engine_series` : 0.3.1 et 0.3.2 ouvrent les mêmes fichiers.
  const series = (v) => v.split(/[.+-]/).slice(0, 2).map(Number);
  const [a, b] = state.engine ? [series(state.engine), series(state.server_engine)] : [[0, 0], [0, 0]];
  const newer = b[0] > a[0] || (b[0] === a[0] && b[1] > a[1]);
  const raise = () => ask(`Passer le projet à SimpleEngine ${state.server_engine} ?`,
    h("p", {}, "À faire quand toute l'équipe a mis son éditeur à jour : un éditeur plus ancien ne pourra plus ouvrir ce projet."), "Passer à cette version", async () => {
      await api("POST", `/projects/${here}/versions`, { engine: state.server_engine, raise_engine: true, message: `Passage à SimpleEngine ${state.server_engine}` });
      render();
    });
  return h("section", { class: "card" },
    h("div", { class: "head" }, h("h2", {}, "Fichiers du projet"), h("div", { class: "side" },
      empty && can("edit") && h("button", { class: "primary", onclick: () => importProject(p) }, "Importer un projet"),
      !empty && h("a", { class: "button", href: "#travail/" + here }, "Qui fait quoi"),
      !empty && h("a", { class: "button", href: "#fichiers/" + here }, "Voir les fichiers"),
      !empty && h("a", { class: "button", href: "#historique/" + here }, "Historique"))),
    empty
      ? h("p", { class: "muted" }, "Ce projet est vide. Importez-le ici, ou depuis l'éditeur : menu Fichier, Serveur d'équipe, « Envoyer ce projet ».")
      : h("div", { class: "facts" },
        h("div", {}, h("span", { class: "muted small" }, "Contenu"), h("b", {}, count(state.files, "fichier") + ", " + size(state.bytes))),
        h("div", {}, h("span", { class: "muted small" }, "Version"), h("b", {}, state.version)),
        h("div", {}, h("span", { class: "muted small" }, "Dernier changement"), h("b", {}, `${date(state.last.time)}, ${author(state.last)}`)),
        h("div", {}, h("span", { class: "muted small" }, "Moteur"), h("b", {}, state.engine ? "SimpleEngine " + state.engine : "Fixé au premier envoi de l'éditeur"),
          newer && can("members") && h("button", { class: "small", onclick: raise }, `Passer à ${state.server_engine}`))));
}
const author = (v) => (v.ai ? "IA de " + v.who : v.who);

// ----- Import -------------------------------------------------------------------------------

// `project` : projet vide où importer ; sans lui, un nouveau projet est créé.
function importProject(project) {
  const d = h("dialog", { "aria-label": "Importer un projet" });
  const stop = { asked: false };
  const close = () => { stop.asked = true; d.close(); };
  d.addEventListener("cancel", (e) => { if (importing) e.preventDefault(); });
  const folder = h("input", { type: "file", webkitdirectory: true, multiple: true, hidden: true, "aria-label": "Dossier du projet" });
  const zip = h("input", { type: "file", accept: ".zip", hidden: true, "aria-label": "Archive .zip du projet" });
  const page = (...content) => d.replaceChildren(h("h2", {}, "Importer un projet"), ...content.flat().filter(Boolean));
  const foot = (...buttons) => h("div", { class: "foot" }, buttons);
  const fail = (e) => page(h("p", { class: "error", role: "alert" }, e.message), foot(h("button", { onclick: close }, "Fermer"), h("button", { class: "primary", onclick: choose }, "Réessayer")));

  function choose() {
    page(
      h("p", {}, "Choisissez le projet sur votre PC. Il y reste tel quel : le serveur en reçoit une copie."),
      h("div", { class: "pick" },
        h("button", { onclick: () => folder.click() }, "Un dossier", h("span", {}, "Celui qui contient le fichier .seproj")),
        h("button", { onclick: () => zip.click() }, "Une archive .zip", h("span", {}, "Le même dossier, compressé"))),
      folder, zip, foot(h("button", { onclick: close }, "Annuler")));
  }

  async function busy(work) {
    const bar = h("progress", { max: 1, value: 0, "aria-label": "Avancement" });
    const line = h("p", { class: "muted", role: "status" }, "Préparation");
    const quit = h("button", { onclick: close }, "Arrêter");
    page(line, bar, h("p", { class: "small muted" }, "Gardez cette page ouverte. Si la connexion coupe, l'envoi reprend tout seul ; si la page se ferme, rechoisissez le même projet et il continue où il en était."), foot(quit));
    importing = true;
    try {
      await work((text, part) => { line.textContent = text; if (part !== undefined) bar.value = part; });
    } catch (e) {
      if (!stop.asked) fail(e);
    } finally {
      importing = false;
    }
  }

  // Projet choisi : son nom vient du fichier .seproj, sinon de celui du dossier.
  async function target(name) {
    if (project) return project;
    try {
      const r = await api("POST", "/projects", { name, description: "" });
      project = { id: r.id, name };
    } catch (e) {
      // Un import repris retrouve le projet vide qu'il avait créé.
      const same = (await api("GET", "/projects")).projects.find((p) => p.name.toLowerCase() === name.toLowerCase());
      const state = same && await api("GET", `/projects/${url(same.id)}/state`);
      if (!state || state.version !== 0) throw e;
      project = same;
    }
    return project;
  }

  function named(name, then) {
    if (project) return then(project);
    page(form({}, (error) => [
      field("name", "Nom du projet sur le serveur", { value: name.slice(0, 60), required: true, maxlength: 60 }),
      error, foot(h("button", { type: "button", onclick: choose }, "Revenir"), h("button", { type: "submit", class: "primary" }, "Continuer")),
    ], async (data) => then(await target(data.get("name").trim()))));
  }

  // Dernière vérification avant que quoi que ce soit ne soit partagé.
  function review(list, ignored, suspects, go) {
    const bytes = list.reduce((n, f) => n + f.size, 0);
    const big = [...list].sort((a, b) => b.size - a.size).slice(0, 5);
    const secret = Object.entries(suspects);
    const left = Object.entries(ignored);
    const reasons = {};
    for (const [, why] of left) reasons[why] = (reasons[why] || 0) + 1;
    if (!list.length) return fail(new Error("Aucun fichier à importer ici : choisir le dossier qui contient le projet."));
    const seproj = list.some((f) => /^[^/]+\.seproj$/.test(f.path));
    page(
      h("p", {}, h("b", {}, count(list.length, "fichier") + ", " + size(bytes)), ` à mettre dans « ${project.name} ».`),
      !seproj && h("div", { class: "note" }, "Aucun fichier .seproj à la racine : vérifiez que c'est bien le dossier du projet."),
      secret.length > 0 && h("div", { class: "note" }, h("b", {}, "Ces fichiers ressemblent à des secrets. "), "Cochez seulement ceux que toute l'équipe peut voir.",
        secret.map(([path, why]) => check("secret", path, false, path, sentence(why)))),
      h("details", {}, h("summary", {}, "Les plus gros fichiers"), h("ul", { class: "list" }, big.map((f) => h("li", {}, f.path, " ", h("span", { class: "muted" }, size(f.size)))))),
      left.length > 0 && h("details", {}, h("summary", {}, `${count(left.length, "fichier")} laissé${left.length > 1 ? "s" : ""} de côté`),
        h("p", { class: "small muted" }, Object.entries(reasons).map(([why, n]) => `${sentence(why)} : ${n}`).join(". ") + "."),
        h("ul", { class: "list" }, left.slice(0, 300).map(([path, why]) => h("li", {}, path, " ", h("span", { class: "muted" }, why))))),
      foot(h("button", { onclick: close }, "Annuler"), h("button", { class: "primary", onclick: () => {
        const allowed = new Set([...d.querySelectorAll("[name=secret]:checked")].map((c) => c.value));
        go(list.filter((f) => !suspects[f.path] || allowed.has(f.path)));
      } }, "Importer")));
  }

  async function commit(base, files) {
    const changes = {};
    for (const [path, f] of Object.entries(files)) changes[path] = { from: null, to: f };
    await api("POST", base + "/versions", { message: "Import depuis le panneau", changes });
    d.close();
    toast(`« ${project.name} » est sur le serveur : ${count(Object.keys(files).length, "fichier")}`);
    if (location.hash === "#projet/" + url(project.id)) render(); else location.hash = "projet/" + url(project.id);
  }

  folder.addEventListener("change", () => {
    const all = [...folder.files].map((file) => ({ file, path: file.webkitRelativePath.split("/").slice(1).join("/"), size: file.size }));
    if (!all.length) return;
    const top = folder.files[0].webkitRelativePath.split("/")[0];
    named(top, (p) => busy(async (say) => {
      const base = "/projects/" + url(p.id);
      say("Vérification des fichiers", 0);
      const found = await api("POST", base + "/check", { names: all.map((f) => f.path) });
      const list = all.filter((f) => !(f.path in found.ignored));
      let n = 0;
      for (const f of list) {
        if (stop.asked) return;
        if (!(f.path in found.suspects)) {
          const why = secretInside(new Uint8Array(await f.file.slice(0, 64 << 10).arrayBuffer()), found);
          if (why) found.suspects[f.path] = why;
        }
        if (++n % 50 === 0) say("Vérification des fichiers", n / list.length);
      }
      review(list, found.ignored, found.suspects, (chosen) => busy(async (say) => {
        const files = await sendAll(base, chosen, say, stop);
        await commit(base, files);
      }));
    }));
  });

  zip.addEventListener("change", () => {
    const file = zip.files[0];
    if (!file) return;
    named(file.name.replace(/\.zip$/i, ""), (p) => busy(async (say) => {
      const base = "/projects/" + url(p.id);
      const sent = await sendAll(base, [{ file, path: file.name, size: file.size }], say, stop);
      say("Ouverture de l'archive sur le serveur", 1);
      const found = await api("POST", base + "/archive", { hash: sent[file.name].hash });
      const map = (list) => Object.fromEntries(list.map((x) => [x.path, x.why]));
      const list = Object.entries(found.files).map(([path, f]) => ({ path, size: f.size }));
      review(list, map(found.ignored), map(found.suspects), (chosen) => busy(() =>
        commit(base, Object.fromEntries(chosen.map((f) => [f.path, found.files[f.path]])))));
    }));
  });

  choose();
  show(d);
}

// Même contrôle que `share::suspect`, fait ici pour ne pas envoyer le contenu avant de demander.
function secretInside(bytes, rules) {
  const text = Array.from({ length: Math.ceil(bytes.length / 8192) }, (_, i) => String.fromCharCode(...bytes.subarray(i * 8192, (i + 1) * 8192))).join("");
  if (text.includes(rules.private_key)) return "clé privée";
  const token = rules.tokens.some(([start, n]) => new RegExp(start + "[A-Za-z0-9_-]{" + n + "}").test(text));
  return token ? "jeton d'accès à un service" : null;
}

// Refait un appel coupé par le réseau, sans limite : l'utilisateur peut arrêter.
async function insist(call, stop, say) {
  for (let n = 0; ; n++) {
    if (stop.asked) throw new Error("Envoi arrêté.");
    try {
      return await call();
    } catch (e) {
      if (e.status && e.status < 500) throw e;
      say("Connexion perdue. L'envoi reprend dès qu'elle revient.");
      await wait(Math.min(1000 * 2 ** n, 15000));
    }
  }
}

// Envoie les fichiers que le serveur n'a pas. Renvoie `chemin -> { hash, size }`.
async function sendAll(base, list, say, stop) {
  const total = list.reduce((n, f) => n + f.size, 0) || 1;
  const out = {};
  let done = 0;
  const progress = (extra) => say(`Envoi : ${size(Math.min(done + extra, total))} sur ${size(total)}`, (done + extra) / total);
  const small = list.filter((f) => f.size <= SMALL);
  // Petits fichiers : groupés en lots, après avoir demandé lesquels manquent.
  for (let i = 0; i < small.length;) {
    const group = [];
    let bytes = 0;
    while (i < small.length && group.length < 2000 && bytes + small[i].size + 40 <= PIECE) {
      bytes += small[i].size + 40;
      group.push(small[i++]);
    }
    progress(0);
    const read = await Promise.all(group.map(async (f) => {
      const data = new Uint8Array(await f.file.arrayBuffer());
      return { f, data, hash: await sha256(data) };
    }));
    const there = await insist(() => api("POST", base + "/uploads", { names: read.map((r) => r.hash) }), stop, say);
    const parts = [];
    for (const { data, hash } of read) {
      if (there[hash].hash) continue;
      const head = new Uint8Array(40);
      for (let k = 0; k < 32; k++) head[k] = parseInt(hash.slice(k * 2, k * 2 + 2), 16);
      new DataView(head.buffer).setBigUint64(32, BigInt(data.length));
      parts.push(head, data);
    }
    if (parts.length) await insist(() => api("POST", base + "/lot", new Blob(parts)), stop, say);
    for (const { f, data, hash } of read) out[f.path] = { hash, size: data.length };
    done += group.reduce((n, f) => n + f.size, 0);
  }
  // Gros fichiers : par morceaux. Le nom de l'envoi dépend du fichier, pour le retrouver plus tard.
  for (const f of list.filter((x) => x.size > SMALL)) {
    const key = await sha256(new TextEncoder().encode([f.path, f.size, f.file.lastModified].join("|")));
    const state = (await insist(() => api("POST", base + "/uploads", { names: [key] }), stop, say))[key];
    let { hash, have } = state;
    while (!hash) {
      progress(have);
      const at = have;
      const piece = f.file.slice(at, Math.min(at + PIECE, f.size));
      const r = await insist(() => api("PUT", `${base}/uploads/${key}?offset=${at}&size=${f.size}`, piece), stop, say);
      ({ hash, have } = r);
    }
    out[f.path] = { hash, size: f.size };
    done += f.size;
  }
  progress(0);
  return out;
}

// ----- Liste et historique ------------------------------------------------------------------

const back = (id, name) => h("a", { class: "button", href: "#projet/" + url(id) }, "Revenir à " + name);

async function filesPage(id, ...folder) {
  const base = "/projects/" + url(id);
  const [p, { files }] = await Promise.all([api("GET", base), api("GET", base + "/files")]);
  const at = folder.length ? folder.join("/") + "/" : "";
  const dirs = new Map(), here = [];
  for (const [path, f] of Object.entries(files)) {
    if (!path.startsWith(at)) continue;
    const rest = path.slice(at.length);
    const cut = rest.indexOf("/");
    if (cut < 0) { here.push([rest, path, f]); continue; }
    const dir = dirs.get(rest.slice(0, cut)) || { files: 0, bytes: 0 };
    dir.files++; dir.bytes += f.size;
    dirs.set(rest.slice(0, cut), dir);
  }
  const link = (parts) => "#fichiers/" + [id, ...parts].map(url).join("/");
  return [
    heading("Fichiers", back(id, p.name)),
    h("p", { class: "crumbs" }, h("a", { href: link([]) }, p.name), folder.map((name, i) => [" / ", h("a", { href: link(folder.slice(0, i + 1)) }, name)])),
    h("section", { class: "card" }, table(["Nom", "Taille", ""], [
      ...[...dirs].map(([name, dir]) => h("tr", {}, h("td", {}, h("a", { href: link([...folder, name]) }, name + "/")), h("td", { class: "muted" }, `${size(dir.bytes)}, ${count(dir.files, "fichier")}`), h("td", {}))),
      ...here.map(([name, path, f]) => h("tr", {}, h("td", {}, name), h("td", { class: "muted" }, size(f.size)),
        h("td", { class: "end" }, h("button", { class: "small", onclick: () => fileHistory(id, p, path) }, "Versions"), " ",
          h("a", { class: "button small", href: `/v1${base}/objects/${f.hash}`, download: name }, "Télécharger")))),
    ], "Aucun fichier ici.")),
  ];
}

const what = (v) => v.message || (v.count === 1 ? Object.entries(v.changes).map(([path, f]) => (f ? "" : "Suppression de ") + path)[0] : count(v.count, "fichier") + " changés");

function restoreAsk(id, version, path) {
  ask(path ? "Remettre cette version ?" : `Revenir à la version ${version.n} ?`,
    h("p", {}, path ? `« ${path} » redevient comme le ${date(version.time)} chez toute l'équipe. ` : `Tout le projet redevient comme le ${date(version.time)}, chez toute l'équipe. `,
      "C'est une nouvelle version : rien n'est perdu, et l'on peut revenir en avant."),
    "Remettre", async () => {
      await api("POST", `/projects/${url(id)}/restore`, { version: version.n, paths: path ? [path] : [] });
      toast("Version remise. Les éditeurs de l'équipe la reçoivent.");
      render();
    });
}

async function fileHistory(id, p, path) {
  try {
    const { versions } = await api("GET", `/projects/${url(id)}/versions?limit=50&path=${url(path)}`);
    tell("Versions de " + path.split("/").pop(), table(["Date", "Qui", ""], versions.map((v, i) => {
      const f = v.changes[path];
      return h("tr", {}, h("td", {}, date(v.time)), h("td", { class: "muted" }, author(v)), h("td", { class: "end" },
        f ? h("a", { class: "button small", href: `/v1/projects/${url(id)}/objects/${f.hash}`, download: path.split("/").pop() }, "Télécharger") : h("span", { class: "muted" }, "Supprimé"), " ",
        i > 0 && p.permissions.includes("restore") && h("button", { class: "small", onclick: (e) => { e.target.closest("dialog").close(); restoreAsk(id, v, path); } }, "Remettre")));
    })), h("p", {}));
  } catch (e) { toast(e.message, true); }
}

async function historyPage(id, before) {
  const base = "/projects/" + url(id);
  const [p, { versions, last }] = await Promise.all([api("GET", base), api("GET", `${base}/versions?limit=50${before ? "&before=" + url(before) : ""}`)]);
  const can = (x) => p.permissions.includes(x);
  const label = (v) => ask("Nommer cette version", field("label", "Nom", { value: v.label || "", maxlength: 60, placeholder: "Démo du lundi" }, "Pour la retrouver plus tard. Vide : retirer le nom."), "Enregistrer", async (d) => {
    await api("POST", `${base}/versions/${v.n}/label`, { label: d.get("label") });
    render();
  });
  const detail = (v) => tell("Version " + v.n, h("p", { class: "muted" }, `${date(v.time)}, ${author(v)}`), v.message && h("p", {}, v.message),
    h("ul", { class: "list" }, Object.entries(v.changes).map(([path, f]) => h("li", {}, path, " ", h("span", { class: "muted" }, f ? size(f.size) : "supprimé"))),
      v.count > Object.keys(v.changes).length && h("li", { class: "muted" }, `et ${count(v.count - Object.keys(v.changes).length, "autre")}`)));
  const oldest = versions.length ? versions[versions.length - 1].n : 1;
  return [
    heading("Historique", back(id, p.name)),
    h("section", { class: "card" }, table(["Version", "Date", "Qui", "Quoi", ""], versions.map((v) => h("tr", {},
      h("td", {}, v.n, " ", v.label && badge(v.label, "accent")), h("td", { class: "muted" }, date(v.time)), h("td", {}, author(v)), h("td", {}, what(v)),
      h("td", { class: "end" }, h("button", { class: "small", onclick: () => detail(v) }, "Voir"), " ",
        can("edit") && h("button", { class: "small", onclick: () => label(v) }, "Nommer"), " ",
        can("restore") && v.n < last && h("button", { class: "small", onclick: () => restoreAsk(id, v) }, "Revenir ici")))), "Rien pour l'instant.")),
    oldest > 1 && h("a", { class: "button", href: `#historique/${url(id)}/${oldest}` }, "Versions plus anciennes"),
  ];
}
