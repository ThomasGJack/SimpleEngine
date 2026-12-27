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

// ── Carte graphique ─────────────────────────────────────────────────────────────────────
//
// Une scène 3D demande une quarantaine de gros programmes de dessin. Créés un par un, ils occupent
// tout le navigateur : vingt secondes et plus sous Windows, qui finit par croire la carte bloquée
// et la coupe. Pendant la préparation (`seGpuBatch`), ils sont donc demandés tous ensemble, sur
// tous les cœurs, les plus longs dès l'ouverture ; les ordres de dessin attendent dans `line`, puis
// partent dans le même ordre. Hors préparation, rien n'est retenu.

let batch = false;
const line = [];
const making = new Set();
let made = 0;
let sending = false;
const held = () => batch || line.length > 0;
const real = (value) => (value?.taped ? value.real : value);
// Le programme réutilise sa mémoire dès le retour de l'appel : ses données sont copiées.
const kept = (value) => (ArrayBuffer.isView(value) ? value.slice() : value);

async function send() {
  if (sending) return;
  sending = true;
  const since = performance.now();
  try {
    while (line.length > 0 || making.size > 0) {
      while (making.size > 0) await Promise.all(making);
      line[0]?.();
      line.shift();
    }
    if (made > 0) console.log(`${made} programmes de dessin préparés en ${((performance.now() - since) / 1000).toFixed(1)} s`);
  } catch (error) {
    fail(error);
  }
  made = 0;
  sending = false;
}

function later(run) {
  line.push(run);
  send();
}

if (globalThis.GPUDevice) {
  const own = (type) => Object.getOwnPropertyNames(type.prototype)
    .filter((name) => typeof Object.getOwnPropertyDescriptor(type.prototype, name).value === "function" && name !== "constructor");
  // Un objet qui note ses appels sur `tape` au lieu de les faire.
  const taped = (type, children = {}) => {
    class Taped {
      taped = true;
      label = "";
      constructor(tape) {
        this.tape = tape;
      }
    }
    for (const name of own(type)) {
      Taped.prototype[name] = function (...args) {
        const child = children[name]?.(this.tape);
        this.tape.push([this, name, args.map(kept), child]);
        return child;
      };
    }
    return Taped;
  };
  const RenderPass = taped(GPURenderPassEncoder);
  const ComputePass = taped(GPUComputePassEncoder);
  const Encoder = taped(GPUCommandEncoder, {
    beginRenderPass: (tape) => new RenderPass(tape),
    beginComputePass: (tape) => new ComputePass(tape),
    finish: (tape) => ({ taped: true, tape }),
  });
  const play = (orders) => {
    if (!orders.taped) return orders;
    const [encoder] = orders.tape[0];
    encoder.real = encoder.open();
    for (const [target, name, args, child] of orders.tape) {
      const made = target.real[name](...args.map(real));
      if (child) child.real = made;
    }
    return orders.real;
  };

  // Le navigateur choisit ses cœurs ; un téléphone n'a pas la mémoire de tout compiler à la fois.
  const small = matchMedia("(pointer: coarse)").matches && !matchMedia("(any-pointer: fine)").matches;
  let free = small ? 2 : 64;
  const waiting = [];
  const make = (ask) => {
    const pipeline = { taped: true, label: "" };
    const work = (async () => {
      if (free === 0) await new Promise((go) => waiting.push(go));
      else free--;
      try {
        pipeline.real = await ask();
      } finally {
        if (waiting.length > 0) waiting.shift()();
        else free++;
      }
    })();
    const done = work.finally(() => making.delete(done));
    done.catch(() => {});
    making.add(done);
    made += 1;
    return pipeline;
  };

  const device = GPUDevice.prototype;
  for (const name of ["createRenderPipeline", "createComputePipeline"]) {
    const create = device[name];
    device[name] = function (wanted) {
      return batch && wanted.layout !== "auto" ? make(() => this[`${name}Async`](wanted)) : create.call(this, wanted);
    };
  }
  const { createCommandEncoder } = device;
  device.createCommandEncoder = function (wanted) {
    if (!held()) return createCommandEncoder.call(this, wanted);
    const encoder = new Encoder([]);
    encoder.open = () => createCommandEncoder.call(this, wanted);
    return encoder;
  };
  for (const type of [GPURenderPassEncoder, GPUComputePassEncoder]) {
    const { setPipeline } = type.prototype;
    type.prototype.setPipeline = function (pipeline) {
      setPipeline.call(this, real(pipeline));
    };
  }

  const { submit } = GPUQueue.prototype;
  GPUQueue.prototype.submit = function (orders) {
    if (!held() && !orders.some((o) => o.taped)) return submit.call(this, orders);
    later(() => submit.call(this, orders.map(play)));
  };
  // Ce qui change la mémoire de la carte garde sa place dans la file.
  for (const [type, names] of [[GPUQueue, ["writeBuffer", "writeTexture", "copyExternalImageToTexture"]], [GPUBuffer, ["destroy"]], [GPUTexture, ["destroy"]]]) {
    for (const name of names) {
      const act = type.prototype[name];
      type.prototype[name] = function (...args) {
        if (!held()) return act.apply(this, args);
        const copies = args.map(kept);
        later(() => act.apply(this, copies));
      };
    }
  }
  for (const [type, name] of [[GPUBuffer, "mapAsync"], [GPUQueue, "onSubmittedWorkDone"]]) {
    const ask = type.prototype[name];
    type.prototype[name] = function (...args) {
      return held() ? new Promise((done) => later(() => done(ask.apply(this, args)))) : ask.apply(this, args);
    };
  }

  // Une carte perdue ne dessine plus rien : la page le dit au lieu d'attendre sans fin.
  const { requestDevice } = GPUAdapter.prototype;
  GPUAdapter.prototype.requestDevice = async function (wanted) {
    const opened = await requestDevice.call(this, wanted);
    opened.lost.then(({ reason, message }) => {
      if (reason === "destroyed") return;
      console.error(`carte graphique perdue (${reason}) : ${message}`);
      fail("la carte graphique ne répond plus. Rechargez la page pour reprendre.");
    });
    return opened;
  };
}
globalThis.seGpuBatch = (on) => { batch = on; };
globalThis.seGpuBusy = () => making.size > 0 || line.length > 0;

const url = (text) => URL.createObjectURL(new Blob([text], { type: "text/javascript" }));

// Compilé pendant son téléchargement, morceau par morceau.
let program;
const module = WebAssembly.compileStreaming(new Response(
  new ReadableStream({ start: (stream) => { program = stream; } }),
  { headers: { "content-type": "application/wasm" } },
));
module.catch(fail);

addEventListener("message", async ({ data, source }) => {
  if (source !== parent) return;
  if (data.kind === "programme") program.enqueue(data.value);
  if (data.kind !== "jeu") return;
  try {
    program.close();
    const wasiUrl = url(data.wasi);
    const wasi = await import(wasiUrl);
    const engine = await import(url(data.engine.replaceAll('"./wasi.js"', JSON.stringify(wasiUrl))));
    wasi.put("/jeu/data.sepak", new Uint8Array(data.pak));
    for (const [path, content] of data.saves) wasi.put(path, new Uint8Array(content));
    const ready = await engine.default({ module_or_path: await module });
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
