// Page des démos : rien n'est téléchargé avant le clic sur « Lancer » (ou l'adresse `&go=1`,
// que le site ajoute quand le visiteur vient de cliquer sur la démo).

import { TAILLES } from "./tailles.js";

// Langue : `?lang=en` ou `?lang=fr` (ajouté par le site), sinon le choix fait sur le site
// (même origine, même clé), sinon la langue préférée du navigateur.
const LANGUE = (() => {
  const demandee = new URLSearchParams(location.search).get("lang");
  if (demandee === "fr" || demandee === "en") return demandee;
  try { const l = localStorage.getItem("se-langue"); if (l === "fr" || l === "en") return l; } catch { /* stockage refusé */ }
  return /^fr\b/i.test((navigator.languages && navigator.languages[0]) || navigator.language || "") ? "fr" : "en";
})();
const EN = LANGUE === "en";
const T = (fr, en) => (EN ? en : fr);
const LOC = EN ? "en-GB" : "fr-FR";
document.documentElement.lang = LANGUE;

// Textes produits par le moteur (chiffres et bandeau), traduits à l'affichage.
const MOTS_EN = {
  "Score": "Score", "Meilleur": "Best", "Vies": "Lives", "Niveau": "Level",
  "Personnages": "Characters", "En fuite": "Fleeing",
  "Boulets lancés": "Balls thrown", "Morceaux détachés": "Pieces broken off", "Corps simulés": "Simulated bodies",
  "Objets en feu": "Objects on fire", "Puissance": "Power", "Eau versée": "Water poured",
  "Vent": "Wind", "En plein vent": "In the open", "Derrière le mur": "Behind the wall", "Objets emportés": "Objects blown away",
  "Touchez l'écran ou Espace pour lancer la balle": "Tap the screen or press Space to launch the ball",
};
const traduire = (t) => {
  if (!EN || t == null) return t;
  if (Object.hasOwn(MOTS_EN, t)) return MOTS_EN[t];
  const fin = /^Partie finie : (\d+) points\. Touchez pour rejouer$/.exec(t);
  return fin ? `Game over: ${fin[1]} points. Tap to play again` : t;
};

const FOULE = ["personnage_lod0.glb", "personnage_lod1.glb", "personnage_lod2.glb"];
const RECOMMENCER = { type: "bouton", nom: "recommencer", texte: T("Recommencer", "Restart") };

const DEMOS = {
  demolition: {
    titre: T("Démolition", "Demolition"),
    texte: T("Un mur de briques, des vitres, des caisses et une tour de pierre. Chaque objet casse selon sa matière et la force du choc.",
      "A brick wall, windows, crates and a stone tower. Each object breaks according to its material and the force of the impact."),
    aide: T("Touchez un point pour y lancer un boulet. Glissez pour tourner, pincez ou roulez pour approcher.",
      "Tap a spot to throw a ball at it. Drag to turn, pinch or scroll to zoom in."),
    reglages: [
      { type: "choix", nom: "projectile", valeurs: T(["Boulet", "Boule de chantier", "Volée de billes"], ["Cannonball", "Wrecking ball", "Volley of marbles"]) },
      { type: "bascule", nom: "ralenti", texte: T("Ralenti", "Slow motion") },
      RECOMMENCER,
    ],
  },
  incendie: {
    titre: T("Incendie", "Fire"),
    texte: T("Un marché de bois et de toile prend feu. Les flammes gagnent les étals voisins par leur chaleur, poussées par le vent ; l'eau refroidit et éteint.",
      "A market of wood and canvas catches fire. The heat spreads the flames to the next stalls, pushed by the wind; water cools them and puts them out."),
    aide: T("Lance : gardez le doigt ou le clic sur les flammes. Allumette : touchez un objet. Clic droit ou deux doigts pour tourner.",
      "Hose: hold your finger or the mouse button on the flames. Match: tap an object. Right-click or two fingers to turn."),
    reglages: [
      { type: "choix", nom: "outil", valeurs: T(["Allumette", "Lance à eau"], ["Match", "Water hose"]), depart: 1 },
      { type: "curseur", nom: "vent", texte: T("Vent", "Wind"), min: 0, max: 12, pas: 0.5, depart: 2.5, dit: (v) => `${Math.round(v * 3.6)} km/h` },
      RECOMMENCER,
    ],
  },
  tempete: {
    titre: T("Tempête", "Storm"),
    texte: T("De la brise à l'ouragan. Le vent pousse chaque objet selon sa forme et son poids, couche l'herbe et la fumée, et contourne le mur.",
      "From a breeze to a hurricane. The wind pushes each object according to its shape and weight, flattens the grass and the smoke, and flows around the wall."),
    aide: T("Montez le vent, puis touchez le sol pour lâcher un ballon, un carton et un bidon.",
      "Turn up the wind, then tap the ground to drop a ball, a cardboard box and a can."),
    reglages: [
      { type: "curseur", nom: "vent", texte: T("Vent", "Wind"), min: 0, max: 45, pas: 1, depart: 9, dit: (v) => `${Math.round(v * 3.6)} km/h` },
      RECOMMENCER,
    ],
  },
  foule: {
    titre: T("Foule", "Crowd"),
    texte: T("Jusqu'à 700 passants sur une place. Chacun choisit son chemin et évite les autres.",
      "Up to 700 passers-by on a square. Each one picks their own path and avoids the others."),
    aide: T("Touchez la place pour y jeter un pétard et regardez la foule s'écarter.",
      "Tap the square to throw a firecracker and watch the crowd scatter."),
    fichiers: FOULE,
    reglages: [
      { type: "curseur", nom: "personnes", texte: T("Passants", "Passers-by"), min: 20, max: 700, pas: 20, depart: 260, dit: (v) => `${v}` },
      { type: "bascule", nom: "concert", texte: T("Concert", "Concert") },
    ],
  },
  briques: {
    titre: T("Casse-briques", "Brick breaker"),
    texte: T("Un petit jeu 2D complet : rebonds, enchaînements, balles bonus et niveaux.",
      "A small, complete 2D game: bounces, combos, bonus balls and levels."),
    aide: T("Glissez pour déplacer la raquette, touchez pour lancer. Au clavier : flèches et Espace.",
      "Drag to move the paddle, tap to launch. On a keyboard: arrow keys and Space."),
    plat: true,
    reglages: [RECOMMENCER],
  },
};

