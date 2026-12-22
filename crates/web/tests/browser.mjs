// Phase 38 (Toile) — validation : un joueur navigateur et un joueur PC se voient sur le
// même serveur, et le navigateur dessine les vrais sprites et modèles du jeu.
//
// Lance le vrai serveur (section [web] ouverte), un joueur PC (`client --connect`, qui se
// déplace en carré), sert la page construite par `sebuild --web` (et le dossier `assets/`
// du dépôt) et l'ouvre dans Chromium (Playwright) :
// 1. monde 2D, WebSocket + WebGL2 de secours puis WebTransport + WebGPU : les joueurs sont
//    dessinés avec leur sprite (`player_sprite`) ;
// 2. monde 3D (village `monde3d.sescene`, joueurs en `personnage.glb` animés), WebTransport
//    + WebGPU : le rendu 3D du moteur dessine la carte et les joueurs ;
// 3. mode sécurisé (`secure = true`, clé SE_NET_KEY) : un « service de connexion » (rôle
//    `login` d'admin.toml) demande à la console d'admin un jeton par joueur
//    (`admin_connect_token`) ; le joueur PC (UDP) et les joueurs navigateur (WebTransport,
//    WebSocket) entrent avec leur jeton, et une page sans jeton est refusée.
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
import { createHash, randomBytes } from "node:crypto";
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
function run(bin, args, name, env = process.env) {
  const child = spawn(bin, args, { stdio: ["ignore", "pipe", "pipe"], env });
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
                ".png": "image/png", ".glb": "model/gltf-binary", ".ogg": "audio/ogg", ".wav": "audio/wav" };
