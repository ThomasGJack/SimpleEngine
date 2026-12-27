"""Têtes et yeux des personnages modulaires (phase 193) : assets/characters/tete et yeux.

Même source que corps_reference.py, et mêmes étapes pour l'obtenir (maillage et cibles MPFB2 /
MakeHuman, domaine public CC0 1.0 ; aucune photo) :

    python tools/corps/tetes.py /tmp/anny/x/anny/data/mpfb2

Chaque pièce garde le squelette, les clips et les noms de blend shapes d'avant : les personnages
déjà créés prennent la nouvelle tête sans rien changer.

Ce que lit le rendu (`living.wgsl`) :
- matière « extras.se_nature » : peau, oeil, poils ou dents ;
- peau : TEXCOORD_0 = (lèvres, sang), TEXCOORD_1 = (paupières, racines des cheveux ou de la barbe
  si négatif) ;
- œil : TEXCOORD_0 = position sur l'œil, en rayons, vue de face ; TEXCOORD_1 = (1 à gauche, part du ciel vue entre les paupières) ;
- poils : TEXCOORD_0 = (place en travers de −1 à 1, place le long de 0 à 1), tangente = la fibre,
  TEXCOORD_1 = (hasard, plus foncé que les cheveux : 0,5 aux sourcils, 1 aux cils).

Phase 200 : les muscles du visage (`muscles`) s'ajoutent aux blend shapes des têtes, à la suite, et
chaque œil a son os (« oeil.G », « oeil.D ») pour tourner dans son orbite. Le centre des yeux, et
ce que chaque trait y change, est écrit dans `catalog.json` (`eyes`).

Dépendance : numpy.
"""

import json
import struct
import sys
from pathlib import Path

import numpy as np

from corps_reference import read_obj, read_target

ROOT = Path(__file__).resolve().parents[2]
OUT = ROOT / "assets/characters"
SCALE = 0.11
EYE = np.array([0.0, 1.667, 0.095])
RACES, SEXES = ("african", "asian", "caucasian"), ("male", "female")
# Œil humain moyen (mm) : rayon du globe, de la cornée, du bord de l'iris.
GLOBE, CORNEA, LIMBUS = 12.0, 7.8, 5.9


class Glb:
    """Fichier .glb qui reprend les nœuds, le squelette et les clips d'une ancienne pièce."""

    KINDS = {5126: "f4", 5123: "u2", 5121: "u1", 5125: "u4"}
    SIZES = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4, "MAT4": 16}

    def __init__(self, path):
        data = path.read_bytes()
        size = struct.unpack("<I", data[12:16])[0]
        old = json.loads(data[20 : 20 + size])
        blob = data[28 + size :]
        self.buffer, self.views, self.accessors = bytearray(), [], []

        def copy(i):
            a = old["accessors"][i]
            v = old["bufferViews"][a["bufferView"]]
            start = v.get("byteOffset", 0) + a.get("byteOffset", 0)
            n = self.SIZES[a["type"]]
            values = np.frombuffer(blob, "<" + self.KINDS[a["componentType"]], a["count"] * n, start)
            return self.put(values.reshape(a["count"], n), a["componentType"], a["type"],
                            bounds="min" in a)

        kept = {}
        def once(i):
            if i not in kept:
                kept[i] = copy(i)
            return kept[i]

        for clip in old["animations"]:
            for s in clip["samplers"]:
                s["input"], s["output"] = once(s["input"]), once(s["output"])
        for skin in old["skins"]:
            skin["inverseBindMatrices"] = once(skin["inverseBindMatrices"])
        self.bones = [old["nodes"][j]["name"] for j in old["skins"][0]["joints"]]
        self.out = {k: old[k] for k in ("nodes", "skins", "animations", "scenes", "scene")}

    def put(self, values, kind, shape, target=None, bounds=False):
        values = np.ascontiguousarray(values, dtype="<" + self.KINDS[kind])
        entry = {"bufferView": self.view(values, target), "componentType": kind, "type": shape,
                 "count": len(values)}
        if bounds:
            flat = values.reshape(len(values), -1)
            entry["min"], entry["max"] = flat.min(0).tolist(), flat.max(0).tolist()
        self.accessors.append(entry)
        return len(self.accessors) - 1

    def view(self, values, target=None):
        while len(self.buffer) % 4:
            self.buffer.append(0)
        view = {"buffer": 0, "byteOffset": len(self.buffer), "byteLength": values.nbytes}
        if target:
            view["target"] = target
        self.views.append(view)
        self.buffer.extend(values.tobytes())
        return len(self.views) - 1

    def sparse(self, delta):
        """Écart d'un blend shape : seuls les sommets qui bougent sont écrits."""
        delta = delta.astype("<f4")
        moved = np.nonzero(np.abs(delta).max(1) > 2e-6)[0]
        entry = {"componentType": 5126, "type": "VEC3", "count": len(delta),
                 "min": np.minimum(delta.min(0), 0).tolist(), "max": np.maximum(delta.max(0), 0).tolist()}
        # Rien ne bouge : un seul sommet, à zéro. Certains lecteurs refusent un accesseur sans données.
        moved = moved if len(moved) else np.zeros(1, np.int64)
        entry["sparse"] = {
            "count": len(moved),
            "indices": {"bufferView": self.view(moved.astype("<u4")), "componentType": 5125},
            "values": {"bufferView": self.view(delta[moved])},
        }
        self.accessors.append(entry)
        return len(self.accessors) - 1

    def add_bones(self, parent, places):
        """Ajoute des os au repos, sous `parent`, à des points du personnage. Renvoie leurs numéros."""
        skin = self.out["skins"][0]
        a = self.accessors[skin["inverseBindMatrices"]]
        view = self.views[a["bufferView"]]
        raw = bytes(self.buffer[view["byteOffset"] : view["byteOffset"] + view["byteLength"]])
        binds = np.frombuffer(raw, "<f4").reshape(-1, 16)
        # Refaire la pièce : les os de la fois précédente sont remplacés.
        known = [i for i, b in enumerate(self.bones) if b not in places]
        above = self.bones.index(parent)
        node = self.out["nodes"][skin["joints"][above]]
        node["children"] = [c for c in node.get("children", [])
                            if self.out["nodes"][c]["name"] not in places]
        rest = binds[above].reshape(4, 4).T
        binds, joints = [binds[i] for i in known], [skin["joints"][i] for i in known]
        self.bones = [self.bones[i] for i in known]
        out = []
        for name, place in places.items():
            old = [i for i, n in enumerate(self.out["nodes"]) if n["name"] == name]
            if not old:
                self.out["nodes"].append({"name": name})
                old = [len(self.out["nodes"]) - 1]
            self.out["nodes"][old[0]]["translation"] = (rest @ [*place, 1])[:3].tolist()
            node.setdefault("children", []).append(old[0])
            bind = np.eye(4)
            bind[3, :3] = -np.asarray(place)
            out.append(len(joints))
            binds.append(bind.ravel())
            joints.append(old[0])
            self.bones.append(name)
        skin["joints"] = joints
        skin["inverseBindMatrices"] = self.put(np.array(binds), 5126, "MAT4")
        return out

    def primitive(self, part, names, material):
        points, normals = part["points"], part["normals"]
        joints = np.zeros((len(points), 4), "u1")
        joints[:, 0], joints[:, 1] = self.bones.index("tete"), self.bones.index("torse")
        if "bone" in part:
            joints[:, 0] = part["bone"]
        weights = np.zeros((len(points), 4), "f4")
        weights[:, 0] = part.get("head", np.ones(len(points)))
        weights[:, 1] = 1 - weights[:, 0]
        attributes = {
            "POSITION": self.put(points, 5126, "VEC3", 34962, True),
            "NORMAL": self.put(normals, 5126, "VEC3", 34962),
            "TEXCOORD_0": self.put(part["uv0"], 5126, "VEC2", 34962),
            "TEXCOORD_1": self.put(part["uv1"], 5126, "VEC2", 34962),
            "JOINTS_0": self.put(joints, 5121, "VEC4", 34962),
            "WEIGHTS_0": self.put(weights, 5126, "VEC4", 34962),
        }
        if "tangents" in part:
            attributes["TANGENT"] = self.put(part["tangents"], 5126, "VEC4", 34962)
        faces = part["faces"].reshape(-1, 1)
        out = {"attributes": attributes, "material": material,
               "indices": self.put(faces, 5125, "SCALAR", 34963)}
        if names:
            out["targets"] = [{"POSITION": self.sparse(part["morphs"][n][0]),
                               "NORMAL": self.sparse(part["morphs"][n][1])} for n in names]
        return out

    def save(self, path, name, parts, names, materials):
        mesh = {"name": name, "primitives": [self.primitive(p, names, i) for i, p in enumerate(parts)]}
        if names:
            mesh["extras"] = {"targetNames": names}
            mesh["weights"] = [0.0] * len(names)
        for node in self.out["nodes"]:
            if "mesh" in node:
                node["name"] = name
        self.out["asset"] = {"version": "2.0", "generator": "SimpleEngine tools/corps",
                             "copyright": "Visage : MakeHuman / MPFB2, CC0 1.0"}
        self.out |= {"meshes": [mesh], "materials": materials, "accessors": self.accessors,
                     "bufferViews": self.views, "buffers": [{"byteLength": len(self.buffer)}]}
        text = json.dumps(self.out, separators=(",", ":"), ensure_ascii=False).encode()
        text += b" " * (-len(text) % 4)
        self.buffer += b"\0" * (-len(self.buffer) % 4)
        total = 28 + len(text) + len(self.buffer)
        path.write_bytes(struct.pack("<4sIIII", b"glTF", 2, total, len(text), 0x4E4F534A) + text
                         + struct.pack("<II", len(self.buffer), 0x004E4942) + bytes(self.buffer))
        print(f"{path.name} : {total / 1e6:.2f} Mo, {sum(len(p['faces']) for p in parts)} triangles")


