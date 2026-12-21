// Phase 38 (Toile) — validation : un joueur navigateur et un joueur PC se voient sur le
// même serveur, et le navigateur dessine les vrais sprites et modèles du jeu.
//
// Lance le vrai serveur (section [web] ouverte), un joueur PC (`client --connect`, qui se
// déplace en carré), sert la page construite par `sebuild --web` (et le dossier `assets/`
// du dépôt) et l'ouvre dans Chromium (Playwright) :
// 1. monde 2D, WebSocket + WebGL2 de secours puis WebTransport + WebGPU : les joueurs sont
//    dessinés avec leur sprite (`player_sprite`) ;
// 2. monde 3D (village `monde3d.sescene`, joueurs en `personnage.glb` animés), WebTransport
//    + WebGPU : le rendu 3D du moteur dessine la carte et les joueurs.
//
//   cargo build -p server -p client
//   cargo run -p se_build --bin sebuild -- --web --out target/toile
//   node crates/web/tests/browser.mjs [target/toile]
//
// Variables : SE_SERVER_BIN, SE_CLIENT_BIN (défaut target/debug/…), SE_SHOT_DIR (captures),
// SE_ASSETS (dossier d'assets servi en /assets, défaut assets), SE_PLAYWRIGHT_CHROMIUM
// (chemin de Chromium s'il n'est pas celui de Playwright).
//
// WebGPU : Chromium sans écran (headless) perd son GPU WebGPU logiciel dès qu'un canvas
// est présenté ; avec un écran (DISPLAY, ex. Xvfb), le navigateur est lancé fenêtré. Les
// captures viennent de la page elle-même (`window.__toile_capture`, image lue sur le GPU).

import { spawn } from "node:child_process";
import { createServer } from "node:http";
import { mkdtempSync, readFileSync, writeFileSync, existsSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, extname, resolve } from "node:path";
import { createRequire } from "node:module";

// `require` suit NODE_PATH (Playwright installé globalement ou dans le projet).
const { chromium } = createRequire(import.meta.url)("playwright");

const webDir = resolve(process.argv[2] ?? "target/toile");
const serverBin = process.env.SE_SERVER_BIN ?? "target/debug/server";
const clientBin = process.env.SE_CLIENT_BIN ?? "target/debug/client";
const shots = process.env.SE_SHOT_DIR;
const assetsDir = resolve(process.env.SE_ASSETS ?? "assets");
for (const f of [join(webDir, "index.html"), serverBin, clientBin]) {
  if (!existsSync(f)) throw new Error(`introuvable : ${f} (voir l'en-tête du script)`);
}

const HTTP = 5643;
const dir = mkdtempSync(join(tmpdir(), "toile-"));
function serverConfig(name, udp, extra) {
  const path = join(dir, `${name}.seserver`);
  writeFileSync(path, `version = 1
name = "Toile ${name}"
bind = "127.0.0.1"
port = ${udp}
slots = 8
${extra}
[web]
websocket_port = ${udp + 1}
webtransport_port = ${udp + 2}
`);
  return path;
}

const children = [];
function run(bin, args, name) {
  const child = spawn(bin, args, { stdio: ["ignore", "pipe", "pipe"] });
  child.log = "";
  const keep = (d) => { child.log += d.toString(); };
  child.stdout.on("data", keep);
  child.stderr.on("data", keep);
  child.name = name;
  children.push(child);
  return child;
}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function waitFor(what, fn, ms = 20000) {
  const start = Date.now();
  for (;;) {
    const v = await fn();
    if (v) return v;
    if (Date.now() - start > ms) throw new Error(`délai dépassé : ${what}`);
    await sleep(200);
  }
}

const types = { ".html": "text/html", ".js": "text/javascript", ".wasm": "application/wasm",
                ".png": "image/png", ".glb": "model/gltf-binary" };
