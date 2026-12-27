"use strict";
// Panneau du serveur d'équipe. Il affiche ce que le serveur lui donne et ne décide de rien :
// cacher un bouton est un confort, le serveur refuse de toute façon ce qui n'est pas permis.
// Tout texte passe par textContent : un nom de compte ne peut pas devenir du code.

const app = document.getElementById("app");
let me = null;

function h(tag, attributes, ...children) {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(attributes || {})) {
    if (v === undefined || v === null || v === false) continue;
    if (k.startsWith("on")) e.addEventListener(k.slice(2), v);
    else if (k === "value") e.value = v;
    else e.setAttribute(k, v === true ? "" : v);
  }
  e.append(...children.flat(9).filter((c) => c !== null && c !== undefined && c !== false));
  return e;
}

let toastTimer;
function toast(text, bad) {
  const t = document.getElementById("toast");
  t.textContent = text;
  t.className = bad ? "on bad" : "on";
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => { t.className = ""; }, bad ? 7000 : 3500);
}

async function api(method, path, body, headers) {
  let r;
  try {
    r = await fetch("/v1" + path, {
      method,
      headers: { "x-se-panneau": "1", ...(body !== undefined && !(body instanceof Blob) ? { "content-type": "application/json" } : {}), ...headers },
      body: body === undefined ? undefined : body instanceof Blob ? body : JSON.stringify(body),
    });
  } catch {
    throw new Error("Le serveur ne répond pas. Vérifiez votre connexion, puis réessayez.");
  }
  const data = await r.json().catch(() => ({}));
  if (r.ok) return data;
  const e = new Error(sentence(data.error || "Réponse " + r.status + " du serveur"));
  e.status = r.status;
  e.needCode = data.need_code;
  throw e;
}

const sentence = (t) => t.charAt(0).toUpperCase() + t.slice(1);
const device = () => {
  const u = navigator.userAgent;
  const os = /Windows/.test(u) ? "Windows" : /Android/.test(u) ? "Android" : /iPhone|iPad/.test(u) ? "iOS" : /Mac/.test(u) ? "macOS" : "Linux";
  const browser = /Edg\//.test(u) ? "Edge" : /Firefox/.test(u) ? "Firefox" : /Chrome/.test(u) ? "Chrome" : /Safari/.test(u) ? "Safari" : "Navigateur";
  return browser + " sur " + os;
};
const date = (s) => s ? new Date(s * 1000).toLocaleString("fr-FR", { dateStyle: "medium", timeStyle: "short" }) : "Jamais";
const size = (b) => b < 1e3 ? b + " o" : b < 1e6 ? (b / 1e3).toFixed(0) + " Ko" : b < 1e9 ? (b / 1e6).toFixed(1).replace(".", ",") + " Mo" : (b / 1e9).toFixed(2).replace(".", ",") + " Go";
const plural = (n, word) => n + " " + word + (n > 1 ? "s" : "");
const url = encodeURIComponent;
const badge = (text, kind) => h("span", { class: "badge " + (kind || "") }, text);

function field(name, title, options = {}, help) {
  const { choices, ...rest } = options;
  const control = choices
    ? h("select", { name, ...rest }, choices.map(([v, t]) => h("option", { value: v, selected: v === options.selected }, t)))
    : h(options.long ? "textarea" : "input", { name, autocomplete: "off", ...rest });
  return h("label", {}, title, help && h("span", { class: "help" }, help), control);
}
const check = (name, title, checked, value, help) =>
  h("label", { class: "check" }, h("input", { type: "checkbox", name, checked, value }), h("span", {}, title, help && h("span", { class: "help" }, help)));

// Formulaire : bouton bloqué pendant l'envoi, erreur affichée au-dessus.
function form(attributes, children, submit) {
  const error = h("p", { class: "error", role: "alert" });
  const f = h("form", attributes, children(error));
  f.addEventListener("submit", async (event) => {
    event.preventDefault();
    const button = f.querySelector("button[type=submit]");
    button.disabled = true;
    error.textContent = "";
    try {
      await submit(new FormData(f), f);
    } catch (e) {
      error.textContent = e.message;
    }
    button.disabled = false;
  });
  return f;
}