def nature(name, color, roughness):
    return {"name": name, "extras": {"se_nature": name},
            "pbrMetallicRoughness": {"baseColorFactor": [*color, 1.0], "metallicFactor": 0.0,
                                     "roughnessFactor": roughness}}


def normals_of(points, faces):
    n = np.zeros_like(points)
    a, b, c = (points[faces[:, i]] for i in range(3))
    across = np.cross(b - a, c - a)
    for i in range(3):
        np.add.at(n, faces[:, i], across)
    return n / np.maximum(np.linalg.norm(n, axis=1, keepdims=True), 1e-12)


def fan(polygons):
    return np.array([(p[0], p[i], p[i + 1]) for p in polygons for i in range(1, len(p) - 1)])


def smooth(x, a, b):
    t = np.clip((x - a) / (b - a), 0, 1)
    return t * t * (3 - 2 * t)


class Source:
    def __init__(self, data):
        self.data = data
        self.base, _, self.groups = read_obj(data / "3dobjs/base.obj")
        self.count = len(self.base)
        macro = {}
        for s in SEXES:
            build = f"macrodetails/universal-{s}-{{}}-averagemuscle-averageweight"
            for age in ("young", "old"):
                body = self.target(build.format(age))
                for r in RACES:
                    macro[r, s, age] = body + self.target(f"macrodetails/{r}-{s}-{age}")
        mean = lambda keep: np.mean([v for k, v in macro.items() if keep(*k)], 0)  # noqa: E731
        young = mean(lambda r, s, a: a == "young")
        self.base = self.base + young
        self.morphs = {
            "feminin": mean(lambda r, s, a: a == "young" and s == "female") - young,
            "masculin": mean(lambda r, s, a: a == "young" and s == "male") - young,
            "age": mean(lambda r, s, a: a == "old") - young,
        }
        for name, race in (("africain", "african"), ("asiatique", "asian"), ("europeen", "caucasian")):
            self.morphs[name] = mean(lambda r, s, a: a == "young" and r == race) - young
        unit = lambda n: np.mean(  # noqa: E731
            [self.target(f"expression/units/{r}/{n}") for r in RACES], 0)
        both = lambda n: self.target(n.format("l")) + self.target(n.format("r"))  # noqa: E731
        t = self.target
        self.morphs |= {
            "nez": t("nose/nose-scale-depth-incr") + 0.5 * t("nose/nose-scale-vert-incr"),
            "machoire": t("chin/chin-width-incr") + t("chin/chin-bones-incr") + 0.4 * t("head/head-square")
            * (1 - smooth(self.base[:, 1], 7.25, 7.9))[:, None],
            "sourire": unit("mouth-corner-puller") + 0.35 * unit("eye-left-slit") + 0.35 * unit("eye-right-slit"),
            "bouche_ouverte": unit("mouth-open"),
            "levres_rondes": unit("mouth-pursing") + 0.5 * unit("mouth-protusion"),
            "levres_etirees": unit("mouth-retraction"),
            "levres_fermees": unit("mouth-compression"),
            "levres_dents": 0.6 * unit("mouth-compression") + 0.5 * unit("mouth-upward-retraction"),
            "paupieres": unit("eye-left-closure") + unit("eye-right-closure"),
            "yeux_grands": both("eyes/{}-eye-height2-incr") + 0.5 * both("eyes/{}-eye-scale-incr"),
            "yeux_amande": 0.6 * both("eyes/{}-eye-height2-decr") + 0.5 * both("eyes/{}-eye-corner1-up"),
        }
        self.morphs["bouche_ouverte"] += self.tongue_with_jaw()
        self.traits = list(self.morphs)
        self.morphs |= self.muscles(unit)

    def tongue_with_jaw(self):
        """La langue est posée sur la mâchoire : elle descend avec les dents du bas."""
        jaw = self.morphs["bouche_ouverte"]
        ids = lambda g: np.array(sorted({c[0] for f in self.groups[g] for c in f}))  # noqa: E731
        low, own = ids("helper-lower-teeth"), ids("helper-tongue")
        flat = lambda i: np.concatenate([self.base[i], np.ones((len(i), 1))], 1)  # noqa: E731
        turn = np.linalg.lstsq(flat(low), jaw[low], rcond=None)[0]
        out = np.zeros_like(jaw)
        out[own] = 0.9 * flat(own) @ turn - jaw[own]
        return out

    def muscles(self, unit):
        """Muscles du visage, un par mouvement décrit par le système FACS (Ekman et Friesen) ; le
        numéro du mouvement est à droite. Mêmes noms et même ordre que `MUSCLES` de
        `crates/character/src/face/muscles.rs`."""
        t, base = self.target, self.base
        x, y, z = base.T
        out = {}
        left = smooth(x, -0.16, 0.16)[:, None]
        lids = []
        skin = np.zeros(len(base))
        skin[list({c[0] for f in self.groups["body"] for c in f})] = 1
        for side, word, half in (("g", "left", left), ("d", "right", 1 - left)):
            s = word[0]
            u = lambda n: unit(n.format(word))  # noqa: E731,B023
            slit = u("eye-{}-slit")
            below = np.where(slit[:, 1:2] > 0, slit, 0)
            sign = 1 if side == "g" else -1
            # Entre les sourcils, la peau se serre vers le milieu.
            near = np.exp(-(((x - sign * 0.20) / 0.13) ** 2 + ((y - 7.47) / 0.12) ** 2)) * (z > 1.2)
            near *= skin
            pinch = np.stack([-sign * 0.035 * near, 0 * near, 0.010 * near], 1)
            out[f"sourcil_interieur_{side}"] = u("eyebrows-{}-inner-up") * 1.25  # 1
            out[f"sourcil_exterieur_{side}"] = 0.6 * u("eyebrows-{}-extern-up") + 0.45 * u("eyebrows-{}-up")  # 2
            out[f"sourcil_bas_{side}"] = 0.9 * u("eyebrows-{}-down") + pinch  # 4
            out[f"paupiere_haute_{side}"] = u("eye-{}-opened-up")  # 5
            out[f"joue_{side}"] = (0.7 * t(f"cheek/{s}-cheek-trans-up") + 0.35 * t(f"cheek/{s}-cheek-volume-incr")
                                   + 1.2 * below)  # 6
            out[f"paupiere_serree_{side}"] = 0.35 * (slit - below) + 1.1 * below  # 7
            out[f"nez_plisse_{side}"] = u("nose-{}-elevation") + 0.35 * half * unit("mouth-elevation")  # 9
            out[f"sourire_{side}"] = half * unit("mouth-corner-puller")  # 12
            close = u("eye-{}-closure")
            out[f"clignement_{side}"], over = self.closed(close, word[0])  # 45
            lids.append((f"clignement_galbe_{side}", over))
        chin = np.exp(-((x / 0.22) ** 2 + ((y - 6.36) / 0.13) ** 2)) * (z > 1.2) * skin
        lower = self.lower_lip()
        out |= {
            "narines": unit("nose-left-dilatation") + unit("nose-right-dilatation"),  # 38
            "levre_haute": unit("mouth-elevation"),  # 10
            "coins_bas": unit("mouth-depression"),  # 15
            "levre_basse": 0.6 * unit("mouth-depression-retraction"),  # 16
            "menton": 0.030 * np.stack([0 * chin, chin, 0.35 * chin], 1)
            + 0.45 * lower * [0, 0.05, 0.02],  # 17
            "levres_entrouvertes": 0.8 * unit("mouth-parling") + 0.2 * unit("mouth-part-later"),  # 25
            # Lèvres jointes malgré une mâchoire ouverte : la lèvre du bas remonte d'autant.
            "levres_jointes": -lower * self.morphs["bouche_ouverte"],
            "cou": unit("neck-platysma"),  # 21
            "joues_gonflees": sum(t(f"cheek/{s}-cheek-inner-incr") + 0.6 * t(f"cheek/{s}-cheek-volume-incr")
                                  for s in "lr"),  # 34
        }
        tongue = np.array(sorted({c[0] for f in self.groups["helper-tongue"] for c in f}))
        tip = np.zeros(len(base))
        tip[tongue] = smooth(z[tongue], 0.75, z[tongue].max()) ** 1.5
        out["langue_haute"] = tip[:, None] * [0, 0.16, 0.01]
        out["langue_avant"] = tip[:, None] * [0, 0.03, 0.17]
        out |= dict(lids)
        return out

    def lower_lip(self):
        """Part de chaque point qui suit la lèvre du bas (0 à 1), fondue vers le menton."""
        ids = np.linalg.norm(self.target("mouth/mouth-lowerlip-volume-incr"), axis=1)
        own = np.clip(ids / ids.max() * 3, 0, 1)
        x, y, z = self.base.T
        soft = smooth(y, 6.32, 6.52) * (1 - smooth(np.abs(x), 0.22, 0.40)) * (z > 1.25)
        teeth = {c[0] for g in ("helper-lower-teeth", "helper-tongue") for f in self.groups[g] for c in f}
        soft[list(teeth)] = 0
        moved = np.linalg.norm(self.morphs["bouche_ouverte"], axis=1)
        return np.maximum(own, soft)[:, None] * (moved > 1e-4)[:, None]

    def closed(self, close, side):
        """Paupière fermée, posée sur l'œil, et le galbe qui l'empêche de traverser l'œil à mi-course."""
        eye = self.eyes(self.base)[0 if side == "l" else 1]
        radius = self.eye_radius(self.base)
        lids = np.nonzero(np.linalg.norm(close, axis=1) > 0.004)[0]
        # La cornée dépasse du globe ; la paupière a son épaisseur.
        def out_of(p):
            d = p - eye
            far = np.linalg.norm(d, axis=1)
            front = d[:, 2] / np.maximum(far, 1e-9)
            least = radius * (1.015 + 0.055 * smooth(front, 0.86, 0.95))
            return p + d / far[:, None] * np.maximum(least - far, 0)[:, None] * (d[:, 2] > 0)[:, None]
        rest = self.base[lids]
        end = out_of(rest + close[lids])
        half = (rest + end) / 2
        full = np.zeros_like(close)
        full[:] = close
        full[lids] = end - rest
        over = np.zeros_like(close)
        over[lids] = out_of(half) - half
        return full, over

    def target(self, name):
        return read_target(self.data / f"targets/{name}.target.gz", self.count)

    def eyes(self, points):
        out = []
        for side in "lr":
            ids = sorted({c[0] for f in self.groups[f"helper-{side}-eye"] for c in f})
            out.append(points[ids].mean(0))
        return np.array(out)

    def eye_radius(self, points):
        ids = sorted({c[0] for f in self.groups["helper-l-eye"] for c in f})
        return np.ptp(points[ids], axis=0).max() / 2


