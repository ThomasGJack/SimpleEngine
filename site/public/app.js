// se.simplegames.fr — données en direct (lues dans /data/*.json, mis à jour par se_sync.py)
"use strict";

/* Langue de la page : <html lang="fr"> à la racine, <html lang="en"> sous /en/ */
const EN = document.documentElement.lang === "en";
const T = (fr, en) => (EN ? en : fr);
const LOC = EN ? "en-GB" : "fr-FR";
/** Champ traduit d'un objet de données : `titre_en` en anglais s'il existe, sinon `titre`. */
const tr = (o, k) => (o ? (EN && o[`${k}_en`]) || o[k] || "" : "");

const $ = (s, r = document) => r.querySelector(s);
const $$ = (s, r = document) => [...r.querySelectorAll(s)];

function el(tag, attrs = {}, ...enfants) {
  const n = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (k === "class") n.className = v;
    else if (k === "text") n.textContent = v;
    else n.setAttribute(k, v);
  }
  for (const e of enfants) if (e != null) n.append(e);
  return n;
}

async function lire(nom) {
  try {
    const r = await fetch(`/data/${nom}`, { cache: "no-cache" });
    if (!r.ok) return null;
    return await r.json();
  } catch { return null; }
}

const taille = (o) => o >= 1e9 ? `${(o / 1e9).toFixed(1)} ${T("Go", "GB")}` : o >= 1e6 ? `${Math.round(o / 1e6)} ${T("Mo", "MB")}` : `${Math.max(1, Math.round(o / 1e3))} ${T("Ko", "kB")}`;
const dateFr = (d) => d ? new Date(d).toLocaleDateString(LOC, { day: "numeric", month: "long", year: "numeric" }) : "";

/** Empreinte FNV-1a 32 bits (même calcul que site/i18n/roadmap_en.py). */
function empreinte(t) {
  let h = 0x811c9dc5;
  for (let i = 0; i < t.length; i++) { h ^= t.charCodeAt(i); h = Math.imul(h, 0x01000193) >>> 0; }
  return h.toString(16).padStart(8, "0");
}

/** Feuille de route en anglais : chaque texte n'est remplacé que si son original français
 *  est encore celui qui a été traduit ; sinon le français reste affiché, jamais un vide. */
function traduireRoadmap(r, en) {
  if (!r || !en) return r;
  const ok = (e, champ, fr) => e && e[champ] && Array.isArray(e[`h${champ}`]) && e[`h${champ}`].includes(empreinte(fr || ""));
  const vagues = (r.vagues || []).map((v) => {
    const m = /^\s*(\d+)\s*[—–-]/.exec(v.nom);
    const e = en.vagues && en.vagues[m ? m[1] : "encours"];
    return ok(e, "t", v.nom) ? { ...v, nom_en: m ? `${m[1]} — ${e.t}` : `en cours — ${e.t}` } : v;
  });
  const blocs = r.blocs.map((b) => {
    const eb = en.blocs && en.blocs[b.lettre];
    return {
      ...b,
      titre: ok(eb, "t", b.titre) ? eb.t : b.titre,
      phases: b.phases.map((p) => {
        const e = en.phases && en.phases[p.numero];
        return { ...p, titre: ok(e, "t", p.titre) ? e.t : p.titre, resume: p.resume && ok(e, "r", p.resume) ? e.r : p.resume };
      }),
    };
  });
  return { ...r, vagues, blocs };
}

/* Menu : bouton mobile et sous-menus (souris, clavier, toucher) */
function menu() {
  const b = $(".barre__menu"), nav = $("#nav");
  if (!nav) return;
  const titres = $$(".nav__titre", nav);
  const mobile = () => b && getComputedStyle(b).display !== "none";
  const fermer = (sauf) => titres.forEach((t) => { if (t !== sauf) t.setAttribute("aria-expanded", "false"); });
  const fermerTout = () => { fermer(); if (b) { nav.classList.remove("ouvert"); b.setAttribute("aria-expanded", "false"); } };
  if (b) b.addEventListener("click", () => {
    const ouvert = nav.classList.toggle("ouvert");
    b.setAttribute("aria-expanded", String(ouvert));
    if (!ouvert) fermer();
  });
  titres.forEach((t) => {
    const groupe = t.parentElement, sous = $(".sous-nav", groupe);
    const liens = () => $$("a:not([hidden])", sous);
    t.addEventListener("click", (e) => {
      // À la souris, le survol a déjà ouvert le menu : un clic le laisse ouvert.
      const ouvert = (e.pointerType === "mouse" && !mobile()) || t.getAttribute("aria-expanded") !== "true";
      fermer(t);
      t.setAttribute("aria-expanded", String(ouvert));
    });
    t.addEventListener("keydown", (e) => {
      if (e.key === "ArrowDown") { e.preventDefault(); fermer(t); t.setAttribute("aria-expanded", "true"); const l = liens(); if (l[0]) l[0].focus(); }
    });
    sous.addEventListener("keydown", (e) => {
      const l = liens(), i = l.indexOf(document.activeElement);
      if (e.key === "ArrowDown") { e.preventDefault(); l[(i + 1) % l.length].focus(); }
      else if (e.key === "ArrowUp") { e.preventDefault(); if (i <= 0) t.focus(); else l[i - 1].focus(); }
      else if (e.key === "Home") { e.preventDefault(); l[0].focus(); }
      else if (e.key === "End") { e.preventDefault(); l[l.length - 1].focus(); }
    });
    // Survol à la souris sur grand écran : ouvre sans clic, referme en sortant.
    groupe.addEventListener("pointerenter", (e) => { if (e.pointerType === "mouse" && !mobile()) { fermer(t); t.setAttribute("aria-expanded", "true"); } });
    groupe.addEventListener("pointerleave", (e) => { if (e.pointerType === "mouse" && !mobile()) t.setAttribute("aria-expanded", "false"); });
    groupe.addEventListener("focusout", (e) => { if (!mobile() && !groupe.contains(e.relatedTarget)) t.setAttribute("aria-expanded", "false"); });
  });
  document.addEventListener("keydown", (e) => {
    if (e.key !== "Escape") return;
    const ouvert = titres.find((t) => t.getAttribute("aria-expanded") === "true");
    if (ouvert) { ouvert.setAttribute("aria-expanded", "false"); ouvert.focus(); }
    else if (b && nav.classList.contains("ouvert")) { fermerTout(); b.focus(); }
  });
  document.addEventListener("click", (e) => { if (!nav.contains(e.target) && !(b && b.contains(e.target))) { fermer(); if (b && nav.classList.contains("ouvert")) fermerTout(); } });
  $$("a", nav).forEach((a) => a.addEventListener("click", fermerTout));
}

