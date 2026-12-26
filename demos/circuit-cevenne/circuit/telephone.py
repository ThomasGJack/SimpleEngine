"""Version téléphone de la Coupe Cévenne : même route et mêmes règles, image plus légère.

    python telephone.py

Lit `assets/` et écrit `telephone/assets/` (hors du dépôt : ce script le refait en une minute). Les
six voitures passent de 190 000 à moins de 20 000 triangles et de 215 morceaux à une vingtaine, le
décor garde un arbre sur deux et l'herbe reste près de la voiture. Demande numpy, scipy, pillow et
fast-simplification.
"""

import collections
import io
import json
import random
import shutil
import struct
import sys
from pathlib import Path

import fast_simplification
import numpy as np
from PIL import Image
from scipy.spatial import cKDTree

ICI = Path(__file__).resolve().parent
JEU = ICI.parent
SOURCE, SORTIE = JEU / "assets", JEU / "telephone/assets"
sys.path.insert(0, str(JEU.parent / "piste-essais/terrain"))
sys.path.insert(0, str(ICI))

from voitures import ecrire, lire  # noqa: E402

rnd = random.Random(5)

# --- Voiture ---------------------------------------------------------------------------------
# Matières réunies : (matières d'origine, triangles gardés pour la caisse, pour une roue).
VITRES = ("glass", "glass_sombre")
LISSE = ("plastic_laque", "optique")
LAMPES = ("light_rear", "light_front", "light_front_lentille", "light_indicator")
OUBLIE = ("hub_", "body.floor", "chassis.", "body.seams")
JETE = ("glass_optique", "glass_rouge", "passage_de_roue", "interior_moquette", "etrier_nom", "metal_usine")
GARDE = {"paint.001": 5200, "vitre": 600, "lisse": 2600, "mat": 1800, "metal": 500}
ROUE = {"mat": 420, "metal": 700}


def groupe(matiere):
    nom = matiere["name"]
    if nom == "paint.001" or nom in LAMPES:
        return nom
    if nom in VITRES:
        return "vitre"
    if nom in LISSE:
        return "lisse"
    return "metal" if matiere["pbrMetallicRoughness"].get("metallicFactor", 1) > .5 else "mat"


def tableau(doc, blob, i):
    a = doc["accessors"][i]
    v = doc["bufferViews"][a["bufferView"]]
    genre = {5121: "u1", 5123: "<u2", 5125: "<u4", 5126: "<f4"}[a["componentType"]]
    large = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4}[a["type"]]
    debut = v.get("byteOffset", 0) + a.get("byteOffset", 0)
    return np.frombuffer(blob, genre, a["count"] * large, debut).reshape(-1, large)


def tourner(q, v):
    x, y, z, w = q
    m = np.array([[1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)],
                  [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)],
                  [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)]])
    return v @ m.T


def simplifier(v, t, but):
    """Soude les sommets confondus, puis retire les triangles les moins utiles."""
    _, rang, inverse = np.unique(np.round(v, 5), axis=0, return_index=True, return_inverse=True)
    v, t = v[rang], inverse.reshape(-1)[t]
    t = t[(t[:, 0] != t[:, 1]) & (t[:, 1] != t[:, 2]) & (t[:, 0] != t[:, 2])]
    if len(t) > but:
        v, t = fast_simplification.simplify(v.astype(np.float32), t.astype(np.uint32), target_count=int(but), agg=3)
    return np.asarray(v, float), np.asarray(t, int)


def aretes(v, t, angle=38):
    """Normales douces sur une courbe, nettes sur un pli : un sommet par triangle, puis réunis."""
    f = np.cross(v[t[:, 1]] - v[t[:, 0]], v[t[:, 2]] - v[t[:, 0]])
    long = np.linalg.norm(f, axis=1)
    t, f, long = t[long > 1e-9], f[long > 1e-9], long[long > 1e-9]
    unite, voisins, cos = f / long[:, None], collections.defaultdict(list), np.cos(np.radians(angle))
    for i, tri in enumerate(t):
        for s in tri:
            voisins[s].append(i)
    normales = np.empty((len(t), 3, 3))
    for i, tri in enumerate(t):
        for k, s in enumerate(tri):
            autour = voisins[s]
            n = f[autour][unite[autour] @ unite[i] > cos].sum(0)
            normales[i, k] = n / max(np.linalg.norm(n), 1e-9)
    tout = np.concatenate([v[t].reshape(-1, 3), normales.reshape(-1, 3)], 1).astype(np.float32)
    uniques, inverse = np.unique(np.round(tout, 4), axis=0, return_inverse=True)
    return uniques[:, :3], uniques[:, 3:], inverse.reshape(-1, 3)