def head(src, shape):
    """Points du maillage entier (m), blend shapes, triangles de la peau et masques."""
    raw = src.base + shape
    eyes = src.eyes(raw).mean(0)
    place = lambda p: (p - eyes) * SCALE + EYE  # noqa: E731
    polygons = [[c[0] for c in f] for f in src.groups["body"]]
    low = raw[:, 1]
    keep = [f for f in polygons if low[f].min() > 5.9]
    skin = fan(keep)
    points = place(raw)
    trunk = points[(low > 5.9) & (low < 6.2)][:, 2].mean()
    slim = points[:, [0, 2]] - [0, trunk]
    most = (0.6 + np.maximum(low - 5.95, 0) * 1.6) * SCALE
    slim *= np.minimum(1, most / np.maximum(np.linalg.norm(slim, axis=1), 1e-6))[:, None]
    points[:, [0, 2]] = np.where((low < 6.2)[:, None], slim + [0, trunk], points[:, [0, 2]])
    # Bord du bas : mis à plat, puis prolongé droit dans le torse. Les épaules sont au corps.
    sides = {(p[i], p[(i + 1) % len(p)]) for p in keep for i in range(len(p))}
    edge = [(p, q) for p, q in sides if (q, p) not in sides]
    after = dict(edge)
    loops = []
    while after:
        first = next(iter(after))
        loop, at = [first], after.pop(first)
        while at != first:
            loop.append(at)
            at = after.pop(at)
        loops.append(loop)
    # Les autres bords ouverts (fond des narines ou de la bouche) restent tels quels.
    loop = max(loops, key=lambda v: -low[v].mean())
    flat = (5.9 - 7.284) * SCALE + EYE[1]
    axis = np.array([0.0, points[loop, 2].mean()])
    out = points[loop][:, [0, 2]] - axis
    out *= np.minimum(1, 0.066 / np.linalg.norm(out, axis=1))[:, None]
    points[loop] = np.stack([out[:, 0] + axis[0], np.full(len(loop), flat), out[:, 1] + axis[1]], 1)
    rings, previous = [], list(loop)
    for step, y in enumerate((1.495, 1.47, 1.43), 1):
        r = out * (1 - 0.05 * step)
        ring = np.stack([r[:, 0], np.full(len(loop), y), r[:, 1] + axis[1] * (1 - step / 4)], 1)
        ids = list(range(len(points) + len(rings) * len(loop), len(points) + (len(rings) + 1) * len(loop)))
        n = len(loop)
        skin = np.concatenate([skin, [(previous[i], ids[i], ids[(i + 1) % n]) for i in range(n)],
                               [(previous[i], ids[(i + 1) % n], previous[(i + 1) % n]) for i in range(n)]])
        rings.append(ring)
        previous = ids
    whole = len(points)
    points = np.concatenate([points, *rings])
    low = np.concatenate([low, np.zeros(len(points) - whole)])
    full = lambda v: np.concatenate([v, np.zeros((len(points) - whole, *v.shape[1:]))])  # noqa: E731
    near = np.linalg.norm
    move = lambda name: full(near(src.morphs[name], axis=1))  # noqa: E731
    amount = lambda v, k=1.0: np.clip((full(v) if len(v) == whole else v) / max(v.max(), 1e-9) * k, 0, 1)  # noqa: E731

    # Masques.
    lips = amount(near(src.target("mouth/mouth-upperlip-volume-incr"), axis=1), 2.2)
    lips = np.maximum(lips, amount(near(src.target("mouth/mouth-lowerlip-volume-incr"), axis=1), 2.2))
    center = points - EYE
    front = center[:, 2]
    # Muqueuse et gencives, derrière les lèvres.
    cavity = points[sorted({c[0] for f in src.groups["helper-tongue"] for c in f})].mean(0) + [0, 0.004, 0.006]
    normals = normals_of(points, skin)
    toward = points - cavity
    deep = (near(toward, axis=1) < 0.06) & ((normals * toward).sum(1) < 0) & (lips < 0.75)
    lips = np.where(deep, 1 + smooth(near(toward - [0, 0, 0.045], axis=1), 0.008, 0.03), lips)
    ears = sum(amount(near(src.target(f"ears/{s}-ear-scale-incr"), axis=1), 1.6) for s in "lr")
    ears *= 1 - smooth(points[:, 2], 0.024, 0.036)  # la joue devant l'oreille ne rougit pas avec elle
    nose = amount(near(src.target("nose/nose-volume-incr"), axis=1), 1.2)
    cheeks = sum(amount(near(src.target(f"cheek/{s}-cheek-volume-incr"), axis=1)) for s in "lr")
    cheeks *= smooth(points[:, 2], 0.045, 0.080)  # la pommette, pas la joue devant l'oreille
    blood = np.clip(0.75 * ears + 0.7 * nose + 0.6 * cheeks, 0, 1)
    lids = amount(move("paupieres"), 1.3)
    # Racines : crâne, sans le visage, les oreilles ni la nuque.
    x, y, z = center[:, 0], center[:, 1], front
    line = 0.062 - 0.35 * np.maximum(np.abs(x) - 0.045, 0)
    line = line * (1 - smooth(-z, 0.022, 0.062)) - 0.062 * smooth(-z, 0.115, 0.15)
    scalp = smooth(y - line, 0.0, 0.012) * smooth(np.hypot((points[:, 1] - 1.641) / 0.036, (points[:, 2] + 0.012) / 0.024), 1.0, 1.25)
    chin = EYE + np.array([0, -0.115, 0])
    # Barbe : moustache sous le nez, joue dégagée, puis montée devant l'oreille jusqu'aux tempes.
    cheek = -0.050 - 0.022 * smooth(np.abs(x), 0.024, 0.044) + 0.095 * smooth(-z, 0.026, 0.070)
    beard = smooth(cheek - y, 0.0, 0.014) * (z > -0.092)
    # En bas, elle suit la mâchoire.
    jaw = chin[1] - 0.030 + 0.055 * smooth(-z, 0.030, 0.090)
    beard *= smooth(points[:, 1], jaw, jaw + 0.022)
    beard *= 1 - np.clip(lips, 0, 1)
    # Devant l'oreille et sous le lobe, jamais dessus.
    beard *= smooth(points[:, 2], 0.028, 0.035) + (1 - smooth(points[:, 1], 1.606, 1.612))
    roots = np.where(scalp > 0.01, scalp, -np.clip(beard, 0, 1))
    masks = np.stack([lips, blood, lids, roots], 1)
    # Les yeux gardent leur hauteur : grandir ou vieillir ne déplace pas la tête.
    still = lambda d: d - (src.eyes(raw + d) - src.eyes(raw)).mean(0)  # noqa: E731
    hold = smooth(low, 5.95, 6.5)[:, None]
    moved = {n: full(still(d)) * SCALE * hold for n, d in src.morphs.items()}
    return points, moved, skin, masks


