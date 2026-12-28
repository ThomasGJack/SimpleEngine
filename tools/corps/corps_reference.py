"""Corps de référence (phase 181) : assets/models/corps_reference.glb.

Un homme de 1,78 m, en short, avec le squelette et les clips de personnage.glb, plus trois os par doigt (phase 201).

Source de la peau : maillage de base et cibles « male-young » de MPFB2 (MakeHuman), domaine
public CC0 1.0. Le paquet PyPI `anny` les redistribue avec leur licence :

    pip download anny==0.6.2 --no-deps --only-binary :all: -d /tmp/anny
    python -m zipfile -e /tmp/anny/anny-0.6.2-py3-none-any.whl /tmp/anny/x
    python tools/corps/corps_reference.py /tmp/anny/x/anny/data/mpfb2

Le reste (pose bras le long du corps, short, poids ramenés aux os du moteur, blend shapes
« corpulence », « maigreur » et « muscles ») est fait ici. Dépendance : numpy.
"""

import gzip
import json
import struct
import sys
from pathlib import Path

import numpy as np

ROOT = Path(__file__).resolve().parents[2]
SOURCE = ROOT / "assets/models/personnage.glb"
OUT = ROOT / "assets/models/corps_reference.glb"
HEIGHT = 1.78
BODY_VERTICES = 13380
# Part du muscle et du poids en plus de la moyenne.
BUILD = {"muscle": 0.35, "weight": 0.5}

# Os de MakeHuman portés par chaque os du moteur. « .D » est à −X, la gauche du personnage.
GROUPS = {
    "bassin": ["root", "spine05", "pelvis.L", "pelvis.R"],
    "torse": ["spine04", "spine03", "spine02", "spine01", "breast.L", "breast.R",
              "clavicle.L", "clavicle.R", "shoulder01.L", "shoulder01.R", "neck01"],
    "tete": ["neck02", "neck03", "head"],
}
LIMBS = {
    "bras": ["upperarm01", "upperarm02"],
    "avant-bras": ["lowerarm01", "lowerarm02"],
    "main": ["wrist", "metacarpal"],
    "cuisse": ["upperleg01", "upperleg02"],
    "tibia": ["lowerleg01", "lowerleg02"],
    "pied": ["foot", "toe"],
}
# Doigts (phase 201) : trois os chacun, du pouce à l'auriculaire, enfants de la main.
FINGERS = ["pouce", "index", "majeur", "annulaire", "auriculaire"]


def read_obj(path):
    points, uvs, faces, group = [], [], {}, ""
    for line in path.read_text().splitlines():
        head, _, rest = line.partition(" ")
        if head == "v":
            points.append([float(x) for x in rest.split()])
        elif head == "vt":
            uvs.append([float(x) for x in rest.split()[:2]])
        elif head == "g":
            group = rest.strip()
        elif head == "f":
            corners = [tuple(int(i) - 1 for i in c.split("/")[:2]) for c in rest.split()]
            faces.setdefault(group, []).append(corners)
    return np.array(points), np.array(uvs), faces


def read_target(path, count):
    delta = np.zeros((count, 3))
    for line in gzip.open(path, "rt"):
        if line.strip() and line[0] != "#":
            i, *d = line.split()
            delta[int(i)] = [float(x) for x in d]
    return delta


def turn(a, b):
    """Rotation qui amène la direction a sur b."""
    a, b = a / np.linalg.norm(a), b / np.linalg.norm(b)
    v, c = np.cross(a, b), a @ b
    k = np.array([[0, -v[2], v[1]], [v[2], 0, -v[0]], [-v[1], v[0], 0]])
    return np.eye(3) + k + k @ k / (1 + c)


