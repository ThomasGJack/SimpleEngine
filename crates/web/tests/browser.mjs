// Phase 38 (Toile) — validation : un joueur navigateur et un joueur PC se voient sur le
// même serveur.
//
// Lance le vrai serveur (section [web] ouverte), un joueur PC (`client --connect`, qui se
// déplace en carré), sert la page construite par `sebuild --web` et l'ouvre dans Chromium
// (Playwright), une fois en WebSocket avec le rendu WebGL2 de secours, puis en WebTransport
// avec WebGPU.
//
//   cargo build -p server -p client
//   cargo run -p se_build --bin sebuild -- --web --out target/toile
//   node crates/web/tests/browser.mjs [target/toile]
//
// Variables : SE_SERVER_BIN, SE_CLIENT_BIN (défaut target/debug/…), SE_SHOT_DIR (captures),
// SE_PLAYWRIGHT_CHROMIUM (chemin de Chromium s'il n'est pas celui de Playwright).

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
for (const f of [join(webDir, "index.html"), serverBin, clientBin]) {
  if (!existsSync(f)) throw new Error(`introuvable : ${f} (voir l'en-tête du script)`);
}

const UDP = 5640, WS = 5641, WT = 5642, HTTP = 5643;
const dir = mkdtempSync(join(tmpdir(), "toile-"));
const config = join(dir, "toile.seserver");
writeFileSync(config, `version = 1
name = "Toile"
bind = "127.0.0.1"
port = ${UDP}
slots = 8

[web]
websocket_port = ${WS}
webtransport_port = ${WT}
`);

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

const types = { ".html": "text/html", ".js": "text/javascript", ".wasm": "application/wasm" };
const http = createServer((req, res) => {
  const path = join(webDir, decodeURIComponent(new URL(req.url, "http://x").pathname));
  if (!path.startsWith(webDir) || !existsSync(path)) { res.writeHead(404); res.end(); return; }
  res.writeHead(200, { "content-type": types[extname(path)] ?? "application/octet-stream" });
  res.end(readFileSync(path === webDir ? join(webDir, "index.html") : path));
}).listen(HTTP, "127.0.0.1");

let failed = false;
const browser = await chromium.launch({
  executablePath: process.env.SE_PLAYWRIGHT_CHROMIUM,
  args: ["--enable-unsafe-webgpu", "--enable-features=Vulkan", "--use-angle=swiftshader",
         "--ignore-gpu-blocklist"],
});
try {
  const server = run(serverBin, ["--config", config, "--headless", "--seconds", "90"], "serveur");
  const query = await waitFor("adresse navigateur du serveur", () =>
    server.log.match(/index\.html\?(\S+)/)?.[1]);
  const params = new URLSearchParams(query);
  const pc = run(clientBin, ["--connect", `127.0.0.1:${UDP}`, "--name", "PC", "--bot", "carre",
                             "--headless", "--seconds", "80"], "client PC");

  for (const transport of ["ws", "wt"]) {
    const only = new URLSearchParams();
    for (const [k, v] of params) if (k.startsWith(transport) || (transport === "wt" && k === "cert")) only.set(k, v);
    only.set("name", `Navigateur-${transport}`);
    // WebSocket : rendu WebGL2 de secours (et capture lisible : Chromium sans écran ne
    // capture pas un canvas WebGPU) ; WebTransport : WebGPU.
    if (transport === "ws") only.set("backend", "webgl");
    const page = await browser.newPage({ viewport: { width: 900, height: 600 } });
    const logs = [];
    page.on("console", (m) => logs.push(m.text()));
    await page.goto(`http://127.0.0.1:${HTTP}/index.html?${only}`);
    try {
      const status = await waitFor(`${transport} : connexion et joueur PC visible`, async () => {
        const raw = await page.evaluate(() => window.__toile ?? null);
        if (!raw) return null;
        const s = JSON.parse(raw);
        if (s.state === "error") throw new Error(`page : ${s.reason}`);
        const pc = s.entities?.find((e) => !e.own);
        return s.state === "connected" && pc && s.entities.some((e) => e.own) ? s : null;
      });
      const pcId = status.entities.find((e) => !e.own).net_id;
      const pos = (s) => s.entities.find((e) => e.net_id === pcId)?.position;
      const before = pos(status);
      await page.keyboard.down("ArrowRight");
      await sleep(1500);
      await page.keyboard.up("ArrowRight");
      const after = JSON.parse(await page.evaluate(() => window.__toile));
      const moved = Math.hypot(pos(after)[0] - before[0], pos(after)[1] - before[1]);
      const own = after.entities.find((e) => e.own);
      console.log(`${transport} : ${after.transport} + ${after.backend}, ${after.entities.length} entités, ` +
                  `joueur PC déplacé de ${moved.toFixed(2)} m, joueur navigateur en x = ${own.position[0].toFixed(2)}`);
      if (moved < 0.5) throw new Error(`${transport} : le joueur PC ne bouge pas dans le navigateur`);
      if (own.position[0] < 1) throw new Error(`${transport} : le joueur navigateur n'avance pas`);
      if (shots) await page.screenshot({ path: join(shots, `toile_${transport}.png`) });
      if (process.env.SE_VERBOSE) console.log(logs.join("\n"));
      const name = `Navigateur-${transport}`;
      await waitFor(`le serveur accueille ${name}`, () => server.log.includes(`+ ${name}`), 5000);
      // Et le joueur PC voit le joueur navigateur (son client affiche 2 entités).
      const mark = pc.log.length;
      await waitFor("le joueur PC voit le joueur navigateur", () =>
        pc.log.slice(mark).includes("| 2 entités"), 8000);
    } catch (e) {
      console.error(`console de la page :\n${logs.join("\n")}`);
      throw e;
    }
    await page.close();
  }
  console.log("OK : joueurs navigateur (WebSocket, WebTransport) et joueur PC sur le même serveur");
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
