"use strict";
// Serveurs de test : lancer le jeu du projet, le rejoindre, suivre son journal. Relu toutes les
// deux secondes.

async function trialsPage(id, open) {
  const base = "/projects/" + url(id);
  const [p, first] = await Promise.all([api("GET", base), api("GET", base + "/trials")]);
  const can = (x) => p.permissions.includes(x);
  const list = h("div", {});
  let shownLog = open ? Number(open) : null;
  const refresh = async () => { await draw(await api("GET", base + "/trials")); };
  const post = async (method, path, message) => {
    try {
      await api(method, `${base}/trials/${path}`, method === "POST" ? {} : undefined);
      if (message) toast(message);
      await refresh();
    } catch (e) { toast(e.message, true); }
  };

  const launch = async () => {
    const named = can("view") ? (await api("GET", base + "/versions?limit=200")).versions.filter((v) => v.label) : [];
    ask("Déployer un serveur de test", [
      field("version", "Version du jeu", { choices: [["", "État actuel du projet"], ...named.map((v) => [v.n, `${v.label} (version ${v.n})`])] },
        named.length ? null : "Les versions que vous nommez dans l'historique apparaissent ici."),
      h("p", { class: "muted small" }, "Le jeu tourne sur une copie : rien de ce qui s'y passe ne change le projet."),
    ], "Déployer", async (d) => {
      const r = await api("POST", base + "/trials", { version: d.get("version") ? Number(d.get("version")) : null });
      shownLog = r.id;
      await refresh();
    });
  };
  const limits = () => ask("Limites des serveurs de test", [
    field("servers", "Serveurs en même temps", { type: "number", min: 0, max: 50, required: true, value: first.limits.servers }, "0 : personne ne peut en lancer."),
    field("memory_mb", "Mémoire de chacun (Mo)", { type: "number", min: 256, max: 65536, required: true, value: first.limits.memory_mb }),
    field("players", "Joueurs de chacun", { type: "number", min: 1, max: 1000, required: true, value: first.limits.players }),
    field("idle_minutes", "Arrêt sans joueur (minutes)", { type: "number", min: 5, max: 10080, required: true, value: first.limits.idle_minutes }),
    h("p", { class: "muted small" }, "Les serveurs déjà lancés gardent leurs limites."),
  ], "Enregistrer", async (d) => {
    const tests = Object.fromEntries([...d].map(([k, v]) => [k, Number(v)]));
    await api("PATCH", base, { name: p.name, description: p.description, tests });
    render();
  });
  const join = (t) => tell("Rejoindre le serveur " + t.id,
    h("p", {}, "Dans SimpleEngine : menu Fichier, « Serveurs de test… », puis « Rejoindre ». Le jeu s'ouvre dans la bonne version."),
    h("p", { class: "muted small" }, "Avec un jeu déjà exporté, utilisez cette adresse et ce mot de passe :"),
    h("p", {}, "Adresse"), copyRow(t.address), h("p", {}, "Mot de passe"), copyRow(t.password));

  const phases = { starting: ["Démarre", "warn"], open: ["Ouvert", "ok"], stopping: ["S'arrête", "warn"], over: ["Arrêté"] };
  function card(t, manage, log) {
    const live = t.phase !== "over";
    return h("section", { class: "card" },
      h("div", { class: "head" },
        h("h2", {}, `Serveur ${t.id} `, badge(...phases[t.phase])),
        h("div", { class: "side" },
          t.phase === "open" && h("button", { class: "small primary", onclick: () => join(t) }, "Rejoindre"),
          manage && t.phase === "open" && h("button", { class: "small", onclick: () => post("POST", t.id + "/restart", "Le serveur redémarre") }, "Redémarrer"),
          manage && live && t.phase !== "stopping" && h("button", { class: "small danger", onclick: () => post("DELETE", t.id) }, "Arrêter"),
          manage && h("button", { class: "small", "aria-expanded": String(shownLog === t.id), onclick: () => { shownLog = shownLog === t.id ? null : t.id; refresh().catch((e) => toast(e.message, true)); } }, shownLog === t.id ? "Cacher le journal" : "Journal"))),
      h("div", { class: "facts" },
        h("div", {}, h("span", { class: "muted small" }, "Jeu"), h("b", {}, t.label || "Version " + t.version)),
        live && h("div", {}, h("span", { class: "muted small" }, "Joueurs"), h("b", {}, `${t.players} sur ${t.places}`)),
        live && h("div", {}, h("span", { class: "muted small" }, "Mémoire"), h("b", {}, `${t.memory_mb} Mo sur ${t.memory_limit_mb}`)),
        t.opened_in !== null && h("div", {}, h("span", { class: "muted small" }, "Ouvert en"), h("b", {}, `${t.opened_in.toFixed(1).replace(".", ",")} s`))),
      h("p", { class: "muted small" }, `Lancé par ${t.by}${t.ai ? " (IA)" : ""}, ${date(t.started)}.`),
      t.why && h("p", { class: "ask" }, sentence(t.why) + "."),
      log && h("pre", { class: "log", tabindex: 0, "aria-label": "Journal du serveur " + t.id }, log.join("\n") || "Rien pour l'instant."));
  }

  async function draw(r) {
    let log = null;
    if (shownLog !== null && r.can_manage && r.servers.some((t) => t.id === shownLog)) {
      log = (await api("GET", `${base}/trials/${shownLog}`)).log;
    }
    const old = list.querySelector("pre");
    const at = old && old.scrollTop + old.clientHeight < old.scrollHeight - 30 ? old.scrollTop : null;
    // Un menu au clavier ne doit pas perdre sa place toutes les deux secondes.
    const focus = list.contains(document.activeElement) ? [...list.querySelectorAll("button, pre")].indexOf(document.activeElement) : -1;
    list.replaceChildren(...(r.servers.length ? r.servers.map((t) => card(t, r.can_manage, t.id === shownLog ? log : null))
      : [h("section", { class: "card" }, h("p", { class: "muted" }, r.can_manage ? "Aucun serveur de test. Déployez le jeu pour l'essayer à plusieurs." : "Aucun serveur de test en ce moment."))]));
    const now = list.querySelector("pre");
    if (now) now.scrollTop = at === null ? now.scrollHeight : at;
    if (focus >= 0) list.querySelectorAll("button, pre")[focus]?.focus({ preventScroll: true });
  }

  await draw(first);
  let shown = false;
  const timer = setInterval(() => {
    // Page redessinée : la suivante a son propre minuteur.
    if (shown && !list.isConnected) return clearInterval(timer);
    shown = list.isConnected;
    if (shown && !document.hidden) refresh().catch(() => {});
  }, 2000);
  window.addEventListener("hashchange", () => clearInterval(timer), { once: true });
  const l = first.limits;
  const hours = l.idle_minutes % 60 ? l.idle_minutes + " min" : plural(l.idle_minutes / 60, "heure");
  return [
    heading("Serveurs de test", back(id, p.name), me.admin && h("button", { onclick: limits }, "Limites"),
      first.can_manage && h("button", { class: "primary", onclick: launch, disabled: !first.ready }, "Déployer un serveur de test")),
    !first.ready && h("div", { class: "note" }, "Le serveur de jeu n'est pas installé sur cette machine : relancez la commande d'installation du serveur d'équipe."),
    list,
    h("p", { class: "muted small" }, `Ces serveurs servent à essayer, pas à ouvrir le jeu au public. Chacun s'arrête seul après ${hours} sans joueur ; ${plural(l.servers, "serveur")} à la fois pour ce projet.`),
  ];
}
