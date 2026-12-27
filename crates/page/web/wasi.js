// Fichiers et horloge du jeu dans la page (interface WASI « preview 1 »).
//
// Le moteur lit et écrit ses fichiers comme sur PC : ici, ils sont gardés dans la mémoire de
// l'onglet. Seul le dossier du joueur (`/joueur`) survit à la page, par `onPlayerFile`.

const OK = 0, BADF = 8, EXIST = 20, INVAL = 28, ISDIR = 31, NOENT = 44, NOSYS = 52, NOTDIR = 54;
const NOTEMPTY = 55;
const DIR = 3, FILE = 4;
const ALL_RIGHTS = 0x1fffffffn;

/** Dossier dont le contenu est gardé d'une visite à l'autre. */
export const PLAYER = "/joueur";

const files = new Map(); // chemin → { data: Uint8Array, size, time (ms), ino }
const dirs = new Map([["/", { time: Date.now(), ino: 1n }]]);
const open = new Map([[3, { path: "/", dir: true }]]);
let nextFd = 4;
let nextIno = 2n;
let memory = null;
let onPlayerFile = () => {};

const encoder = new TextEncoder();
const decoder = new TextDecoder();
const view = () => new DataView(memory.buffer);
const bytes = (at, length) => new Uint8Array(memory.buffer, at, length);

/** À appeler avant la première fonction du moteur. */
export function attach(wasmMemory, playerFileChanged) {
  memory = wasmMemory;
  if (playerFileChanged) onPlayerFile = playerFileChanged;
}

function normal(path) {
  const parts = [];
  for (const part of path.split("/")) {
    if (part === "..") parts.pop();
    else if (part && part !== ".") parts.push(part);
  }
  return "/" + parts.join("/");
}
const parent = (path) => path.slice(0, path.lastIndexOf("/")) || "/";

function makeDirs(path) {
  if (dirs.has(path)) return;
  makeDirs(parent(path));
  dirs.set(path, { time: Date.now(), ino: nextIno++ });
}

/** Pose un fichier (assets téléchargés, partie enregistrée). */
export function put(path, data) {
  path = normal(path);
  makeDirs(parent(path));
  files.set(path, { data, size: data.length, time: Date.now(), ino: nextIno++ });
}

/** Contenu d'un fichier, ou `undefined`. */
export function get(path) {
  const file = files.get(normal(path));
  return file && file.data.subarray(0, file.size);
}

/** Chemins des fichiers sous `dir`. */
export function list(dir) {
  const start = normal(dir) + "/";
  return [...files.keys()].filter((path) => path.startsWith(start));
}

function changed(path) {
  if (path.startsWith(PLAYER + "/")) onPlayerFile(path, get(path));
}

function at(fd, ptr, length) {
  const base = open.get(fd);
  if (!base || !base.dir) return null;
  return normal(base.path + "/" + decoder.decode(bytes(ptr, length).slice()));
}

function stat(path) {
  const file = files.get(path);
  if (file) return { kind: FILE, size: file.size, time: file.time, ino: file.ino };
  const dir = dirs.get(path);
  return dir && { kind: DIR, size: 0, time: dir.time, ino: dir.ino };
}

function writeStat(ptr, s) {
  const v = view();
  v.setBigUint64(ptr, 1n, true);
  v.setBigUint64(ptr + 8, s.ino, true);
  v.setBigUint64(ptr + 16, 0n, true);
  v.setUint8(ptr + 16, s.kind);
  v.setBigUint64(ptr + 24, 1n, true);
  v.setBigUint64(ptr + 32, BigInt(s.size), true);
  const time = BigInt(Math.trunc(s.time)) * 1_000_000n;
  for (const place of [40, 48, 56]) v.setBigUint64(ptr + place, time, true);
}

function resize(file, size) {
  if (size > file.data.length || file.shared) {
    const grown = new Uint8Array(Math.max(size, Math.min(file.data.length * 2, size + (1 << 24))));
    grown.set(file.data.subarray(0, Math.min(file.size, size)));
    file.data = grown;
  } else if (size < file.size) {
    file.data.fill(0, size, file.size);
  }
  file.size = size;
}

