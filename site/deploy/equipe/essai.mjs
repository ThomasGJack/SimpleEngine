// Essai d'un serveur d'équipe tout neuf, par Internet, avec un vrai navigateur : création de
// l'équipe, import d'un jeu, démo publiée, partie d'un testeur, bug signalé, démo fermée.
//
//   npm install playwright-core   (dans un dossier à part)
//   SE_EQUIPE_CODE=... SE_EQUIPE_MDP=... node essai.mjs https://equipe.exemple.fr examples/loup sortie
//
// À lancer sur une équipe d'essai, à effacer ensuite. Ni le code ni le mot de passe ne sont écrits.
// SE_NAVIGATEUR : "msedge" (par défaut) ou "chrome".
import { createRequire } from "node:module";
import fs from "node:fs";
import path from "node:path";

const { chromium } = createRequire(path.join(process.cwd(), "essai.js"))("playwright-core");
const [address, game, out] = process.argv.slice(2);
const { SE_EQUIPE_CODE: code, SE_EQUIPE_MDP: password } = process.env;
if (!address || !game || !out || !code || !password) {
  console.error("il manque l'adresse, le jeu, le dossier de sortie, SE_EQUIPE_CODE ou SE_EQUIPE_MDP");
  process.exit(2);
}
const base = address.replace(/\/$/, "") + "/";
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
fs.mkdirSync(out, { recursive: true });
const channel = process.env.SE_NAVIGATEUR ?? "msedge";
const browser = await chromium.launch(channel === "chromium" ? {} : { channel });
// Aucune tolérance : un certificat refusé fait échouer l'essai.
const page = async (deviceScaleFactor) =>
  (await browser.newContext({ viewport: { width: 1280, height: 800 }, deviceScaleFactor, locale: "fr-FR" })).newPage();
const [admin, tester] = [await page(2), await page(1)];
const errors = [];
for (const p of [admin, tester]) p.on("pageerror", (e) => errors.push(String(e)));
const shot = async (p, name) => { await sleep(400); await p.screenshot({ path: path.join(out, name + ".png") }); };
const play = () => tester.evaluate(() => JSON.parse(window.__toile || "{}"));
const button = (text) => `button:text-is("${text}")`;
let failed = false;
try {
  let start = Date.now();
  const since = () => ((Date.now() - start) / 1000).toFixed(1) + " s";
  await admin.goto(base + "#installation=" + code);
  await admin.fill("[name=team]", "Essai Internet");
  await admin.fill("[name=name]", "Thomas");
  await admin.fill("[name=password]", password);
  await admin.click("text=Créer mon serveur");
  await admin.waitForSelector("text=Aucun projet pour");
  console.log("équipe créée", since());
  await shot(admin, "1-panneau");

  start = Date.now();
  await admin.click("text=Importer un projet");
  await admin.setInputFiles("dialog input[webkitdirectory]", game);
  await admin.waitForSelector("dialog [name=name]");
  await admin.fill("dialog [name=name]", "Jeu d'essai");
  await admin.click("text=Continuer");
  await admin.waitForSelector("dialog >> text=à mettre dans");
  await admin.click("dialog >> " + button("Importer"));
  await admin.waitForSelector("text=est sur le serveur", { timeout: 120000 });
  console.log("projet importé", since());

  const { projects } = await admin.evaluate(() => fetch("/v1/projects").then((r) => r.json()));
  await admin.goto(base + "#projet/" + projects[0].id);
  await shot(admin, "2-projet");
  await admin.click("text=Aperçus et démos");
  await admin.click('button:text("Préparer une démo")');
  await admin.fill("dialog [name=title]", "Démo d'essai");
  await admin.click("dialog >> " + button("Préparer"));
  await admin.waitForSelector("text=À relire");
  await admin.click(button("Publier"));
  await admin.click("dialog >> " + button("Publier"));
  await admin.waitForSelector("text=Démo publiée");
  const link = await admin.inputValue("dialog input");
  await admin.click("dialog >> text=Fermer");

  start = Date.now();
  await tester.goto(link);
  await tester.waitForSelector(button("Jouer"));
  console.log("page de la démo", since());
  await shot(tester, "3-page");
  start = Date.now();
  await tester.fill("input", "Inès");
  await tester.click(button("Jouer"));
  let seen = {};
  while (!(seen.state === "connected" && seen.place)) {
    if (Date.now() - start > 90000) throw new Error("partie pas commencée : " + JSON.stringify(seen).slice(0, 400));
    await sleep(200);
    seen = await play();
  }
  console.log("dans la partie", since());
  const from = JSON.stringify(seen.place);
  await sleep(2000);
  await tester.keyboard.down("KeyD");
  start = Date.now();
  while (JSON.stringify((await play()).place) === from) {
    if (Date.now() - start > 10000) throw new Error("le joueur ne bouge pas");
    await sleep(20);
  }
  console.log("premier pas", since());
  await sleep(1000);
  await tester.keyboard.up("KeyD");
  await sleep(500);
  console.log("déplacement", from, "puis", JSON.stringify((await play()).place));
  await shot(tester, "4-partie");

  await tester.click("#barre >> text=Signaler un bug");
  await tester.waitForSelector("dialog textarea", { timeout: 70000 });
  await tester.keyboard.type("Je reste coincé contre la clôture.");
  await tester.click("dialog >> text=Envoyer");
  await tester.waitForSelector("text=Bug envoyé");
  await admin.goto(base + "#bugs/" + projects[0].id);
  await admin.click("text=Je reste coincé");
  await admin.waitForSelector("text=Je m'en occupe");
  console.log("bug reçu dans le panneau");
  await shot(admin, "5-bug");

  await admin.goto(base + "#vitrine/" + projects[0].id);
  await admin.click("text=Fermer la démo");
  await admin.waitForSelector("text=Fermée");
  await tester.goto(link);
  await tester.waitForSelector("text=Démo introuvable");
  console.log("démo fermée : le lien ne mène plus à rien");
  console.log("ESSAI RÉUSSI");
} catch (e) {
  failed = true;
  // L'adresse de la page porte le code d'installation : il ne doit pas sortir d'ici.
  console.log("ÉCHEC", String(e).replaceAll(code, "[code]").replaceAll(password, "[mot de passe]").slice(0, 900));
  await shot(tester, "echec-testeur").catch(() => {});
}
console.log("erreurs de page :", errors);
await browser.close();
process.exit(failed ? 1 : 0);