const $ = (id) => document.getElementById(id);
const adresse = new URLSearchParams(location.search);
const nom = Object.hasOwn(DEMOS, adresse.get("demo") ?? "") ? adresse.get("demo") : "demolition";
const fiche = DEMOS[nom];
const vue = $("vue");
document.body.classList.toggle("plat", Boolean(fiche.plat));
const attendre = () => new Promise((fait) => requestAnimationFrame(() => setTimeout(fait)));

document.title = `${fiche.titre} · SimpleEngine`;
$("titre").textContent = $("nom").textContent = fiche.titre;
$("texte").textContent = fiche.texte;
const fichiers = [["se_demos_bg.wasm", TAILLES["se_demos_bg.wasm"]], ...(fiche.fichiers ?? []).map((f) => [f, TAILLES[f]])];
const total = fichiers.reduce((somme, [, taille]) => somme + taille.reel, 0);
const reseau = fichiers.reduce((somme, [, taille]) => somme + taille.reseau, 0);
const mo = (o) => (o / 1e6).toLocaleString(LOC, { minimumFractionDigits: 1, maximumFractionDigits: 1 });
$("poids").textContent = T(`Environ ${mo(reseau)} Mo à télécharger, une seule fois. Rien à installer.`,
  `About ${mo(reseau)} MB to download, only once. Nothing to install.`);
$("lancer").textContent = T("Lancer la démo", "Start the demo");
$("vue").setAttribute("aria-label", T("Démo interactive", "Interactive demo"));
$("reglages").setAttribute("aria-label", T("Réglages", "Settings"));
$("autres").setAttribute("aria-label", T("Autres démos", "Other demos"));
for (const [autre, { titre }] of Object.entries(DEMOS)) {
  if (autre === nom) continue;
  const lien = document.createElement("a");
  lien.className = "lien";
  lien.href = `?demo=${autre}${EN ? "&lang=en" : ""}`;
  lien.textContent = titre;
  $("autres").append(lien);
}
const affiche = new Image();
affiche.onload = () => { $("accueil").style.backgroundImage = `url("${affiche.src}")`; };
affiche.src = `./images/${nom}.jpg`;

function avancer(part, texte) {
  const pourcent = Math.round(part * 100);
  $("barre").firstElementChild.style.width = `${pourcent}%`;
  $("barre").setAttribute("aria-valuenow", pourcent);
  $("etat").textContent = texte;
}

function refuser(texte) {
  $("accueil").hidden = false;
  for (const id of ["haut", "aide", "annonce", "reglages"]) $(id).hidden = true;
  $("lancer").hidden = true;
  $("attente").hidden = false;
  $("barre").hidden = true;
  $("etat").textContent = texte;
}