/* Galerie : agrandir une image */
function galerie() {
  const dlg = $("[data-visionneuse]");
  if (!dlg || typeof dlg.showModal !== "function") return;
  $$("[data-galerie] figure").forEach((f) => {
    $("button", f).addEventListener("click", () => {
      const img = $("img", f);
      $("img", dlg).src = img.src;
      $("img", dlg).alt = img.alt;
      $("p", dlg).innerHTML = $("figcaption", f).innerHTML;
      dlg.showModal();
    });
  });
  dlg.addEventListener("click", (e) => { if (e.target === dlg) dlg.close(); });
}

/* Section active dans le menu */
function suivi() {
  const liens = new Map($$("#nav a[href^='#']").map((a) => [a.getAttribute("href").slice(1), a]));
  if (!("IntersectionObserver" in window)) return;
  const obs = new IntersectionObserver((entrees) => {
    for (const e of entrees) {
      const a = liens.get(e.target.id);
      if (a) a.setAttribute("aria-current", String(e.isIntersecting));
    }
    $$("#nav .nav__groupe").forEach((g) => g.classList.toggle("nav__groupe--actif", !!$(".sous-nav a[aria-current='true']", g)));
  }, { rootMargin: "-45% 0px -50% 0px" });
  liens.forEach((_, id) => { const s = document.getElementById(id); if (s) obs.observe(s); });
}

/* Feuille de route */
/* Feuille de route : trois temps, domaines, horizon (données de ROADMAP.md via se_sync.py) */
const DOMAINES = [
  { id: "lumiere", nom: "Lumière et rendu", texte: "Éclairage, matériaux, ciel, ray tracing et styles graphiques.", nom_en: "Light and rendering", texte_en: "Lighting, materials, sky, ray tracing and visual styles.", img: "/media/photos/port-voilier-640.webp", lettres: ["E", "F", "G", "R", "RT", "AC", "AN"] },
  { id: "physique", nom: "Physique", texte: "Objets, contacts, destruction, fluides, chaleur et électricité.", nom_en: "Physics", texte_en: "Objects, contacts, destruction, fluids, heat and electricity.", img: "/media/clips/mur-materiaux.jpg", lettres: ["AB"] },
  { id: "vehicules", nom: "Véhicules", texte: "Voitures, motos, bateaux, avions et vaisseaux réalistes.", nom_en: "Vehicles", texte_en: "Realistic cars, motorcycles, boats, planes and spaceships.", img: "/media/clips/course-pluie.jpg", lettres: ["AM"] },
  { id: "monde", nom: "Mondes et terrains", texte: "Monde ouvert, terrain, génération procédurale et ressources.", nom_en: "Worlds and terrain", texte_en: "Open worlds, terrain, procedural generation and assets.", img: "/media/photos/decor-parking-640.webp", lettres: ["H", "T", "AG", "AO"] },
  { id: "personnages", nom: "Personnages", texte: "Créateur, animation, foules et corps crédibles.", nom_en: "Characters", texte_en: "Creator, animation, crowds and believable bodies.", img: "/img/perso_foule.jpg", lettres: ["I", "S", "AD"] },
  { id: "multijoueur", nom: "Multijoueur", texte: "Serveur autoritaire, milliers de joueurs, connexions difficiles.", nom_en: "Multiplayer", texte_en: "Authoritative server, thousands of players, poor connections.", img: "/img/reseau_shards.jpg", lettres: ["B", "J", "K", "AJ"] },
  { id: "ia", nom: "IA", texte: "L'IA qui construit le jeu, et les PNJ qui vivent dedans.", nom_en: "AI", texte_en: "The AI that builds the game, and the NPCs that live in it.", img: "/img/ia_pietons.jpg", lettres: ["L", "Q", "AI"] },
  { id: "editeur", nom: "Éditeur et création", texte: "Créer un jeu en le décrivant, outils, mods et premiers pas.", nom_en: "Editor and creation", texte_en: "Making a game by describing it, tools, mods and first steps.", img: "/media/photos/editeur-reflexion-ia-640.webp", lettres: ["D", "N", "Z", "P", "AL", "M", "C", "V", "AH"] },
  { id: "son", nom: "Son et interface", texte: "Mixage, son en relief, menus, texte et accessibilité.", nom_en: "Sound and interface", texte_en: "Mixing, spatial sound, menus, text and accessibility.", img: "/img/ui_maquette_hud.jpg", lettres: ["AE", "AK", "AF"] },
  { id: "plateformes", nom: "Plateformes", texte: "Windows, Linux, macOS, navigateur, VR, puis mobile.", nom_en: "Platforms", texte_en: "Windows, Linux, macOS, browser, VR, then mobile.", img: "/img/toile_3d_webgpu.jpg", lettres: ["O", "U"] },
  { id: "coeur", nom: "Cœur et performances", texte: "Stabilité, tick multicœur, très grands mondes, vitesse.", nom_en: "Core and performance", texte_en: "Stability, multicore tick, very large worlds, speed.", img: "/media/photos/rendu-foret-640.webp", lettres: ["A", "W", "X", "Y", "AA"] },
];

