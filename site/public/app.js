// se.simplegames.fr — données en direct (lues dans /data/*.json, mis à jour par se_sync.py)
"use strict";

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

const taille = (o) => o >= 1e9 ? `${(o / 1e9).toFixed(1)} Go` : o >= 1e6 ? `${Math.round(o / 1e6)} Mo` : `${Math.max(1, Math.round(o / 1e3))} Ko`;
const dateFr = (d) => d ? new Date(d).toLocaleDateString("fr-FR", { day: "numeric", month: "long", year: "numeric" }) : "";

/* Menu mobile */
function menu() {
  const b = $(".barre__menu"), nav = $("#nav");
  if (!b) return;
  b.addEventListener("click", () => {
    const ouvert = nav.classList.toggle("ouvert");
    b.setAttribute("aria-expanded", String(ouvert));
  });
  $$("a", nav).forEach((a) => a.addEventListener("click", () => { nav.classList.remove("ouvert"); b.setAttribute("aria-expanded", "false"); }));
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
  }, { rootMargin: "-45% 0px -50% 0px" });
  liens.forEach((_, id) => { const s = document.getElementById(id); if (s) obs.observe(s); });
}

/* Feuille de route */
/* Feuille de route : trois temps, domaines, horizon (données de ROADMAP.md via se_sync.py) */
const DOMAINES = [
  { id: "lumiere", nom: "Lumière et rendu", texte: "Éclairage, matériaux, ciel, ray tracing et styles graphiques.", img: "/media/photos/port-voilier-640.webp", lettres: ["E", "F", "G", "R", "RT", "AC", "AN"] },
  { id: "physique", nom: "Physique", texte: "Objets, contacts, destruction, fluides, chaleur et électricité.", img: "/media/clips/mur-materiaux.jpg", lettres: ["AB"] },
  { id: "vehicules", nom: "Véhicules", texte: "Voitures, motos, bateaux, avions et vaisseaux réalistes.", img: "/media/clips/course-pluie.jpg", lettres: ["AM"] },
  { id: "monde", nom: "Mondes et terrains", texte: "Monde ouvert, terrain, génération procédurale et ressources.", img: "/media/photos/decor-parking-640.webp", lettres: ["H", "T", "AG"] },
  { id: "personnages", nom: "Personnages", texte: "Créateur, animation, foules et corps crédibles.", img: "/img/perso_foule.jpg", lettres: ["I", "S", "AD"] },
  { id: "multijoueur", nom: "Multijoueur", texte: "Serveur autoritaire, milliers de joueurs, connexions difficiles.", img: "/img/reseau_shards.jpg", lettres: ["B", "J", "K", "AJ"] },
  { id: "ia", nom: "IA", texte: "L'IA qui construit le jeu, et les PNJ qui vivent dedans.", img: "/img/ia_pietons.jpg", lettres: ["L", "Q", "AI"] },
  { id: "editeur", nom: "Éditeur et création", texte: "Créer un jeu en le décrivant, outils, mods et premiers pas.", img: "/media/photos/editeur-reflexion-ia-640.webp", lettres: ["D", "N", "Z", "P", "AL", "M", "C", "V", "AH"] },
  { id: "son", nom: "Son et interface", texte: "Mixage, son en relief, menus, texte et accessibilité.", img: "/img/ui_maquette_hud.jpg", lettres: ["AE", "AK", "AF"] },
  { id: "plateformes", nom: "Plateformes", texte: "Windows, Linux, macOS, navigateur, VR, puis mobile.", img: "/img/toile_3d_webgpu.jpg", lettres: ["O", "U"] },
  { id: "coeur", nom: "Cœur et performances", texte: "Stabilité, tick multicœur, très grands mondes, vitesse.", img: "/media/photos/rendu-foret-640.webp", lettres: ["A", "W", "X", "Y", "AA"] },
];

const numero = (p) => String(parseInt(p.numero, 10));
const nomEtape = (nom) => {
  const m = /^(\d+)\s*[—–-]\s*(.+)$/.exec(nom);
  if (m) return `étape ${m[1]} : ${m[2]}`;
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
      el("p", { class: "temps__domaine", text: p.domaine.nom }),
      el("h4", { text: p.titre }),
      el("span", { class: "temps__num", text: `Phase ${p.numero}` })));
}

