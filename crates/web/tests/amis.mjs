// Phase 215, validation dans un vrai navigateur : la page du jeu rejoint par un code la partie
// d'un joueur PC, à travers le relais ; l'hôte est coupé, un autre joueur PC reprend la partie, et
// la page y revient sans rien demander.
//
//   cargo build -p se_invite --features relay && cargo build -p server -p se_build
//   node crates/web/tests/amis.mjs
//
// `wasm-bindgen` doit être dans PATH. SE_SHOT_DIR : dossier des captures.
// SE_RELAY : essayer un relais en ligne au lieu d'en lancer un. SE_MINUTES : durée de la partie, la
// coupure de l'hôte au milieu ; débits et délais s'écrivent chaque minute. SE_TARGET : dossier des
// programmes compilés (`target/debug`).

import { spawn, execFileSync } from "node:child_process";
import { createServer } from "node:http";
import { existsSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { extname, join } from "node:path";
import { createInterface } from "node:readline";
import { createRequire } from "node:module";

const { chromium } = createRequire(import.meta.url)("playwright");
const dir = mkdtempSync(join(tmpdir(), "amis-"));
const web = join(dir, "page");
const TARGET = process.env.SE_TARGET ?? "target/debug";
const HALF = Number(process.env.SE_MINUTES ?? 0) * 30_000;
const [RELAY, HTTP] = [4_791, 5_691];
const children = [];

/// Lance un programme et rend ses lignes.
function run(program, args, env = {}) {
  const child = spawn(program, args, { env: { ...process.env, ...env }, stdio: ["pipe", "pipe", "pipe"] });
  children.push(child);
  const lines = [];
  for (const stream of [child.stdout, child.stderr]) createInterface({ input: stream }).on("line", (l) => lines.push(l));
  if (HALF) createInterface({ input: child.stdout }).on("line", (l) => console.log(`  jeu : ${l}`));
  child.on("exit", (code) => { child.over = code; });
  return { child, lines };
}
async function until(what, find, seconds = 30) {
  const start = Date.now();
  for (;;) {
    const found = await find();
    if (found) return found;
    if (Date.now() - start > seconds * 1000) throw new Error(`délai dépassé : ${what}`);
    await new Promise((done) => setTimeout(done, 50));
  }
}
const line = (program, start, seconds) => until(start, () => {
  if (program.child.over) throw new Error(`arrêté :\n${program.lines.slice(-25).join("\n")}`);
  return program.lines.find((l) => l.includes(start));
}, seconds).then((l) => l.slice(l.indexOf(start) + start.length).trim());

let browser, http;
try {
  let address = process.env.SE_RELAY;
  if (!address) {
    const relay = run(join(TARGET, "serelais"), ["--port", RELAY, "--key", join(dir, "relais.key")]);
    address = (await until("adresse du relais", () => relay.lines.find((l) => l.includes("serelais://"))))
      .match(/serelais:\/\/[^\s"]+/)[0];
  }
  const messages = execFileSync("cargo", ["test", ...(/release$/.test(TARGET) ? ["--release"] : []), "-p", "server", "--test", "entre_amis", "--no-run", "--message-format=json"], { maxBuffer: 1 << 30, stdio: ["ignore", "pipe", "ignore"] });
  const test = messages.toString().split("\n").filter(Boolean).map((l) => JSON.parse(l))
    .find((m) => m.executable && m.target?.name === "entre_amis").executable;
  const game = run(test, ["--ignored", "--nocapture", "with_a_friend_in_a_browser"], { SE_RELAY: address });
  const project = await line(game, "PROJET ", 60);
  const link = await line(game, "LIEN ");
  execFileSync(join(TARGET, "sebuild"), ["--web", project, "--out", web], { stdio: "inherit" });

  const types = { ".html": "text/html", ".js": "text/javascript", ".wasm": "application/wasm", ".json": "application/json" };
  http = createServer((request, answer) => {
    const path = decodeURIComponent(new URL(request.url, "http://page").pathname);
    const file = join(web, path === "/" ? "index.html" : path);
    if (path.includes("..") || !existsSync(file)) return answer.writeHead(404).end();
    answer.writeHead(200, { "content-type": types[extname(file)] ?? "application/octet-stream" });
    answer.end(readFileSync(file));
  }).listen(HTTP, "127.0.0.1");

  browser = await chromium.launch({
    executablePath: process.env.SE_PLAYWRIGHT_CHROMIUM,
    headless: !process.env.DISPLAY,
    args: ["--enable-unsafe-webgpu", "--enable-features=Vulkan", "--use-angle=swiftshader", "--ignore-gpu-blocklist"],
  });
  const page = await browser.newPage({ viewport: { width: 960, height: 540 } });
  page.on("console", (m) => console.log(`  page : ${m.text()}`));
  const shot = async (name) => {
    if (!process.env.SE_SHOT_DIR) return;
    const file = join(process.env.SE_SHOT_DIR, `${name}.png`);
    await page.screenshot({ path: file });
    // L'image du jeu se lit sur le GPU : sans carte graphique, une capture de la page reste blanche.
    await page.evaluate(() => { window.__toile_capture = null; window.__toile_want_capture = true; });
    const game = await until("image du jeu", () => page.evaluate(() => window.__toile_capture && Array.from(window.__toile_capture)), 3).catch(() => null);
    if (game) writeFileSync(file.replace(".png", "-jeu.png"), Buffer.from(game));
  };
  const status = async () => {
    const s = JSON.parse(await page.evaluate(() => window.__toile ?? "null"));
    if (s?.state === "error") throw new Error(`page : ${s.reason}`);
    return s;
  };
  const playing = async () => { const s = await status(); return s?.state === "connected" && s.transport === "amis" && s.player && s; };

  // Sans code ni serveur, la page demande le code.
  await page.goto(`http://127.0.0.1:${HTTP}/`);
  await until("champ du code", () => page.isVisible("#code"));
  await shot("amis-code");
  const [code, secret] = link.split("/").pop().split("#");
  const start = Date.now();
  await page.fill("#code-value", code.toLowerCase());
  await page.click("#code button");
  const first = await until("entrée par le code", playing, 60);
  console.log(`code ${code} : dans la partie en ${Date.now() - start} ms`, JSON.stringify(first).slice(0, 400));
  await new Promise((done) => setTimeout(done, 3000));
  await shot("amis-partie");

  // Une longue partie : la page doit rester dans le jeu, sans trou de plus d'une seconde.
  const last = async (what) => {
    const end = Date.now() + HALF;
    let out = 0;
    for (let n = 1; Date.now() < end; n++) {
      if (!(await playing())) out++;
      if (n % 60 === 0) console.log(`  page : ${JSON.stringify(await status()).slice(0, 500)}`);
      await new Promise((done) => setTimeout(done, 1000));
    }
    if (HALF) console.log(`page, ${what} : ${out} s hors du jeu`);
  };
  await last("avant la coupure");
  game.child.stdin.write("coupe\n");
  const cut = Date.now();
  await until("coupure vue", async () => !(await playing()), 15);
  await shot("amis-coupure");
  await until("retour chez le nouvel hôte", playing, 30);
  console.log(`hôte coupé : la page rejoue après ${Date.now() - cut} ms`);
  await shot("amis-reprise");
  await last("après la coupure");

  // Le lien complet, avec son secret : la page le garde.
  await page.goto(`http://127.0.0.1:${HTTP}/?code=${code}&name=Lien#${secret}`);
  await until("entrée par le lien", playing, 60);
  if (!page.url().endsWith(`#${secret}`)) throw new Error(`secret perdu : ${page.url()}`);
  game.child.stdin.write("fin\n");
  await line(game, "FIN");
  console.log(game.lines.filter((l) => l.startsWith("AMIS ")).pop());

  // Un code inconnu le dit, sans rien ouvrir.
  await page.goto(`http://127.0.0.1:${HTTP}/?code=234567`);
  console.log(`code inconnu : ${await until("refus", async () => {
    const text = await page.textContent("#hud");
    return text.startsWith("Erreur") && text;
  })}`);
  console.log("OK");
} catch (e) {
  console.error(e);
  process.exitCode = 1;
} finally {
  await browser?.close();
  http?.close();
  for (const child of children) child.kill();
}