const numero = (p) => String(parseInt(p.numero, 10));
const nomEtape = (nom) => {
  const m = /^(\d+)\s*[—–-]\s*(.+)$/.exec(nom);
  if (m) return T(`étape ${m[1]} : ${m[2]}`, `stage ${m[1]}: ${m[2]}`);
  return nom.replace(/^en cours\s*[—–-]\s*/i, "").replace(/^./, (c) => c.toLowerCase());
};

function domaines(r) {
  const parLettre = new Map();
  DOMAINES.forEach((d) => d.lettres.forEach((l) => parLettre.set(l, d)));
  const liste = DOMAINES.map((d) => ({ ...d, phases: [] }));
  const parId = new Map(liste.map((d) => [d.id, d]));
  for (const b of r.blocs) {
    if (b.horizon) continue;
    const d = parId.get((parLettre.get(b.lettre) || DOMAINES[DOMAINES.length - 1]).id);
    for (const p of b.phases) d.phases.push({ ...p, bloc: b.titre, domaine: d });
  }
  return liste.filter((d) => d.phases.length);
}

function carteTemps(p, etat) {
  return el("article", { class: `temps__carte temps__carte--${etat}` },
    el("div", { class: "temps__img" }, el("img", { src: p.domaine.img, alt: "", loading: "lazy", width: "640", height: "360" })),
    el("div", { class: "temps__corps" },
      el("p", { class: "temps__domaine", text: tr(p.domaine, "nom") }),
      el("h4", { text: p.titre }),
      el("span", { class: "temps__num", text: `Phase ${p.numero}` })));
}