function roadmap(r) {
  const zone = $("[data-blocs]");
  if (!r || !r.blocs) { zone.innerHTML = ""; zone.append(el("p", { class: "chargement" }, "Feuille de route momentanément indisponible. ", el("a", { href: "https://github.com/ThomasGJack/SimpleEngine/blob/main/ROADMAP.md" }, "Consulter ROADMAP.md sur GitHub"), ".")); return; }
  const pct = Math.round((100 * r.faites) / r.total);
  $("[data-progres-chiffre]").textContent = `${r.faites} / ${r.total}`;
  $("[data-progres-libelle]").textContent = `phases terminées (${pct} %)`;
  const barre = $(".progres__barre");
  barre.setAttribute("aria-valuenow", String(pct));
  requestAnimationFrame(() => { $("span", barre).style.width = `${pct}%`; });
  if (r.lu_le) $("[data-progres-maj]").textContent = `Lu sur GitHub le ${new Date(r.lu_le).toLocaleString("fr-FR", { dateStyle: "long", timeStyle: "short" })}.`;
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
      grille, reste > 0 ? el("p", { class: "temps__reste petit", text: `et ${reste} autre${reste > 1 ? "s" : ""} phase${reste > 1 ? "s" : ""} dans cette étape.` }) : null);
  };
  const tempsZone = el("div", { class: "trois-temps" });
  if (dejaLa.length) tempsZone.append(colonne("Déjà là", "Les dernières avancées livrées, testées et mesurées.", dejaLa, "fait", 0));
  if (maintenant) {
    const a = maintenant.phases.filter((p) => !p.fait);
    tempsZone.append(colonne("En ce moment", `En chantier : ${nomEtape(maintenant.nom)}. ${maintenant.phases.length - a.length} sur ${maintenant.phases.length} déjà livrées.`, a.slice(0, 6), "encours", a.length - 6));
  }
  if (ensuite) {
    const a = ensuite.phases.filter((p) => !p.fait);
    tempsZone.append(colonne("Ensuite", `Puis ${nomEtape(ensuite.nom)}.`, a.slice(0, 6), "ensuite", a.length - 6));
  }
  if (tempsZone.children.length) zone.append(tempsZone);

  // 2. Domaines : progression, détail au clic, recherche
  const fiche = $("[data-fiche]");
  const ouvrir = (d, focus) => {
    if (!fiche || typeof fiche.showModal !== "function") return;
    $("[data-fiche-titre]", fiche).textContent = d.nom;
    const faites = d.phases.filter((p) => p.fait).length;
    $("[data-fiche-compte]", fiche).textContent = `${faites} phases livrées sur ${d.phases.length}`;
    $("[data-fiche-img]", fiche).src = d.img;
    const liste = $("[data-fiche-liste]", fiche);
    const remplir = (filtre) => {
      liste.innerHTML = "";
      const ordre = [...d.phases].sort((a, b) => (a.fait - b.fait) || (cle(a) - cle(b)));
      for (const p of ordre) {
        if (filtre === "fait" && !p.fait) continue;
        if (filtre === "avenir" && p.fait) continue;
        const li = el("li", { class: p.fait ? "fait" : "", id: `phase-${numero(p)}` },
          el("span", { class: "fiche__etat", text: p.fait ? "Livré" : "À venir" }),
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
        el("span", { class: "domaine__nom", text: d.nom }),
        el("span", { class: "domaine__texte", text: d.texte }),
        jauge,
        el("span", { class: "domaine__compte" }, el("b", { text: `${faites} / ${total}` }), prochaine ? ` · ensuite : ${prochaine.titre}` : " · tout est livré")));
    bouton.addEventListener("click", () => ouvrir(d));
    grille.append(bouton);
  }
  const recherche = el("input", { type: "search", class: "fdr__recherche", placeholder: "Chercher une phase : pluie, VR, bateau, 140…", "aria-label": "Chercher une phase" });
  const resultats = el("ul", { class: "fdr__resultats", "aria-live": "polite" });
  recherche.addEventListener("input", () => {
    const q = recherche.value.trim().toLowerCase().normalize("NFD").replace(/[\u0300-\u036f]/g, "");
    resultats.innerHTML = "";
    if (q.length < 2) return;
    const trouve = [...toutes.values()].filter((p) => `${p.numero} ${p.titre} ${p.resume} ${p.domaine.nom}`.toLowerCase().normalize("NFD").replace(/[\u0300-\u036f]/g, "").includes(q)).slice(0, 12);
    if (!trouve.length) { resultats.append(el("li", { class: "petit", text: "Aucune phase ne correspond." })); return; }
    for (const p of trouve) {
      const b = el("button", { type: "button" }, el("span", { class: `fiche__etat${p.fait ? "" : " fiche__etat--avenir"}`, text: p.fait ? "Livré" : "À venir" }), el("b", { text: p.titre }), el("small", { text: ` ${p.domaine.nom} · phase ${p.numero}` }));
      b.addEventListener("click", () => ouvrir(p.domaine, numero(p)));
      resultats.append(el("li", {}, b));
    }
  });
  zone.append(el("div", { class: "fdr__domaines" },
    el("div", { class: "fdr__barre" }, el("div", {}, el("h3", { text: "Par domaine" }), el("p", { class: "petit", text: "Touchez un domaine pour voir chaque étape, livrée ou à venir." })), recherche),
    resultats, grille));

  // 3. Horizon : feuille de route suivante, pas commencée
  const horizon = r.blocs.filter((b) => b.horizon && b.phases.length);
  if (horizon.length) {
    const ul = el("ul", { class: "horizon__liste" });
    horizon.forEach((b) => b.phases.forEach((p) => ul.append(el("li", {}, el("b", { text: p.titre }), p.resume ? el("small", { text: p.resume.replace(/^./, (c) => c.toUpperCase()) }) : null))));
    zone.append(el("div", { class: "horizon" },
      el("p", { class: "surtitre", text: "À l'horizon" }),
      el("h3", { text: horizon.map((b) => b.titre).join(" · ") }),
      el("p", { class: "petit", text: "Prochaine feuille de route, pas encore commencée." }), ul));
  }

  // État des technologies maison
  $$("[data-maison] article[data-phase]").forEach((a) => {
    const p = toutes.get(a.dataset.phase);
    if (!p) return;
    a.dataset.etat = p.fait ? "fait" : "encours";
    a.dataset.etatLibelle = p.fait ? "livrée" : "en chantier";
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
  if (/Setup.*\.exe$/i.test(nom)) return ["Installeur Windows", "recommandé"];
  if (/Setup.*linux/i.test(nom)) return ["Installeur Linux", "recommandé"];
  if (/windows.*\.zip$/i.test(nom)) return ["Version portable Windows", ".zip"];
  if (/linux.*\.zip$/i.test(nom)) return ["Version portable Linux", ".zip"];
  if (/sources\.zip$/i.test(nom)) return ["Code source de la version", ".zip"];
  if (/SHA256SUMS/i.test(nom)) return ["Empreintes SHA-256", ".txt"];
  return [nom, ""];
}

function telechargements(rel) {
  const liste = rel && rel.donnees;
  if (!liste || !liste.length) return;
  const derniere = liste[0];
  $("[data-dl-titre]").textContent = derniere.nom;
  const badge = $("[data-dl-badge]");
  badge.textContent = derniere.prerelease ? "préversion" : "dernière version";
  badge.hidden = false;
  $("[data-dl-date]").textContent = `Publiée le ${dateFr(derniere.date)} · `;
  $("[data-dl-date]").append(el("a", { href: derniere.url, rel: "noopener", text: "notes de version" }));

  const boutons = $("[data-dl-boutons]");
  boutons.innerHTML = "";
  const principaux = choisirPrincipal(derniere.fichiers);
  principaux.forEach((f, i) => {
    const [nom, info] = libelle(f.nom);
    boutons.append(el("a", { class: `bouton${i === 0 ? " bouton--plein" : ""}`, href: f.url, rel: "noopener" },
      el("span", { text: `${nom}` }), el("small", { text: `${info ? info + " · " : ""}${taille(f.taille)}` })));
  });
  if (!principaux.length) boutons.append(el("a", { class: "bouton bouton--plein", href: derniere.url, rel: "noopener", text: "Voir la version sur GitHub" }));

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
  if (!anciennes.length) hist.append(el("li", { class: "petit", text: "Aucune version antérieure." }));
  anciennes.forEach((r) => hist.append(el("li", {}, el("a", { href: r.url, rel: "noopener", text: r.nom }), el("span", { class: "petit", text: dateFr(r.date) }))));

  const hero = $("[data-version-hero]");
  if (hero) hero.textContent = `Version ${derniere.tag} du ${dateFr(derniere.date)} · Windows et Linux · licence GPL v3 avec exception jeux`;
  if (principaux[0]) {
    const b = $("[data-bouton-dl]");
    b.textContent = `Télécharger ${derniere.tag}`;
  }
}

function depot(d) {
  const x = d && d.donnees;
  if (!x) return;
  $$("[data-etoiles]").forEach((n) => { n.textContent = `★ ${x.etoiles}`; n.hidden = false; });
  const c = $("[data-depot-chiffres]");
  if (c) c.textContent = `★ ${x.etoiles} étoiles · ${x.forks} forks`;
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
        el.textContent = `${v.toLocaleString("fr-FR").replace(/\u202f/g, "")}${k === 1 ? suffixe : ""}`;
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
const nombreFr = (v, dec) => v.toLocaleString("fr-FR", { minimumFractionDigits: dec, maximumFractionDigits: dec });
function perfs(p) {
  const zone = $("[data-perfs]");
  const liste = p && Array.isArray(p.mesures) ? p.mesures.filter((m) => m && typeof m.valeur === "number" && m.titre) : [];
  if (!zone || !liste.length) return;
  const machines = new Map((p.machines || []).map((m) => [m.id, m]));
  const cartes = [];
  for (const m of liste) {
    const dec = Number.isInteger(m.decimales) ? m.decimales : (Number.isInteger(m.valeur) ? 0 : 1);
    const mach = machines.get(m.machine);
    const unite = m.unite ? ` ${m.unite}` : "";
    let gain = null;
    if (typeof m.avant === "number" && m.avant > 0 && m.valeur > 0) {
      const r = m.sens === "bas" ? m.avant / m.valeur : m.valeur / m.avant;
      if (r >= 1.05) gain = m.gain || `×${nombreFr(r, r < 10 ? 1 : 0)}${m.sens === "bas" ? " plus rapide" : ""}`;
    }
    const chiffre = el("strong", { class: "mesure__chiffre", "data-valeur": String(m.valeur), "data-decimales": String(dec) }, nombreFr(calme ? m.valeur : 0, dec));
    const reglage = m.reglage || (mach && mach.reglage) || "";
    const carte = el("article", { class: "mesure", "data-machine": m.machine || "" },
      el("p", { class: "mesure__titre", text: m.titre }),
      el("div", { class: "mesure__valeur" }, chiffre, m.unite ? el("span", { class: "mesure__unite", text: m.unite }) : null),
      typeof m.avant === "number"
        ? el("p", { class: "mesure__avant" }, el("span", { text: `Avant : ${nombreFr(m.avant, dec)}${unite}` }), gain ? el("b", { text: gain }) : null)
        : null,
      m.phrase ? el("p", { class: "mesure__phrase", text: m.phrase }) : null,
      el("p", { class: "mesure__machine" },
        el("span", { class: "mesure__puce", text: mach ? mach.nom : (m.machine || "") }),
        reglage ? el("span", { text: reglage }) : null,
        m.techno ? el("span", { text: m.techno }) : null));
    cartes.push(carte);
    zone.append(carte);
  }
  const filtres = $("[data-perfs-filtres]");
  const ids = [...new Set(liste.map((m) => m.machine).filter(Boolean))];
  if (filtres && ids.length > 1) {
    const boutons = [["", "Toutes"], ...ids.map((id) => [id, (machines.get(id) || {}).nom || id])].map(([id, nom]) => {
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
  for (const m of machines.values()) pied.push(`${m.nom} : ${m.detail}${m.reglage ? `, ${m.reglage}` : ""}`);
  if (p.mesure_le) pied.push(`Mesuré le ${new Date(p.mesure_le).toLocaleDateString("fr-FR", { dateStyle: "long" })}`);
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
      const v = el("video", { muted: "", loop: "", playsinline: "", preload: "none", "aria-label": c.titre || "Clip du moteur" });
      v.muted = true;
      if (c.affiche) v.poster = c.affiche;
      const controles = calme || !obs;
      if (controles) { v.controls = true; v.preload = c.affiche ? "none" : "metadata"; v.src = c.fichier; } else { v.dataset.src = c.fichier; obs.observe(v); }
      zone.append(el("figure", { class: `clip${c.vertical ? " clip--vertical" : ""}${controles ? " clip--controles" : ""}` }, v,
        el("figcaption", {}, c.titre ? el("b", { text: c.titre }) : null, c.legende || null)));
    }
    $("[data-section-clips]").hidden = false;
    $$("[data-nav-clips]").forEach((a) => { a.hidden = false; });
  }
  const demos = (m.demos || []).filter((d) => d && d.url);
  if (demos.length && $("[data-demos]")) {
    const zone = $("[data-demos]");
    for (const d of demos) {
      zone.append(el("a", { class: "demo", href: d.url, rel: "noopener" },
        d.image ? el("img", { src: d.image, alt: "", loading: "lazy", width: "640", height: "360" }) : null,
        el("div", { class: "demo__corps" }, el("h3", { text: d.titre || "Démo" }), d.texte ? el("p", { text: d.texte }) : null,
          el("span", { class: "demo__jouer", text: "Lancer dans le navigateur →" }))));
    }
    $("[data-section-demos]").hidden = false;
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
  const [r, rel, d, m, pf] = await Promise.all([lire("roadmap.json"), lire("releases.json"), lire("depot.json"), lirePublic("medias.json"), lirePublic("perfs.json")]);
  roadmap(r);
  telechargements(rel);
  depot(d);
  medias(m, suivre);
  perfs(pf);
  if (suivre) suivre();
});