/** Suite de tampons (`iovec`) décrits en mémoire. */
function* buffers(ptr, count) {
  for (let i = 0; i < count; i++) {
    const v = view();
    yield bytes(v.getUint32(ptr + i * 8, true), v.getUint32(ptr + i * 8 + 4, true));
  }
}

let line = "";
function print(chunk) {
  line += decoder.decode(chunk.slice());
  const end = line.lastIndexOf("\n");
  if (end < 0) return;
  console.log(line.slice(0, end));
  line = line.slice(end + 1);
}

function readAt(fd, iovs, count, from, done) {
  const file = open.get(fd)?.file;
  if (!file) return -1;
  let total = 0;
  for (const target of buffers(iovs, count)) {
    const part = file.data.subarray(from + total, Math.min(file.size, from + total + target.length));
    target.set(part);
    total += part.length;
    if (part.length < target.length) break;
  }
  view().setUint32(done, total, true);
  return total;
}

function writeAt(entry, iovs, count, from, done) {
  let total = 0;
  for (const source of buffers(iovs, count)) {
    const end = from + total + source.length;
    if (end > entry.file.size) resize(entry.file, end);
    entry.file.data.set(source, from + total);
    total += source.length;
  }
  entry.file.time = Date.now();
  entry.written = true;
  view().setUint32(done, total, true);
  return total;
}

export function fd_write(fd, iovs, count, done) {
  if (fd === 1 || fd === 2) {
    let total = 0;
    for (const source of buffers(iovs, count)) {
      print(source);
      total += source.length;
    }
    view().setUint32(done, total, true);
    return OK;
  }
  const entry = open.get(fd);
  if (!entry?.file) return BADF;
  if (entry.append) entry.place = entry.file.size;
  entry.place += writeAt(entry, iovs, count, entry.place, done);
  return OK;
}

export function fd_pwrite(fd, iovs, count, from, done) {
  const entry = open.get(fd);
  if (!entry?.file) return BADF;
  writeAt(entry, iovs, count, Number(from), done);
  return OK;
}

export function fd_read(fd, iovs, count, done) {
  if (fd === 0) {
    view().setUint32(done, 0, true);
    return OK;
  }
  const read = readAt(fd, iovs, count, open.get(fd)?.place ?? 0, done);
  if (read < 0) return BADF;
  open.get(fd).place += read;
  return OK;
}

export function fd_pread(fd, iovs, count, from, done) {
  return readAt(fd, iovs, count, Number(from), done) < 0 ? BADF : OK;
}

export function fd_seek(fd, offset, whence, result) {
  const entry = open.get(fd);
  if (!entry?.file) return BADF;
  const from = [0, entry.place, entry.file.size][whence];
  if (from === undefined || from + Number(offset) < 0) return INVAL;
  entry.place = from + Number(offset);
  view().setBigUint64(result, BigInt(entry.place), true);
  return OK;
}

export function fd_tell(fd, result) {
  return fd_seek(fd, 0n, 1, result);
}

export function fd_close(fd) {
  const entry = open.get(fd);
  if (!entry) return BADF;
  open.delete(fd);
  if (entry.written) changed(entry.path);
  return OK;
}

export function fd_fdstat_get(fd, ptr) {
  const entry = open.get(fd);
  if (!entry && fd > 2) return BADF;
  const v = view();
  v.setBigUint64(ptr, 0n, true);
  v.setUint8(ptr, entry ? (entry.dir ? DIR : FILE) : 2);
  v.setBigUint64(ptr + 8, ALL_RIGHTS, true);
  v.setBigUint64(ptr + 16, ALL_RIGHTS, true);
  return OK;
}
export const fd_fdstat_set_flags = () => OK;
export const fd_sync = () => OK;
export const fd_datasync = () => OK;
export const fd_advise = () => OK;

