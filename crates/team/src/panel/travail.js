"use strict";
// « Qui fait quoi » : qui est là et sur quoi, ce qui est réservé. Relu toutes les trois secondes.

async function workPage(id) {
  const base = "/projects/" + url(id);
  const [p, first] = await Promise.all([api("GET", base), api("GET", base + "/work")]);
  const can = (x) => p.permissions.includes(x);
  const list = h("div", {});
  const refresh = async () => { draw(await api("GET", base + "/work")); };
  const post = async (path, body, message) => {
    try {
      await api("POST", `${base}/work/${path}`, body);
      if (message) toast(message);
      await refresh();
    } catch (e) { toast(e.message, true); }
  };
  // « L'objet « Phare » », mais « assets/audio/ » reste tel quel.
  const title = (what) => /^(l'|la |\d)/.test(what) ? sentence(what) : what;
  const left = (until, now) => { const s = until - now; return s < 60 ? "moins d'une minute" : Math.ceil(s / 60) + " min"; };

  const note = () => ask("Ce que vous faites", field("text", "Note", { maxlength: 200, placeholder: "Je dessine les icônes" }, "Toute l'équipe et ses IA la voient. Vide : retirer la note."), "Enregistrer", async (d) => {
    await api("POST", base + "/work/note", { text: d.get("text") });
    await refresh();
  });
  const reserve = () => ask("Réserver", [
    field("path", "Fichier ou dossier", { required: true, class: "mono", placeholder: "assets/audio/" }, "Un dossier finit par /. Les autres ne pourront plus le modifier."),
    field("note", "Ce que vous y faites", { maxlength: 200 }),
  ], "Réserver", async (d) => {
    await api("POST", base + "/work/hold", { target: { path: d.get("path").trim() }, note: d.get("note") });
    await refresh();
  });
  const place = (r) => ask("Demander la place", [
    h("p", {}, `${title(r.what)}, réservé par ${author(r)}.`),
    field("text", "Message", { maxlength: 200, placeholder: "J'aimerais finir le port" }, "Sans réponse ni travail de sa part pendant cinq minutes, la place se libère."),
  ], "Envoyer", async (d) => {
    await api("POST", base + "/work/ask", { id: r.id, text: d.get("text") });
    await refresh();
  });
  const answer = (r) => ask("Répondre", field("text", "Message", { maxlength: 200, required: true, placeholder: "Encore dix minutes" }, "La place reste à vous. Pour la laisser, libérez-la."), "Envoyer", async (d) => {
    await api("POST", base + "/work/answer", { id: r.id, text: d.get("text") });
    await refresh();
  });

  function hold(r, now) {
    const force = !r.open_to_me && can("free_locks");
    return h("tr", {},
      h("td", {}, h("b", {}, title(r.what)), " ", r.auto && badge("Automatique"),
        r.note && h("div", { class: "muted small" }, `« ${r.note} »`),
        r.asks.map((a) => h("div", { class: "small ask" }, `${author(a)} demande la place. ${a.text}`)),
        r.answer && h("div", { class: "muted small" }, "Réponse : " + r.answer)),
      h("td", {}, author(r)),
      h("td", { class: "muted" }, date(r.since)),
      h("td", { class: "muted" }, left(r.until, now)),
      h("td", { class: "end" },
        r.open_to_me && r.asks.length > 0 && [h("button", { class: "small", onclick: () => answer(r) }, "Répondre"), " "],
        !r.open_to_me && can("edit") && [h("button", { class: "small", onclick: () => place(r) }, "Demander la place"), " "],
        (r.open_to_me || force) && h("button", { class: "small", onclick: () => post("free", { id: r.id }, "Place libérée") }, r.open_to_me ? "Libérer" : "Libérer quand même")));
  }

  function draw(work) {
    list.replaceChildren(
      h("section", { class: "card" }, h("h2", {}, "Dans le projet"),
        table(["Qui", "Où", "Ce qui se fait"], work.people.map((x) => h("tr", {},
          h("td", {}, author(x), " ", x.online ? badge("Dans l'éditeur", "ok") : badge("Hors de l'éditeur")),
          h("td", { class: "muted" }, x.scene || ""),
          h("td", {}, x.note ? [`« ${x.note} » `, h("span", { class: "muted small" }, date(x.note_at))] : ""))),
          "Personne n'a ouvert ce projet dans l'éditeur en ce moment.")),
      h("section", { class: "card" }, h("h2", {}, "Réservé"),
        table(["Quoi", "Par qui", "Depuis", "Libre sans activité dans", ""], work.holds.map((r) => hold(r, work.now)), "Rien : chacun peut toucher à tout."),
        h("p", { class: "muted small" }, `Une réservation sans activité pendant ${work.hold_minutes} min se libère toute seule.`)));
  }

  draw(first);
  let shown = false;
  const timer = setInterval(() => {
    // Page redessinée : la suivante a son propre minuteur.
    if (shown && !list.isConnected) return clearInterval(timer);
    shown = list.isConnected;
    if (shown && !document.hidden) refresh().catch(() => {});
  }, 3000);
  window.addEventListener("hashchange", () => clearInterval(timer), { once: true });
  return [
    heading("Qui fait quoi", back(id, p.name), can("edit") && h("button", { onclick: note }, "Dire ce que je fais"), can("edit") && h("button", { class: "primary", onclick: reserve }, "Réserver")),
    list,
  ];
}