function roadmap(r, en) {
  const zone = $("[data-blocs]");
  if (!r || !r.blocs) { zone.innerHTML = ""; zone.append(el("p", { class: "chargement" }, T("Feuille de route momentanément indisponible. ", "The roadmap is temporarily unavailable. "), el("a", { href: "https://github.com/ThomasGJack/SimpleEngine/blob/main/ROADMAP.md" }, T("Consulter ROADMAP.md sur GitHub", "Read ROADMAP.md on GitHub")), ".")); return; }
  if (EN) r = traduireRoadmap(r, en);
  const pct = Math.round((100 * r.faites) / r.total);
  $("[data-progres-chiffre]").textContent = `${r.faites} / ${r.total}`;
  $("[data-progres-libelle]").textContent = T(`phases terminées (${pct} %)`, `phases completed (${pct}%)`);
  const barre = $(".progres__barre");
  barre.setAttribute("aria-valuenow", String(pct));
  requestAnimationFrame(() => { $("span", barre).style.width = `${pct}%`; });
  if (r.lu_le) $("[data-progres-maj]").textContent = `${T("Lu sur GitHub le", "Read from GitHub on")} ${new Date(r.lu_le).toLocaleString(LOC, { dateStyle: "long", timeStyle: "short" })}.`;
  $$("[data-phases-faites]").forEach((n) => { n.textContent = String(r.faites); });

  const doms = domaines(r);
  const toutes = new Map();
  doms.forEach((d) => d.phases.forEach((p) => toutes.set(numero(p), p)));
  zone.innerHTML = "";

  // 1. Trois temps : déjà là, en ce moment, ensuite
  const vagues = (r.vagues || []).filter((v) => !/feuille de route/i.test(v.nom))
    .map((v) => ({ ...v, phases: v.phases.map((n) => toutes.get(String(parseInt(n, 10)))).filter(Boolean) }))
    .filter((v) => v.phases.length);
  const ouvertes = vagues.filter((v) => v.phases.some((p) => !p.fait));
  const maintenant = ouvertes[0], ensuite = ouvertes[1];
  const recentes = [...toutes.values()].filter((p) => p.fait).sort((a, b) => cle(b) - cle(a));
  const dejaLa = [];
  const vus = new Set();
  for (const p of recentes) { if (vus.has(p.domaine.id)) continue; vus.add(p.domaine.id); dejaLa.push(p); if (dejaLa.length === 6) break; }
  const colonne = (titre, sous, phases, etat, reste) => {
    const grille = el("div", { class: "temps__grille" });
    phases.forEach((p) => grille.append(carteTemps(p, etat)));
    return el("div", { class: `temps temps--${etat}` },
      el("div", { class: "temps__tete" }, el("span", { class: "temps__pastille" }), el("h3", { text: titre }), el("p", { class: "petit", text: sous })),
      grille, reste > 0 ? el("p", { class: "temps__reste petit", text: T(`et ${reste} autre${reste > 1 ? "s" : ""} phase${reste > 1 ? "s" : ""} dans cette étape.`, `and ${reste} more phase${reste > 1 ? "s" : ""} in this stage.`) }) : null);
  };
  const tempsZone = el("div", { class: "trois-temps" });
  if (dejaLa.length) tempsZone.append(colonne(T("Déjà là", "Already here"), T("Les dernières avancées livrées, testées et mesurées.", "The latest progress, delivered, tested and measured."), dejaLa, "fait", 0));
  if (maintenant) {
    const a = maintenant.phases.filter((p) => !p.fait);
    const nom = nomEtape(tr(maintenant, "nom")), faites = maintenant.phases.length - a.length;
    tempsZone.append(colonne(T("En ce moment", "Right now"), T(`En chantier : ${nom}. ${faites} sur ${maintenant.phases.length} déjà livrées.`, `In the works: ${nom}. ${faites} of ${maintenant.phases.length} already delivered.`), a.slice(0, 6), "encours", a.length - 6));
  }
  if (ensuite) {
    const a = ensuite.phases.filter((p) => !p.fait);
    tempsZone.append(colonne(T("Ensuite", "Next"), T(`Puis ${nomEtape(tr(ensuite, "nom"))}.`, `Then ${nomEtape(tr(ensuite, "nom"))}.`), a.slice(0, 6), "ensuite", a.length - 6));
  }
  if (tempsZone.children.length) zone.append(tempsZone);

  // 2. Domaines : progression, détail au clic, recherche
  const fiche = $("[data-fiche]");
  const ouvrir = (d, focus) => {
    if (!fiche || typeof fiche.showModal !== "function") return;
    $("[data-fiche-titre]", fiche).textContent = tr(d, "nom");
    const faites = d.phases.filter((p) => p.fait).length;
    $("[data-fiche-compte]", fiche).textContent = T(`${faites} phases livrées sur ${d.phases.length}`, `${faites} of ${d.phases.length} phases delivered`);
    $("[data-fiche-img]", fiche).src = d.img;
    const liste = $("[data-fiche-liste]", fiche);
    const remplir = (filtre) => {
      liste.innerHTML = "";
      const ordre = [...d.phases].sort((a, b) => (a.fait - b.fait) || (cle(a) - cle(b)));
      for (const p of ordre) {
        if (filtre === "fait" && !p.fait) continue;
        if (filtre === "avenir" && p.fait) continue;
        const li = el("li", { class: p.fait ? "fait" : "", id: `phase-${numero(p)}` },
          el("span", { class: "fiche__etat", text: p.fait ? T("Livré", "Delivered") : T("À venir", "Coming") }),
          el("div", {}, el("b", { text: p.titre }), p.resume ? el("small", { text: p.resume.replace(/^./, (c) => c.toUpperCase()) }) : null, el("span", { class: "fiche__num", text: `Phase ${p.numero} · ${p.bloc}` })));
        liste.append(li);
      }
    };
    $$("[data-filtre]", fiche).forEach((b) => {
      b.setAttribute("aria-pressed", String(b.dataset.filtre === "tout"));
      b.onclick = () => { $$("[data-filtre]", fiche).forEach((x) => x.setAttribute("aria-pressed", String(x === b))); remplir(b.dataset.filtre); };
    });
    remplir("tout");
    fiche.showModal();
    if (focus) { const n = document.getElementById(`phase-${focus}`); if (n) { n.classList.add("cible"); n.scrollIntoView({ block: "center" }); } }
  };
  if (fiche && !fiche.dataset.pret) { fiche.dataset.pret = "1"; fiche.addEventListener("click", (e) => { if (e.target === fiche) fiche.close(); }); }

  const grille = el("div", { class: "domaines" });
  for (const d of doms) {
    const faites = d.phases.filter((p) => p.fait).length, total = d.phases.length, k = Math.round((100 * faites) / total);
    const prochaine = d.phases.filter((p) => !p.fait).sort((a, b) => cle(a) - cle(b))[0];
    const jauge = el("span", { class: "domaine__jauge" }, el("span"));
    jauge.firstChild.style.width = `${k}%`;
    const bouton = el("button", { type: "button", class: `domaine${faites === total ? " domaine--fini" : ""}` },
      el("span", { class: "domaine__img" }, el("img", { src: d.img, alt: "", loading: "lazy", width: "640", height: "360" })),
      el("span", { class: "domaine__corps" },
        el("span", { class: "domaine__nom", text: tr(d, "nom") }),
        el("span", { class: "domaine__texte", text: tr(d, "texte") }),
        jauge,
        el("span", { class: "domaine__compte" }, el("b", { text: `${faites} / ${total}` }), prochaine ? T(` · ensuite : ${prochaine.titre}`, ` · next: ${prochaine.titre}`) : T(" · tout est livré", " · all delivered"))));
    bouton.addEventListener("click", () => ouvrir(d));
    grille.append(bouton);
  }
  const recherche = el("input", { type: "search", class: "fdr__recherche", placeholder: T("Chercher une phase : pluie, VR, bateau, 140…", "Search a phase: rain, VR, boat, 140…"), "aria-label": T("Chercher une phase", "Search a phase") });
  const resultats = el("ul", { class: "fdr__resultats", "aria-live": "polite" });
  recherche.addEventListener("input", () => {
    const q = recherche.value.trim().toLowerCase().normalize("NFD").replace(/[\u0300-\u036f]/g, "");
    resultats.innerHTML = "";
    if (q.length < 2) return;
    const trouve = [...toutes.values()].filter((p) => `${p.numero} ${p.titre} ${p.resume} ${tr(p.domaine, "nom")}`.toLowerCase().normalize("NFD").replace(/[\u0300-\u036f]/g, "").includes(q)).slice(0, 12);
    if (!trouve.length) { resultats.append(el("li", { class: "petit", text: T("Aucune phase ne correspond.", "No phase matches.") })); return; }
    for (const p of trouve) {
      const b = el("button", { type: "button" }, el("span", { class: `fiche__etat${p.fait ? "" : " fiche__etat--avenir"}`, text: p.fait ? T("Livré", "Delivered") : T("À venir", "Coming") }), el("b", { text: p.titre }), el("small", { text: ` ${tr(p.domaine, "nom")} · phase ${p.numero}` }));
      b.addEventListener("click", () => ouvrir(p.domaine, numero(p)));
      resultats.append(el("li", {}, b));
    }
  });
  zone.append(el("div", { class: "fdr__domaines" },
    el("div", { class: "fdr__barre" }, el("div", {}, el("h3", { text: T("Par domaine", "By area") }), el("p", { class: "petit", text: T("Touchez un domaine pour voir chaque étape, livrée ou à venir.", "Tap an area to see every phase, delivered or coming.") })), recherche),
    resultats, grille));

  // 3. Horizon : feuille de route 3, commencée le 25 décembre 2026.
  // Phases en cours (vague A et phase 180, voir « Ordre conseillé » dans ROADMAP.md) : à tenir à jour.
  const horizon = r.blocs.filter((b) => b.horizon && b.phases.length);
  if (horizon.length) {
    const ul = el("ul", { class: "horizon__liste" });
    const enCours = new Set(["192", "218", "184", "179", "180"]);
    const liste = horizon.flatMap((b) => b.phases);
    const rang = (p) => (enCours.has(numero(p)) && !p.fait ? 0 : 1);
    [...liste].sort((a, b) => rang(a) - rang(b)).forEach((p) => ul.append(el("li", {},
      rang(p) === 0 ? el("span", { class: "fdr3__etat", text: T("en cours", "in progress") }) : null, " ", el("b", { text: p.titre }),
      p.resume ? el("small", { text: p.resume.replace(/^./, (c) => c.toUpperCase()) }) : null)));
    zone.append(el("div", { class: "horizon" },
      el("p", { class: "surtitre", text: T("À l'horizon", "On the horizon") }),
      el("h3", { text: horizon.map((b) => b.titre).join(" · ") }),
      el("p", { class: "petit", text: T("Feuille de route 3, commencée le 25 décembre 2026. Les phases en cours sont en tête ; rien n'est encore livré.", "Roadmap 3, started on December 25, 2026. Phases in progress come first; nothing is delivered yet.") }), ul));
  }

  // État des technologies maison
  $$("[data-maison] article[data-phase]").forEach((a) => {
    const p = toutes.get(a.dataset.phase);
    if (!p) return;
    a.dataset.etat = p.fait ? "fait" : "encours";
    a.dataset.etatLibelle = p.fait ? T("livrée", "delivered") : T("en chantier", "in the works");
  });
}
const cle = (p) => parseInt(p.numero, 10) + (/bis/.test(p.numero) ? 0.5 : 0);

