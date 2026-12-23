// Langue du site : français à la racine, anglais sous /en/.
// 1. Un choix fait avec le sélecteur FR / EN est retenu et l'emporte toujours.
// 2. Sans choix : français si le navigateur préfère le français, anglais sinon.
// Les robots des moteurs de recherche ne sont jamais redirigés (chaque version a son adresse
// et ses balises hreflang). Rien n'est envoyé nulle part : tout se décide dans le navigateur.
(function () {
  "use strict";
  var CLE = "se-langue";
  var page = document.documentElement.lang === "en" ? "en" : "fr";

  function adresse(langue) {
    var chemin = location.pathname.replace(/^\/en(\/|$)/, "/");
    if (langue === "en") chemin = chemin === "/" ? "/en/" : "/en" + chemin;
    return chemin + location.search + location.hash;
  }

  function lire() { try { return localStorage.getItem(CLE); } catch (e) { return null; } }
  function retenir(l) { try { localStorage.setItem(CLE, l); } catch (e) { /* stockage refusé */ } }

  var robot = /bot|crawl|spider|slurp|mediapartners|facebookexternalhit|embedly|preview|lighthouse|headless/i.test(navigator.userAgent || "");
  var choix = lire();
  if (!robot) {
    var voulue = choix;
    if (voulue !== "fr" && voulue !== "en") {
      var prefs = navigator.languages && navigator.languages.length ? navigator.languages : [navigator.language || ""];
      voulue = /^fr\b/i.test(prefs[0] || "") ? "fr" : "en";
    }
    if (voulue !== page) { location.replace(adresse(voulue)); return; }
  }

  // Sélecteur : retient le choix et garde l'endroit de la page (#ancre).
  document.addEventListener("click", function (e) {
    var a = e.target.closest && e.target.closest("[data-langue]");
    if (!a) return;
    var l = a.getAttribute("data-langue");
    retenir(l);
    if (l !== page) { e.preventDefault(); location.href = adresse(l); }
  });
})();
