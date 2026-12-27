// Ouvre un jeu exporté dans Chromium et y joue :
//   node crates/page/tests/jouer.mjs <dossier exporté | adresse> [touches] [captures]
// `touches` : codes séparés par des virgules, tenus une seconde chacun (« KeyD,Space »), ou un doigt
// posé à x % de la largeur du jeu et y % de sa hauteur (« @15-80 »).
// SE_WEBGL=1 : un navigateur sans WebGPU (jeux 2D). SE_TELEPHONE=1 : écran et doigts d'un téléphone. SE_REVENIR=1 : une deuxième
// visite, pour retrouver ses parties. SE_PATIENCE : secondes d'attente (60).
import { createServer } from "node:http";
import { readFile, writeFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { extname, join, normalize } from "node:path";

const { chromium, devices } = createRequire(import.meta.url)("playwright");
const [target, keys = "", shots = ""] = process.argv.slice(2);
const patience = Number(process.env.SE_PATIENCE ?? 60) * 1000;
const types = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".json": "application/json", ".svg": "image/svg+xml", ".png": "image/png" };

let address = target;
let server;
if (!/^https?:/.test(target)) {
  server = createServer(async (request, answer) => {
    const path = normalize(decodeURIComponent(request.url.split("?")[0])).replace(/\/$/, "/index.html");
    try {
      const body = await readFile(join(target, path));
      answer.writeHead(200, { "content-type": types[extname(path)] ?? "application/octet-stream" }).end(body);
    } catch {
      answer.writeHead(404).end();
    }
  }).listen(0, "127.0.0.1");
  await new Promise((ready) => server.on("listening", ready));
  address = `http://127.0.0.1:${server.address().port}/`;
}

