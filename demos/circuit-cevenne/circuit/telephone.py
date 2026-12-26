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
GARDE = {"paint.001": 4400, "vitre": 500, "lisse": 1900, "mat": 1200, "metal": 400}
ROUE = {"mat": 260, "metal": 480}
# Écart entre deux panneaux de carrosserie, refermé : à cette taille il ferait des pointillés.
JOINT = .009
# Une image du sol couvre 3 m.
PAS = 3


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


def simplifier(v, t, but, force=3):
    """Soude les sommets confondus, puis retire les triangles les moins utiles."""
    _, rang, inverse = np.unique(np.round(v, 5), axis=0, return_index=True, return_inverse=True)
    v, t = v[rang], inverse.reshape(-1)[t]
    t = t[(t[:, 0] != t[:, 1]) & (t[:, 1] != t[:, 2]) & (t[:, 0] != t[:, 2])]
    if len(t) > but:
        v, t = fast_simplification.simplify(v.astype(np.float32), t.astype(np.uint32), target_count=int(but), agg=force)
    return np.asarray(v, float), np.asarray(t, int)


def refermer(v, ecart):
    """Rapproche les sommets de part et d'autre d'un joint."""
    proches, sortie, vu = cKDTree(v).query_ball_point(v, ecart), v.copy(), np.zeros(len(v), bool)
    for i, autour in enumerate(proches):
        if not vu[i]:
            autour = [k for k in autour if not vu[k]]
            sortie[autour], vu[autour] = v[autour].mean(0), True
    return sortie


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


def voiture(cible):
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
                v, t = np.concatenate(vs), np.concatenate(ts)
                if g == "paint.001":
                    v = refermer(v, JOINT)
                v, t = simplifier(v, t, max(24, but * len(t) / nombre))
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
def triangles(doc, blob, piece):
    return tableau(doc, blob, piece["indices"]).reshape(-1, 3).astype(int)


