// Le jeu, seul dans son cadre : une origine à part, sans réseau, sans accès à la page ni aux
// autres jeux. La page lui donne ses fichiers ; il lui rend les parties à garder.

const page = (kind, value) => parent.postMessage({ kind, value }, "*");
const fail = (error) => page("fin", String(error?.message ?? error).replace(/^Error: /, ""));
addEventListener("error", (e) => fail(e.error ?? e.message));
addEventListener("unhandledrejection", (e) => fail(e.reason));
addEventListener("contextmenu", (e) => e.preventDefault());

// Le navigateur n'ouvre le son qu'après un geste du joueur, et le jeu se tait en arrière-plan.
const sounds = new Set();
const Context = globalThis.AudioContext;
if (Context) {
  globalThis.AudioContext = class extends Context {
    constructor(options) {
      super(options);
      sounds.add(this);
    }
    close() {
      sounds.delete(this);
      return super.close();
    }
  };
}
const wake = () => document.hidden || sounds.forEach((s) => s.state === "suspended" && s.resume());
for (const gesture of ["pointerdown", "pointerup", "keydown"]) addEventListener(gesture, wake, true);
document.addEventListener("visibilitychange", () => {
  if (document.hidden) sounds.forEach((s) => s.suspend());
  else wake();
});

const url = (text) => URL.createObjectURL(new Blob([text], { type: "text/javascript" }));

addEventListener("message", async ({ data, source }) => {
  if (source !== parent || data.kind !== "jeu") return;
  try {
    const wasiUrl = url(data.wasi);
    const wasi = await import(wasiUrl);
    const engine = await import(url(data.engine.replaceAll('"./wasi.js"', JSON.stringify(wasiUrl))));
    wasi.put("/jeu/data.sepak", new Uint8Array(data.pak));
    for (const [path, content] of data.saves) wasi.put(path, new Uint8Array(content));
    const ready = await engine.default({ module_or_path: data.wasm });
    wasi.attach(ready.memory, (path, content) => {
      if (!path.includes("/cache/")) page("partie", [path, content ? content.slice() : null]);
    });
    engine.boot();
    engine.start("/jeu/data.sepak", (kind, text) => page(kind, text ?? null));
    const canvas = document.querySelector("canvas");
    canvas?.focus();
    addEventListener("pointerdown", () => canvas?.focus(), true);
  } catch (error) {
    fail(error);
  }
});
page("pret");