const http = createServer((req, res) => {
  const url = decodeURIComponent(new URL(req.url, "http://x").pathname);
  const [root, rel] = url.startsWith("/assets/") ? [assetsDir, url.slice(7)] : [webDir, url];
  const path = join(root, rel);
  if (!path.startsWith(root) || !existsSync(path)) { res.writeHead(404); res.end(); return; }
  res.writeHead(200, { "content-type": types[extname(path)] ?? "application/octet-stream" });
  res.end(readFileSync(path === webDir ? join(webDir, "index.html") : path));
}).listen(HTTP, "127.0.0.1");

let failed = false;
const browser = await chromium.launch({
  executablePath: process.env.SE_PLAYWRIGHT_CHROMIUM,
  headless: !process.env.DISPLAY,
  args: ["--enable-unsafe-webgpu", "--enable-features=Vulkan", "--use-angle=swiftshader",
         "--ignore-gpu-blocklist"],
});
const status = async (page) => {
  const raw = await page.evaluate(() => window.__toile ?? null);
  if (!raw) return null;
  const s = JSON.parse(raw);
  if (s.state === "error") throw new Error(`page : ${s.reason}`);
  return s;
};

async function scenario({ label, udp, transports, check, extra = "" }) {
  const config = serverConfig(label, udp, extra);
  const server = run(serverBin, ["--config", config, "--headless", "--seconds", "90"], `serveur ${label}`);
  const query = await waitFor("adresse navigateur du serveur", () =>
    server.log.match(/index\.html\?(\S+)/)?.[1]);
  const params = new URLSearchParams(query);
  const pc = run(clientBin, ["--connect", `127.0.0.1:${udp}`, "--name", "PC", "--bot", "carre",
                             "--headless", "--seconds", "80"], `client PC ${label}`);

  for (const transport of transports) {
    const only = new URLSearchParams();
    for (const [k, v] of params) if (k.startsWith(transport) || (transport === "wt" && k === "cert")) only.set(k, v);
    only.set("name", `Navigateur-${label}-${transport}`);
    // WebSocket : rendu WebGL2 de secours (et capture lisible : Chromium sans écran ne
    // capture pas toujours un canvas WebGPU) ; WebTransport : WebGPU.
    if (transport === "ws") only.set("backend", "webgl");
    const page = await browser.newPage({ viewport: { width: 900, height: 600 } });
    const logs = [];
    page.on("console", (m) => logs.push(m.text()));
    if (process.env.SE_DEBUG_GPU) await page.addInitScript(() => {
      const d = GPUDevice.prototype.destroy;
      GPUDevice.prototype.destroy = function () { console.log("GPUDevice.destroy " + new Error().stack); return d.call(this); };
      const rd = GPUAdapter.prototype.requestDevice;
      GPUAdapter.prototype.requestDevice = function (...a) { console.log("requestDevice " + JSON.stringify(a)); return rd.apply(this, a); };
    });
    await page.goto(`http://127.0.0.1:${HTTP}/index.html?${only}`);
    try {
      const first = await waitFor(`${label}/${transport} : connexion et joueur PC visible`, async () => {
        const s = await status(page);
        const other = s?.entities?.find((e) => !e.own && e.name === "PC");
        return s?.state === "connected" && other && s.entities.some((e) => e.own) ? s : null;
      });
      const pcId = first.entities.find((e) => e.name === "PC").net_id;
      const pos = (s) => s.entities.find((e) => e.net_id === pcId)?.position;
      const before = pos(first);
      const ownBefore = first.entities.find((e) => e.own).position;
      // Flèche droite tenue jusqu'à ce que les deux joueurs aient bougé (au plus 8 s : le
      // rendu 3D logiciel de Chromium sans GPU tourne à quelques images par seconde).
      await page.keyboard.down("ArrowRight");
      let after, moved = 0, advanced = 0;
      const start = Date.now();
      while (Date.now() - start < 8000) {
        await sleep(300);
        after = await status(page);
        moved = Math.hypot(pos(after)[0] - before[0], pos(after)[1] - before[1]);
        advanced = after.entities.find((e) => e.own).position[0] - ownBefore[0];
        if (moved >= 0.5 && advanced >= 1 && Date.now() - start >= 1500) break;
      }
      await page.keyboard.up("ArrowRight");
      if (moved < 0.5) throw new Error(`${transport} : le joueur PC ne bouge pas dans le navigateur`);
      if (advanced < 1) throw new Error(`${transport} : le joueur navigateur n'avance pas`);
      // Rendu : les vrais sprites / modèles, une fois les fichiers téléchargés.
      const drawn = await waitFor(`${label}/${transport} : rendu des assets du jeu`, async () => {
        const s = await status(page);
        return s?.render && check(s.render) ? s : null;
      });
      const r = drawn.render;
      console.log(`${label}/${transport} : ${after.transport} + ${after.backend}, ${after.entities.length} entités, ` +
                  `joueur PC déplacé de ${moved.toFixed(2)} m, navigateur avancé de ${advanced.toFixed(2)} m ; ` +
                  `rendu ${r.mode} : ${r.sprites} sprite(s), ${r.models} modèle(s) dont ${r.animated} animé(s), ` +
                  `${r.markers} repère(s)${r.errors.length ? `, erreurs : ${r.errors.join(" | ")}` : ""}`);
      if (shots) {
        // Capture lue sur le GPU par la page (WebGPU) ; sinon (WebGL2) capture de Chromium.
        const file = join(shots, `toile_${label}_${transport}.png`);
        await page.evaluate(() => { window.__toile_capture = null; window.__toile_want_capture = true; });
        const png = await waitFor("capture de la page", () =>
          page.evaluate(() => window.__toile_capture ? Array.from(window.__toile_capture) : null), 3000)
          .catch(() => null);
        if (png) writeFileSync(file, Buffer.from(png));
        else await page.screenshot({ path: file });
      }
      if (process.env.SE_VERBOSE) console.log(logs.join("\n"));
      const name = `Navigateur-${label}-${transport}`;
      await waitFor(`le serveur accueille ${name}`, () => server.log.includes(`+ ${name}`), 5000);
      // Et le joueur PC voit le joueur navigateur (son client compte une entité de plus).
      const mark = pc.log.length;
      const counts = () => [...pc.log.slice(mark).matchAll(/\| (\d+) entités/g)].map((m) => +m[1]);
      await waitFor("le joueur PC voit le joueur navigateur", () => counts().length > 0, 8000);
    } catch (e) {
      console.error(`console de la page :\n${logs.join("\n")}`);
      throw e;
    }
    await page.close();
  }
  server.kill();
  pc.kill();
}