def take(points, morphs, faces, masks):
    ids, inverse = np.unique(faces, return_inverse=True)
    faces = inverse.reshape(faces.shape)
    p = points[ids]
    n = normals_of(p, faces)
    shapes = {k: (d[ids], normals_of(p + d[ids], faces) - n) for k, d in morphs.items()}
    m = masks[ids]
    return {"points": p, "normals": n, "faces": faces, "uv0": m[:, :2], "uv1": m[:, 2:],
            "morphs": shapes, "ids": ids, "head": smooth(p[:, 1], 1.475, 1.55)}


# Dents du milieu vers le fond : largeur, hauteur de couronne, épaisseur (mm). Moyennes de l'anatomie
# dentaire (Wheeler), sans les dents de sagesse.
UPPER_TEETH = [(8.5, 10.5, 7), (6.5, 9, 6), (7.5, 10, 8), (7, 8.5, 9), (7, 8.5, 9), (10, 7.5, 11), (9, 7, 11)]
LOWER_TEETH = [(5, 9, 6), (5.5, 9.5, 6.5), (7, 10.5, 7.5), (7, 8.5, 7.5), (7, 8, 8), (11, 7.5, 10.5), (10.5, 7, 10)]


def carried(src, points, morphs, group, new):
    """Points neufs portés par une rangée de dents du maillage : la mâchoire et les traits les déplacent
    comme elle, d'un bloc."""
    ids = sorted({c[0] for f in src.groups[group] for c in f})
    base = points[ids]
    middle = base.mean(0)
    known = np.c_[base - middle, np.ones(len(ids))]
    out = {}
    for name, d in morphs.items():
        law = np.linalg.lstsq(known, d[ids], rcond=None)[0]
        moved = np.c_[new - middle, np.ones(len(new))] @ law
        out[name] = moved if np.abs(d[ids]).max() > 1e-5 else np.zeros_like(new)
    return out


