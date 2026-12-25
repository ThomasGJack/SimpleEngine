"""Outils communs : bruit qui se répète, écriture de .glb depuis numpy, dossiers."""

import io
import json
import struct
from pathlib import Path

import numpy as np
from numba import njit, prange
from PIL import Image

ICI = Path(__file__).resolve().parent
MODELES = ICI.parent / "assets" / "models"
CACHE = ICI / "cache"
CACHE.mkdir(exist_ok=True)


@njit(parallel=True, cache=True)
def _bruit(x, y, graine, periode, out):
    def coin(i, j, dx, dy):
        if periode:
            i, j = i % periode, j % periode
        h = (i * 374761393 + j * 668265263 + graine * 982451653) & 0xFFFFFFFF
        h = ((h ^ (h >> 13)) * 1274126177) & 0xFFFFFFFF
        a = (h ^ (h >> 16)) * (2 * np.pi / 2**32)
        return np.cos(a) * dx + np.sin(a) * dy

    for k in prange(x.size):
        xi, yi = int(np.floor(x[k])), int(np.floor(y[k]))
        fx, fy = x[k] - xi, y[k] - yi
        u = fx**3 * (fx * (fx * 6 - 15) + 10)
        v = fy**3 * (fy * (fy * 6 - 15) + 10)
        bas = coin(xi, yi, fx, fy) * (1 - u) + coin(xi + 1, yi, fx - 1, fy) * u
        haut = coin(xi, yi + 1, fx, fy - 1) * (1 - u) + coin(xi + 1, yi + 1, fx - 1, fy - 1) * u
        out[k] = (bas * (1 - v) + haut * v) * 1.5


def bruit(x, y, graine=0, periode=None):
    """Bruit de gradient (−1 à 1). `periode` : nombre entier de cases avant la répétition."""
    x, y = np.broadcast_arrays(np.asarray(x, float), np.asarray(y, float))
    out = np.empty(x.size)
    _bruit(x.ravel(), y.ravel(), int(graine), int(periode or 0), out)
    return out.reshape(x.shape) if x.ndim else float(out[0])


def fbm(x, y, octaves=5, graine=0, periode=None, gain=.5):
    total, poids, somme, f = 0., 1., 0., 1
    for k in range(octaves):
        total = total + poids * bruit(x * f, y * f, graine + k * 17, periode and periode * f)
        somme += poids
        poids *= gain
        f *= 2
    return total / somme


def lisse(a, b, x):
    t = np.clip((x - a) / (b - a), 0, 1)
    return t * t * (3 - 2 * t)


def relief_normale(h, pas, force=1.):
    """Carte de relief glTF (Y vers le haut de l'image) d'une hauteur `h` en mètres."""
    dx = (np.roll(h, -1, 1) - np.roll(h, 1, 1)) / (2 * pas) * force
    dy = (np.roll(h, -1, 0) - np.roll(h, 1, 0)) / (2 * pas) * force
    n = np.stack([-dx, dy, np.ones_like(h)], -1)
    n /= np.linalg.norm(n, axis=-1, keepdims=True)
    return np.uint8(np.clip(n * 127.5 + 128, 0, 255))


def srgb(c):
    c = np.clip(c, 0, 1)
    return np.where(c <= .0031308, c * 12.92, 1.055 * c ** (1 / 2.4) - .055)


def lineaire(c):
    return np.where(c <= .04045, c / 12.92, ((c + .055) / 1.055) ** 2.4)


def octets(c):
    return np.uint8(np.clip(c * 255 + .5, 0, 255))


class Matiere:
    """`couleur` : image RVB, ou RVBA pour une découpe. `orm` : occlusion, rugosité, métal."""

    def __init__(self, nom, couleur=None, normale=None, orm=None, teinte=(1, 1, 1), rugosite=1.,
                 metal=0., decoupe=None, deux_faces=False, lumiere=None, extras=None, qualite=90):
        self.__dict__.update(locals())


def normales(v, t):
    f = v[t].astype(np.float64)
    n = np.cross(f[:, 1] - f[:, 0], f[:, 2] - f[:, 0])
    out = np.zeros((len(v), 3))
    for c in range(3):
        for k in range(3):
            out[:, k] += np.bincount(t[:, c], n[:, k], len(v))
    return out / np.maximum(np.linalg.norm(out, axis=1, keepdims=True), 1e-12)