/* Téléchargements */
function choisirPrincipal(fichiers) {
  const ua = navigator.userAgent;
  const linux = /Linux/i.test(ua) && !/Android/i.test(ua);
  const cles = linux
    ? [/Setup.*linux/i, /linux.*\.zip$/i]
    : [/Setup.*windows.*\.exe$/i, /windows.*\.zip$/i];
  return cles.map((c) => fichiers.find((f) => c.test(f.nom))).filter(Boolean);
}

function libelle(nom) {
  if (/Setup.*\.exe$/i.test(nom)) return [T("Installeur Windows", "Windows installer"), T("recommandé", "recommended")];
  if (/Setup.*linux/i.test(nom)) return [T("Installeur Linux", "Linux installer"), T("recommandé", "recommended")];
  if (/windows.*\.zip$/i.test(nom)) return [T("Version portable Windows", "Portable Windows version"), ".zip"];
  if (/linux.*\.zip$/i.test(nom)) return [T("Version portable Linux", "Portable Linux version"), ".zip"];
  if (/sources\.zip$/i.test(nom)) return [T("Code source de la version", "Source code of this version"), ".zip"];
  if (/SHA256SUMS/i.test(nom)) return [T("Empreintes SHA-256", "SHA-256 checksums"), ".txt"];
  return [nom, ""];
}

