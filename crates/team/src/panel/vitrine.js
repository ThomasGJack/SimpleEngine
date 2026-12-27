"use strict";
// Images, démos et bugs d'un projet. Une démo se publie ici, par une personne : le serveur refuse
// ce geste à une IA et à l'éditeur.

const uploadOne = async (base, file, say) => {
  if (!file || !file.size) throw new Error("Choisissez un fichier.");
  const sent = await sendAll(base, [{ path: file.name, size: file.size, file }], say, { asked: false });
  return sent[file.name].hash;
};

async function showcasePage(id) {
  const base = "/projects/" + url(id);
  const [p, s] = await Promise.all([api("GET", base), api("GET", base + "/showcase")]);
  const can = (x) => p.permissions.includes(x);
  const shows = can("edit") || can("demo");
  const src = (m) => `/v1${base}/media/${m.id}`;
  const picture = (m) => m.kind.startsWith("video") ? h("video", { src: src(m), controls: true, preload: "metadata", "aria-label": m.title }) : h("img", { src: src(m), alt: m.title, loading: "lazy" });

  const addMedia = () => {
    const status = h("p", { class: "muted small", role: "status" });
    ask("Ajouter une image ou une vidéo", [
      field("file", "Fichier", { type: "file", required: true, accept: "image/png,image/jpeg,image/webp,image/gif,video/mp4,video/webm" }, "PNG, JPEG, WebP, GIF, MP4 ou WebM."),
      field("title", "Ce qu'on y voit", { maxlength: 120 }, "Facultatif."), status,
    ], "Ajouter", async (d) => {
      const hash = await uploadOne(base, d.get("file"), (t) => { status.textContent = t; });
      await api("POST", base + "/media", { hash, title: d.get("title") });
      render();
    });
  };

  const demoForm = async (d) => {
    const versions = can("view") ? (await api("GET", base + "/versions?limit=200")).versions.filter((v) => v.label) : [];
    const status = h("p", { class: "muted small", role: "status" });
    const kind = field("kind", "Le jeu", { choices: [["page", "Se joue dans le navigateur (jeu en ligne)"], ["file", "Se télécharge (jeu exporté)"]], selected: d?.download ? "file" : "page" });
    const file = field("file", "Jeu exporté", { type: "file", accept: ".zip,.apk" }, d?.download ? "Laissez vide pour garder " + d.download.name + "." : "Une archive .zip, ou un .apk pour Android.");
    const online = kind.querySelector("select");
    const swap = () => { file.hidden = online.value === "page"; };
    online.addEventListener("change", swap);
    kind.hidden = !!d;
    swap();
    ask(d ? "Modifier la démo" : "Préparer une démo", [
      field("title", "Titre", { required: true, maxlength: 80, value: d?.title }),
      field("text", "Quoi essayer", { long: true, maxlength: 1000, value: d?.text }, "Ce que verront les testeurs avant de jouer."),
      field("version", "Version", { choices: [["", d ? `Garder la version ${d.game}` : "État actuel du projet"], d && ["now", "État actuel du projet"], ...versions.map((v) => [v.n, `${v.label} (version ${v.n})`])].filter(Boolean) }),
      kind, file,
      s.media.length > 0 && h("fieldset", {}, h("legend", {}, "Images et vidéos de la page"), s.media.map((m) => check("media", m.title || "Sans titre", d?.media.includes(m.id), m.id))),
      status,
    ], d ? "Enregistrer" : "Préparer", async (f) => {
      const body = { title: f.get("title"), text: f.get("text"), media: f.getAll("media").map(Number) };
      const v = f.get("version");
      if (v === "now") body.version = s.latest;
      else if (v) body.version = Number(v);
      const picked = f.get("file");
      if (online.value === "file" && (picked.size || !d)) body.file = [await uploadOne(base, picked, (t) => { status.textContent = t; }), picked.name];
      await (d ? api("PATCH", `${base}/demos/${d.id}`, body) : api("POST", base + "/demos", body));
      render();
    });
  };

  const publish = (d) => ask(`Publier « ${d.title} » ?`, [
    h("p", {}, d.download ? "Toute personne qui a le lien pourra télécharger ce jeu et signaler des bugs, sans compte." : "Toute personne qui a le lien pourra jouer et signaler des bugs, sans compte."),
    h("p", {}, d.download ? `Elle recevra le fichier ${d.download.name}, avec tout ce qu'il contient.` : "Son navigateur recevra les images, modèles, sons et écrans de cette version. Les scripts et les réglages du serveur restent ici."),
    h("p", { class: "muted small" }, "Vous pourrez la fermer à tout moment : le lien ne marchera plus."),
  ], "Publier", async () => {
    const { link } = await api("POST", `${base}/demos/${d.id}/publish`, {});
    render();
    tell("Démo publiée", h("p", {}, "Envoyez ce lien à vos testeurs."), copyRow(link));
  });

  const states = { draft: ["À relire", "warn"], open: ["Publiée", "ok"], closed: ["Fermée"] };
  const demoCard = (d) => h("section", { class: "card" },
    h("div", { class: "head" }, h("h2", {}, d.title + " ", badge(...states[d.state])),
      can("demo") && h("div", { class: "side" },
        d.state !== "open" && h("button", { class: "small primary", onclick: () => publish(d) }, "Publier"),
        d.state === "open" && h("button", { class: "small", onclick: () => act(api("POST", `${base}/demos/${d.id}/close`, {}), "Démo fermée") }, "Fermer la démo"),
        h("button", { class: "small", onclick: () => demoForm(d).catch((e) => toast(e.message, true)) }, "Modifier"),
        h("button", { class: "small danger", onclick: () => ask(`Supprimer « ${d.title} » ?`, h("p", {}, "Son lien ne marchera plus. Les bugs signalés restent."), "Supprimer", async () => { await api("DELETE", `${base}/demos/${d.id}`); render(); }, true) }, "Supprimer"))),
    d.text && h("p", { class: "lines" }, d.text),
    d.state === "open" && d.link && copyRow(d.link),
    h("p", { class: "muted small" }, [
      d.download ? `À télécharger : ${d.download.name}, ${size(d.download.file.size)}` : "Se joue dans le navigateur", `version ${d.game}`,
      `préparée par ${d.ai ? "l'IA de " : ""}${d.by}`, d.published_by && `publiée par ${d.published_by}`,
      d.server?.phase === "open" && `${plural(d.server.players, "joueur")} sur ${d.server.places}`, d.server?.phase === "starting" && "le jeu démarre"].filter(Boolean).join(", ") + "."));

  return [
    heading("Aperçus et démos", back(id, p.name), (can("view") || can("report")) && h("a", { class: "button", href: "#bugs/" + url(id) }, "Bugs signalés")),
    !s.web_client && h("div", { class: "note" }, "Le client navigateur n'est pas installé sur cette machine : relancez la commande d'installation du serveur d'équipe."),
    h("div", { class: "head" }, h("h2", { class: "big" }, "Démos"), can("demo") && h("div", { class: "side" }, h("button", { class: "primary", onclick: () => demoForm().catch((e) => toast(e.message, true)) }, "Préparer une démo"))),
    s.demos.length ? s.demos.map(demoCard) : h("section", { class: "card" }, h("p", { class: "muted" }, "Aucune démo. Préparez-en une pour faire essayer le jeu à des gens qui n'ont pas SimpleEngine.")),
    h("div", { class: "head" }, h("h2", { class: "big" }, "Images et vidéos"), shows && h("div", { class: "side" }, h("button", { onclick: addMedia }, "Ajouter une image ou une vidéo"))),
    s.media.length ? h("div", { class: "grid media" }, s.media.map((m) => h("figure", { class: "card" }, picture(m),
      h("figcaption", {}, h("b", {}, m.title || "Sans titre"), h("span", { class: "muted small" }, `${m.ai ? "IA de " : ""}${m.by}, ${date(m.time)}`),
        shows && h("button", { class: "small danger", onclick: () => ask("Retirer cette image ou cette vidéo ?", h("p", {}, "Elle quitte aussi la page des démos."), "Retirer", async () => { await api("DELETE", `${base}/media/${m.id}`); render(); }, true) }, "Retirer")))))
      : h("section", { class: "card" }, h("p", { class: "muted" }, "Rien pour l'instant. Montrez où en est le jeu : l'équipe le verra ici.")),
  ];
}