export function fd_filestat_get(fd, ptr) {
  const entry = open.get(fd);
  if (!entry) return BADF;
  const file = entry.file;
  const s = file ? { kind: FILE, size: file.size, time: file.time, ino: file.ino } : stat(entry.path);
  if (!s) return NOENT;
  writeStat(ptr, s);
  return OK;
}

export function fd_filestat_set_size(fd, size) {
  const entry = open.get(fd);
  if (!entry?.file) return BADF;
  resize(entry.file, Number(size));
  entry.written = true;
  return OK;
}
export const fd_filestat_set_times = () => OK;
export const path_filestat_set_times = () => OK;

export function fd_prestat_get(fd, ptr) {
  if (fd !== 3) return BADF;
  view().setUint32(ptr, 0, true);
  view().setUint32(ptr + 4, 1, true);
  return OK;
}

export function fd_prestat_dir_name(fd, ptr) {
  if (fd !== 3) return BADF;
  bytes(ptr, 1)[0] = 47;
  return OK;
}

export function fd_readdir(fd, ptr, length, cookie, used) {
  const entry = open.get(fd);
  if (!entry?.dir) return NOTDIR;
  if (cookie === 0n || !entry.names) {
    const start = entry.path === "/" ? "/" : entry.path + "/";
    const inside = (path) => path !== "/" && parent(path) + (entry.path === "/" ? "" : "/") === start;
    entry.names = [...dirs.keys(), ...files.keys()].filter(inside).sort();
  }
  let place = 0;
  for (let i = Number(cookie); i < entry.names.length && place < length; i++) {
    const path = entry.names[i];
    const s = stat(path) ?? { kind: FILE, ino: 0n };
    const name = encoder.encode(path.slice(path.lastIndexOf("/") + 1));
    const record = new Uint8Array(24 + name.length);
    const v = new DataView(record.buffer);
    v.setBigUint64(0, BigInt(i + 1), true);
    v.setBigUint64(8, s.ino, true);
    v.setUint32(16, name.length, true);
    v.setUint8(20, s.kind);
    record.set(name, 24);
    const part = record.subarray(0, length - place);
    bytes(ptr + place, part.length).set(part);
    place += part.length;
  }
  view().setUint32(used, place, true);
  return OK;
}

export function path_open(fd, _look, ptr, length, flags, rights, _inherit, fdflags, result) {
  const path = at(fd, ptr, length);
  if (path === null) return BADF;
  const [create, directory, exclusive, truncate] = [1, 2, 4, 8].map((bit) => (flags & bit) !== 0);
  let file = files.get(path);
  const dir = dirs.has(path);
  if ((file || dir) && create && exclusive) return EXIST;
  if (directory && !dir) return file ? NOTDIR : NOENT;
  if (dir && (create || truncate)) return ISDIR;
  const entry = { path, dir, file, place: 0, append: (fdflags & 1) !== 0 };
  if (!dir) {
    if (!file) {
      if (!create) return NOENT;
      if (!dirs.has(parent(path))) return NOENT;
      put(path, new Uint8Array(0));
      file = entry.file = files.get(path);
      entry.written = true;
    } else if (truncate) {
      file.data = new Uint8Array(0);
      file.size = 0;
      entry.written = true;
    }
  }
  open.set(nextFd, entry);
  view().setUint32(result, nextFd++, true);
  return OK;
}

export function path_filestat_get(fd, _flags, ptr, length, result) {
  const path = at(fd, ptr, length);
  if (path === null) return BADF;
  const s = stat(path);
  if (!s) return NOENT;
  writeStat(result, s);
  return OK;
}

export function path_create_directory(fd, ptr, length) {
  const path = at(fd, ptr, length);
  if (path === null) return BADF;
  if (stat(path)) return EXIST;
  if (!dirs.has(parent(path))) return NOENT;
  makeDirs(path);
  return OK;
}

export function path_unlink_file(fd, ptr, length) {
  const path = at(fd, ptr, length);
  if (path === null) return BADF;
  if (dirs.has(path)) return ISDIR;
  if (!files.delete(path)) return NOENT;
  changed(path);
  return OK;
}