function telechargements(rel) {
  const liste = rel && rel.donnees;
  if (!liste || !liste.length) return;
  const derniere = liste[0];
  $("[data-dl-titre]").textContent = derniere.nom;
  const badge = $("[data-dl-badge]");
  badge.textContent = derniere.prerelease ? T("préversion", "pre-release") : T("dernière version", "latest version");
  badge.hidden = false;
  $("[data-dl-date]").textContent = `${T("Publiée le", "Released on")} ${dateFr(derniere.date)} · `;
  $("[data-dl-date]").append(el("a", { href: derniere.url, rel: "noopener", text: T("notes de version", "release notes") }));

  const boutons = $("[data-dl-boutons]");
  boutons.innerHTML = "";
  const principaux = choisirPrincipal(derniere.fichiers);
  principaux.forEach((f, i) => {
    const [nom, info] = libelle(f.nom);
    boutons.append(el("a", { class: `bouton${i === 0 ? " bouton--plein" : ""}`, href: f.url, rel: "noopener" },
      el("span", { text: `${nom}` }), el("small", { text: `${info ? info + " · " : ""}${taille(f.taille)}` })));
  });
  if (!principaux.length) boutons.append(el("a", { class: "bouton bouton--plein", href: derniere.url, rel: "noopener", text: T("Voir la version sur GitHub", "See this version on GitHub") }));

  const autres = $("[data-dl-autres]");
  const ul = $("ul", autres);
  derniere.fichiers.forEach((f) => {
    const [nom] = libelle(f.nom);
    ul.append(el("li", {}, el("a", { href: f.url, rel: "noopener", text: nom === f.nom ? f.nom : `${nom} (${f.nom})` }), el("span", { text: taille(f.taille) })));
  });
  autres.hidden = !derniere.fichiers.length;

  const hist = $("[data-dl-historique]");
  hist.innerHTML = "";
  const anciennes = liste.slice(1, 8);
  if (!anciennes.length) hist.append(el("li", { class: "petit", text: T("Aucune version antérieure.", "No earlier version.") }));
  anciennes.forEach((r) => hist.append(el("li", {}, el("a", { href: r.url, rel: "noopener", text: r.nom }), el("span", { class: "petit", text: dateFr(r.date) }))));

  const hero = $("[data-version-hero]");
  if (hero) hero.textContent = T(`Version ${derniere.tag} du ${dateFr(derniere.date)} · Windows et Linux · licence GPL v3 avec exception jeux`, `Version ${derniere.tag}, ${dateFr(derniere.date)} · Windows and Linux · GPL v3 license with a games exception`);
  if (principaux[0]) {
    const b = $("[data-bouton-dl]");
    b.textContent = `${T("Télécharger", "Download")} ${derniere.tag}`;
  }
}

function depot(d) {
  const x = d && d.donnees;
  if (!x) return;
  $$("[data-etoiles]").forEach((n) => { n.textContent = `★ ${x.etoiles}`; n.hidden = false; });
  const c = $("[data-depot-chiffres]");
  if (c) c.textContent = T(`★ ${x.etoiles} étoiles · ${x.forks} forks`, `★ ${x.etoiles} stars · ${x.forks} forks`);
}


/* ===== Refonte : mouvement (désactivé si le visiteur réduit les animations) ===== */
const calme = window.matchMedia("(prefers-reduced-motion: reduce)").matches;

function apparitions() {
  if (calme || !("IntersectionObserver" in window)) return;
  document.documentElement.classList.add("anim");
  const cibles = ".section__tete, .grille > *, .galerie figure, .maison article, .archi, .regles, .tableau-bord > *, .progres, .dl > *, .wiki__groupe, .licence li, .clip, .demo, .temps__carte, .domaine, .horizon, .mesure";
  const obs = new IntersectionObserver((entrees) => {
    for (const e of entrees) if (e.isIntersecting) { e.target.classList.add("visible"); obs.unobserve(e.target); }
  }, { rootMargin: "0px 0px -8% 0px", threshold: 0.08 });
  const suivre = (racine = document) => $$(cibles, racine).forEach((n) => {
    if (n.classList.contains("revele")) return;
    const freres = n.parentElement ? [...n.parentElement.children] : [];
    n.style.setProperty("--delai", `${Math.min(freres.indexOf(n), 8) * 0.06}s`);
    n.classList.add("revele");
    obs.observe(n);
  });
  suivre();
  return suivre;
}