def arch(front, back, half):
    """Ligne des dents vue de dessus, du milieu vers la gauche : places, direction et longueur."""
    a = np.linspace(0, np.pi / 2, 400)
    line = np.stack([half * np.sin(a), np.zeros_like(a), back + (front - back) * np.cos(a)], 1)
    along = np.r_[0, np.cumsum(np.linalg.norm(np.diff(line, axis=0), axis=1))]

    def at(s):
        p = np.stack([np.interp(s, along, line[:, k]) for k in range(3)], -1)
        q = np.stack([np.interp(s + 1e-4, along, line[:, k]) for k in range(3)], -1)
        side = (q - p) / np.linalg.norm(q - p, axis=-1, keepdims=True)
        out = np.stack([-side[..., 2], np.zeros_like(side[..., 0]), side[..., 0]], -1)
        return p, side, out

    return at


def tooth(kind, size, up):
    """Couronne : anneaux de la gencive au bord, dans le repère (largeur, hauteur, avant), en mètres."""
    width, height, deep = np.array(size) / 1000
    ring = np.linspace(0, 2 * np.pi, 12, endpoint=False) + np.pi / 12
    front = kind < 3
    rings = []
    for v in (-0.25, 0.05, 0.35, 0.7, 0.92, 1.0):
        body = np.interp(v, [-0.25, 0.05, 0.6, 0.92, 1], [0.62, 0.78, 1.0, 0.95, 0.80])
        thick = np.interp(v, [-0.25, 0.1, 0.35, 1], [0.8, 1, 0.8, 0.16] if front else [0.8, 0.95, 1.0, 0.62])
        square = 0.55 if front else 0.7
        c, k = np.cos(ring), np.sin(ring)
        x = np.sign(c) * np.abs(c) ** square * width * 0.485 * body
        z = np.sign(k) * np.abs(k) ** 0.8 * deep / 2 * thick
        # La face avant est bombée et presque droite ; l'arrière s'amincit vers le bord.
        face = -deep / 2 * (0.10 * (2 * v - 0.7) ** 2)
        z = z + (deep / 2 * (1 - thick) if front else 0) + face
        tip = 1.0
        if kind == 2 and v > 0.9:
            tip = 1.0 + (0.10 * (1 - np.abs(x) / (width * 0.4)))
        rings.append(np.stack([x, np.full_like(x, v) * tip * height, z], 1))
    points = np.concatenate(rings)
    top = rings[-1].mean(0) - [0, 0 if front else height * 0.10, 0]
    # Fermée aussi du côté de la racine : le moteur ne simplifie pas un bord ouvert.
    points = np.r_[points, top[None], rings[0].mean(0)[None]]
    n, m = len(ring), len(rings)
    faces = []
    for r in range(m - 1):
        for i in range(n):
            a, b = r * n + i, r * n + (i + 1) % n
            faces += [(a, b, b + n), (a, b + n, a + n)]
    faces += [((m - 1) * n + i, (m - 1) * n + (i + 1) % n, m * n) for i in range(n)]
    faces += [((i + 1) % n, i, m * n + 1) for i in range(n)]
    points[:, 1] *= up
    faces = np.array(faces)
    return points, faces if up < 0 else faces[:, ::-1]


