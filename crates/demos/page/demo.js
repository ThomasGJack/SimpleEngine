// Page des démos : rien n'est téléchargé avant le clic sur « Lancer » (ou l'adresse `&go=1`,
// que le site ajoute quand le visiteur vient de cliquer sur la démo).

import { TAILLES } from "./tailles.js";

const FOULE = ["personnage_lod0.glb", "personnage_lod1.glb", "personnage_lod2.glb"];
const RECOMMENCER = { type: "bouton", nom: "recommencer", texte: "Recommencer" };

const DEMOS = {
  demolition: {
    titre: "Démolition",
    texte: "Un mur de briques, des vitres, des caisses et une tour de pierre. Chaque objet casse selon sa matière et la force du choc.",
    aide: "Touchez un point pour y lancer un boulet. Glissez pour tourner, pincez ou roulez pour approcher.",
    reglages: [
      { type: "choix", nom: "projectile", valeurs: ["Boulet", "Boule de chantier", "Volée de billes"] },
      { type: "bascule", nom: "ralenti", texte: "Ralenti" },
      RECOMMENCER,
    ],
  },
  incendie: {
    titre: "Incendie",
    texte: "Un marché de bois et de toile prend feu. Les flammes gagnent les étals voisins par leur chaleur, poussées par le vent ; l'eau refroidit et éteint.",
    aide: "Lance : gardez le doigt ou le clic sur les flammes. Allumette : touchez un objet. Clic droit ou deux doigts pour tourner.",
    reglages: [
      { type: "choix", nom: "outil", valeurs: ["Allumette", "Lance à eau"], depart: 1 },
      { type: "curseur", nom: "vent", texte: "Vent", min: 0, max: 12, pas: 0.5, depart: 2.5, dit: (v) => `${Math.round(v * 3.6)} km/h` },
      RECOMMENCER,
    ],
  },
  tempete: {
    titre: "Tempête",
    texte: "De la brise à l'ouragan. Le vent pousse chaque objet selon sa forme et son poids, couche l'herbe et la fumée, et contourne le mur.",
    aide: "Montez le vent, puis touchez le sol pour lâcher un ballon, un carton et un bidon.",
    reglages: [
      { type: "curseur", nom: "vent", texte: "Vent", min: 0, max: 45, pas: 1, depart: 9, dit: (v) => `${Math.round(v * 3.6)} km/h` },
      RECOMMENCER,
    ],
  },
  foule: {
    titre: "Foule",
    texte: "Jusqu'à 700 passants sur une place. Chacun choisit son chemin et évite les autres.",
    aide: "Touchez la place pour y jeter un pétard et regardez la foule s'écarter.",
    fichiers: FOULE,
    reglages: [
      { type: "curseur", nom: "personnes", texte: "Passants", min: 20, max: 700, pas: 20, depart: 260, dit: (v) => `${v}` },
      { type: "bascule", nom: "concert", texte: "Concert" },
    ],
  },
  briques: {
    titre: "Casse-briques",
    texte: "Un petit jeu 2D complet : rebonds, enchaînements, balles bonus et niveaux.",
    aide: "Glissez pour déplacer la raquette, touchez pour lancer. Au clavier : flèches et Espace.",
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
$("poids").textContent = `Environ ${(reseau / 1e6).toLocaleString("fr-FR", { maximumFractionDigits: 1 })} Mo à télécharger, une seule fois. Rien à installer.`;
for (const [autre, { titre }] of Object.entries(DEMOS)) {
  if (autre === nom) continue;
  const lien = document.createElement("a");
  lien.className = "lien";
  lien.href = `?demo=${autre}`;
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
  if (!reponse.ok) throw new Error(`${fichier} : réponse ${reponse.status} du site`);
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
  if (typeof WebAssembly !== "object") return "Ce navigateur est trop ancien pour cette démo. Mettez-le à jour, ou ouvrez-la dans Chrome, Edge ou Safari 26.";
  if (navigator.gpu && await navigator.gpu.requestAdapter().catch(() => null)) return null;
  if (fiche.plat) {
    return document.createElement("canvas").getContext("webgl2") ? null
      : "L'accélération graphique est coupée dans ce navigateur. Activez-la dans ses réglages, puis rechargez la page.";
  }
  if (!isSecureContext) return "Cette démo doit être ouverte par une adresse en https.";
  return "Cette démo en 3D demande WebGPU, absent ou coupé dans ce navigateur. Ouvrez-la dans une version récente de Chrome, Edge ou Safari. Le casse-briques, lui, marche ici.";
}

let demo = null;
let panne = false;

async function lancer() {
  $("lancer").hidden = $("poids").hidden = true;
  $("attente").hidden = false;
  avancer(0, "Vérification du navigateur…");
  const refus = await compatible();
  if (refus) return refuser(refus);
  try {
    let recu = 0;
    const compter = (n) => {
      recu += n;
      avancer(0.9 * Math.min(1, recu / total), `Téléchargement : ${(recu / 1e6).toFixed(1).replace(".", ",")} sur ${(total / 1e6).toFixed(1).replace(".", ",")} Mo`);
    };
    const [moteur, ...recus] = await Promise.all([
      import("./se_demos.js"),
      ...fichiers.map(([f]) => telecharger(f, compter)),
    ]);
    avancer(0.92, "Démarrage du moteur…");
    await attendre();
    await moteur.default({ module_or_path: recus[0] });
    avancer(0.95, "Construction de la scène…");
    await attendre();
    const enMain = matchMedia("(pointer: coarse)").matches;
    demo = await moteur.Demo.open(vue, nom, enMain, adresse.get("backend") === "webgl");
    fichiers.slice(1).forEach(([f], i) => demo.give_file(f, recus[i + 1]));
    avancer(0.98, "Préparation de l'image…");
    await attendre();
    montrerReglages();
    boucle();
  } catch (erreur) {
    console.error(erreur);
    refuser(navigator.onLine ? `La démo n'a pas pu démarrer (${erreur?.message ?? erreur}). Rechargez la page pour réessayer.`
      : "La connexion a été coupée. Rechargez la page pour réessayer.");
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
      refuser("La démo s'est arrêtée sur une erreur. Rechargez la page pour la relancer.");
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
    return refuser("La carte graphique de cet appareil ne peut pas dessiner cette démo en 3D. Le casse-briques, lui, marche ici.");
  }
  const liste = $("chiffres");
  if (liste.children.length !== etat.figures.length * 2) {
    liste.replaceChildren(...etat.figures.flatMap(() => [document.createElement("dt"), document.createElement("dd")]));
  }
  etat.figures.forEach(([cle, valeur], i) => {
    liste.children[i * 2].textContent = cle;
    liste.children[i * 2 + 1].textContent = valeur;
  });
  $("annonce").hidden = !etat.banner || !$("accueil").hidden;
  $("annonce").textContent = etat.banner ?? "";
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
