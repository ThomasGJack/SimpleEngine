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

  zone.innerHTML = "";
  const groupes = {};
  const groupe = (cle, titre, texte) => {
    if (!groupes[cle]) {
      const liste = el("div", { class: "blocs" });
      zone.append(el("div", { class: "blocs-groupe" }, el("h3", { class: "blocs-groupe__titre", text: titre }), el("p", { class: "petit", text: texte }), liste));
      groupes[cle] = liste;
    }
    return groupes[cle];
  };
  const phases = new Map();
  for (const b of r.blocs) {
    const faites = b.phases.filter((p) => p.fait).length;
    const etat = faites === b.phases.length ? "fini" : faites > 0 ? "encours" : "avenir";
    const ul = el("ul");
    for (const p of b.phases) {
      phases.set(String(parseInt(p.numero, 10)), p);
      ul.append(el("li", { class: p.fait ? "fait" : "" },
        el("span", { class: "coche", "aria-label": p.fait ? "terminée" : "à faire", text: p.fait ? "✓" : "○" }),
        el("div", {}, el("b", { text: `Phase ${p.numero} · ${p.titre}` }), p.resume ? el("small", { text: p.resume }) : null)));
    }
    const mini = el("span", { class: "bloc__mini" }, el("span"));
    mini.firstChild.style.width = `${Math.round((100 * faites) / Math.max(1, b.phases.length))}%`;
    const d = el("details", { class: `bloc bloc--${etat}` },
      el("summary", {},
        el("span", { class: "bloc__lettre", text: b.lettre }),
        el("span", {}, el("span", { class: "bloc__titre", text: b.titre }), mini),
        el("span", { class: "bloc__compte", text: `${faites} / ${b.phases.length}` })),
      ul);
    if (etat === "encours") d.open = true;
    if (etat === "fini") groupe("fini", "Systèmes terminés", "Phases livrées depuis le début du projet.").append(d);
    else groupe("avenir", "Feuille de route par système", "Chaque système du moteur gagne en stabilité, en performance, en fonctionnalités et en réalisme.").append(d);
  }

  // État des technologies maison (une phase non cochée dont le bloc a commencé = en cours)
  $$("[data-maison] article[data-phase]").forEach((a) => {
    const p = phases.get(a.dataset.phase);
    if (!p) return;
    a.dataset.etat = p.fait ? "fait" : "encours";
    a.dataset.etatLibelle = p.fait ? "livrée" : "en chantier";
  });
}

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
  const cibles = ".section__tete, .grille > *, .galerie figure, .maison article, .archi, .regles, .tableau-bord > *, .progres, .dl > *, .wiki__groupe, .licence li, .clip, .demo, [data-blocs] .blocs-groupe";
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
      if (controles) { v.controls = true; v.preload = "metadata"; v.src = c.fichier; } else { v.dataset.src = c.fichier; obs.observe(v); }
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
  const lireMedias = async () => { try { const r = await fetch("/medias.json", { cache: "no-cache" }); return r.ok ? await r.json() : null; } catch { return null; } };
  const [r, rel, d, m] = await Promise.all([lire("roadmap.json"), lire("releases.json"), lire("depot.json"), lireMedias()]);
  roadmap(r);
  telechargements(rel);
  depot(d);
  medias(m, suivre);
  if (suivre) suivre();
});