async function telecharger(fichier, recu) {
  const reponse = await fetch(`./${fichier}`);
  if (!reponse.ok) throw new Error(T(`${fichier} : réponse ${reponse.status} du site`, `${fichier}: the site answered ${reponse.status}`));
  const morceaux = [];
  let octets = 0;
  const lecteur = reponse.body.getReader();
  for (;;) {
    const { done, value } = await lecteur.read();
    if (done) break;
    morceaux.push(value);
    octets += value.length;
    recu(value.length);
  }
  const tout = new Uint8Array(octets);
  let place = 0;
  for (const m of morceaux) { tout.set(m, place); place += m.length; }
  return tout;
}

/** Ce navigateur sait-il dessiner cette démo ? Vérifié avant tout téléchargement. */
async function compatible() {
  if (typeof WebAssembly !== "object") return T("Ce navigateur est trop ancien pour cette démo. Mettez-le à jour, ou ouvrez-la dans Chrome, Edge ou Safari 26.",
    "This browser is too old for this demo. Update it, or open the demo in Chrome, Edge or Safari 26.");
  if (navigator.gpu && await navigator.gpu.requestAdapter().catch(() => null)) return null;
  if (fiche.plat) {
    return document.createElement("canvas").getContext("webgl2") ? null
      : T("L'accélération graphique est coupée dans ce navigateur. Activez-la dans ses réglages, puis rechargez la page.",
        "Graphics acceleration is turned off in this browser. Turn it on in its settings, then reload the page.");
  }
  if (!isSecureContext) return T("Cette démo doit être ouverte par une adresse en https.", "This demo must be opened from an https address.");
  return T("Cette démo en 3D demande WebGPU, absent ou coupé dans ce navigateur. Ouvrez-la dans une version récente de Chrome, Edge ou Safari. Le casse-briques, lui, marche ici.",
    "This 3D demo needs WebGPU, which is missing or turned off in this browser. Open it in a recent version of Chrome, Edge or Safari. The brick breaker does work here.");
}

let demo = null;
let panne = false;

async function lancer() {
  $("lancer").hidden = $("poids").hidden = true;
  $("attente").hidden = false;
  avancer(0, T("Vérification du navigateur…", "Checking the browser…"));
  const refus = await compatible();
  if (refus) return refuser(refus);
  try {
    let recu = 0;
    const compter = (n) => {
      recu += n;
      avancer(0.9 * Math.min(1, recu / total), T(`Téléchargement : ${mo(recu)} sur ${mo(total)} Mo`, `Downloading: ${mo(recu)} of ${mo(total)} MB`));
    };
    const [moteur, ...recus] = await Promise.all([
      import("./se_demos.js"),
      ...fichiers.map(([f]) => telecharger(f, compter)),
    ]);
    avancer(0.92, T("Démarrage du moteur…", "Starting the engine…"));
    await attendre();
    await moteur.default({ module_or_path: recus[0] });
    avancer(0.95, T("Construction de la scène…", "Building the scene…"));
    await attendre();
    const enMain = matchMedia("(pointer: coarse)").matches;
    demo = await moteur.Demo.open(vue, nom, enMain, adresse.get("backend") === "webgl");
    fichiers.slice(1).forEach(([f], i) => demo.give_file(f, recus[i + 1]));
    avancer(0.98, nom === "briques" ? T("Préparation de l'image…", "Preparing the image…") : T("Préparation de l'image… Comptez une dizaine de secondes la première fois.", "Preparing the image… This takes about ten seconds the first time."));
    await attendre();
    montrerReglages();
    boucle();
  } catch (erreur) {
    console.error(erreur);
    refuser(navigator.onLine ? T(`La démo n'a pas pu démarrer (${erreur?.message ?? erreur}). Rechargez la page pour réessayer.`,
      `The demo could not start (${erreur?.message ?? erreur}). Reload the page to try again.`)
      : T("La connexion a été coupée. Rechargez la page pour réessayer.", "The connection was lost. Reload the page to try again."));
  }
}

function boucle() {
  let visible = false;
  let prochain = 0;
  const image = (instant) => {
    if (panne) return;
    try {
      if (!document.hidden) {
        demo.frame(instant);
        if (!visible && demo.shown()) {
          visible = true;
          ouvrir();
        }
        if (instant >= prochain) {
          prochain = instant + 200;
          afficher(JSON.parse(demo.status()));
        }
      }
    } catch (erreur) {
      panne = true;
      console.error(erreur);
      refuser(T("La démo s'est arrêtée sur une erreur. Rechargez la page pour la relancer.", "The demo stopped on an error. Reload the page to restart it."));
      return;
    }
    // Essais automatiques : ils dessinent les images eux-mêmes.
    if (window.__pause) {
      window.__image = image;
      window.__avancer = (s) => demo.advance(s);
      return;
    }
    requestAnimationFrame(image);
  };
  requestAnimationFrame(image);
}