def main(data):
    base, uvs, groups = read_obj(data / "3dobjs/base.obj")
    count = len(base)
    macro = data / "targets/macrodetails"

    def build(muscle, weight):
        name = f"{muscle}muscle-{weight}weight"
        shape = read_target(macro / f"universal-male-young-{name}.target.gz", count)
        proportion = f"male-young-{name}-idealproportions.target.gz"
        return shape + 0.5 * read_target(macro / "proportions" / proportion, count)

    average = build("average", "average")
    strong = build("max", "average") - average
    heavy = build("average", "max") - average
    thin = build("average", "min") - average
    base = base + read_target(macro / "caucasian-male-young.target.gz", count) + average
    base = base + BUILD["muscle"] * strong + BUILD["weight"] * heavy
    morphs = {"corpulence": heavy, "maigreur": thin, "muscles": strong}

    # Mètres, pieds au sol, visage vers −Z.
    low, high = base[:BODY_VERTICES, 1].min(), base[:BODY_VERTICES, 1].max()
    scale = HEIGHT / (high - low)
    flip = np.array([-scale, scale, -scale])
    points = (base - [0, low, 0]) * flip
    morphs = {k: d * flip for k, d in morphs.items()}

    def joint(name):
        corners = {c[0] for f in groups[f"joint-{name}"] for c in f}
        return points[sorted(corners)].mean(0)

    # Poids des os, ramenés aux os du moteur.
    raw = json.loads((data / "rigs/standard/weights.default.json").read_text())["weights"]
    names = ["bassin", "torse", "tete"]
    names += [f"{limb}.{side}" for side in "GD" for limb in LIMBS]
    names += [f"{f}{k}.{side}" for side in "GD" for f in FINGERS for k in (1, 2, 3)]
    weights = np.zeros((count, len(names)))
    for bone, pairs in raw.items():
        side = {"L": "D", "R": "G"}.get(bone.rpartition(".")[2])
        target = next((g for g, bones in GROUPS.items() if bone in bones), None)
        if bone.startswith("finger"):
            target = f"{FINGERS[int(bone[6]) - 1]}{bone[8]}.{side}"
        if target is None:
            limb = next((l for l, b in LIMBS.items() if bone.startswith(tuple(b)) and side), None)
            target = f"{limb}.{side}" if limb else "tete"
        for i, w in pairs:
            weights[i, names.index(target)] += w
    total = weights.sum(1, keepdims=True)
    weights = np.where(total > 0, weights / np.maximum(total, 1e-9), 0)

    # Bras et jambes ramenés à la verticale, mains et pieds droits.
    at = {"bassin": 0.5 * (joint("l-upper-leg") + joint("r-upper-leg")),
          "torse": joint("spine-3"), "tete": joint("neck")}
    for side, s in (("D", "l"), ("G", "r")):
        for limb, name in (("bras", "shoulder"), ("avant-bras", "elbow"), ("main", "hand"),
                           ("cuisse", "upper-leg"), ("tibia", "knee"), ("pied", "ankle")):
            at[f"{limb}.{side}"] = joint(f"{s}-{name}")
    for name in ("bassin", "torse", "tete"):
        at[name][0] = 0
    at["bassin"][2] = at["torse"][2] = at["cuisse.G"][2]
    down = np.array([0, -1.0, 0])
    place = {n: (np.eye(3), at[n], at[n]) for n in names if n in at}
    rest = {n: at[n].copy() for n in ("bassin", "torse", "tete")}
    for side in "GD":
        out = 1 if side == "G" else -1
        r_hand = None
        for top, mid, end in (("bras", "avant-bras", "main"), ("cuisse", "tibia", "pied")):
            a, b, c = (f"{x}.{side}" for x in (top, mid, end))
            hang = down + (np.array([0.06 * out, 0, 0]) if top == "bras" else 0)
            r1, r2 = turn(at[b] - at[a], hang), turn(at[c] - at[b], down)
            rest[a] = at[a]
            rest[b] = rest[a] + r1 @ (at[b] - at[a])
            rest[c] = rest[b] + r2 @ (at[c] - at[b])
            place[a], place[b] = (r1, at[a], rest[a]), (r2, at[b], rest[b])
            place[c] = (r2 if top == "bras" else np.eye(3), at[c], rest[c])
            r_hand = r2 if top == "bras" else r_hand
        # La main garde sa forme : ses doigts la suivent d'un bloc, le bout compris.
        hand = f"main.{side}"
        for f, finger in enumerate(FINGERS):
            for k in (1, 2, 3, 4):
                name = f"{finger}{k}.{side}"
                here = joint(f"{'l' if side == 'D' else 'r'}-finger-{f + 1}-{k}")
                rest[name] = rest[hand] + r_hand @ (here - at[hand])
                if k < 4:
                    place[name] = (r_hand, here, rest[name])
    posed = np.zeros_like(points)
    turned = {k: np.zeros_like(d) for k, d in morphs.items()}
    for k, n in enumerate(names):
        r, a, b = place[n]
        w = weights[:, k : k + 1]
        posed += w * ((points - a) @ r.T + b)
        for key, d in morphs.items():
            turned[key] += w * (d @ r.T)
    points, morphs = posed, turned
    drop = points[:BODY_VERTICES, 1].min()
    points[:, 1] -= drop
    for n in rest:
        rest[n][1] -= drop

    # Short : le haut des cuisses et les hanches, écartés de la peau et lissés.
    body = [f for f in groups["body"]]
    near = {i: set() for i in range(count)}
    for f in body:
        for (a, _), (b, _) in zip(f, f[1:] + f[:1]):
            near[a].add(b)
            near[b].add(a)
    crotch = rest["cuisse.G"][1]
    hem, belt = crotch - 0.23, crotch + 0.09
    arms = ("bras", "avant-bras", "main", *FINGERS)
    arm = [i for i, n in enumerate(names) if n[:-2].rstrip("123") in arms]
    legs = weights[:, arm].sum(1) < 0.2
    covered = (points[:, 1] > hem) & (points[:, 1] < belt) & legs
    shorts = [f for f in body if all(covered[c[0]] for c in f)]
    skin = [f for f in body if not all(covered[c[0]] for c in f)]
    cloth_ids = sorted({c[0] for f in shorts for c in f})
    inner = set(cloth_ids) - {c[0] for f in skin for c in f}
    normals = vertex_normals(points, body)
    cloth = points.copy()
    for _ in range(12):
        step = cloth.copy()
        for i in inner:
            if abs(points[i, 0]) < 0.06:
                step[i] = 0.4 * cloth[i] + 0.6 * np.mean([cloth[j] for j in near[i]], 0)
        cloth = step
    cloth_normals = vertex_normals(cloth, body)
    cloth = cloth + cloth_normals * 0.005
    # Ourlet et ceinture droits : le bord du tissu descend et monte par-dessus la peau.
    for i in set(cloth_ids) - inner:
        low = abs(points[i, 1] - hem) < abs(points[i, 1] - belt)
        cloth[i, 1] = hem - 0.012 if low else belt + 0.012
        cloth[i] += cloth_normals[i] * [0.003, 0, 0.003]

    materials = [
        ("peau", [0.72, 0.45, 0.32, 1], 0.55),
        ("short", [0.012, 0.013, 0.016, 1], 0.8),
        ("oeil", [0.75, 0.74, 0.72, 1], 0.12),
        ("iris", [0.05, 0.028, 0.015, 1], 0.1),
    ]
    eyes, iris = [], []
    for g in ("helper-l-eye", "helper-r-eye"):
        ids = sorted({c[0] for f in groups[g] for c in f})
        front, middle = points[ids, 2].min(), points[ids].mean(0)
        for f in groups[g]:
            c = np.mean([points[c[0]] for c in f], 0)
            disc = np.hypot(c[0] - middle[0], c[1] - middle[1]) < 0.0062 and c[2] < middle[2]
            (iris if disc else eyes).append(f)
        assert front < middle[2]
    eye_normals = vertex_normals(points, eyes + iris)
    parts = [
        (skin, points, normals, 0), (shorts, cloth, cloth_normals, 1),
        (eyes, points, eye_normals, 2), (iris, points, eye_normals, 3),
    ]
    volume = mesh_volume(points, body)
    print(f"volume {volume * 1000:.1f} L, {volume * 985:.1f} kg")
    write(parts, uvs, weights, names, rest, morphs, materials)