// Fenêtre avec un formulaire ; se ferme quand `submit` réussit.
function ask(title, fields, action, submit, danger) {
  const d = h("dialog", {});
  d.append(form({}, (error) => [
    h("h2", {}, title), fields, error,
    h("div", { class: "foot" },
      h("button", { type: "button", onclick: () => d.close() }, "Annuler"),
      h("button", { type: "submit", class: danger ? "danger" : "primary" }, action)),
  ], async (data, f) => {
    await submit(data, f);
    d.close();
  }));
  show(d);
}
function show(d) {
  d.addEventListener("close", () => d.remove());
  document.body.append(d);
  d.showModal();
}
function tell(title, ...content) {
  const d = h("dialog", {});
  d.append(h("h2", {}, title), ...content, h("div", { class: "foot" }, h("button", { class: "primary", onclick: () => d.close() }, "Fermer")));
  show(d);
}
async function act(promise, message) {
  try {
    await promise;
    if (message) toast(message);
  } catch (e) {
    toast(e.message, true);
  }
  render();
}
function copyRow(text) {
  const input = h("input", { value: text, readonly: true, class: "mono", "aria-label": "À copier" });
  return h("div", { class: "row" }, h("div", { class: "grow" }, input), h("button", {
    type: "button", onclick: async () => {
      input.select();
      try { await navigator.clipboard.writeText(text); toast("Copié"); } catch { toast("Texte sélectionné : Ctrl+C pour le copier"); }
    },
  }, "Copier"));
}

// ----- Entrée -------------------------------------------------------------------------------

function gate(...content) {
  app.replaceChildren(h("div", { class: "gate" }, ...content));
  app.querySelector("input")?.focus();
}
const brand = () => h("div", { class: "brand" }, "SimpleEngine · Serveur d'équipe");
const passwordHelp = "Au moins 10 caractères. Trois ou quatre mots au hasard font un bon mot de passe.";

function setupPage() {
  const code = new URLSearchParams(location.hash.slice(1)).get("installation") || "";
  gate(form({}, (error) => [
    brand(), h("h1", {}, "Bienvenue"),
    h("p", { class: "muted" }, "Créez le premier compte, celui de l'administrateur."),
    field("code", "Code d'installation", { value: code, required: true, class: "mono" }, "Affiché par la commande d'installation, valable 30 minutes."),
    field("team", "Nom de l'équipe", { required: true, maxlength: 60 }),
    field("name", "Votre nom", { required: true, maxlength: 32, autocomplete: "username" }),
    field("password", "Mot de passe", { type: "password", required: true, autocomplete: "new-password" }, passwordHelp),
    error, h("button", { type: "submit", class: "primary wide" }, "Créer mon serveur"),
    h("p", {}), h("button", { type: "button", class: "link", onclick: restoreSetup }, "J'ai déjà une sauvegarde"),
  ], async (d) => {
    await api("POST", "/setup", { ...Object.fromEntries(d), device: device() });
    enter();
  }));
}

function restoreSetup() {
  gate(form({}, (error) => [
    brand(), h("h1", {}, "Reprendre une sauvegarde"),
    h("p", { class: "muted" }, "Les comptes, les rôles et les projets reviennent comme au jour de la sauvegarde."),
    field("code", "Code d'installation", { required: true, class: "mono" }),
    field("file", "Sauvegarde (.zip)", { type: "file", accept: ".zip", required: true }),
    error, h("button", { type: "submit", class: "primary wide" }, "Restaurer"),
    h("p", {}), h("button", { type: "button", class: "link", onclick: setupPage }, "Revenir"),
  ], async (d) => {
    const r = await api("POST", "/setup/restore", new Blob([d.get("file")]), { "x-se-code": d.get("code") });
    loginPage();
    toast(`Équipe « ${r.team} » restaurée : ${plural(r.accounts, "compte")}, ${plural(r.projects, "projet")}. Connectez-vous.`);
  }));
}

function loginPage() {
  let needCode = false;
  const codeField = h("div", { hidden: true }, field("code", "Code de votre téléphone", { inputmode: "numeric", autocomplete: "one-time-code" }, "Ou l'un de vos codes de secours."));
  gate(form({}, (error) => [
    brand(), h("h1", {}, "Connexion"), h("p", {}),
    field("name", "Nom", { required: true, autocomplete: "username" }),
    field("password", "Mot de passe", { type: "password", required: true, autocomplete: "current-password" }),
    codeField, error,
    h("button", { type: "submit", class: "primary wide" }, "Se connecter"),
    h("p", {}), h("p", { class: "muted small" }, "Mot de passe oublié ? Demandez un nouveau lien à l'administrateur."),
  ], async (d) => {
    try {
      await api("POST", "/session", { ...Object.fromEntries(d), device: device() });
    } catch (e) {
      if (!e.needCode || needCode) throw e;
      needCode = true;
      codeField.hidden = false;
      codeField.querySelector("input").focus();
      return;
    }
    enter();
  }));
}