const browser = await chromium.launch({
  // Avec un écran (`xvfb-run -a`), les captures montrent aussi le jeu.
  headless: !process.env.DISPLAY,
  args: ["--enable-unsafe-webgpu", "--enable-features=Vulkan", "--use-angle=swiftshader", "--ignore-gpu-blocklist", "--disable-gpu-watchdog"],
});
// Le cadre du jeu a son propre processus, que Chromium n'agrandit pas comme la page quand il imite
// un téléphone : à l'échelle 1, les doigts tombent au bon endroit dans les deux.
const context = await browser.newContext(process.env.SE_TELEPHONE ? { ...devices["Pixel 7 landscape"], deviceScaleFactor: 1 } : { viewport: { width: 1280, height: 900 } });
if (process.env.SE_WEBGL) await context.addInitScript(() => delete Navigator.prototype.gpu);
// Relit le canevas WebGPU juste après l'image que le jeu vient de dessiner.
await context.addInitScript(() => {
  const proto = globalThis.GPUCanvasContext?.prototype;
  if (!proto) return;
  let settings, texture, last, wanted;
  const { configure, getCurrentTexture } = proto;
  const { submit } = GPUQueue.prototype;
  proto.configure = function (asked) {
    settings = { ...asked, usage: (asked.usage ?? 16) | GPUTextureUsage.COPY_SRC };
    return configure.call(this, settings);
  };
  // L'image est finie quand le jeu demande la suivante : la dernière copie est la bonne.
  proto.getCurrentTexture = function () {
    if (last && wanted) [wanted, last] = [wanted(last), null];
    return (texture = getCurrentTexture.call(this));
  };
  GPUQueue.prototype.submit = function (orders) {
    submit.call(this, orders);
    if (!wanted || !texture) return;
    const { width, height } = texture;
    const row = Math.ceil((width * 4) / 256) * 256;
    const { device } = settings;
    const buffer = device.createBuffer({ size: row * height, usage: GPUBufferUsage.COPY_DST | GPUBufferUsage.MAP_READ });
    const copy = device.createCommandEncoder();
    copy.copyTextureToBuffer({ texture }, { buffer, bytesPerRow: row }, [width, height]);
    submit.call(this, [copy.finish()]);
    last = { buffer, width, height, row };
  };
  globalThis.lireImage = async () => {
    const { buffer, width, height, row } = await new Promise((ready) => { wanted = (image) => void ready(image); });
    const { format } = settings;
    await buffer.mapAsync(GPUMapMode.READ);
    const read = new Uint8Array(buffer.getMappedRange());
    const image = new ImageData(width, height);
    const [r, b] = format.startsWith("bgra") ? [2, 0] : [0, 2];
    for (let y = 0; y < height; y += 1) {
      for (let x = 0; x < width; x += 1) {
        const [from, to] = [y * row + x * 4, (y * width + x) * 4];
        image.data[to] = read[from + r];
        image.data[to + 1] = read[from + 1];
        image.data[to + 2] = read[from + b];
        image.data[to + 3] = 255;
      }
    }
    const canvas = Object.assign(document.createElement("canvas"), { width, height });
    canvas.getContext("2d").putImageData(image, 0, 0);
    return canvas.toDataURL("image/png");
  };
});
const page = await context.newPage();
// Au fil de l'eau : un jeu 3D sans carte graphique met du temps à avancer.
const lines = { push: (line) => console.log(line) };
// Un dessin refusé par la carte graphique laisse un écran vide, puis se répète à chaque image : le
// premier suffit, et l'essai échoue.
let refused = null;
page.on("console", (m) => {
  const bad = /erreur validation|\[Invalid |Error while parsing WGSL/.test(m.text());
  if (bad && refused) return;
  if (bad) refused = m.text().split("\n")[0];
  lines.push(`[${m.type()}] ${m.text()}`);
});
page.on("requestfailed", (r) => lines.push(`[réseau] ${r.url()} : ${r.failure()?.errorText}`));
page.on("response", (r) => r.ok() || lines.push(`[réseau] ${r.status()} ${r.url()}`));
page.on("pageerror", (e) => lines.push(`[page] ${e.message}`));
const shot = async (name) => {
  if (!shots) return;
  await page.screenshot({ path: join(shots, `${name}.png`) }).catch(() => console.log(`capture « ${name} » impossible`));
  // Sans carte graphique, la capture de page ne montre pas le jeu : son image est relue à part.
  if (process.env.SE_WEBGL) return;
  const image = await page.frames()[1]?.evaluate(() => globalThis.lireImage?.()).catch(() => null);
  if (image) await writeFile(join(shots, `${name}-jeu.png`), Buffer.from(image.split(",")[1], "base64"));
};
// Un doigt posé à `x` % de la largeur du jeu et `y` % de sa hauteur.
const fingers = await context.newCDPSession(page);
const touch = async (type, at) => {
  const box = await page.locator("iframe").boundingBox();
  const point = at && { x: box.x + (box.width * at[0]) / 100, y: box.y + (box.height * at[1]) / 100 };
  await fingers.send("Input.dispatchTouchEvent", { type, touchPoints: point ? [point] : [] });
};
let failed = null;
try {
  await page.goto(address);
  await shot("page");
  await (process.env.SE_TELEPHONE ? page.tap("#jouer") : page.click("#jouer"));
  await page.waitForFunction(() => document.documentElement.dataset.image || !document.getElementById("probleme").hidden, null, { timeout: patience });
  const problem = await page.locator("#probleme").textContent();
  if (problem) throw new Error(problem);
  console.log(`première image : ${await page.evaluate(() => document.documentElement.dataset.image)} ms après le clic`);
  await page.waitForTimeout(1500);
  await shot("depart");
  for (const key of keys.split(",").filter(Boolean)) {
    const finger = /^@(\d+)-(\d+)$/.exec(key)?.slice(1).map(Number);
    if (finger) await touch("touchStart", finger);
    else await page.keyboard.down(key);
    await page.waitForTimeout(1000);
    await shot(key);
    if (finger) await touch("touchEnd");
    else await page.keyboard.up(key);
  }
  // Une deuxième visite : les parties gardées par le navigateur doivent revenir.
  if (process.env.SE_REVENIR) {
    console.log("— deuxième visite —");
    await page.reload();
    await page.click("#jouer");
    await page.waitForFunction(() => document.documentElement.dataset.image, null, { timeout: patience });
    await page.waitForTimeout(6000);
  }
  const end = await page.locator("#probleme").textContent();
  if (end) throw new Error(end);
  if (refused) throw new Error(`dessin refusé par le navigateur : ${refused}`);
} catch (error) {
  failed = error;
  await shot("probleme");
}
await browser.close();
server?.close();
if (failed) {
  console.error(`échec : ${failed.message}`);
  process.exit(1);
}