def reduire(source, cible, cote, moitie=1.0, sol=None):
    """Recopie un .glb pour le téléphone : une seule image par matière, d'au plus `cote` pixels,
    et une part `moitie` des triangles pour les matières pleines. `sol` : arbre des points de la
    route, pour alléger le terrain seulement loin d'elle."""
    doc, blob = lire(source)
    sortie, vues, acces, images = bytearray(), [], [], []

    def ranger(octets, **plus):
        sortie.extend(b"\0" * (-len(sortie) % 4))
        vues.append({"buffer": 0, "byteOffset": len(sortie), "byteLength": len(octets), **plus})
        sortie.extend(octets)
        return len(vues) - 1

    def poser(a, genre, comp, vue, **plus):
        acces.append({"bufferView": ranger(a.tobytes(), target=vue), "componentType": comp, "count": len(a), "type": genre, **plus})
        return len(acces) - 1

    # Le relief fin et la rugosité par pixel coûtent deux lectures d'image pour presque rien à cette taille.
    textures = []
    for m in doc["materials"]:
        pbr = m["pbrMetallicRoughness"]
        for nom in ("normalTexture", "occlusionTexture"):
            m.pop(nom, None)
        pbr.pop("metallicRoughnessTexture", None)
        if "baseColorTexture" not in pbr:
            continue
        im = doc["images"][doc["textures"][pbr["baseColorTexture"]["index"]]["source"]]
        v = doc["bufferViews"][im["bufferView"]]
        with Image.open(io.BytesIO(blob[v.get("byteOffset", 0):][:v["byteLength"]])) as image:
            if max(image.size) > cote:
                k = cote / max(image.size)
                image = image.resize([max(4, round(q * k / 4) * 4) for q in image.size], Image.LANCZOS)
            if sol is not None:
                # Un sol moins contrasté : au loin, sa trame faisait du grain.
                moyenne = tuple(round(q) for q in np.asarray(image.convert("RGB")).mean((0, 1)))
                image = Image.blend(image.convert("RGB"), Image.new("RGB", image.size, moyenne), .5)
            tampon = io.BytesIO()
            image.save(tampon, "PNG")
        images.append({"bufferView": ranger(tampon.getvalue()), "mimeType": "image/png"})
        ancienne = doc["textures"][pbr["baseColorTexture"]["index"]]
        textures.append({**ancienne, "source": len(images) - 1})
        pbr["baseColorTexture"] = {"index": len(textures) - 1}

    total = 0
    for maille in doc["meshes"]:
        pieces = maille["primitives"]
        lots = []
        if sol is not None:
            lots = terrain(doc, blob, pieces, sol, moitie)
        else:
            for piece in pieces:
                a = {k: tableau(doc, blob, i) for k, i in piece["attributes"].items()}
                t = triangles(doc, blob, piece)
                plein = doc["materials"][piece["material"]].get("alphaMode", "OPAQUE") == "OPAQUE"
                if plein and moitie < 1 and len(t) > 200:
                    a, t = alleger(a, t, len(t) * moitie)
                lots.append((piece["material"], a, t))
        maille["primitives"] = []
        for matiere, a, t in lots:
            garde, t = np.unique(t, return_inverse=True)
            total += t.size // 3
            maille["primitives"].append({"material": matiere, "indices": poser(t.astype("<u4").ravel(), "SCALAR", 5125, 34963), "attributes": {
                k: poser(v[garde].astype("<f4"), f"VEC{v.shape[1]}", 5126, 34962, **(
                    {"min": v[garde].min(0).tolist(), "max": v[garde].max(0).tolist()} if k == "POSITION" else {}))
                for k, v in a.items()}})
    sortie.extend(b"\0" * (-len(sortie) % 4))
    doc |= {"buffers": [{"byteLength": len(sortie)}], "bufferViews": vues, "accessors": acces, "images": images, "textures": textures}
    if not images:
        del doc["images"], doc["textures"]
    cible.parent.mkdir(parents=True, exist_ok=True)
    ecrire(cible, doc, bytes(sortie))
    return total


def alleger(a, t, but):
    """Retire des triangles ; chaque sommet gardé reprend les valeurs du sommet d'origine le plus proche."""
    v, t = simplifier(a["POSITION"], t, but, 6)
    _, pres = cKDTree(a["POSITION"]).query(v)
    return {k: v if k == "POSITION" else x[pres] for k, x in a.items()}, t


def terrain(doc, blob, pieces, route, part):
    """Le sol garde sa forme exacte au bord de la route, et s'allège plus loin."""
    a = {k: tableau(doc, blob, i) for k, i in pieces[0]["attributes"].items()}
    lots = [triangles(doc, blob, p) for p in pieces]
    t = np.concatenate(lots)
    matiere = np.repeat([p["material"] for p in pieces], [len(x) for x in lots])
    loin = route.query(a["POSITION"][:, [0, 2]])[0]
    pres = (loin[t] < 7).any(1)
    sortie = [(m, a, t[pres & (matiere == m)]) for m in dict.fromkeys(matiere.tolist()) if (pres & (matiere == m)).any()]
    # Le sol allégé passe un peu dessous le sol exact : aucun jour entre les deux.
    dessous = {**a, "POSITION": a["POSITION"] - np.outer(np.where(loin < 7, .3, 0), [0, 1, 0]).astype(np.float32)}
    reste = t[(loin[t] >= 3).all(1)]
    b, u = alleger(dessous, reste, len(reste) * part)
    b, u = images_du_sol(b, u)
    _, proche = cKDTree(a["POSITION"][t].mean(1)).query(b["POSITION"][u].mean(1))
    for m in dict.fromkeys(matiere.tolist()):
        if (matiere[proche] == m).any():
            # La roche n'est vue que de loin : une image trois fois plus grande cache sa répétition.
            grand = 3 if doc["materials"][m]["name"] == "roche" else 1
            sortie.append((m, {**b, "TEXCOORD_0": b["TEXCOORD_0"] / grand}, u[matiere[proche] == m]))
    return sortie