async function invitationPage(code) {
  let who;
  try {
    who = await api("POST", "/invitation/check", { code });
  } catch (e) {
    return gate(h("div", { class: "box" }, brand(), h("h1", {}, "Invitation refusée"), h("p", {}, e.message),
      h("button", { class: "primary wide", onclick: () => { location.hash = ""; start(); } }, "Aller à la connexion")));
  }
  gate(form({}, (error) => [
    brand(), h("h1", {}, "Bonjour " + who.name),
    h("p", { class: "muted" }, `Vous rejoignez l'équipe « ${who.team} ». Choisissez votre mot de passe : personne d'autre ne le connaîtra.`),
    h("input", { name: "user", value: who.name, autocomplete: "username", hidden: true }),
    field("password", "Mot de passe", { type: "password", required: true, autocomplete: "new-password" }, passwordHelp),
    error, h("button", { type: "submit", class: "primary wide" }, "Rejoindre l'équipe"),
    h("p", {}), h("p", { class: "muted small" }, "Pour utiliser l'éditeur, collez le lien reçu dans SimpleEngine, menu Fichier, Serveur d'équipe."),
  ], async (d) => {
    await api("POST", "/invitation", { code, password: d.get("password"), device: device() });
    enter();
  }));
}

// ----- Pages --------------------------------------------------------------------------------

const pages = {
  projets: { title: "Projets", show: projectsPage },
  projet: { show: projectPage },
  fichiers: { show: filesPage },
  historique: { show: historyPage },
  travail: { show: workPage },
  essais: { show: trialsPage },
  vitrine: { show: showcasePage },
  bugs: { show: bugsPage },
  comptes: { title: "Comptes", show: accountsPage, admin: true },
  roles: { title: "Rôles", show: rolesPage, admin: true },
  journal: { title: "Journal", show: journalPage, admin: true },
  serveur: { title: "Serveur", show: serverPage, admin: true },
  compte: { title: "Mon compte", show: accountPage },
};

function enter() {
  history.replaceState(null, "", location.pathname + "#projets");
  start();
}

async function start() {
  const invitation = new URLSearchParams(location.hash.slice(1)).get("invitation");
  if (invitation) return invitationPage(invitation);
  try {
    if ((await api("GET", "/info")).needs_setup) return setupPage();
    me = await api("GET", "/me");
  } catch (e) {
    if (e.status === 401) return loginPage();
    return gate(h("div", { class: "box" }, brand(), h("h1", {}, "Serveur injoignable"), h("p", {}, e.message), h("button", { class: "primary wide", onclick: start }, "Réessayer")));
  }
  render();
}

let drawing = 0;
async function render() {
  const mine = ++drawing;
  const [name, ...rest] = location.hash.slice(1).split("/").map(decodeURIComponent);
  const id = pages[name] && (!pages[name].admin || me.admin) ? name : "projets";
  const link = (k) => h("a", { href: "#" + k, class: k === id || (k === "projets" && ["projet", "fichiers", "historique", "travail", "essais", "vitrine", "bugs"].includes(id)) ? "on" : "", "aria-current": k === id ? "page" : null }, pages[k].title);
  let content;
  try {
    me = await api("GET", "/me");
    const locked = me.needs_totp && pages[id].admin;
    content = locked ? [heading(pages[id].title), h("div", { class: "note" }, "Votre équipe demande la double authentification aux administrateurs. "), h("a", { class: "button", href: "#compte" }, "L'activer")] : await pages[id].show(...rest);
  } catch (e) {
    if (e.status === 401) return loginPage();
    content = [heading("Impossible d'afficher cette page"), h("p", {}, e.message)];
  }
  if (mine !== drawing) return;
  app.replaceChildren(h("div", { class: "shell" },
    h("nav", { "aria-label": "Menu" },
      h("div", { class: "team" }, h("span", { class: "muted small" }, "Équipe"), h("b", {}, me.team)),
      Object.keys(pages).filter((k) => pages[k].title && k !== "compte" && (!pages[k].admin || me.admin)).map(link),
      h("div", { class: "end" }, link("compte"), h("a", { href: "#", onclick: (e) => { e.preventDefault(); signOut(); } }, "Se déconnecter"))),
    h("main", {}, content)));
}
async function signOut() {
  await api("DELETE", "/session").catch(() => {});
  loginPage();
}
const heading = (title, ...side) => h("div", { class: "head" }, h("h1", {}, title), h("div", { class: "side" }, side));
const table = (heads, rows, empty) => rows.length
  ? h("div", { class: "scroll" }, h("table", {}, h("thead", {}, h("tr", {}, heads.map((t) => h("th", { scope: "col" }, t)))), h("tbody", {}, rows)))
  : h("p", { class: "muted" }, empty);