function compteurs() {
  const n = $$("[data-compteur]");
  if (calme || !n.length || !("IntersectionObserver" in window)) return;
  const obs = new IntersectionObserver((entrees) => {
    for (const e of entrees) {
      if (!e.isIntersecting) continue;
      obs.unobserve(e.target);
      const el = e.target, fin = Number(el.dataset.compteur), suffixe = el.dataset.suffixe || "", t0 = performance.now();
      const pas = (t) => {
        const k = Math.min(1, (t - t0) / 1400), v = Math.round(fin * (1 - Math.pow(1 - k, 3)));
        el.textContent = `${v.toLocaleString(LOC).replace(/[\u202f,]/g, "")}${k === 1 ? suffixe : ""}`;
        if (k < 1) requestAnimationFrame(pas);
      };
      requestAnimationFrame(pas);
    }
  }, { threshold: 0.6 });
  n.forEach((x) => obs.observe(x));
}

function halos() {
  if (calme || !window.matchMedia("(hover: hover)").matches) return;
  document.addEventListener("pointermove", (e) => {
    const c = e.target.closest && e.target.closest(".carte, .maison article, .wiki__groupe");
    if (!c) return;
    const r = c.getBoundingClientRect();
    c.style.setProperty("--mx", `${e.clientX - r.left}px`);
    c.style.setProperty("--my", `${e.clientY - r.top}px`);
  }, { passive: true });
}

function barre() {
  const b = $(".barre");
  if (!b) return;
  const maj = () => b.classList.toggle("defile", window.scrollY > 12);
  maj();
  window.addEventListener("scroll", maj, { passive: true });
}

function videoHero() {
  const v = $("[data-video-hero]");
  if (!v) return;
  if (calme) { v.removeAttribute("autoplay"); v.pause(); return; }
  if (!("IntersectionObserver" in window)) return;
  new IntersectionObserver(([e]) => { if (e.isIntersecting) v.play().catch(() => {}); else v.pause(); }, { threshold: 0.25 }).observe(v);
}

/* Performances mesurées (public/perfs.json) : la section reste cachée sans vraies mesures */
const nombreFr = (v, dec) => v.toLocaleString(LOC, { minimumFractionDigits: dec, maximumFractionDigits: dec });
function perfs(p) {
  const zone = $("[data-perfs]");
  const liste = p && Array.isArray(p.mesures) ? p.mesures.filter((m) => m && typeof m.valeur === "number" && m.titre) : [];
  if (!zone || !liste.length) return;
  const machines = new Map((p.machines || []).map((m) => [m.id, m]));
  const cartes = [];
  for (const m of liste) {
    const dec = Number.isInteger(m.decimales) ? m.decimales : (Number.isInteger(m.valeur) ? 0 : 1);
    const mach = machines.get(m.machine);
    const unite = tr(m, "unite") ? ` ${tr(m, "unite")}` : "";
    let gain = null;
    if (typeof m.avant === "number" && m.avant > 0 && m.valeur > 0) {
      const r = m.sens === "bas" ? m.avant / m.valeur : m.valeur / m.avant;
      if (r >= 1.05) gain = tr(m, "gain") || `×${nombreFr(r, r < 10 ? 1 : 0)}${m.sens === "bas" ? T(" plus rapide", " faster") : ""}`;
    }
    const chiffre = el("strong", { class: "mesure__chiffre", "data-valeur": String(m.valeur), "data-decimales": String(dec) }, nombreFr(calme ? m.valeur : 0, dec));
    const reglage = tr(m, "reglage") || tr(mach, "reglage");
    const carte = el("article", { class: "mesure", "data-machine": m.machine || "" },
      el("p", { class: "mesure__titre", text: tr(m, "titre") }),
      el("div", { class: "mesure__valeur" }, chiffre, unite ? el("span", { class: "mesure__unite", text: tr(m, "unite") }) : null),
      typeof m.avant === "number"
        ? el("p", { class: "mesure__avant" }, el("span", { text: `${T("Avant :", "Before:")} ${nombreFr(m.avant, dec)}${unite}` }), gain ? el("b", { text: gain }) : null)
        : null,
      tr(m, "phrase") ? el("p", { class: "mesure__phrase", text: tr(m, "phrase") }) : null,
      el("p", { class: "mesure__machine" },
        el("span", { class: "mesure__puce", text: mach ? tr(mach, "nom") : (m.machine || "") }),
        reglage ? el("span", { text: reglage }) : null,
        tr(m, "techno") ? el("span", { text: tr(m, "techno") }) : null));
    cartes.push(carte);
    zone.append(carte);
  }
  const filtres = $("[data-perfs-filtres]");
  const ids = [...new Set(liste.map((m) => m.machine).filter(Boolean))];
  if (filtres && ids.length > 1) {
    const boutons = [["", T("Toutes", "All")], ...ids.map((id) => [id, tr(machines.get(id), "nom") || id])].map(([id, nom]) => {
      const b = el("button", { type: "button", "aria-pressed": String(id === ""), text: nom });
      b.addEventListener("click", () => {
        boutons.forEach((x) => x.setAttribute("aria-pressed", String(x === b)));
        cartes.forEach((c) => { c.hidden = id !== "" && c.dataset.machine !== id; });
      });
      return b;
    });
    filtres.append(...boutons);
  }
  const pied = [];
  for (const m of machines.values()) pied.push(`${tr(m, "nom")}${T(" : ", ": ")}${tr(m, "detail")}${tr(m, "reglage") ? `, ${tr(m, "reglage")}` : ""}`);
  const jour = (x) => new Date(x).toLocaleDateString(LOC, { dateStyle: "long" });
  if (p.mesure_du && p.mesure_le && p.mesure_du !== p.mesure_le) pied.push(`${T("Mesuré du", "Measured from")} ${jour(p.mesure_du)} ${T("au", "to")} ${jour(p.mesure_le)}`);
  else if (p.mesure_le) pied.push(`${T("Mesuré le", "Measured on")} ${jour(p.mesure_le)}`);
  $("[data-perfs-pied]").textContent = pied.join(" · ");
  $("[data-section-perfs]").hidden = false;
  $$("[data-nav-perfs]").forEach((a) => { a.hidden = false; });
  const ancien = $(".perfs#performances");
  if (ancien) ancien.hidden = true;
  if (calme || !("IntersectionObserver" in window)) {
    $$(".mesure__chiffre", zone).forEach((n) => { n.textContent = nombreFr(+n.dataset.valeur, +n.dataset.decimales); });
    return;
  }
  const obs = new IntersectionObserver((entrees) => {
    for (const e of entrees) {
      if (!e.isIntersecting) continue;
      obs.unobserve(e.target);
      const n = e.target, fin = +n.dataset.valeur, dec = +n.dataset.decimales, t0 = performance.now(), duree = 1100;
      const pas = (t) => {
        const k = Math.min(1, (t - t0) / duree);
        n.textContent = nombreFr(k < 1 ? fin * (1 - Math.pow(1 - k, 3)) : fin, dec);
        if (k < 1) requestAnimationFrame(pas);
      };
      requestAnimationFrame(pas);
    }
  }, { threshold: 0.4 });
  $$(".mesure__chiffre", zone).forEach((n) => obs.observe(n));
}