export function path_remove_directory(fd, ptr, length) {
  const path = at(fd, ptr, length);
  if (path === null) return BADF;
  if (!dirs.has(path)) return files.has(path) ? NOTDIR : NOENT;
  const start = path + "/";
  const inside = (other) => other.startsWith(start);
  if ([...files.keys()].some(inside) || [...dirs.keys()].some(inside)) return NOTEMPTY;
  dirs.delete(path);
  return OK;
}

export function path_rename(fd, ptr, length, toFd, toPtr, toLength) {
  const [from, to] = [at(fd, ptr, length), at(toFd, toPtr, toLength)];
  if (from === null || to === null) return BADF;
  if (!stat(from)) return NOENT;
  if (!dirs.has(parent(to))) return NOENT;
  if (from === to) return OK;
  const file = files.get(from);
  if (file) {
    if (dirs.has(to)) return ISDIR;
    files.delete(from);
    files.set(to, file);
    changed(from);
    changed(to);
    return OK;
  }
  const start = from + "/";
  for (const map of [files, dirs]) {
    for (const [path, value] of [...map]) {
      if (path !== from && !path.startsWith(start)) continue;
      map.delete(path);
      map.set(to + path.slice(from.length), value);
      if (map === files) {
        changed(path);
        changed(to + path.slice(from.length));
      }
    }
  }
  return OK;
}
// Aucune connexion dans la page.
export const sock_accept = () => NOSYS;
export const sock_recv = () => NOSYS;
export const sock_send = () => NOSYS;
export const sock_shutdown = () => NOSYS;

export const path_link = () => NOSYS;
export const path_symlink = () => NOSYS;
export const path_readlink = () => INVAL;

export function clock_time_get(id, _precision, result) {
  const ms = id === 0 ? Date.now() : performance.now();
  view().setBigUint64(result, BigInt(Math.round(ms * 1e6)), true);
  return OK;
}
export function clock_res_get(_id, result) {
  view().setBigUint64(result, 5000n, true);
  return OK;
}

export function random_get(ptr, length) {
  for (let i = 0; i < length; i += 65536) {
    crypto.getRandomValues(bytes(ptr + i, Math.min(65536, length - i)));
  }
  return OK;
}

// Un écran qu'on touche du doigt, sans souris : le jeu prend ses réglages de téléphone.
const touch = () => matchMedia("(pointer: coarse)").matches && !matchMedia("(any-pointer: fine)").matches;
const environment = touch() ? [encoder.encode("SE_DEVICE=mobile\0")] : [];

export function environ_sizes_get(count, size) {
  view().setUint32(count, environment.length, true);
  view().setUint32(size, environment.reduce((sum, line) => sum + line.length, 0), true);
  return OK;
}
export function environ_get(places, text) {
  for (const line of environment) {
    view().setUint32(places, text, true);
    bytes(text, line.length).set(line);
    places += 4;
    text += line.length;
  }
  return OK;
}
export function args_sizes_get(count, size) {
  view().setUint32(count, 0, true);
  view().setUint32(size, 0, true);
  return OK;
}
export const args_get = () => OK;
export const sched_yield = () => OK;
/** Une seule attente possible : l'horloge (`thread::sleep`). La page n'a qu'un fil. */
export function poll_oneoff(sub, event, count, done) {
  const v = view();
  if (count !== 1 || v.getUint8(sub + 8) !== 0) return NOSYS;
  const wanted = Number(v.getBigUint64(sub + 24, true)) / 1e6;
  const absolute = v.getUint16(sub + 40, true) & 1;
  const end = absolute ? wanted : performance.now() + wanted;
  while (performance.now() < end);
  v.setBigUint64(event, v.getBigUint64(sub, true), true);
  v.setUint16(event + 8, OK, true);
  v.setUint8(event + 10, 0);
  v.setUint32(done, 1, true);
  return OK;
}
export function proc_exit(code) {
  throw new Error(`le jeu s'est arrêté (code ${code})`);
}