def voiture(cible, matieres_sup=None):
    doc, blob = lire(SOURCE / "models/voitures/cevenne_course.glb")
    tas = collections.defaultdict(list)
    for n in doc["nodes"]:
        if "mesh" not in n or n["name"].startswith(OUBLIE):
            continue
        roue = n["name"] if n["name"].startswith("wheel_") else None
        for p in doc["meshes"][n["mesh"]]["primitives"]:
            m = doc["materials"][p["material"]]
            if m["name"] in JETE:
                continue
            v = tableau(doc, blob, p["attributes"]["POSITION"]).astype(float) * np.array(n.get("scale", [1, 1, 1]))
            if "rotation" in n and not roue:
                v = tourner(n["rotation"], v)
            if not roue:
                v = v + np.array(n.get("translation", [0, 0, 0]))
            t = tableau(doc, blob, p["indices"]).reshape(-1, 3).astype(int)
            couleur = m["pbrMetallicRoughness"].get("baseColorFactor", [.7, .7, .68, 1])[:3]
            tas[roue or "body", groupe(m)].append((v, t, couleur))
    de = {m["name"]: m for m in doc["materials"]}
    matieres = {
        "paint.001": {"name": "paint.001", "doubleSided": True, "pbrMetallicRoughness": {
            **de["paint.001"]["pbrMetallicRoughness"], "metallicFactor": .35, "roughnessFactor": .28}},
        "vitre": {"name": "glass", "doubleSided": True, "pbrMetallicRoughness": {
            "baseColorFactor": [.006, .008, .009, 1], "metallicFactor": 0, "roughnessFactor": .06}},
        "lisse": {"name": "plastic_laque", "doubleSided": True, "pbrMetallicRoughness": {
            "baseColorFactor": [.006, .008, .009, 1], "metallicFactor": 0, "roughnessFactor": .08}},
        "mat": {"name": "plastic", "doubleSided": True, "pbrMetallicRoughness": {
            "baseColorFactor": [1, 1, 1, 1], "metallicFactor": 0, "roughnessFactor": .7}},
        "metal": {"name": "chrome", "doubleSided": True, "pbrMetallicRoughness": {
            "baseColorFactor": [1, 1, 1, 1], "metallicFactor": .9, "roughnessFactor": .32}},
    }
    for nom in LAMPES:
        matieres[nom] = {k: v for k, v in de[nom].items() if k not in ("extensions", "normalTexture")}
    noms, vues, acces, meshes, noeuds, sortie, total = [], [], [], [], [], bytearray(), 0
    libres = {n["name"]: n for n in doc["nodes"]}

    def poser(a, genre, comp, cible_vue, **plus):
        sortie.extend(b"\0" * (-len(sortie) % 4))
        vues.append({"buffer": 0, "byteOffset": len(sortie), "byteLength": a.nbytes, "target": cible_vue})
        sortie.extend(a.tobytes())
        acces.append({"bufferView": len(vues) - 1, "componentType": comp, "count": a.size if genre == "SCALAR" else len(a), "type": genre, **plus})
        return len(acces) - 1

    for objet in ("body", "wheel_fr", "wheel_fl", "wheel_rr", "wheel_rl"):
        parts = []
        for (o, g), morceaux in tas.items():
            if o != objet:
                continue
            nombre = sum(len(t) for _, t, _ in morceaux)
            but = (GARDE if objet == "body" else ROUE).get(g, 260)
            for couleur in sorted({tuple(c) for _, _, c in morceaux}) if g in ("mat", "metal") else [None]:
                choix = [(v, t) for v, t, c in morceaux if couleur is None or tuple(c) == couleur]
                base, vs, ts = 0, [], []
                for v, t in choix:
                    vs.append(v)
                    ts.append(t + base)
                    base += len(v)
                t = np.concatenate(ts)
                v, t = simplifier(np.concatenate(vs), t, max(24, but * len(t) / nombre))
                if len(t):
                    v, n, t = aretes(v, t)
                    parts.append((g, couleur or (1, 1, 1), v, n, t))
        primitives = []
        for g in dict.fromkeys(p[0] for p in parts):
            base, vs, ns, cs, ts = 0, [], [], [], []
            for _, c, v, n, t in (p for p in parts if p[0] == g):
                vs.append(v)
                ns.append(n)
                cs.append(np.tile(np.array([*c, 1], np.float32), (len(v), 1)))
                ts.append(t + base)
                base += len(v)
            v, n, c, t = (np.concatenate(x) for x in (vs, ns, cs, ts))
            total += len(t)
            if g not in noms:
                noms.append(g)
            v = v.astype(np.float32)
            primitives.append({"attributes": {
                "POSITION": poser(v, "VEC3", 5126, 34962, min=v.min(0).tolist(), max=v.max(0).tolist()),
                "NORMAL": poser(n.astype(np.float32), "VEC3", 5126, 34962), "COLOR_0": poser(c, "VEC4", 5126, 34962)},
                "indices": poser(t.astype(np.uint32).ravel(), "SCALAR", 5125, 34963), "material": noms.index(g)})
        meshes.append({"name": objet, "primitives": primitives})
        noeuds.append({"name": objet, "mesh": len(meshes) - 1} | {k: libres[objet][k] for k in ("translation", "rotation") if objet != "body" and k in libres[objet]})
    sortie.extend(b"\0" * (-len(sortie) % 4))
    cible.parent.mkdir(parents=True, exist_ok=True)
    ecrire(cible, {"asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": list(range(len(noeuds)))}], "nodes": noeuds,
                   "meshes": meshes, "materials": [matieres[g] for g in noms], "accessors": acces, "bufferViews": vues,
                   "buffers": [{"byteLength": len(sortie)}]}, bytes(sortie))
    print(cible.name, total, "triangles,", sum(len(m["primitives"]) for m in meshes), "morceaux,", cible.stat().st_size >> 10, "Ko")