async function projectsPage() {
  const { projects } = await api("GET", "/projects");
  const create = () => ask("Nouveau projet", [
    field("name", "Nom", { required: true, maxlength: 60 }),
    field("description", "Description", { long: true, maxlength: 300 }, "Facultative."),
  ], "Créer", async (d) => {
    const r = await api("POST", "/projects", Object.fromEntries(d));
    location.hash = "projet/" + url(r.id);
  });
  return [
    heading("Projets", me.admin && [h("button", { onclick: () => importProject() }, "Importer un projet"), h("button", { class: "primary", onclick: create }, "Nouveau projet")]),
    projects.length ? h("div", { class: "grid" }, projects.map((p) => h("a", { class: "card", href: "#projet/" + url(p.id) },
      h("b", {}, p.name), h("span", { class: "muted" }, p.description || "Sans description"),
      h("span", { class: "row small" }, badge(p.role, "accent"), h("span", { class: "muted" }, plural(p.members, "membre"))))))
      : h("div", { class: "card" }, h("p", { class: "muted" }, me.admin ? "Aucun projet pour l'instant. Créez le premier, puis ajoutez-y votre équipe." : "Aucun projet partagé avec vous. Demandez à l'administrateur de vous ajouter.")),
  ];
}

const extras = [["test_server", "Peut lancer un serveur de test"], ["demo", "Peut publier une démo"]];

async function projectPage(id) {
  const [p, { roles }] = await Promise.all([api("GET", "/projects/" + url(id)), api("GET", "/roles")]);
  const can = (x) => p.permissions.includes(x);
  const manages = can("members");
  const base = "/projects/" + url(id);
  const [entries, state] = can("view") ? await Promise.all([api("GET", base + "/journal").then((r) => r.entries), api("GET", base + "/state")]) : [[], null];
  const choices = roles.map((r) => [r.id, r.name]);
  const add = () => ask("Ajouter un membre", [
    p.candidates.length ? field("account", "Compte", { choices: p.candidates.map((c) => [c.key, c.name]) })
      : h("p", {}, "Tous les comptes sont déjà dans ce projet. Créez d'abord un compte dans la page Comptes."),
    field("role", "Rôle", { choices, selected: "developpeur" }),
  ], "Ajouter", async (d) => {
    if (!d.get("account")) throw new Error("Aucun compte à ajouter.");
    await api("PUT", `${base}/members/${url(d.get("account"))}`, { role: d.get("role"), extra: [] });
    render();
  });
  const change = (m) => ask("Droits de " + m.name, [
    field("role", "Rôle", { choices, selected: m.role }),
    extras.map(([k, t]) => check("extra", t, m.extra.includes(k), k)),
  ], "Enregistrer", async (d) => {
    await api("PUT", `${base}/members/${url(m.key)}`, { role: d.get("role"), extra: d.getAll("extra") });
    render();
  });
  const edit = () => ask("Fiche du projet", [
    field("name", "Nom", { value: p.name, required: true, maxlength: 60 }),
    field("description", "Description", { long: true, value: p.description, maxlength: 300 }),
    field("hold_minutes", "Réservation oubliée", { type: "number", min: 5, max: 1440, required: true, value: p.hold_minutes }, "Minutes sans activité avant qu'elle se libère toute seule."),
  ], "Enregistrer", async (d) => { await api("PATCH", base, { ...Object.fromEntries(d), hold_minutes: Number(d.get("hold_minutes")) }); render(); });
  const remove = () => ask("Supprimer ce projet ?", [
    h("p", {}, "Tous ses fichiers partagés et leur historique sont retirés du serveur. Les copies sur les PC de l'équipe restent. Une sauvegarde est faite juste avant ; elle est gardée 14 jours."),
    field("name", "Écrivez le nom du projet pour confirmer : " + p.name, { required: true }),
  ], "Supprimer", async (d) => {
    await api("DELETE", base, { name: d.get("name") });
    location.hash = "projets";
  }, true);
  return [
    heading(p.name, can("media") && h("a", { class: "button", href: "#vitrine/" + url(id) }, "Aperçus et démos"), (can("view") || can("report")) && h("a", { class: "button", href: "#bugs/" + url(id) }, "Bugs"), can("play") && h("a", { class: "button", href: "#essais/" + url(id) }, "Serveurs de test"), manages && h("button", { onclick: edit }, "Modifier la fiche"), me.admin && h("button", { class: "danger", onclick: remove }, "Supprimer")),
    h("p", { class: "muted" }, p.description),
    state && filesCard(p, state, can),
    h("section", { class: "card" },
      h("div", { class: "head" }, h("h2", {}, "Membres"), h("div", { class: "side" }, manages && h("button", { class: "primary", onclick: add }, "Ajouter un membre"))),
      table(["Nom", "Rôle", "En plus", ""], p.members.map((m) => h("tr", {},
        h("td", {}, m.name, " ", m.disabled && badge("Suspendu", "err"), !m.ready && badge("Invité", "warn")),
        h("td", {}, m.role_name || m.role),
        h("td", { class: "muted" }, extras.filter(([k]) => m.extra.includes(k)).map(([, t]) => t).join(", ")),
        h("td", { class: "end" }, manages && [
          h("button", { class: "small", onclick: () => change(m) }, "Changer"), " ",
          h("button", { class: "small danger", onclick: () => act(api("DELETE", `${base}/members/${url(m.key)}`), m.name + " retiré du projet") }, "Retirer")]))),
        "Personne pour l'instant, à part les administrateurs.")),
    can("view") && h("section", { class: "card" }, h("h2", {}, "Derniers changements"), journalTable(entries.slice(0, 30))),
  ];
}

