"""Allège un .glb sans rien changer à l'image.

Blender écrit des coordonnées de texture partout, même sur les matières sans image. On les retire, ce qui
permet de refondre les sommets qui ne différaient que par elles : fichier plus petit, moins de sommets à
traiter, et moins de fausses coutures pour les niveaux de détail du moteur.
"""

import json
import struct

import numpy as np

TYPES = {5121: np.uint8, 5123: np.uint16, 5125: np.uint32, 5126: np.float32}
TAILLES = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4}


def alleger(chemin):
    brut = chemin.read_bytes()
    taille = struct.unpack("<I", brut[12:16])[0]
    doc, donnees = json.loads(brut[20:20 + taille]), brut[28 + taille:]
    vues, acces = doc["bufferViews"], doc["accessors"]

    def lire(i):
        a = acces[i]
        v = vues[a["bufferView"]]
        if "byteStride" in v or "sparse" in a:
            raise ValueError(f"accesseur {i} entrelacé ou creux : non géré")
        n = TAILLES[a["type"]]
        debut = v.get("byteOffset", 0) + a.get("byteOffset", 0)
        t = np.frombuffer(donnees, TYPES[a["componentType"]], a["count"] * n, debut)
        return t.reshape(-1, n) if n > 1 else t

    paquet, nouvelles, sortie = bytearray(), [], []

    def ranger(octets, **plus):
        paquet.extend(b"\0" * (-len(paquet) % 4))
        nouvelles.append({"buffer": 0, "byteOffset": len(paquet), "byteLength": len(octets), **plus})
        paquet.extend(octets)
        return len(nouvelles) - 1

    def ecrire(tableau, genre, cible, bornes=False):
        code = next(c for c, t in TYPES.items() if t == tableau.dtype)
        a = {"bufferView": ranger(tableau.tobytes(), target=cible), "componentType": code, "count": len(tableau), "type": genre}
        if bornes:
            a["min"], a["max"] = (f(tableau, axis=0).astype(float).tolist() for f in (np.min, np.max))
        sortie.append(a)
        return len(sortie) - 1

    faits, avant, apres = {}, 0, 0
    for maillage in doc["meshes"]:
        for p in maillage["primitives"]:
            cle = json.dumps([p["attributes"], p["indices"], p.get("material")], sort_keys=True)
            if cle not in faits:
                image = "material" in p and "Texture" in json.dumps(doc["materials"][p["material"]])
                noms = [k for k in p["attributes"] if image or not k.startswith("TEXCOORD")]
                champs = {k: lire(p["attributes"][k]) for k in noms}
                indices = lire(p["indices"])
                ensemble = np.ascontiguousarray(np.concatenate([champs[k].astype(np.float32) for k in noms], axis=1)) + 0.0
                cles = ensemble.view(np.dtype((np.void, ensemble.dtype.itemsize * ensemble.shape[1]))).ravel()
                _, premier, envers = np.unique(cles, return_index=True, return_inverse=True)
                # L'ordre d'origine est gardé : il suit les faces, ce que le cache de la carte graphique aime.
                ordre = np.argsort(premier)
                rang = np.empty_like(ordre)
                rang[ordre] = np.arange(len(ordre))
                avant, apres = avant + len(cles), apres + len(ordre)
                indices = rang[envers.ravel()[indices]].astype(np.uint16 if len(ordre) < 65535 else np.uint32)
                faits[cle] = ({k: ecrire(champs[k][premier[ordre]], acces[p["attributes"][k]]["type"], 34962, k == "POSITION") for k in noms}, ecrire(indices, "SCALAR", 34963))
            p["attributes"], p["indices"] = dict(faits[cle][0]), faits[cle][1]
    for image in doc.get("images", []):
        v = vues[image["bufferView"]]
        debut = v.get("byteOffset", 0)
        image["bufferView"] = ranger(donnees[debut:debut + v["byteLength"]])
    paquet.extend(b"\0" * (-len(paquet) % 4))
    doc["accessors"], doc["bufferViews"], doc["buffers"] = sortie, nouvelles, [{"byteLength": len(paquet)}]
    texte = json.dumps(doc, ensure_ascii=False, separators=(",", ":")).encode()
    texte += b" " * (-len(texte) % 4)
    chemin.write_bytes(struct.pack("<4sII", b"glTF", 2, 28 + len(texte) + len(paquet)) + struct.pack("<I4s", len(texte), b"JSON") + texte
                       + struct.pack("<I4s", len(paquet), b"BIN\0") + bytes(paquet))
    print(f"ALLÉGÉ {len(brut) / 1e6:.1f} Mo -> {chemin.stat().st_size / 1e6:.1f} Mo, sommets {avant} -> {apres}")