function ouvrir() {
  avancer(1, "");
  $("accueil").hidden = true;
  for (const id of ["haut", "aide", "reglages"]) $(id).hidden = false;
  $("aide").textContent = fiche.aide;
  setTimeout(() => { $("aide").style.opacity = 0; }, 12000);
  vue.focus({ preventScroll: true });
  window.__pret = true;
}

function afficher(etat) {
  window.__demo = etat;
  if (etat.lacks3d) {
    panne = true;
    return refuser(T("La carte graphique de cet appareil ne peut pas dessiner cette démo en 3D. Le casse-briques, lui, marche ici.",
      "This device's graphics card cannot draw this 3D demo. The brick breaker does work here."));
  }
  const liste = $("chiffres");
  if (liste.children.length !== etat.figures.length * 2) {
    liste.replaceChildren(...etat.figures.flatMap(() => [document.createElement("dt"), document.createElement("dd")]));
  }
  etat.figures.forEach(([cle, valeur], i) => {
    liste.children[i * 2].textContent = traduire(cle);
    liste.children[i * 2 + 1].textContent = valeur;
  });
  $("annonce").hidden = !etat.banner || !$("accueil").hidden;
  $("annonce").textContent = traduire(etat.banner) ?? "";
}

function montrerReglages() {
  const barre = $("reglages");
  const bouton = (texte, agir) => {
    const b = document.createElement("button");
    b.type = "button";
    b.textContent = texte;
    b.addEventListener("click", () => { agir(b); vue.focus({ preventScroll: true }); });
    barre.append(b);
    return b;
  };
  for (const r of fiche.reglages) {
    if (r.type === "bouton") bouton(r.texte, () => demo.set(r.nom, 1));
    if (r.type === "bascule") {
      bouton(r.texte, (b) => {
        const actif = b.getAttribute("aria-pressed") !== "true";
        b.setAttribute("aria-pressed", actif);
        demo.set(r.nom, actif ? 1 : 0);
      }).setAttribute("aria-pressed", "false");
    }
    if (r.type === "choix") {
      const choisis = r.valeurs.map((texte, i) => bouton(texte, () => choisir(i)));
      const choisir = (i) => {
        choisis.forEach((b, j) => b.setAttribute("aria-pressed", i === j));
        demo.set(r.nom, i);
      };
      choisir(r.depart ?? 0);
    }
    if (r.type === "curseur") {
      const etiquette = document.createElement("label");
      const curseur = Object.assign(document.createElement("input"), { type: "range", min: r.min, max: r.max, step: r.pas, value: r.depart });
      const valeur = document.createElement("output");
      const dire = () => { valeur.textContent = r.dit(Number(curseur.value)); };
      curseur.addEventListener("input", () => { dire(); demo.set(r.nom, Number(curseur.value)); });
      dire();
      etiquette.append(r.texte, curseur, valeur);
      barre.append(etiquette);
    }
  }
}

const pret = () => demo && !panne && $("accueil").hidden;
for (const type of ["pointerdown", "pointermove", "pointerup", "pointercancel"]) {
  vue.addEventListener(type, (e) => {
    if (!pret()) return;
    if (type === "pointerdown") {
      vue.setPointerCapture(e.pointerId);
      vue.focus({ preventScroll: true });
    }
    const cadre = vue.getBoundingClientRect();
    demo.pointer(type, e.pointerId, (e.clientX - cadre.left) / cadre.width, (e.clientY - cadre.top) / cadre.height, e.button === 2);
  });
}
vue.addEventListener("contextmenu", (e) => e.preventDefault());
vue.addEventListener("wheel", (e) => {
  e.preventDefault();
  if (pret()) demo.zoom(Math.exp(Math.max(-60, Math.min(60, e.deltaY)) * 0.002));
}, { passive: false });
for (const type of ["keydown", "keyup"]) {
  vue.addEventListener(type, (e) => {
    if (!pret() || e.ctrlKey || e.metaKey || e.altKey) return;
    if (/^(Arrow|Space|Enter|Key[AWSD])/.test(e.code)) {
      e.preventDefault();
      demo.key(e.code, type === "keydown");
    }
  });
}
const lacher = () => { if (pret()) demo.release(); };
window.addEventListener("blur", lacher);
document.addEventListener("visibilitychange", lacher);

$("lancer").addEventListener("click", lancer);
if (adresse.get("go") === "1") lancer();