def dentition(src, points, morphs):
    """Les vingt-huit dents, et les gencives qui les portent (dans la matière de la peau, comme la
    langue)."""
    teeth, gums = [], []
    rows = (("helper-upper-teeth", UPPER_TEETH, -1, 1.5943, arch(0.1168, 0.0650, 0.0315)),
            ("helper-lower-teeth", LOWER_TEETH, 1, 1.5962, arch(0.1138, 0.0640, 0.0300)))
    for group, sizes, up, edge, at in rows:
        found, faces, depth, count = [], [], [], 0
        s, neck_at, neck_y = 0.0, [0.0], []
        for kind, size in enumerate(sizes):
            width, height, deep = np.array(size) / 1000
            place, side, out = at(np.array(s + width / 2))
            # Les dents de côté se ferment un peu au-dessus de celles de devant.
            level = edge + up * -0.0004 * (kind == 1) + 0.0010 * smooth(kind, 2, 6)
            local, tris = tooth(kind, size, up)
            local[:, 1] -= up * height
            for mirror in (1, -1):
                p = place + local[:, :1] * side + (local[:, 2:] - deep / 2) * out
                p[:, 1] = level + local[:, 1]
                p[:, 0] *= mirror
                found.append(p)
                faces.append((tris if mirror > 0 else tris[:, ::-1]) + count)
                depth.append(np.full(len(p), smooth(kind, 1.5, 6)))
                count += len(p)
            s += width
            neck_at.append(s)
            neck_y.append(level - up * height)
        p, f, d = np.concatenate(found), np.concatenate(faces), np.concatenate(depth)
        # Vers l'extérieur : le sens des triangles se vérifie sur la première dent.
        if (normals_of(p, f)[:12] * (p[:12] - p[:74].mean(0))).sum() < 0:
            f = f[:, ::-1]
        teeth.append(solid(p, f, np.c_[d, np.zeros((len(p), 3))], carried(src, points, morphs, group, p)))
        # Gencive : elle monte entre deux dents et découvre chaque couronne en arc.
        # Six pas par dent : la pointe entre deux dents tombe toujours sur un pas.
        steps = np.r_[np.linspace(neck_at[:-1], neck_at[1:], 6, endpoint=False).T.ravel(), s]
        kind = np.clip(np.searchsorted(neck_at, steps, side="right") - 1, 0, len(sizes) - 1)
        inside = (steps - np.array(neck_at)[kind]) / np.diff(neck_at)[kind]
        arc = np.abs(2 * inside - 1) ** 2.2 * 0.0046
        deep = np.interp(steps, (np.array(neck_at)[1:] + neck_at[:-1]) / 2, [z[2] / 1000 for z in sizes])
        neck = np.interp(steps, (np.array(neck_at)[1:] + neck_at[:-1]) / 2, neck_y)
        place, _, out = at(steps)
        profile = [(1.0, 0.0011, -0.0012), (1.0, 0.0005, 0.0), (1.0, 0.0006, 0.0022), (1.0, -0.0002, 0.0080),
                   (0.5, 0.0, 0.0095), (0.0, 0.0012, 0.0070), (0.0, 0.0008, 0.0010), (0.0, -0.0010, -0.0010),
                   (0.5, 0.0, 0.0030)]
        band = []
        for k, (outer, shift, away) in enumerate(profile):
            shift = -0.0011 if k == 0 else shift
            q = place + ((outer - 1) * deep + shift)[:, None] * out
            scallop = arc if k in (0, 1, 7) else arc * (0.5 if k in (2, 6) else 0)
            q[:, 1] = neck + up * (scallop + 0.0008) - up * away
            band.append(q)
        band = np.stack(band, 1)
        whole = np.concatenate([(band * [-1, 1, 1])[:0:-1], band])
        # Boudin fermé, bouts compris : il se simplifie avec la peau.
        for end in (0, -1):
            whole[end] = whole[end].mean(0)
        n, m = whole.shape[:2]
        a = np.arange(n - 1)[:, None] * m
        i, j = (a + np.arange(m)).ravel(), (a + (np.arange(m) + 1) % m).ravel()
        f = np.concatenate([np.stack([i, j, j + m], 1), np.stack([i, j + m, i + m], 1)])
        p = whole.reshape(-1, 3)
        middle = (n // 2) * m + 2
        if normals_of(p, f)[middle, 2] < 0:
            f = f[:, ::-1]
        back = np.repeat(smooth(np.abs(np.r_[-steps[:0:-1], steps]), 0.015, 0.045), m)
        gums.append(solid(p, f, np.c_[1.5 + 0.3 * back, np.full(len(p), 0.8), np.zeros((len(p), 2))],
                          carried(src, points, morphs, group, p)))
    return merge(*teeth), merge(*gums)


def solid(p, faces, masks, moves):
    """Pièce neuve de la tête, avec ses blend shapes `moves`."""
    n = normals_of(p, faces)
    shapes = {k: (d, normals_of(p + d, faces) - n) for k, d in moves.items()}
    return {"points": p, "normals": n, "faces": faces, "uv0": masks[:, :2], "uv1": masks[:, 2:],
            "morphs": shapes, "head": np.ones(len(p))}


def tongue(src, points, morphs):
    faces = fan([[c[0] for c in f] for f in src.groups["helper-tongue"]])
    masks = np.tile([1.6, 1.0, 0.0, 0.0], (len(points), 1))
    return take(points, morphs, faces, masks)


def merge(a, b):
    out = {k: np.concatenate([a[k], b[k]]) for k in ("points", "normals", "uv0", "uv1", "head")}
    out["faces"] = np.concatenate([a["faces"], b["faces"] + len(a["points"])])
    out["morphs"] = {k: tuple(np.concatenate([x, y]) for x, y in zip(v, b["morphs"][k]))
                     for k, v in a["morphs"].items()}
    return out


def ribbons(roots, follow, skin, steps, width, dark):
    """Poils en rubans : `steps` = points de chaque poil (n, k, 3), `follow` = sommet suivi,
    `dark` = plus foncés que les cheveux (0,5 : sourcils, 1 : cils)."""
    n, k, _ = steps.shape
    along = np.gradient(steps, axis=1)
    along /= np.maximum(np.linalg.norm(along, axis=2, keepdims=True), 1e-12)
    out = roots["out"][:, None, :]
    across = np.cross(along, np.broadcast_to(out, along.shape))
    across /= np.maximum(np.linalg.norm(across, axis=2, keepdims=True), 1e-12)
    facing = np.cross(across, along)
    v = np.linspace(0, 1, k)[None, :, None]
    half = width * (1 - 0.85 * v**2) / 2
    points = np.stack([steps - across * half, steps + across * half], 2).reshape(-1, 3)
    double = lambda a: np.repeat(a[:, :, None], 2, 2).reshape(-1, a.shape[-1])  # noqa: E731
    uv0 = np.stack([np.tile([-1.0, 1.0], n * k), np.repeat(np.tile(v.ravel(), n), 2)], 1)
    uv1 = np.stack([np.repeat(roots["random"], 2 * k), np.full(2 * n * k, dark)], 1)
    a = (np.arange(n)[:, None] * k + np.arange(k - 1)).ravel() * 2
    faces = np.concatenate([np.stack([a, a + 1, a + 3], 1), np.stack([a, a + 3, a + 2], 1)])
    each = np.repeat(follow, 2 * k)
    morphs = {m: (d[0][each], np.zeros((len(each), 3))) for m, d in skin["morphs"].items()}
    tangents = np.concatenate([double(along), np.ones((2 * n * k, 1))], 1)
    return {"points": points, "normals": double(facing), "faces": faces, "uv0": uv0, "uv1": uv1,
            "tangents": tangents, "morphs": morphs, "head": np.ones(2 * n * k)}


def join(parts):
    out = parts[0]
    for p in parts[1:]:
        more = {k: np.concatenate([out[k], p[k]]) for k in ("tangents", "bone") if k in out}
        out = merge(out, p) | more
    return out


def brows_and_lashes(src, skin, points, eyes, rng):
    p, normal = skin["points"], skin["normals"]
    parts = []
    for eye, side in zip(eyes, "lr"):
        sign = 1 if eye[0] > 0 else -1
        # Sourcil : bande au-dessus de l'œil, plus dense près du nez.
        n = 420
        t = rng.random(n) ** 1.1
        x = sign * (np.abs(eye[0]) - 0.0235 + 0.052 * t)
        y = eye[1] + 0.0215 + 0.0075 * np.sin(np.pi * np.minimum(t * 0.8 + 0.05, 1)) - 0.004 * t
        y = y + (rng.random(n) - 0.5) * 0.0075 * (1 - 0.7 * t)
        target = np.stack([x, y], 1)
        ahead = np.nonzero((normal[:, 2] > 0.05) & (p[:, 2] > 0.04))[0]
        d = np.linalg.norm(p[ahead][None, :, :2] - target[:, None], axis=2)
        close = np.argsort(d, axis=1)[:, :3]
        w = 1 / np.maximum(np.take_along_axis(d, close, 1), 1e-5)
        w /= w.sum(1, keepdims=True)
        root = np.concatenate([target, (p[ahead[close], 2] * w).sum(1)[:, None]], 1)
        out = (normal[ahead[close]] * w[..., None]).sum(1)
        out /= np.linalg.norm(out, axis=1, keepdims=True)
        up = 0.75 - 1.0 * t + (rng.random(n) - 0.5) * 0.3
        way = np.stack([sign * np.ones(n), up, np.zeros(n)], 1)
        way -= out * (way * out).sum(1, keepdims=True)
        way /= np.linalg.norm(way, axis=1, keepdims=True)
        length = (0.0062 + 0.0028 * rng.random(n))[:, None, None]
        v = np.linspace(0, 1, 4)[None, :, None]
        steps = root[:, None] + way[:, None] * length * v + out[:, None] * length * (0.03 + 0.24 * v - 0.23 * v**2)
        roots = {"out": out, "random": rng.random(n)}
        parts.append(ribbons(roots, ahead[close[:, 0]], skin, steps, 0.00026, 0.5))
        # Cils : le long des bandes de la source.
        for row, (count, long, lift) in {"1": (70, 0.0062, -0.35), "2": (120, 0.0095, 0.75)}.items():
            ids = np.array(sorted({c[0] for f in src.groups[f"helper-{side}-eyelashes-{row}"] for c in f}))
            q = points[ids]
            far = np.linalg.norm(q - eye, axis=1)
            inner = q[far < np.quantile(far, 0.5)]
            u = np.linspace(0.03, 0.97, count) + (rng.random(count) - 0.5) * 0.012
            x = np.interp(u, [0, 1], [inner[:, 0].min(), inner[:, 0].max()])
            fit = lambda i: np.polyval(np.polyfit(inner[:, 0] - eye[0], inner[:, i], 3), x - eye[0])  # noqa: E731,B023
            root = np.stack([x, fit(1), fit(2)], 1)
            out = root - eye
            out /= np.linalg.norm(out, axis=1, keepdims=True)
            up = np.array([0, np.sign(lift), 0])
            size = long * (0.7 + 0.5 * np.sin(np.pi * u) * rng.uniform(0.8, 1.1, count))
            v = np.linspace(0, 1, 5)[None, :, None]
            steps = root[:, None] - out[:, None] * 0.0006 + size[:, None, None] * (
                out[:, None] * v * 0.85 + up[None, None] * abs(lift) * v**2)
            follow = np.argmin(np.linalg.norm(p[None] - root[:, None], axis=2), axis=1)
            across = np.tile([0.0, np.sign(lift), 0.35], (count, 1))
            parts.append(ribbons({"out": across, "random": rng.random(count)}, follow, skin, steps, 0.00022, 1.0))
    return join(parts)


def openness(points, normals, face, rays=64, reach=0.04):
    """Part du ciel que chaque point voit entre les paupières (0 à 1), par lancer de rayons."""
    corners = face["points"][face["faces"]]
    middle = points.mean(0)
    corners = corners[np.linalg.norm(corners.mean(1) - middle, axis=1) < 0.045]
    a, e1, e2 = corners[:, 0], corners[:, 1] - corners[:, 0], corners[:, 2] - corners[:, 0]
    k = np.arange(rays) + 0.5
    r, phi = np.sqrt(k / rays), k * np.pi * (3 - np.sqrt(5))
    local = np.stack([r * np.cos(phi), r * np.sin(phi), np.sqrt(1 - r**2)], 1)
    out = np.zeros(len(points))
    for i in np.nonzero(normals[:, 2] > 0.1)[0]:
        n = normals[i]
        x = np.cross([0.0, 1.0, 0.0], n)
        x /= np.linalg.norm(x)
        d = local @ np.stack([x, np.cross(n, x), n])
        h = np.cross(d[:, None], e2[None])
        det = np.einsum("tk,rtk->rt", e1, h)
        det = np.where(np.abs(det) < 1e-14, 1e-14, det)
        s = points[i] + n * 1e-5 - a
        u = np.einsum("tk,rtk->rt", s, h) / det
        q = np.cross(s, e1)
        v = d @ q.T / det
        t = np.einsum("tk,tk->t", e2, q)[None] / det
        hit = (u >= 0) & (v >= 0) & (u + v <= 1) & (t > 0) & (t < reach)
        out[i] = 1 - hit.any(1).mean()
    return out


def eyeballs(eyes, radius, moves, face):
    """Deux globes avec leur cornée bombée ; ils suivent les blend shapes qui déplacent l'œil."""
    rings, turns = 40, 48
    limbus = LIMBUS / GLOBE
    bulge = CORNEA / GLOBE
    behind = np.sqrt(1 - limbus**2) - np.sqrt(bulge**2 - limbus**2)
    angle = np.linspace(0, 1, rings) ** 1.4 * np.pi * 0.62
    ring, turn = np.meshgrid(angle, np.arange(turns) / turns * 2 * np.pi, indexing="ij")
    r = np.sin(ring)
    z = np.cos(ring)
    cap = r < limbus
    lifted = behind + np.sqrt(np.maximum(bulge**2 - r**2, 0))
    z = np.where(cap & (ring < np.pi / 2), lifted, z)
    local = np.stack([r * np.cos(turn), r * np.sin(turn), z], 2).reshape(-1, 3)
    i, j = np.meshgrid(np.arange(rings - 1), np.arange(turns), indexing="ij")
    a, b = i * turns + j, i * turns + (j + 1) % turns
    quads = np.stack([a, a + turns, b + turns, a, b + turns, b], 2).reshape(-1, 3)
    parts = []
    for k, eye in enumerate(eyes):
        n = normals_of(local, quads)
        n[:turns] = [0, 0, 1]
        tangent = np.array([1.0, 0, 0]) - n * n[:, :1]
        flat = np.linalg.norm(tangent, axis=1) < 1e-3
        tangent[flat] = [0, 0, -1]
        tangent /= np.linalg.norm(tangent, axis=1, keepdims=True)
        count = len(local)
        parts.append({
            "points": local * radius + eye, "normals": n, "faces": quads,
            "uv0": local[:, :2], "uv1": np.stack([np.full(count, float(eye[0] > 0)),
                                                   openness(local * radius + eye, n, face)], 1),
            "tangents": np.concatenate([tangent, np.ones((count, 1))], 1), "head": np.ones(count),
            "bone": np.full(count, k),
            "morphs": {m: (np.tile(d[k], (count, 1)), np.zeros((count, 3))) for m, d in moves.items()},
        })
    return join(parts)


def note_eyes(eyes, moves):
    """Centre des yeux au repos et ce que chaque trait y change, dans le catalogue."""
    place = OUT / "catalog.json"
    catalog = json.loads(place.read_text())
    short = lambda v: [round(float(c), 5) for c in v]  # noqa: E731
    catalog["eyes"] = {"left": short(eyes[0]), "right": short(eyes[1]),
                       "moves": {m: [short(d[0]), short(d[1])] for m, d in moves.items()}}
    place.write_text(json.dumps(catalog, indent=2, ensure_ascii=False) + "\n")


def main(data):
    src = Source(data)
    shapes = {
        "tete_ovale": src.target("head/head-oval") * 0.5,
        "tete_ronde": src.target("head/head-round") * 0.8 + src.target("head/head-fat-incr") * 0.35,
        "tete_carree": src.target("head/head-square") * 0.8 + src.target("chin/chin-width-incr") * 0.4,
    }
    # Le crâne reste humain : la forme choisie change la mâchoire et les joues.
    low = 1 - smooth(src.base[:, 1], 7.25, 7.9)
    for name in ("tete_ronde", "tete_carree"):
        shapes[name] = shapes[name] * low[:, None]
    materials = [nature("peau", (1, 1, 1), 0.5), nature("dents", (0.8, 0.76, 0.66), 0.25),
                 nature("poils", (1, 1, 1), 0.3)]
    names = list(src.morphs)
    for name, shape in shapes.items():
        points, morphs, skin, masks = head(src, shape)
        eyes = src.eyes(points)
        crowns, gums = dentition(src, points, morphs)
        face = merge(merge(take(points, morphs, skin, masks), tongue(src, points, morphs)), gums)
        hairs = brows_and_lashes(src, face, points, eyes, np.random.default_rng(193))
        path = OUT / f"tete/{name}.glb"
        Glb(path).save(path, name, [face, crowns, hairs], names, materials)
        print("  yeux", eyes.round(4).tolist())
    points, morphs, skin, masks = head(src, shapes["tete_ovale"])
    face = take(points, morphs, skin, masks)
    eyes = src.eyes(points)
    radius = src.eye_radius(points)
    moves = {}
    for m in src.traits:
        d = morphs[m]
        shift = src.eyes(points + d) - eyes
        if np.abs(shift).max() > 2e-5:
            moves[m] = shift
    print("rayon de l'œil", radius, "blend shapes suivis", list(moves))
    balls = eyeballs(eyes, radius * 0.985, moves, face)
    note_eyes(eyes, moves)
    for name in ("yeux_amande", "yeux_grands", "yeux_ronds"):
        path = OUT / f"yeux/{name}.glb"
        glb = Glb(path)
        bones = glb.add_bones("tete", dict(zip(("oeil.G", "oeil.D"), eyes)))
        part = balls | {"bone": np.array(bones)[balls["bone"]]}
        glb.save(path, name, [part], list(moves),
                       [nature("oeil", (1, 1, 1), 0.08)])


if __name__ == "__main__":
    main(Path(sys.argv[1]))