function invited(name, r) {
  tell("Lien pour " + name,
    h("p", {}, `Envoyez ce lien à ${name}. Il sert une seule fois, pendant ${r.hours} heures, pour choisir un mot de passe.`),
    copyRow(r.link),
    h("p", {}),
    h("p", { class: "muted small" }, "Il ouvre le panneau dans un navigateur et se colle aussi dans l'éditeur. Il ne sera plus affiché."));
}

async function accountsPage() {
  const { accounts } = await api("GET", "/accounts");
  const create = () => ask("Nouveau compte", [
    field("name", "Nom", { required: true, maxlength: 32 }),
    check("admin", "Administrateur du serveur", false, "1", "Il pourra tout faire : comptes, projets, sauvegardes."),
  ], "Créer l'invitation", async (d) => {
    const r = await api("POST", "/accounts", { name: d.get("name"), admin: !!d.get("admin") });
    render();
    invited(d.get("name"), r);
  });
  const manage = (a) => {
    const path = "/accounts/" + url(a.key);
    const d = h("dialog", {});
    const button = (text, run, danger) => h("button", { class: "wide " + (danger ? "danger" : ""), onclick: () => { d.close(); run(); } }, text);
    const link = (drop) => async () => {
      try { invited(a.name, await api("POST", path + "/invitation", { drop_totp: drop })); } catch (e) { toast(e.message, true); }
      render();
    };
    d.append(h("h2", {}, a.name), h("div", { class: "stack" },
      button(a.ready ? "Nouveau lien de mot de passe" : "Nouveau lien d'invitation", link(false)),
      a.totp && button("Téléphone perdu : retirer la double authentification", link(true)),
      button(a.admin ? "Retirer les droits d'administrateur" : "Nommer administrateur", () => act(api("PATCH", path, { admin: !a.admin }), "Compte modifié")),
      button(a.disabled ? "Réactiver le compte" : "Suspendre le compte", () => act(api("PATCH", path, { disabled: !a.disabled }), a.disabled ? "Compte réactivé" : "Compte suspendu et déconnecté")),
      button("Supprimer le compte", () => ask(`Supprimer le compte de ${a.name} ?`, h("p", {}, "La personne est déconnectée tout de suite et retirée de tous les projets."), "Supprimer", async () => { await api("DELETE", path); render(); }, true), true)),
      h("div", { class: "foot" }, h("button", { onclick: () => d.close() }, "Fermer")));
    show(d);
  };
  return [
    heading("Comptes", h("button", { class: "primary", onclick: create }, "Nouveau compte")),
    h("section", { class: "card" }, table(["Nom", "Projets", "Sécurité", "Dernière connexion", ""], accounts.map((a) => h("tr", {},
      h("td", {}, a.name, " ", a.admin && badge("Administrateur", "accent"), a.disabled && badge("Suspendu", "err"), !a.ready && badge(a.invited ? "Invitation envoyée" : "Invitation périmée", "warn")),
      h("td", { class: "muted" }, a.admin ? "Tous" : a.projects.join(", ") || "Aucun"),
      h("td", {}, a.totp ? badge("Double authentification", "ok") : h("span", { class: "muted" }, "Mot de passe")),
      h("td", { class: "muted" }, date(a.last_seen)),
      h("td", { class: "end" }, h("button", { class: "small", onclick: () => manage(a) }, "Gérer")))))),
  ];
}