const only = process.env.SE_ONLY; // « 2d » ou « 3d » : un seul scénario (mise au point)
try {
  if (only !== "3d") await scenario({
    label: "2d",
    udp: 5640,
    transports: ["ws", "wt"],
    // Les deux joueurs avec leur sprite (smiley), plus aucun repère d'attente, sans erreur.
    check: (r) => r.mode === "2d" && r.sprites >= 2 && r.markers === 0 && r.errors.length === 0,
  });
  if (only !== "2d") await scenario({
    label: "3d",
    udp: 5650,
    extra: `scene = "${join(assetsDir, "scenes/monde3d.sescene").replaceAll("\\", "/")}"
spawn = [0.0, -6.0]
player_model = "models/personnage.glb"
walk_clip = "marche"
idle_clip = "repos"
`,
    transports: ["wt"],
    // La carte et les deux joueurs en modèles, les joueurs animés, sans erreur.
    check: (r) => r.mode === "3d" && r.models >= 3 && r.animated >= 2 && r.markers === 0 &&
      r.errors.length === 0,
  });
  console.log("OK : joueurs navigateur (WebSocket, WebTransport) et joueur PC sur le même serveur, " +
              "sprites 2D et modèles 3D animés dessinés par le moteur");
} catch (e) {
  failed = true;
  console.error(`ÉCHEC : ${e.message}`);
  for (const c of children) console.error(`--- ${c.name} ---\n${c.log.slice(-3000)}`);
} finally {
  await browser.close();
  http.close();
  for (const c of children) c.kill();
}
process.exit(failed ? 1 : 0);