const http = createServer((req, res) => {
  const url = decodeURIComponent(new URL(req.url, "http://x").pathname);
  const [root, rel] = url.startsWith("/assets/") ? [assetsDir, url.slice(7)] : [webDir, url];
  const path = join(root, rel);
  if (!path.startsWith(root) || !existsSync(path)) { res.writeHead(404); res.end(); return; }
  // CSP stricte, comme sur un vrai site (se.simplegames.fr) : aucun script en ligne permis.
  res.writeHead(200, { "content-type": types[extname(path)] ?? "application/octet-stream",
                       "content-security-policy": "script-src 'self' 'wasm-unsafe-eval'" });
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

// Mode sécurisé : jeton d'un joueur demandé à la console d'admin, comme le ferait le
// service de connexion du jeu (rôle `login`).
const LOGIN_TOKEN = "jeton-du-service-de-connexion";
async function connectToken(adminPort, transport) {
  const res = await fetch(`http://127.0.0.1:${adminPort}/api/call`, {
    method: "POST",
    headers: { "content-type": "application/json", authorization: `Bearer ${LOGIN_TOKEN}` },
    body: JSON.stringify({ tool: "admin_connect_token", args: { transport } }),
  });
  const text = await res.text();
  if (!res.ok) throw new Error(`admin_connect_token (${transport}) : HTTP ${res.status} ${text}`);
  const json = JSON.parse(text);
  const out = json.result ?? json;
  const found = (o) => o && typeof o === "object"
    ? (o.token ? o : Object.values(o).map(found).find(Boolean)) : null;
  const token = found(out);
  if (!token) throw new Error(`admin_connect_token : réponse sans jeton : ${text}`);
  return token;
}

async function scenario({ label, udp, transports, check, extra = "", secure = false }) {
  const config = serverConfig(label, udp, extra);
  const env = { ...process.env };
  const serverArgs = ["--config", config, "--headless", "--seconds", "90"];
  const adminPort = udp + 9;
  if (secure) {
    env.SE_NET_KEY = randomBytes(32).toString("hex");
    const admin = join(dir, `${label}-admin.toml`);
    writeFileSync(admin, `version = 1
[web]
port = ${adminPort}

[[admins]]
name = "connexion"
role = "login"
token_sha256 = "${createHash("sha256").update(LOGIN_TOKEN).digest("hex")}"
`);
    serverArgs.push("--admin-config", admin);
  }
  const server = run(serverBin, serverArgs, `serveur ${label}`, env);
  const query = await waitFor("adresse navigateur du serveur", () =>
    server.log.match(/index\.html\?(\S+)/)?.[1]);
  const params = new URLSearchParams(query);
  const pcArgs = ["--connect", `127.0.0.1:${udp}`, "--name", "PC", "--bot", "carre",
                  "--headless", "--seconds", "80"];
  if (secure) {
    await waitFor("console d'admin", () => fetch(`http://127.0.0.1:${adminPort}/`).then(() => true, () => false));
    pcArgs.push("--connect-token", (await connectToken(adminPort, "udp")).token);
    // Sans jeton, le serveur sécurisé ne laisse pas entrer la page.
    const page = await browser.newPage();
    await page.goto(`http://127.0.0.1:${HTTP}/index.html?${params}&name=SansJeton`);
    await sleep(3000);
    const s = await status(page);
    if (s?.state === "connected") throw new Error("une page sans jeton est entrée sur le serveur sécurisé");
    if (server.log.includes("+ SansJeton")) throw new Error("le serveur sécurisé a accueilli une page sans jeton");
    console.log(`${label} : page sans jeton refusée (état ${s?.state ?? "aucun"})`);
    await page.close();
  }
  const pc = run(clientBin, pcArgs, `client PC ${label}`);

  for (const transport of transports) {
    const only = new URLSearchParams();
    if (secure) {
      // Jeton propre à ce joueur ; il porte l'adresse du serveur.
      const t = await connectToken(adminPort, transport === "wt" ? "webtransport" : "websocket");
      for (const [k, v] of new URLSearchParams(t.page_query)) only.set(k, v);
    } else {
      for (const [k, v] of params) if (k.startsWith(transport) || (transport === "wt" && k === "cert")) only.set(k, v);
    }
    only.set("name", `Navigateur-${label}-${transport}`);
    // WebSocket : rendu WebGL2 de secours (et capture lisible : Chromium sans écran ne
    // capture pas toujours un canvas WebGPU) ; WebTransport : WebGPU.
    if (transport === "ws") only.set("backend", "webgl");
    const page = await browser.newPage({ viewport: { width: 900, height: 600 } });
    const logs = [];
    page.on("console", (m) => logs.push(m.text()));
    page.on("pageerror", (e) => logs.push(`erreur de la page : ${e.message}\n${e.stack ?? ""}`));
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
      if (moved < 0.5) throw new Error(`${transport} : le joueur PC ne bouge pas dans le navigateur ` + JSON.stringify({...after, entities: undefined}));
      if (advanced < 1) throw new Error(`${transport} : le joueur navigateur n'avance pas ` + JSON.stringify({...after, entities: undefined}));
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
      console.error(`dernier état : ${JSON.stringify({ ...(await status(page).catch(() => null)), entities: undefined })}`);
      throw e;
    }
    await page.close();
  }
  server.kill();
  pc.kill();
}

const only = process.env.SE_ONLY; // « 2d », « 3d », « 3d-webgl » ou « secure » : un seul scénario
try {
  if (!only || only === "2d") await scenario({
    label: "2d",
    udp: 5640,
    transports: ["ws", "wt"],
    // Les deux joueurs avec leur sprite (smiley), plus aucun repère d'attente, sans erreur.
    check: (r) => r.mode === "2d" && r.sprites >= 2 && r.markers === 0 && r.errors.length === 0,
  });
  if (!only || only === "3d") await scenario({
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
  // Jeu 3D sur un navigateur sans WebGPU : vue simplifiée et raison publiée, pas d'écran vide.
  if (!only || only === "3d-webgl") await scenario({
    label: "3d-webgl",
    udp: 5670,
    extra: `scene = "${join(assetsDir, "scenes/monde3d.sescene").replaceAll("\\", "/")}"
spawn = [0.0, -6.0]
player_model = "models/personnage.glb"
`,
    transports: ["ws"],
    check: (r) => r.mode === "2d" && r.markers >= 2 && r.errors.some((e) => e.includes("WebGPU")),
  });
  if (!only || only === "secure") await scenario({
    label: "secure",
    udp: 5660,
    extra: "secure = true\n",
    secure: true,
    transports: ["ws", "wt"],
    check: (r) => r.mode === "2d" && r.sprites >= 2 && r.markers === 0 && r.errors.length === 0,
  });
  console.log("OK : joueurs navigateur (WebSocket, WebTransport) et joueur PC sur le même serveur, " +
              "sprites 2D et modèles 3D animés dessinés par le moteur, mode sécurisé avec jetons");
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