class Glb:
    def __init__(self):
        self.parts = []

    def ajouter(self, matiere, v, t, uv, n=None, couleur=None):
        v = np.asarray(v, np.float32)
        t = np.asarray(t, np.uint32).reshape(-1, 3)
        n = normales(v, t) if n is None else n
        self.parts.append((matiere, v, np.asarray(n, np.float32), np.asarray(uv, np.float32), couleur, t))

    def ecrire(self, nom):
        blob, vues, acces, images, textures, mats = bytearray(), [], [], [], [], []

        def vue(d, cible=None):
            while len(blob) % 4:
                blob.append(0)
            vues.append({"buffer": 0, "byteOffset": len(blob), "byteLength": len(d)}
                        | ({"target": cible} if cible else {}))
            blob.extend(d)
            return len(vues) - 1

        deja = {}

        def texture(im, q):
            if id(im) not in deja:
                f = io.BytesIO()
                if im.shape[-1] == 4:
                    Image.fromarray(im).save(f, "PNG")
                    genre = "image/png"
                else:
                    Image.fromarray(im).save(f, "JPEG", quality=q, subsampling=0)
                    genre = "image/jpeg"
                images.append({"bufferView": vue(f.getvalue()), "mimeType": genre})
                textures.append({"source": len(images) - 1, "sampler": 0})
                deja[id(im)] = len(textures) - 1
            return {"index": deja[id(im)]}

        def acc(a, kind, comp, cible, bornes=False, norme=False):
            d = {"bufferView": vue(a.tobytes(), cible), "componentType": comp,
                 "count": a.size if kind == "SCALAR" else len(a), "type": kind}
            if bornes:
                d |= {"min": a.min(0).tolist(), "max": a.max(0).tolist()}
            if norme:
                d["normalized"] = True
            acces.append(d)
            return len(acces) - 1

        groupes = {}
        for p in self.parts:
            groupes.setdefault(id(p[0]), []).append(p)
        prims = []
        for liste in groupes.values():
            m = liste[0][0]
            pbr = {"baseColorFactor": [*m.teinte, 1], "metallicFactor": m.metal, "roughnessFactor": m.rugosite}
            d = {"name": m.nom, "pbrMetallicRoughness": pbr}
            if m.couleur is not None:
                pbr["baseColorTexture"] = texture(m.couleur, m.qualite)
            if m.orm is not None:
                pbr["metallicRoughnessTexture"] = texture(m.orm, 85)
                pbr["metallicFactor"] = 1.
                d["occlusionTexture"] = texture(m.orm, 85)
            if m.normale is not None:
                d["normalTexture"] = texture(m.normale, 92)
            if m.decoupe:
                d |= {"alphaMode": "MASK", "alphaCutoff": m.decoupe}
            if m.deux_faces:
                d["doubleSided"] = True
            if m.lumiere:
                d["emissiveFactor"] = [min(x, 1) for x in m.lumiere]
                if max(m.lumiere) > 1:
                    d["emissiveFactor"] = [x / max(m.lumiere) for x in m.lumiere]
                    d["extensions"] = {"KHR_materials_emissive_strength": {"emissiveStrength": max(m.lumiere)}}
            if getattr(m, "lueur", 0):
                d["emissiveTexture"] = texture(m.couleur, m.qualite)
                d["emissiveFactor"] = [1, 1, 1]
                d["extensions"] = {"KHR_materials_emissive_strength": {"emissiveStrength": m.lueur}}
            if getattr(m, "opacite", 1) < 1:
                pbr["baseColorFactor"][3] = m.opacite
                d["alphaMode"] = "BLEND"
            extras = dict(m.extras or {})
            if m.decoupe and m.deux_faces:
                extras.setdefault("se_leaf", 1.0)  # feuillages : la lumière les traverse
            if extras:
                d["extras"] = extras
            mats.append(d)
            avec = any(p[4] is not None for p in liste)
            base, tas = 0, [[], [], [], [], []]
            for _, v, n, uv, c, t in liste:
                c = np.ones((len(v), 4)) if c is None else np.asarray(c)
                if c.shape[1] == 3:
                    c = np.concatenate([c, np.ones((len(v), 1))], 1)
                for l, x in zip(tas, (v, n, uv, octets(c), t + base)):
                    l.append(x)
                base += len(v)
            v, n, uv, c, t = (np.concatenate(x) for x in tas)
            a = {"POSITION": acc(v, "VEC3", 5126, 34962, True), "NORMAL": acc(n, "VEC3", 5126, 34962),
                 "TEXCOORD_0": acc(uv, "VEC2", 5126, 34962)}
            if avec:
                a["COLOR_0"] = acc(c, "VEC4", 5121, 34962, norme=True)
            prims.append({"attributes": a, "indices": acc(t.astype(np.uint32), "SCALAR", 5125, 34963),
                          "material": len(mats) - 1})
        doc = {"asset": {"version": "2.0", "generator": "SimpleEngine, lac de montagne"}, "scene": 0,
               "scenes": [{"nodes": [0]}], "nodes": [{"name": nom, "mesh": 0}],
               "meshes": [{"name": nom, "primitives": prims}], "materials": mats, "accessors": acces,
               "bufferViews": vues,
               "samplers": [{"wrapS": 10497, "wrapT": 10497, "magFilter": 9729, "minFilter": 9987}]}
        if any("extensions" in m for m in mats):
            doc["extensionsUsed"] = ["KHR_materials_emissive_strength"]
        if images:
            doc |= {"images": images, "textures": textures}
        blob.extend(b"\0" * (-len(blob) % 4))
        doc["buffers"] = [{"byteLength": len(blob)}]
        j = json.dumps(doc, separators=(",", ":")).encode()
        j += b" " * (-len(j) % 4)
        corps = struct.pack("<II", len(j), 0x4E4F534A) + j + struct.pack("<II", len(blob), 0x004E4942) + bytes(blob)
        MODELES.mkdir(parents=True, exist_ok=True)
        (MODELES / f"{nom}.glb").write_bytes(struct.pack("<III", 0x46546C67, 2, 12 + len(corps)) + corps)
        tri = sum(len(p[5]) for p in self.parts)
        print(f"{nom}.glb : {tri} triangles, {len(corps) / 1e6:.1f} Mo")


def grille(nx, nz):
    """Triangles d'une grille de nz lignes × nx colonnes (X croît par colonne, Z par ligne)."""
    i = np.arange(nz - 1)[:, None] * nx + np.arange(nx - 1)[None]
    a, b, c, d = i, i + 1, i + nx, i + nx + 1
    return np.stack([np.stack([a, c, b], -1), np.stack([b, c, d], -1)], 2).reshape(-1, 3)