async function rolesPage() {
  const { roles, permissions } = await api("GET", "/roles");
  const edit = (r) => ask(r.id ? "Modifier le rôle" : "Nouveau rôle", [
    field("name", "Nom", { value: r.name, required: true, maxlength: 32 }),
    h("p", { class: "muted small" }, "Ce que ce rôle permet dans un projet :"),
    permissions.map((p) => check("permissions", p.label, r.permissions.includes(p.id), p.id)),
    field("only", "Fichiers modifiables", { long: true, value: (r.only || []).join("\n"), placeholder: "*.ogg\nassets/audio/" }, "Un par ligne : un type (*.ogg), un dossier (assets/audio/) ou un fichier. Vide : tous."),
  ], "Enregistrer", async (d) => {
    const body = { name: d.get("name"), permissions: d.getAll("permissions"), only: d.get("only").split("\n").map((x) => x.trim()).filter(Boolean) };
    await api(r.id ? "PUT" : "POST", "/roles" + (r.id ? "/" + url(r.id) : ""), body);
    render();
  });
  return [
    heading("Rôles", h("button", { class: "primary", onclick: () => edit({ name: "", permissions: ["view", "media"], only: [] }) }, "Nouveau rôle")),
    h("section", { class: "card" }, h("div", { class: "scroll" }, h("table", { class: "matrix" },
      h("thead", {}, h("tr", {}, h("th", { scope: "col" }, "Permission"), roles.map((r) => h("th", { scope: "col" }, r.name)))),
      h("tbody", {}, permissions.map((p) => h("tr", {}, h("td", {}, p.label), roles.map((r) => h("td", {}, r.permissions.includes(p.id) ? h("span", { class: "yes" }, "Oui") : h("span", { class: "no" }, "Non"))))))))),
    h("p", { class: "muted small" }, "Un administrateur a toutes les permissions dans tous les projets. Lancer un serveur de test et publier une démo s'ajoutent aussi à une personne, depuis la page du projet."),
    h("section", { class: "card" }, h("h2", {}, "Rôles sur mesure"), table(["Nom", "Fichiers modifiables", ""], roles.filter((r) => r.custom).map((r) => h("tr", {},
      h("td", {}, r.name), h("td", { class: "mono muted" }, r.only.join(", ") || "Tous"),
      h("td", { class: "end" }, h("button", { class: "small", onclick: () => edit(r) }, "Modifier"), " ",
        h("button", { class: "small danger", onclick: () => act(api("DELETE", "/roles/" + url(r.id)), "Rôle supprimé") }, "Supprimer")))),
      "Aucun. Exemple : un rôle « Son » qui ne modifie que les fichiers audio.")),
  ];
}

const journalTable = (entries) => table(["Date", "Qui", "Quoi"], entries.map((e) => h("tr", {},
  h("td", { class: "muted" }, date(e.time)), h("td", {}, e.ai ? "IA de " + e.who : e.who || "Serveur"), h("td", {}, sentence(e.what)))), "Rien pour l'instant.");

async function journalPage() {
  const { entries } = await api("GET", "/journal");
  return [heading("Journal"), h("section", { class: "card" }, journalTable(entries))];
}

const reasons = { quotidienne: "Chaque jour", manuelle: "À la demande", "mise-a-jour": "Avant une mise à jour", suppression: "Avant une suppression", restauration: "Avant une restauration" };

