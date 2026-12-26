"""Voiture des adversaires : la Cévenne sans sa mécanique cachée.

    python voitures.py [cevenne.glb] [dossier de sortie]

Le moteur, la boîte et l'habitacle ne se voient pas d'une voiture à l'autre : on les retire et on
teinte les vitres. Le moteur peint ensuite chaque adversaire de la couleur donnée dans `course.json`.
"""

import json
import struct
import sys
from pathlib import Path

ICI = Path(__file__).resolve().parent
SOURCE = Path(sys.argv[1]) if len(sys.argv) > 1 else ICI.parents[1] / "piste-essais/assets/models/voitures/cevenne.glb"
SORTIE = Path(sys.argv[2]) if len(sys.argv) > 2 else ICI.parent / "assets/models/voitures"

CACHE = ("engine.", "interior", "body.bay", "body.carpet", "body.headliner", "body.gas_", "chassis.fuel")
GARDE = ("chassis.exhaust",)
CACHE_FIN = (".panel",)


def visible(nom):
    if nom in GARDE:
        return True
    return not (nom.startswith(CACHE) or nom.endswith(CACHE_FIN) or ".button_" in nom or nom.startswith("chassis."))


def lire(chemin):
    brut = chemin.read_bytes()
    n = struct.unpack("<I", brut[12:16])[0]
    return json.loads(brut[20:20 + n]), brut[28 + n:]


def ecrire(chemin, doc, blob):
    j = json.dumps(doc, ensure_ascii=False, separators=(",", ":")).encode()
    j += b" " * (-len(j) % 4)
    chemin.write_bytes(struct.pack("<4sII", b"glTF", 2, 28 + len(j) + len(blob)) + struct.pack("<I4s", len(j), b"JSON") + j
                       + struct.pack("<I4s", len(blob), b"BIN\0") + blob)


def alleger(doc, blob):
    """Ne garde que les objets visibles, et ce dont ils ont besoin."""
    noeuds = [n for n in doc["nodes"] if "mesh" in n and visible(n["name"])]
    vues, acces, meshes, materiaux, textures, images, sortie = [], [], [], [], [], [], bytearray()
    rangs = {}

    def vue(i):
        def copier():
            v = doc["bufferViews"][i]
            sortie.extend(b"\0" * (-len(sortie) % 4))
            debut = v.get("byteOffset", 0)
            vues.append({**v, "byteOffset": len(sortie)})
            sortie.extend(blob[debut:debut + v["byteLength"]])
        return une_fois("vue", i, vues, copier)

    def une_fois(genre, i, liste, faire):
        if (genre, i) not in rangs:
            faire()
            rangs[genre, i] = len(liste) - 1
        return rangs[genre, i]

    def acceseur(i):
        a = doc["accessors"][i]
        b = vue(a["bufferView"])
        return une_fois("acces", i, acces, lambda: acces.append({**a, "bufferView": b}))

    def texture(i):
        t = doc["textures"][i]
        im = doc["images"][t["source"]]
        b = vue(im["bufferView"])
        k = une_fois("image", t["source"], images, lambda: images.append({**im, "bufferView": b}))
        return une_fois("texture", i, textures, lambda: textures.append({**t, "source": k}))

    def relier(x):
        if isinstance(x, dict):
            return {c: ({**v, "index": texture(v["index"])} if c.endswith("Texture") else relier(v)) for c, v in x.items()}
        return x

    def matiere(i):
        m = relier(doc["materials"][i])
        return une_fois("matiere", i, materiaux, lambda: materiaux.append(m))

    for n in noeuds:
        for p in doc["meshes"][n["mesh"]]["primitives"]:
            p["attributes"] = {k: acceseur(i) for k, i in p["attributes"].items()}
            p["indices"], p["material"] = acceseur(p["indices"]), matiere(p["material"])
        meshes.append(doc["meshes"][n["mesh"]])
        n["mesh"] = len(meshes) - 1
    sortie.extend(b"\0" * (-len(sortie) % 4))
    return {**doc, "nodes": noeuds, "scenes": [{"name": "Scene", "nodes": list(range(len(noeuds)))}], "meshes": meshes,
            "materials": materiaux, "accessors": acces, "bufferViews": vues, "textures": textures, "images": images,
            "buffers": [{"byteLength": len(sortie)}]}, bytes(sortie)


def simplifier(doc):
    """Vitres fumées, l'habitacle est vide ; ni grain ni velours, invisibles de l'extérieur."""
    for m in doc["materials"]:
        if m["name"] in ("glass", "glass_sombre"):
            m["pbrMetallicRoughness"].update(baseColorFactor=[.006, .008, .009, 1], roughnessFactor=.04)
            m.pop("alphaMode", None)
        t = m.get("normalTexture")
        if t and doc["images"][doc["textures"][t["index"]]["source"]].get("name") in ("grain_relief", "velours_relief"):
            del m["normalTexture"]
    return doc


if __name__ == "__main__":
    SORTIE.mkdir(parents=True, exist_ok=True)
    (SORTIE / "cevenne.glb").write_bytes(SOURCE.read_bytes())
    document, octets = lire(SOURCE)
    document, octets = alleger(simplifier(document), octets)
    ecrire(SORTIE / "cevenne_course.glb", document, octets)
    triangles = sum(document["accessors"][p["indices"]]["count"] // 3 for m in document["meshes"] for p in m["primitives"])
    print("cevenne_course.glb", triangles, "triangles", (SORTIE / "cevenne_course.glb").stat().st_size // 1000, "ko")