const bugStates = { open: ["À faire", "warn"], taken: ["En cours", "accent"], fixed: ["Corrigé", "ok"], dropped: ["Sans suite"] };
const metres = (v) => v.map((x) => (Math.round(x * 10) / 10).toLocaleString("fr-FR")).join(" ; ");

async function bugsPage(id, open) {
  const base = "/projects/" + url(id);
  if (open) return bugPage(base, id, Number(open));
  const [p, r] = await Promise.all([api("GET", base), api("GET", base + "/bugs")]);
  const body = h("div", {});
  let all = false;
  const draw = () => {
    const list = r.bugs.filter((b) => all || b.state === "open" || b.state === "taken");
    body.replaceChildren(table(["Bug", "Version", "Signalé par", "État"], list.map((b) => h("tr", {},
      h("td", {}, h("a", { href: `#bugs/${url(id)}/${b.id}` }, `${b.id}. ${b.text.split("\n")[0].slice(0, 90)}`)),
      h("td", { class: "muted" }, b.game),
      h("td", {}, b.who, h("div", { class: "muted small" }, date(b.time))),
      h("td", {}, badge(...bugStates[b.state]), b.owner && h("span", { class: "muted small" }, b.owner)))),
      r.bugs.length ? "Aucun bug à faire." : "Aucun bug signalé pour l'instant."));
  };
  draw();
  const report = () => ask("Signaler un bug", [
    field("text", "Que se passe-t-il ?", { long: true, required: true, minlength: 5, maxlength: 2000 }),
    field("spot", "À quel endroit ?", { maxlength: 200 }, "Facultatif. Depuis l'éditeur, l'endroit exact est joint tout seul."),
    field("shot", "Capture", { type: "file", accept: "image/png,image/jpeg,image/webp" }, "Facultative, 6 Mo au plus."),
  ], "Envoyer", async (d) => {
    const line = JSON.stringify({ text: d.get("text"), spot: d.get("spot"), device: device() });
    await api("POST", base + "/bugs", new Blob([line, "\n", d.get("shot")]));
    render();
  });
  return [
    heading("Bugs signalés", back(id, p.name), h("a", { class: "button", href: "#vitrine/" + url(id) }, "Aperçus et démos"), p.permissions.includes("report") && h("button", { class: "primary", onclick: report }, "Signaler un bug")),
    h("section", { class: "card" }, h("label", { class: "check" }, h("input", { type: "checkbox", onchange: (e) => { all = e.target.checked; draw(); } }), "Montrer aussi les bugs réglés"), body),
  ];
}