async function serverPage() {
  const [s, { backups, keep_days }] = await Promise.all([api("GET", "/server"), api("GET", "/backups")]);
  const restore = (b) => ask("Restaurer cette sauvegarde", [
    h("p", {}, `Sauvegarde du ${date(b.time)}. L'état actuel est sauvegardé juste avant.`),
    field("project", "Quoi restaurer", { choices: [...b.projects.map(([id, name]) => [id, "Le projet " + name]), ["", "Tout le serveur"]] }),
    h("p", { class: "muted small" }, "Tout le serveur : les comptes reviennent aussi à cette date et tout le monde est déconnecté."),
  ], "Restaurer", async (d) => {
    await api("POST", `/backups/${url(b.name)}/restore`, { project: d.get("project") || null });
    toast("Sauvegarde restaurée");
    start();
  }, true);
  const lookForUpdate = async () => {
    try {
      const r = await api("GET", "/server/release");
      if (!r.newer) return toast(`La version ${s.version} est la dernière.`);
      if (!s.updater) return tell(`La version ${r.latest} est disponible`, h("p", {}, "Relancez la commande d'installation sur le serveur : elle met à jour sans toucher aux données."));
      ask(`Installer la version ${r.latest} ?`, h("p", {}, "Une sauvegarde est faite d'abord. Le serveur redémarre en quelques secondes."), "Mettre à jour", async () => {
        await api("POST", "/server/update", {});
        toast("Mise à jour demandée : rechargez cette page dans une minute.");
      });
    } catch (e) { toast(e.message, true); }
  };
  return [
    heading("Serveur"),
    h("div", { class: "two" },
      h("section", { class: "card" }, h("h2", {}, "Connexion"),
        h("p", {}, h("span", { class: "muted" }, "Adresse"), h("br"), h("span", { class: "mono" }, s.address)),
        h("p", {}, h("span", { class: "muted" }, "Certificat"), h("br"),
          s.behind_proxy ? badge("Celui du serveur web de cette machine", "ok") : s.public_certificate ? badge("Public, renouvelé tout seul", "ok") : badge("Propre à ce serveur", "warn")),
        !s.public_certificate && !s.behind_proxy && h("p", { class: "muted small" }, s.can_have_public_certificate
          ? "Le certificat public est demandé automatiquement. En attendant, le navigateur affiche un avertissement ; l'éditeur, lui, vérifie l'empreinte."
          : "La connexion est chiffrée, mais le navigateur affiche un avertissement. Un certificat public demande une adresse visible d'Internet sur le port 443."),
        h("p", {}, h("span", { class: "muted" }, "Empreinte"), h("br"), h("span", { class: "mono" }, s.fingerprint.match(/.{4}/g).join(" ")))),
      h("section", { class: "card" }, form({}, (error) => [
        h("h2", {}, "Réglages"),
        field("name", "Nom de l'équipe", { value: s.settings.name, required: true, maxlength: 60 }),
        field("backup_hour", "Sauvegarde quotidienne", { choices: Array.from({ length: 24 }, (_, i) => {
          const local = new Date(Date.UTC(2026, 0, 1, i)).getHours();
          return [i, String(local).padStart(2, "0") + " h"];
        }).sort((a, b) => a[1].localeCompare(b[1])), selected: s.settings.backup_hour }, "Heure de votre fuseau."),
        check("admins_need_totp", "Double authentification obligatoire pour les administrateurs", s.settings.admins_need_totp, "1"),
        error, h("button", { type: "submit", class: "primary" }, "Enregistrer"),
      ], async (d) => {
        await api("PATCH", "/server", { name: d.get("name"), backup_hour: Number(d.get("backup_hour")), admins_need_totp: !!d.get("admins_need_totp") });
        toast("Réglages enregistrés");
        render();
      }))),
    h("section", { class: "card" }, h("div", { class: "head" }, h("div", {}, h("h2", {}, "Version " + s.version), h("span", { class: "muted" }, "Le serveur et les éditeurs de l'équipe devraient avoir la même.")),
      h("div", { class: "side" }, h("button", { onclick: lookForUpdate }, "Chercher une mise à jour")))),
    h("section", { class: "card" },
      h("div", { class: "head" }, h("h2", {}, "Sauvegardes"), h("div", { class: "side" }, h("button", { class: "primary", onclick: () => act(api("POST", "/backups", {}), "Sauvegarde faite") }, "Sauvegarder maintenant"))),
      h("p", { class: "muted small" }, `Gardées ${keep_days} jours sur ce serveur. Téléchargez-en une de temps en temps : la copie téléchargée contient aussi tous les fichiers des projets et suffit à tout retrouver sur une autre machine. Elle contient les comptes de l'équipe, gardez-la pour vous.`),
      table(["Date", "Raison", "Contenu", "Taille", ""], backups.map((b) => h("tr", {},
        h("td", {}, date(b.time)), h("td", { class: "muted" }, reasons[b.reason] || b.reason),
        h("td", { class: "muted" }, plural(b.projects.length, "projet") + ", " + plural(b.accounts, "compte")), h("td", { class: "muted" }, size(b.bytes)),
        h("td", { class: "end" }, h("a", { class: "button small", href: "/v1/backups/" + url(b.name), download: b.name }, "Télécharger"), " ",
          h("button", { class: "small danger", onclick: () => restore(b) }, "Restaurer")))), "Aucune pour l'instant.")),
  ];
}