def triangles(faces):
    for f in faces:
        for k in range(1, len(f) - 1):
            yield f[0], f[k], f[k + 1]


def vertex_normals(points, faces):
    t = np.array([[c[0] for c in tri] for tri in triangles(faces)])
    n = np.cross(points[t[:, 1]] - points[t[:, 0]], points[t[:, 2]] - points[t[:, 0]])
    out = np.zeros_like(points)
    for k in range(3):
        np.add.at(out, t[:, k], n)
    return out / np.maximum(np.linalg.norm(out, axis=1, keepdims=True), 1e-12)


def mesh_volume(points, faces):
    t = np.array([[c[0] for c in tri] for tri in triangles(faces)])
    a, b, c = (points[t[:, k]] for k in range(3))
    return float(np.einsum("ij,ij->i", a, np.cross(b, c)).sum() / 6)


def write(parts, uvs, weights, names, rest, morphs, materials):
    """Reprend les nœuds et les clips de personnage.glb, avec la peau et les articulations d'ici."""
    data = SOURCE.read_bytes()
    size = struct.unpack("<I", data[12:16])[0]
    old = json.loads(data[20 : 20 + size])
    blob = data[28 + size :]
    formats = {5126: "f4", 5123: "u2", 5121: "u1", 5125: "u4"}
    shapes = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4, "MAT4": 16}

    def read(i):
        a = old["accessors"][i]
        v = old["bufferViews"][a["bufferView"]]
        start = v.get("byteOffset", 0) + a.get("byteOffset", 0)
        n = shapes[a["type"]]
        kind = np.dtype("<" + formats[a["componentType"]])
        return np.frombuffer(blob, kind, a["count"] * n, start).reshape(a["count"], n)

    out = {"asset": {"version": "2.0", "generator": "SimpleEngine tools/corps",
                     "copyright": "Peau : MakeHuman / MPFB2, CC0 1.0"}}
    buffer, views, accessors = bytearray(), [], []

    def put(values, kind, shape, target=None, bounds=False, normalized=False):
        values = np.ascontiguousarray(values, dtype="<" + formats[kind])
        while len(buffer) % 4:
            buffer.append(0)
        view = {"buffer": 0, "byteOffset": len(buffer), "byteLength": values.nbytes}
        if target:
            view["target"] = target
        views.append(view)
        buffer.extend(values.tobytes())
        entry = {"bufferView": len(views) - 1, "componentType": kind, "type": shape,
                 "count": len(values)}
        if bounds:
            flat = values.reshape(len(values), -1)
            entry["min"], entry["max"] = flat.min(0).tolist(), flat.max(0).tolist()
        if normalized:
            entry["normalized"] = True
        accessors.append(entry)
        return len(accessors) - 1

    nodes = json.loads(json.dumps(old["nodes"]))
    # Doigts, et leur bout (sans poids : il donne la longueur de la dernière phalange).
    for side in "GD":
        above = next(n for n in nodes if n["name"] == f"main.{side}")
        for finger in FINGERS:
            up = above
            for k in (1, 2, 3, 4):
                up.setdefault("children", []).append(len(nodes))
                up = {"name": f"{finger}{k}.{side}"}
                nodes.append(up)
    parent = {c: i for i, n in enumerate(nodes) for c in n.get("children", [])}

    def rotation(q):
        x, y, z, w = q
        return np.array([
            [1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)],
            [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)],
            [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)]])

    def world(i, table):
        """Matrice de repos de l'os i."""
        n = table[i]
        m = np.eye(4)
        m[:3, :3] = rotation(n.get("rotation", [0, 0, 0, 1]))
        m[:3, 3] = n.get("translation", [0, 0, 0])
        return world(parent[i], table) @ m if i in parent else m

    by_name = {n["name"]: i for i, n in enumerate(nodes)}

    def settle(i):
        name = nodes[i]["name"]
        if name in rest:
            up = world(parent[i], nodes) if i in parent else np.eye(4)
            local = np.linalg.inv(up) @ np.append(rest[name], 1)
            nodes[i]["translation"] = local[:3].tolist()
        for c in nodes[i].get("children", []):
            settle(c)

    settle(by_name["personnage"])
    nodes[by_name["corps"]].update(mesh=0, skin=0)

    joints = [by_name[n] for n in names]
    inverse = np.array([np.linalg.inv(world(j, nodes)).T.reshape(16) for j in joints])
    skins = [{"joints": joints, "inverseBindMatrices": put(inverse, 5126, "MAT4"),
              "name": "corps_reference"}]

    primitives = []
    for faces, points, normals, material in parts:
        index, order, tris = {}, [], []
        for tri in triangles(faces):
            for c in tri:
                if c not in index:
                    index[c] = len(order)
                    order.append(c)
                tris.append(index[c])
        ids = [c[0] for c in order]
        strongest = np.argsort(-weights[ids], axis=1)[:, :4]
        w = np.take_along_axis(weights[ids], strongest, 1)
        w = w / w.sum(1, keepdims=True)
        strongest = np.where(w > 0, strongest, 0)
        uv = uvs[[c[1] for c in order]] * [1, -1] + [0, 1]
        primitives.append({
            "attributes": {
                "POSITION": put(points[ids], 5126, "VEC3", 34962, True),
                "NORMAL": put(normals[ids], 5126, "VEC3", 34962),
                "TEXCOORD_0": put(uv, 5126, "VEC2", 34962),
                "JOINTS_0": put(strongest, 5121, "VEC4", 34962),
                "WEIGHTS_0": put(w, 5126, "VEC4", 34962),
            },
            "indices": put(np.array(tris), 5123, "SCALAR", 34963),
            "material": material,
            "targets": [{"POSITION": put(d[ids], 5126, "VEC3", 34962, True)}
                        for d in morphs.values()],
        })
        print(materials[material][0], len(order), "sommets", len(tris) // 3, "triangles")

    # Mêmes clips : les articulations gardent leur longueur, le bassin suit celle des jambes.
    hips = by_name["bassin"]
    ratio = nodes[hips]["translation"][1] / old["nodes"][hips]["translation"][1]
    animations = []
    for clip in old["animations"]:
        samplers, channels = [], []
        for c in clip["channels"]:
            node, path = c["target"]["node"], c["target"]["path"]
            s = clip["samplers"][c["sampler"]]
            if path == "scale" or (path == "translation" and node != hips):
                continue
            values = read(s["output"]).astype("f4")
            if path == "translation":
                values = values * ratio + [0, 0, nodes[hips]["translation"][2]]
            times = read(s["input"])
            if np.ptp(values, axis=0).max() < 1e-6 and len(values) > 2 and "CUBIC" not in s.get(
                    "interpolation", ""):
                values, times = values[[0, -1]], times[[0, -1]]
            samplers.append({"input": put(times, 5126, "SCALAR", None, True),
                             "output": put(values, 5126, "VEC3" if values.shape[1] == 3 else "VEC4"),
                             "interpolation": s.get("interpolation", "LINEAR")})
            channels.append({"sampler": len(samplers) - 1,
                             "target": {"node": node, "path": path}})
        animations.append({"name": clip["name"], "samplers": samplers, "channels": channels})

    out.update(
        scene=0, scenes=[{"nodes": [by_name["personnage"]]}], nodes=nodes, skins=skins,
        meshes=[{"name": "corps_reference", "primitives": primitives,
                 "extras": {"targetNames": list(morphs)}, "weights": [0.0] * len(morphs)}],
        materials=[{"name": n, "pbrMetallicRoughness": {
            "baseColorFactor": c, "metallicFactor": 0, "roughnessFactor": r}}
            for n, c, r in materials],
        animations=animations, accessors=accessors, bufferViews=views,
        buffers=[{"byteLength": len(buffer)}])
    text = json.dumps(out, separators=(",", ":")).encode()
    text += b" " * (-len(text) % 4)
    buffer.extend(b"\0" * (-len(buffer) % 4))
    whole = struct.pack("<4sII", b"glTF", 2, 28 + len(text) + len(buffer))
    whole += struct.pack("<I4s", len(text), b"JSON") + text
    whole += struct.pack("<I4s", len(buffer), b"BIN\0") + bytes(buffer)
    OUT.write_bytes(whole)
    print(OUT.name, len(whole) // 1024, "Ko")
    for n in names:
        print(f"  {n:13}", np.round(rest[n], 3))


if __name__ == "__main__":
    main(Path(sys.argv[1]))