/* Clips et démos (public/medias.json) : rien n'est affiché tant que la liste est vide */
function medias(m, suivre) {
  if (!m) return;
  const clips = (m.clips || []).filter((c) => c && c.fichier);
  if (clips.length && $("[data-clips]")) {
    const zone = $("[data-clips]");
    const obs = "IntersectionObserver" in window ? new IntersectionObserver((entrees) => {
      for (const e of entrees) {
        const v = e.target;
        if (e.isIntersecting) {
          if (!v.src) { v.src = v.dataset.src; v.load(); }
          if (!calme) v.play().catch(() => {});
        } else if (v.src) v.pause();
      }
    }, { rootMargin: "200px 0px", threshold: 0.2 }) : null;
    for (const c of clips) {
      const v = el("video", { muted: "", loop: "", playsinline: "", preload: "none", "aria-label": tr(c, "titre") || T("Clip du moteur", "Engine clip") });
      v.muted = true;
      if (c.affiche) v.poster = c.affiche;
      const controles = calme || !obs;
      if (controles) { v.controls = true; v.preload = c.affiche ? "none" : "metadata"; v.src = c.fichier; } else { v.dataset.src = c.fichier; obs.observe(v); }
      zone.append(el("figure", { class: `clip${c.vertical ? " clip--vertical" : ""}${controles ? " clip--controles" : ""}` }, v,
        el("figcaption", {}, tr(c, "titre") ? el("b", { text: tr(c, "titre") }) : null, tr(c, "legende") || null)));
    }
    $("[data-section-clips]").hidden = false;
    $$("[data-nav-clips]").forEach((a) => { a.hidden = false; });
  }
  const demos = (m.demos || []).filter((d) => d && d.url);
  if (demos.length && $("[data-demos]")) {
    const zone = $("[data-demos]");
    for (const d of demos) {
      zone.append(el("a", { class: "demo", href: EN ? `${d.url}${d.url.includes("?") ? "&" : "?"}lang=en` : d.url, rel: "noopener" },
        d.image ? el("img", { src: d.image, alt: "", loading: "lazy", width: "640", height: "360" }) : null,
        el("div", { class: "demo__corps" }, el("h3", { text: tr(d, "titre") || T("Démo", "Demo") }), tr(d, "texte") ? el("p", { text: tr(d, "texte") }) : null,
          el("span", { class: "demo__jouer", text: T("Lancer dans le navigateur →", "Play in your browser →") }))));
    }
    $("[data-section-demos]").hidden = false;
    $$("[data-nav-demos]").forEach((a) => { a.hidden = false; });
  }
  if (suivre) suivre();
}

document.addEventListener("DOMContentLoaded", async () => {
  menu();
  galerie();
  suivi();
  barre();
  halos();
  const suivre = apparitions();
  if (!$("[data-blocs]")) { depot(await lire("depot.json")); return; } // page secondaire (Aider)
  compteurs();
  videoHero();
  const lirePublic = async (nom) => { try { const r = await fetch(`/${nom}`, { cache: "no-cache" }); return r.ok ? await r.json() : null; } catch { return null; } };
  const [r, rel, d, m, pf, en] = await Promise.all([lire("roadmap.json"), lire("releases.json"), lire("depot.json"), lirePublic("medias.json"), lirePublic("perfs.json"), EN ? lirePublic("roadmap-en.json") : null]);
  roadmap(r, en);
  telechargements(rel);
  depot(d);
  medias(m, suivre);
  perfs(pf);
  if (suivre) suivre();
});