function drawQr(rows) {
  const n = rows.length + 8;
  const c = h("canvas", { class: "qr", width: n, height: n, role: "img", "aria-label": "Code QR à photographier avec l'application d'authentification" });
  const g = c.getContext("2d");
  g.fillStyle = "#fff"; g.fillRect(0, 0, n, n); g.fillStyle = "#000";
  rows.forEach((row, y) => [...row].forEach((b, x) => { if (b === "1") g.fillRect(x + 4, y + 4, 1, 1); }));
  return c;
}

async function accountPage() {
  const enable = async () => {
    let t;
    try { t = await api("POST", "/me/totp", {}); } catch (e) { return toast(e.message, true); }
    ask("Activer la double authentification", [
      h("p", {}, "Photographiez ce code avec une application d'authentification, puis recopiez les six chiffres affichés."),
      drawQr(t.qr),
      h("p", { class: "muted small" }, "Sans appareil photo, tapez ce secret : ", h("span", { class: "mono" }, t.secret.match(/.{1,4}/g).join(" "))),
      field("code", "Code à six chiffres", { required: true, inputmode: "numeric", autocomplete: "one-time-code" }),
    ], "Activer", async (d) => {
      const { recovery } = await api("POST", "/me/totp/confirm", { code: d.get("code") });
      render();
      tell("Vos codes de secours",
        h("p", {}, "Notez-les en lieu sûr. Chacun remplace une fois le téléphone si vous le perdez. Ils ne seront plus affichés."),
        h("div", { class: "codes mono" }, recovery.map((c) => h("span", {}, c))), copyRow(recovery.join(" ")), h("p", {}));
    });
  };
  const disable = () => ask("Retirer la double authentification ?", field("password", "Votre mot de passe", { type: "password", required: true, autocomplete: "current-password" }), "Retirer",
    async (d) => { await api("POST", "/me/totp/remove", { password: d.get("password") }); render(); }, true);
  return [
    heading("Mon compte"),
    h("div", { class: "two" },
      h("section", { class: "card" }, form({}, (error) => [
        h("h2", {}, "Mot de passe"),
        h("input", { value: me.name, autocomplete: "username", hidden: true }),
        field("old", "Mot de passe actuel", { type: "password", required: true, autocomplete: "current-password" }),
        field("new", "Nouveau mot de passe", { type: "password", required: true, autocomplete: "new-password" }, passwordHelp),
        error, h("button", { type: "submit", class: "primary" }, "Changer"),
      ], async (d, f) => {
        await api("POST", "/me/password", Object.fromEntries(d));
        f.reset();
        toast("Mot de passe changé. Vos autres appareils sont déconnectés.");
        render();
      })),
      h("div", {},
        h("section", { class: "card" }, h("h2", {}, "Double authentification"),
          me.totp ? [h("p", {}, badge("Active", "ok"), h("span", { class: "muted" }, plural(me.recovery_left, "code") + " de secours")), h("button", { class: "danger", onclick: disable }, "Retirer")]
            : [h("p", { class: "muted" }, "Un code de votre téléphone en plus du mot de passe. Conseillée pour les administrateurs."), h("button", { class: "primary", onclick: enable }, "Activer")]),
        h("section", { class: "card" }, h("h2", {}, "Mon IA"),
          h("p", { class: "muted" }, "Ce que l'IA branchée à votre éditeur peut faire sur ce serveur. Elle ne gère jamais les comptes ni le serveur."),
          h("select", { "aria-label": "Droits de mon IA", onchange: (e) => act(api("POST", "/me/ai", { ai: e.target.value }), "Enregistré") },
            [["full", "Comme moi, dans mes projets"], ["read", "Regarder seulement"], ["none", "Rien"]].map(([v, t]) => h("option", { value: v, selected: me.ai === v }, t)))))),
    h("section", { class: "card" }, h("h2", {}, "Appareils connectés"),
      table(["Appareil", "Connecté le", "Dernière activité", ""], me.devices.map((d) => h("tr", {},
        h("td", {}, d.device, " ", d.current && badge("Celui-ci", "ok")), h("td", { class: "muted" }, date(d.created)), h("td", { class: "muted" }, date(d.seen)),
        h("td", { class: "end" }, !d.current && h("button", { class: "small danger", onclick: () => act(api("DELETE", "/session?id=" + url(d.id)), "Appareil déconnecté") }, "Déconnecter"))))))
  ];
}

window.addEventListener("hashchange", () => { if (document.querySelector(".shell") && !location.hash.includes("invitation=")) render(); else start(); });
start();