async function bugPage(base, id, n) {
  const [p, b] = await Promise.all([api("GET", base), api("GET", `${base}/bugs/${n}`)]);
  const edits = p.permissions.includes("edit");
  const set = (state, message) => () => act(api("PATCH", `${base}/bugs/${n}`, { state }), message);
  const note = () => ask("Note pour l'équipe", field("note", "Note", { long: true, maxlength: 500, value: b.note }), "Enregistrer", async (d) => { await api("PATCH", `${base}/bugs/${n}`, { note: d.get("note") }); render(); });
  const remove = () => ask("Supprimer ce bug ?", h("p", {}, "Le texte et la capture sont effacés. Pour garder une trace, classez-le sans suite."), "Supprimer", async () => { await api("DELETE", `${base}/bugs/${n}`); location.hash = "bugs/" + url(id); }, true);
  const fact = (name, value) => value && h("div", {}, h("span", { class: "muted small" }, name), h("b", {}, value));
  return [
    heading("Bug " + n, h("a", { class: "button", href: "#bugs/" + url(id) }, "Tous les bugs"),
      edits && b.state === "open" && h("button", { class: "primary", onclick: set("taken", "Bug pris en charge") }, "Je m'en occupe"),
      edits && (b.state === "open" || b.state === "taken") && h("button", { onclick: set("fixed", "Bug corrigé") }, "Corrigé"),
      edits && b.state !== "dropped" && b.state !== "fixed" && h("button", { onclick: set("dropped", "Bug classé sans suite") }, "Sans suite"),
      edits && (b.state === "fixed" || b.state === "dropped") && h("button", { onclick: set("open", "Bug rouvert") }, "Rouvrir")),
    h("section", { class: "card" },
      h("p", {}, badge(...bugStates[b.state]), b.owner && h("span", { class: "muted small" }, b.owner)),
      h("p", { class: "lines" }, b.text),
      h("div", { class: "facts" },
        fact("Version", String(b.game)), fact("Scène", b.scene), fact("Endroit (m)", b.place && metres(b.place)), fact("Endroit décrit", b.spot),
        fact("Démo", b.demo_title), fact("Appareil", b.device)),
      h("p", { class: "muted small" }, `Signalé par ${b.ai ? "l'IA de " : ""}${b.who}${b.member ? "" : " (testeur, sans compte)"}, ${date(b.time)}.`),
      b.note && h("p", { class: "note lines" }, b.note),
      edits && h("div", { class: "row" }, h("button", { class: "small", onclick: note }, b.note ? "Changer la note" : "Ajouter une note"), h("button", { class: "small danger", onclick: remove }, "Supprimer"))),
    b.image && h("section", { class: "card" }, h("img", { class: "shot", src: `/v1${base}/bugs/${n}/image`, alt: "Capture du bug " + n })),
    h("p", { class: "muted small" }, "Dans SimpleEngine : menu Fichier, « Bugs signalés… », puis « Ouvrir ». L'éditeur montre cet endroit, dans cette version."),
  ];
}