def images_du_sol(a, t):
    """Pose les images selon la pente de chaque triangle, répétées tous les `PAS` mètres, comme `habiller.py`."""
    v = a["POSITION"]
    face = np.abs(np.cross(v[t[:, 1]] - v[t[:, 0]], v[t[:, 2]] - v[t[:, 0]])).argmax(1)
    cle, t = np.unique(t * 3 + face[:, None], return_inverse=True)
    a, axe = {k: x[cle // 3] for k, x in a.items()}, cle % 3
    x, y, z = a["POSITION"].T
    a["TEXCOORD_0"] = np.c_[np.where(axe == 0, z, x), np.where(axe == 1, z, -y)] / PAS
    return a, t.reshape(-1, 3)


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
    entites = json.loads((SOURCE / "scenes/course.sescene").read_text(encoding="utf8"))["entities"]
    route = np.array([e["components"]["Transform3d"]["translation"] for e in entites if "TrackPoint" in e["components"]])
    # Les adversaires repeints depuis la voiture complète ne servent pas : le jeu repeint la légère.
    for f in sorted(f for f in (SOURCE / "models/race").glob("*.glb") if not f.name.startswith("peinte_")):
        sol = None
        if f.name.startswith("terrain_"):
            doc, blob = lire(SOURCE / "models/race" / f.name.replace("terrain_", "circuit_"))
            chaussee = next(n["mesh"] for n in doc["nodes"] if n["name"] == "chaussee")
            sol = cKDTree(tableau(doc, blob, doc["meshes"][chaussee]["primitives"][0]["attributes"]["POSITION"])[:, [0, 2]])
        n = reduire(f, SORTIE / "models/race" / f.name, 512, .16 if sol else 1, sol)
        print(f.name, n, "triangles")
    for f in sorted((SOURCE / "models/decors").glob("*.glb")):
        reduire(f, SORTIE / "models/decors" / f.name, 256, .3)
    shutil.copy(SOURCE / "models/race/herbe.png", SORTIE / "models/race/herbe.png")
    shutil.copy(ICI / "touch.toml", SORTIE / "touch.toml")

    menu = SORTIE / "ui/course_menu.seui"
    texte = menu.read_text(encoding="utf8")
    for clavier, doigt in CONSIGNES.items():
        assert clavier in texte, f"consigne absente du menu : {clavier}"
        texte = texte.replace(clavier, doigt)
    menu.write_text(texte, encoding="utf8")

    # Le pouce droit cache le coin du bas : la vitesse passe sous le chronomètre.
    hud = SORTIE / "ui/course_hud.seui"
    ecran = json.loads(hud.read_text(encoding="utf8"))
    vitesse = next(p for p in ecran["root"]["children"] if "right" in p and "bottom" in p)
    del vitesse["bottom"]
    vitesse["top"] = 104
    hud.write_text(json.dumps(ecran, ensure_ascii=False, indent=2) + "\n", encoding="utf8")

    scene = SORTIE / "scenes/course.sescene"
    texte = scene.read_text().replace("models/voitures/cevenne.glb", "models/voitures/cevenne_course.glb")
    doc = json.loads(texte)
    pres = cKDTree(np.concatenate([route[:, [0, 2]] * (1 - k) + np.roll(route, -1, 0)[:, [0, 2]] * k for k in np.linspace(0, .9, 10)]))
    garde = []
    for e in doc["entities"]:
        c = e["components"]
        modele = c.get("Model3d", {}).get("model", "")
        if modele.startswith("models/decors"):
            loin = pres.query([c["Transform3d"]["translation"][k] for k in (0, 2)])[0]
            # Au bord de la route on voit chaque arbre ; plus loin, le relief et les bosquets suffisent.
            if rnd.random() < (.3 if loin < 25 else .62 if loin < 70 else .78):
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
