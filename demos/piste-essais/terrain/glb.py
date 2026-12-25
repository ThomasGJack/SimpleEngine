"""Écrit un fichier .glb depuis des tableaux numpy : maillages, couleurs et textures répétées."""

import io
import json
import struct

import numpy as np
from PIL import Image


class Matiere:
    """Couleur, relief et rugosité. `cartes` : sortie de `matieres.cartes`, ou `None`."""

    def __init__(self, nom, teinte=(1, 1, 1), rugosite=.8, metal=0., cartes=None, image=None,
                 lumiere=None, opacite=1.):
        self.nom, self.teinte, self.rugosite, self.metal = nom, teinte, rugosite, metal
        self.cartes, self.image, self.lumiere, self.opacite = cartes, image, lumiere, opacite


class Glb:
    """Rassemble les triangles par matière et par nom d'objet."""

    def __init__(self):
        self.parts = {}

    def ajouter(self, objet, matiere, sommets, triangles, uv=None, couleurs=None, normales=None):
        """`sommets` : n × 3 dans le repère du moteur (Y en haut). Sans normales : facettes."""
        v = np.asarray(sommets, np.float32).reshape(-1, 3)
        t = np.asarray(triangles, np.uint32).reshape(-1, 3)
        if not len(t):
            return
        c = np.ones((len(v), 3), np.float32) if couleurs is None else np.broadcast_to(
            np.asarray(couleurs, np.float32), (len(v), 3))
        if normales is None:
            f = v[t]
            n = np.cross(f[:, 1] - f[:, 0], f[:, 2] - f[:, 0])
            n /= np.maximum(np.linalg.norm(n, axis=1, keepdims=True), 1e-9)
            uv = None if uv is None else np.asarray(uv, np.float32)[t.ravel()]
            c, n, v = c[t.ravel()], np.repeat(n, 3, 0), v[t.ravel()]
            t = np.arange(len(v), dtype=np.uint32).reshape(-1, 3)
        else:
            n = np.asarray(normales, np.float32)
        if uv is None:
            uv = _plaque(v, n)
        if matiere.cartes:
            uv = uv / matiere.cartes["metres"]
        self.parts.setdefault((objet, matiere), []).append((v, n, np.asarray(uv, np.float32), c, t))

    def ecrire(self, chemin):
        blob, vues, acces, images, textures, materiaux, meshes, noeuds = bytearray(), [], [], [], [], [], [], []

        def vue(donnees, cible=None):
            while len(blob) % 4:
                blob.append(0)
            v = {"buffer": 0, "byteOffset": len(blob), "byteLength": len(donnees)}
            if cible:
                v["target"] = cible
            blob.extend(donnees)
            vues.append(v)
            return len(vues) - 1

        def texture(im, qualite=88):
            f = io.BytesIO()
            Image.fromarray(im).convert("RGB").save(f, "JPEG", quality=qualite, subsampling=0)
            images.append({"bufferView": vue(f.getvalue()), "mimeType": "image/jpeg"})
            textures.append({"source": len(images) - 1, "sampler": 0})
            return {"index": len(textures) - 1}

        def acc(a, kind, comp, cible, bornes=False):
            acces.append({"bufferView": vue(a.tobytes(), cible), "componentType": comp,
                          "count": len(a) if kind != "SCALAR" else a.size, "type": kind}
                         | ({"min": a.min(0).tolist(), "max": a.max(0).tolist()} if bornes else {}))
            return len(acces) - 1

        rang, objets = {}, {}
        for (objet, m), morceaux in self.parts.items():
            if m.nom not in rang:
                pbr = {"baseColorFactor": [*m.teinte, m.opacite], "metallicFactor": m.metal,
                       "roughnessFactor": m.rugosite}
                d = {"name": m.nom, "pbrMetallicRoughness": pbr}
                if m.cartes:
                    pbr["baseColorTexture"] = texture(m.cartes["couleur"])
                    pbr["metallicRoughnessTexture"] = texture(m.cartes["orm"], 82)
                    pbr["roughnessFactor"], pbr["metallicFactor"] = m.cartes["rugosite"], m.cartes["metal"]
                    d["normalTexture"] = texture(m.cartes["normale"], 90)
                elif m.image is not None:
                    pbr["baseColorTexture"] = texture(m.image, 93)
                if m.lumiere:
                    d["emissiveFactor"] = list(m.lumiere)
                if m.opacite < 1:
                    d["alphaMode"] = "BLEND"
                rang[m.nom] = len(materiaux)
                materiaux.append(d)
            base, tas = 0, [[], [], [], [], []]
            for v, n, uv, c, t in morceaux:
                for liste, x in zip(tas, (v, n, uv, c, t + base)):
                    liste.append(x)
                base += len(v)
            v, n, uv, c, t = (np.concatenate(x) for x in tas)
            c8 = np.concatenate([np.uint8(np.clip(c * 255 + .5, 0, 255)),
                                 np.full((len(c), 1), 255, np.uint8)], 1)
            attributs = {"POSITION": acc(v, "VEC3", 5126, 34962, True), "NORMAL": acc(n, "VEC3", 5126, 34962),
                         "TEXCOORD_0": acc(uv, "VEC2", 5126, 34962), "COLOR_0": acc(c8, "VEC4", 5121, 34962)}
            acces[-1]["normalized"] = True
            objets.setdefault(objet, []).append({
                "attributes": attributs, "indices": acc(t.astype(np.uint32), "SCALAR", 5125, 34963),
                "material": rang[m.nom]})
        for nom, prims in objets.items():
            meshes.append({"name": nom, "primitives": prims})
            noeuds.append({"name": nom, "mesh": len(meshes) - 1})
        doc = {"asset": {"version": "2.0", "generator": "SimpleEngine, piste d'essai"}, "scene": 0,
               "scenes": [{"nodes": list(range(len(noeuds)))}], "nodes": noeuds, "meshes": meshes,
               "materials": materiaux, "accessors": acces, "bufferViews": vues,
               "buffers": [{"byteLength": len(blob)}], "samplers": [{"wrapS": 10497, "wrapT": 10497,
                                                                    "magFilter": 9729, "minFilter": 9987}]}
        if images:
            doc |= {"images": images, "textures": textures}
        j = json.dumps(doc, ensure_ascii=False, separators=(",", ":")).encode()
        j += b" " * (-len(j) % 4)
        blob += b"\0" * (-len(blob) % 4)
        corps = struct.pack("<II", len(j), 0x4E4F534A) + j + struct.pack("<II", len(blob), 0x004E4942) + bytes(blob)
        chemin.write_bytes(struct.pack("<III", 0x46546C67, 2, 12 + len(corps)) + corps)
        return sum(len(p[4]) for parts in self.parts.values() for p in parts)


def _plaque(v, n):
    """Coordonnées de texture en mètres, posées à plat selon la face la plus proche."""
    a = np.abs(n)
    haut = a[:, 1] >= np.maximum(a[:, 0], a[:, 2]) * .9
    cote = ~haut & (a[:, 0] > a[:, 2])
    uv = np.stack([v[:, 0], v[:, 2]], 1)
    uv[~haut] = np.stack([v[:, 0], -v[:, 1]], 1)[~haut]
    uv[cote] = np.stack([v[:, 2], -v[:, 1]], 1)[cote]
    return uv


def normales(v, t):
    """Normales lissées d'un maillage dont les sommets sont partagés."""
    v = np.asarray(v, np.float64)
    f = v[t]
    n = np.cross(f[:, 1] - f[:, 0], f[:, 2] - f[:, 0])
    out = np.zeros_like(v)
    for k in range(3):
        np.add.at(out, t[:, k], n)
    return out / np.maximum(np.linalg.norm(out, axis=1, keepdims=True), 1e-9)