# --- Décor -----------------------------------------------------------------------------------
def reduire(source, cible, cote):
    """Recopie un .glb avec des images d'au plus `cote` pixels."""
    doc, blob = lire(source)
    sortie, images = bytearray(), {im["bufferView"]: im for im in doc.get("images", [])}
    for i, v in enumerate(doc["bufferViews"]):
        d = v.get("byteOffset", 0)
        morceau = blob[d:d + v["byteLength"]]
        if i in images:
            with Image.open(io.BytesIO(morceau)) as im:
                if max(im.size) > cote:
                    k = cote / max(im.size)
                    im = im.resize([max(4, round(q * k / 4) * 4) for q in im.size], Image.LANCZOS)
                tampon = io.BytesIO()
                im.save(tampon, "PNG")
            morceau, images[i]["mimeType"] = tampon.getvalue(), "image/png"
        sortie.extend(b"\0" * (-len(sortie) % 4))
        v["byteOffset"], v["byteLength"] = len(sortie), len(morceau)
        sortie.extend(morceau)
    sortie.extend(b"\0" * (-len(sortie) % 4))
    doc["buffers"] = [{"byteLength": len(sortie)}]
    cible.parent.mkdir(parents=True, exist_ok=True)
    ecrire(cible, doc, bytes(sortie))


# Le menu de l'ordinateur parle du clavier.
CONSIGNES = {
    "Flèches ou ZQSD : conduire · Espace : frein à main": "Pouce gauche : direction · Pouce droit : gaz et frein",
    "R : se replacer · C : changer de vue · Échap : pause": "Sorti de la route ? Touche « Replacer »",
}


def principal():
    if SORTIE.exists():
        shutil.rmtree(SORTIE)
    shutil.copytree(SOURCE, SORTIE, ignore=shutil.ignore_patterns("models", "*.semeta"))
    voiture(SORTIE / "models/voitures/cevenne_course.glb")
    # Les adversaires repeints depuis la voiture complète ne servent pas : le jeu repeint la légère.
    for f in sorted(f for f in (SOURCE / "models/race").glob("*.glb") if not f.name.startswith("peinte_")):
        reduire(f, SORTIE / "models/race" / f.name, 512)
    for f in sorted((SOURCE / "models/decors").glob("*.glb")):
        reduire(f, SORTIE / "models/decors" / f.name, 256)
    shutil.copy(SOURCE / "models/race/herbe.png", SORTIE / "models/race/herbe.png")
    shutil.copy(ICI / "touch.toml", SORTIE / "touch.toml")

    menu = SORTIE / "ui/course_menu.seui"
    texte = menu.read_text(encoding="utf8")
    for clavier, doigt in CONSIGNES.items():
        assert clavier in texte, f"consigne absente du menu : {clavier}"
        texte = texte.replace(clavier, doigt)
    menu.write_text(texte, encoding="utf8")

    scene = SORTIE / "scenes/course.sescene"
    texte = scene.read_text().replace("models/voitures/cevenne.glb", "models/voitures/cevenne_course.glb")
    doc = json.loads(texte)
    route = np.array([e["components"]["Transform3d"]["translation"] for e in doc["entities"] if "TrackPoint" in e["components"]])
    pres = cKDTree(np.concatenate([route[:, [0, 2]] * (1 - k) + np.roll(route, -1, 0)[:, [0, 2]] * k for k in np.linspace(0, .9, 10)]))
    garde = []
    for e in doc["entities"]:
        c = e["components"]
        modele = c.get("Model3d", {}).get("model", "")
        if modele.startswith("models/decors"):
            loin = pres.query([c["Transform3d"]["translation"][k] for k in (0, 2)])[0]
            if rnd.random() < (.35 if loin < 45 else .5):
                continue
        if "ReflectionProbe" in c:
            continue
        if "GrassField" in c:
            c["GrassField"] |= {"density": 9, "radius": 20, "height": .32}
        for voiture_jeu in c.get("RaceGame", {}).get("cars", []):
            voiture_jeu["paint"] = True
        garde.append(e)
    doc["entities"] = garde
    scene.write_text('{\n"version": ' + str(doc["version"]) + ',\n"entities": [\n' + ",\n".join(
        json.dumps(e, ensure_ascii=False, separators=(",", ":")) for e in garde) + "\n]\n}\n")
    taille = sum(f.stat().st_size for f in SORTIE.rglob("*") if f.is_file())
    print(len(garde), "entités,", taille >> 20, "Mo")


if __name__ == "__main__":
    principal()
