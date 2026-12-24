"""Habille le terrain cuit : à lancer après `terrain_bake` (morceaux de 200 m).

    python decors/outils/habiller_terrain.py            # tout ; `3_0 4_1` : ces morceaux seulement

Chaque morceau .glb garde exactement le sol de `col.seterrain` (la collision) et reçoit jusqu'à trois matières :
- « pre » : l'herbe rase répétée tous les 3 m, teintée par sommet (alpages, replats secs, creux humides,
  accotements, pistes et fonds, dont elle donne le grain) ;
- « pierre » : près du jeu, la roche répétée tous les 6 m, plaquée selon la pente et posée 4 cm au-dessus
  de l'herbe, découpée éclat par éclat pour un bord irrégulier ;
- « relief » : au-delà (voir `FONDU`), roche, éboulis et neige dans des images propres au morceau (couleur,
  relief, occlusion et rugosité), vues de dessus, dont la finesse suit la distance à la zone jouable.
Une seule fonction, `aspect`, donne la couleur partout : les teintes se suivent entre matières et morceaux.
Les niveaux 1 et 2 ne servent pas au jeu (le moteur simplifie seul le niveau 0) : ils restent très légers.
"""
import io
import json
import multiprocessing
import os
import pathlib
import struct
import sys

import numpy as np
from PIL import Image, ImageFile
from scipy import ndimage as nd

sys.path.insert(0, str(pathlib.Path(__file__).parent))
import montagnes as mt  # noqa: E402
from montagnes import lisse  # noqa: E402

ImageFile.MAXBLOCK = 1 << 25      # sinon un grand JPEG à codes optimisés échoue
CUIT = mt.TERRAINS / "col_baked"
TAILLE, PAS, BORD = 200, 2, 700
F = np.float32
CARREAU = 3.0
# `HABILLER_ECHELLE=0.5` : images deux fois plus petites, pour essayer sur une machine à court de mémoire.
ECHELLE = float(os.environ.get("HABILLER_ECHELLE", 1))
# Finesse (m par pixel) selon la distance à la route, aux plateformes et aux décors.
FINESSE = ((45, 0.155), (130, 0.27), (260, 0.42), (1e9, 0.65))


# --- Bruits répétables, lus vite ---
def _spectre(graine, bas, pente, n=1024):
    r = np.random.default_rng(graine)
    f = np.hypot(np.fft.fftfreq(n, 1 / n)[:, None], np.fft.rfftfreq(n, 1 / n)[None])
    g = np.where((f >= bas) & (f < n / 2.5), 1 / np.maximum(f, 1) ** pente, 0)
    x = np.fft.irfft2(np.fft.rfft2(r.standard_normal((n, n))) * g, s=(n, n))
    return np.clip(x / (2.2 * x.std()), -1, 1).astype(F)


BRUITS = [_spectre(k, 3, p) for k, p in ((1, 1.5), (2, 1.5), (3, 1.0), (4, 1.0), (5, 0.7))]
RAIES = [nd.gaussian_filter1d(np.random.default_rng(k).uniform(-1, 1, 512), s, mode="wrap").astype(F) for k, s in ((8, 0.6), (9, 1.6))]


def lit(image, u, v):
    """Lecture bilinéaire répétée ; u, v en pixels."""
    n = image.shape[0]
    i, j = np.floor(u), np.floor(v)
    a, b = (u - i).astype(F), (v - j).astype(F)
    i, j = i.astype(np.int32) % n, j.astype(np.int32) % n
    i1, j1 = (i + 1) % n, (j + 1) % n
    if image.ndim == 3:
        a, b = a[..., None], b[..., None]
    return (image[j, i] * (1 - a) + image[j, i1] * a) * (1 - b) + (image[j1, i] * (1 - a) + image[j1, i1] * a) * b


def bruit(k, x, z, metres):
    """Bruit −1 à 1 ; `metres` : période du carreau (motifs de metres/3 à metres/400), tourné selon `k`."""
    c, s = np.cos(0.6 + k), np.sin(0.6 + k)
    e = 1024 / metres
    return lit(BRUITS[k], (c * x - s * z) * e, (s * x + c * z) * e)


def raie(k, y):
    i = np.floor(y)
    a = (y - i).astype(F)
    i = i.astype(np.int32)
    return RAIES[k][i % 512] * (1 - a) + RAIES[k][(i + 1) % 512] * a


def mele(a, b, k):
    return a * (1 - k[..., None]) + np.asarray(b, F) * k[..., None]


def lineaire(c):
    return np.where(c <= 0.04045, c / 12.92, ((c + 0.055) / 1.055) ** 2.4)


# --- Données de la carte, à 2 m ---
class Carte:
    def __init__(self):
        t, h = mt.charge()
        self.h = h
        gz, gx = np.gradient(h, PAS)
        self.nx, self.nz = -gx, -gz
        n = h.shape[0]
        z, x = np.mgrid[0:n, 0:n] * float(PAS) - BORD
        self.d = mt.distance_jouable(x, z)
        flou = lambda s: nd.gaussian_filter(h, s)
        doux = flou(1.2)
        gz, gx = np.gradient(doux, PAS)
        pente = np.degrees(np.arctan(np.hypot(gx, gz)))
        w0 = np.asarray(Image.open(mt.TERRAINS / t["weights"][0])) / 255.0
        w1 = np.asarray(Image.open(mt.TERRAINS / t["weights"][1])) / 255.0
        montagne = lisse(mt.soulevement(x, z), 0, 25)
        # Creux (positif) et bosses, à l'échelle du couloir puis de la ravine.
        self.champs = {k: v.astype(F) for k, v in dict(
            h=h, pente=pente, creux=np.clip((flou(4) - h) / 3.0, -1, 1), ravine=np.clip((flou(1.6) - h) / 0.7, -1, 1),
            montagne=montagne, est=np.abs(gx) + 1e-3, sud=np.abs(gz) + 1e-3, terre=w0[..., 3], route=w1[..., 1], roche=w0[..., 1]).items()}

    def lire(self, x, z):
        c = np.stack([(z + BORD) / PAS, (x + BORD) / PAS]).astype(F)
        return {k: nd.map_coordinates(v, c, order=1, mode="nearest", output=F) for k, v in self.champs.items()}


def aspect(x, z, f, fin=True, couches=False):
    """Couleur sRGB, hauteur fine (m), rugosité, part de roche, d'éboulis et de neige. `f` : Carte.lire.
    `couches` : couleur du sol meuble seul, couleur de la pierre seule, part de pierre."""
    h, pente, creux, ravine, mont = (f[k] for k in ("h", "pente", "creux", "ravine", "montagne"))
    a, b = bruit(0, x, z, 520), bruit(1, x, z, 190)
    c, d = bruit(2, x, z, 47), bruit(3, x, z, 13)
    e = bruit(4, x, z, 6.1) if fin else np.zeros_like(a)
    n = 0.5 * b + 0.35 * c + 0.25 * d

    # Alpages : vert gras dans les creux, plus sec et doré sur les bosses et en altitude.
    sec = np.clip(0.42 + 0.55 * a + 0.35 * b + 0.18 * c - 0.7 * creux + 0.012 * (pente - 8) + 0.004 * np.maximum(h - 25, 0), 0, 1)
    coul = mele(np.broadcast_to(np.array([0.19, 0.268, 0.105], F), (*x.shape, 3)), (0.375, 0.385, 0.175), sec)
    coul = mele(coul, (0.15, 0.235, 0.085), lisse(0.6 * b - 0.4 * a + 0.35 * c, 0.2, 0.75) * 0.7)
    coul = mele(coul, (0.44, 0.41, 0.24), lisse(0.6 * a + 0.5 * c + 0.3 * d, 0.45, 0.95) * 0.55)
    terre = np.clip(f["terre"] * (0.75 + 0.5 * c + 0.5 * d) + lisse(pente + 9 * n, 25, 34) * 0.4, 0, 1)
    coul = mele(coul, (0.36, 0.295, 0.205), terre * 0.8)
    coul = coul * (1 + 0.10 * d + 0.08 * c)[..., None]

    # Roche calcaire : bancs inclinés, clairs et sombres, coulures, fissures.
    y = h + 0.10 * x + 0.06 * z + 5.5 * b + 1.6 * c + 0.35 * d
    gros = raie(1, y / 8.5)                           # grandes barres, lisibles à 600 m
    bancs = 0.45 * gros + 0.35 * raie(1, y / 2.6) + 0.30 * raie(0, y / 0.62)
    # Grain de la paroi : lu de face (est-ouest ou nord-sud) et non de dessus, sinon il s'étire dans la pente.
    part = (f["est"] ** 3 / (f["est"] ** 3 + f["sud"] ** 3)).astype(F)
    paroi = lambda k, metres: bruit(k, z, 1.0 * h, metres) * part + bruit(k, x + 31.7, 1.0 * h, metres) * (1 - part)
    vert = paroi(3, 41)
    ep = paroi(4, 7.3) if fin else e
    fissure = 1 - lisse(np.abs(0.7 * c + 0.4 * vert), 0.0, 0.11)
    t = np.clip(0.50 + 0.80 * bancs + 0.20 * vert + 0.16 * ep + 0.22 * b - 0.35 * np.clip(ravine, -0.6, 1) * mont, 0, 1)
    roche = mele(np.broadcast_to(np.array([0.235, 0.228, 0.232], F), (*x.shape, 3)), (0.64, 0.61, 0.57), t)
    roche = mele(roche, (0.52, 0.41, 0.29), lisse(b + 0.6 * vert - 0.3 * a, 0.35, 1.0) * 0.45)       # oxydes
    roche = mele(roche, (0.20, 0.205, 0.20), lisse(ravine + 0.5 * c, 0.35, 1.1) * 0.55)               # coulures
    roche = roche * (1 - 0.42 * fissure * lisse(pente, 30, 50))[..., None]
    p_roche = np.maximum(lisse(pente + 7 * n - 3 * creux, 31, 39), lisse(h + 40 * n, 125, 170) * mont * lisse(pente, 12, 26))
    # Vires herbeuses entre les bancs.
    vires = lisse(0.8 * raie(1, y / (2.6 + 5.9 * (mont > 0.5)) + 0.4) + 0.7 * c + 0.35 * d - 0.55 * mont, 0.12, 0.42) * (1 - lisse(pente, 43, 54)) * (1 - lisse(h + 25 * b, 55, 105))
    p_roche = p_roche * (1 - 0.88 * vires)

    # Éboulis : cailloux clairs au pied des parois et dans les couloirs.
    p_eb = lisse(pente + 5 * n, 23, 30) * (1 - lisse(pente + 5 * n, 37, 44)) * lisse(creux + 0.35 * n + 0.004 * (h - 40), -0.05, 0.4) * lisse(mont * 1.0 + 0.0 * h, 0.3, 0.9)
    p_eb = np.maximum(p_eb, lisse(ravine + 0.4 * c, 0.5, 0.9) * lisse(pente, 26, 32) * (1 - lisse(pente, 44, 52)) * 0.85)
    grain = 0.5 * e + 0.5 * d
    eboulis = (np.array([0.52, 0.495, 0.455], F) * (0.94 + 0.24 * grain + 0.10 * c)[..., None])

    # Neige : sommets, et langues dans les couloirs ombragés.
    ligne = 146 + 24 * a + 16 * b + 6 * c - 6 * gros - 92 * np.clip(creux, -0.35, 1) - 22 * np.clip(ravine, 0, 1)
    p_neige = lisse(h - ligne, -5, 7) * (1 - lisse(pente + 6 * n + 7 * gros, 50, 58)) * mont
    neige = np.array([0.90, 0.925, 0.965], F) * (0.975 + 0.035 * c - 0.05 * np.clip(creux, 0, 1) + 0.02 * d)[..., None]

    # Pistes et accès : bitume usé, bord de gravillons.
    p_route = lisse(f["route"] + 0.10 * c + 0.12 * d, 0.40, 0.60)
    usure = 0.40 + 0.05 * c + 0.05 * d + 0.05 * e + 0.05 * b
    route = np.stack([usure, usure * 0.985, usure * 0.955], -1).astype(F)
    # Bassin : roche mouillée puis vase.
    mouille = ((np.abs(x + 380) < 80) & (np.abs(z - 271) < 53)) | ((np.abs(x - 250) < 38) & (np.abs(z + 270) < 38))
    p_eau = lisse(-h + 0.25 * c, 0.55, 1.1) * mouille
    vase = np.array([0.33, 0.31, 0.235], F) * (0.9 + 0.2 * c + 0.12 * d)[..., None]

    autre = np.maximum.reduce([p_eb, p_roche, p_neige]) * (1 - p_eau) * (1 - p_route)
    if couches:
        sol = mele(mele(coul, route, p_route), vase, p_eau)
        pierre = mele(mele(eboulis, roche, p_roche / np.maximum(np.maximum(p_roche, p_eb), 1e-3)), neige, p_neige)
        ombre = (1 - 0.30 * np.clip(creux, -0.4, 1) * mont - 0.13 * np.clip(ravine, 0, 1))[..., None]
        return np.clip(sol * ombre, 0, 1), np.clip(pierre * ombre, 0, 1), autre
    for q, p in ((eboulis, p_eb), (roche, p_roche), (neige, p_neige), (route, p_route), (vase, p_eau)):
        coul = coul * (1 - p[..., None]) + q * p[..., None]
    # Lumière du ciel moins forte au fond des creux.
    coul = coul * (1 - 0.30 * np.clip(creux, -0.4, 1) * mont - 0.13 * np.clip(ravine, 0, 1))[..., None]
    fine = (p_roche * (1 - p_neige) * (0.34 * bancs + 0.26 * vert + 0.11 * ep - 0.22 * fissure + 0.5 * gros * mont)
            + p_eb * (1 - p_roche) * (0.07 * e + 0.07 * d) + p_neige * (0.10 * c + 0.05 * d) + p_route * 0.006 * e
            + (1 - p_roche) * (1 - p_eb) * (1 - p_neige) * (1 - p_route) * 0.05 * d) * (1 - 0.7 * p_eau)
    rug = np.clip(0.96 - 0.10 * p_roche * (0.5 + 0.5 * vert) - 0.34 * p_neige - 0.08 * p_route, 0.3, 1)
    return np.clip(coul, 0, 1), fine.astype(F), rug.astype(F), autre


# --- Écriture ---
def jpeg(a, q=88, plein=False):
    s = io.BytesIO()
    Image.fromarray(np.uint8(np.clip(np.round(a * 255), 0, 255))).save(s, "JPEG", quality=q, subsampling=0 if plein else 2, optimize=True)
    return s.getvalue()


def glb(chemin, parties, matieres, images):
    """parties : (positions, normales, uv, couleurs ou None, indices, matière). images : octets JPEG ou PNG."""
    bin_, vues, acc = bytearray(), [], []

    def vue(octets, cible=None):
        while len(bin_) % 4:
            bin_.append(0)
        vues.append({"buffer": 0, "byteOffset": len(bin_), "byteLength": len(octets), **({"target": cible} if cible else {})})
        bin_.extend(octets)
        return len(vues) - 1

    def tableau(a, genre, code, cible, **plus):
        acc.append({"bufferView": vue(a.tobytes(), cible), "componentType": code, "count": len(a), "type": genre, **plus})
        return len(acc) - 1

    prims = []
    for pos, nor, uv, col, ind, mat in parties:
        pos = pos.astype("<f4")
        at = {"POSITION": tableau(pos, "VEC3", 5126, 34962, min=pos.min(0).tolist(), max=pos.max(0).tolist()),
              "NORMAL": tableau(nor.astype("<f4"), "VEC3", 5126, 34962), "TEXCOORD_0": tableau(uv.astype("<f4"), "VEC2", 5126, 34962)}
        if col is not None:
            col = col if col.shape[1] == 4 else np.c_[col, np.ones(len(col))]
            c = np.clip(np.round(col * 65535), 0, 65535).astype("<u2")
            at["COLOR_0"] = tableau(c, "VEC4", 5123, 34962, normalized=True)
        ind = ind.ravel().astype("<u2" if len(pos) < 65536 else "<u4")
        prims.append({"attributes": at, "indices": tableau(ind, "SCALAR", 5123 if len(pos) < 65536 else 5125, 34963), "material": mat, "mode": 4})
    doc = {"asset": {"version": "2.0", "generator": "habiller_terrain.py"}, "scene": 0, "scenes": [{"nodes": [0]}],
           "nodes": [{"name": chemin.stem, "mesh": 0}], "meshes": [{"name": chemin.stem, "primitives": prims}], "materials": matieres,
           "images": [{"bufferView": vue(i), "mimeType": "image/png" if i[:4] == b"\x89PNG" else "image/jpeg"} for i in images],
           "textures": [{"source": k, "sampler": 0} for k in range(len(images))], "samplers": [{"magFilter": 9729, "minFilter": 9987}]}
    while len(bin_) % 4:
        bin_.append(0)
    doc |= {"bufferViews": vues, "accessors": acc, "buffers": [{"byteLength": len(bin_)}]}
    j = json.dumps(doc, separators=(",", ":")).encode()
    j += b" " * (-len(j) % 4)
    chemin.write_bytes(struct.pack("<4sII", b"glTF", 2, 28 + len(j) + len(bin_)) + struct.pack("<I4s", len(j), b"JSON") + j
                       + struct.pack("<I4s", len(bin_), b"BIN\0") + bytes(bin_))


FONDU = (95, 140)            # mètres : de la roche répétée à l'image des versants lointains
METRES_PIERRE, COTE_PIERRE = 6.0, 512


def matiere(nom, premiere, rug, relief=1.0):
    return {"name": nom, "pbrMetallicRoughness": {"baseColorTexture": {"index": premiere}, "metallicFactor": 0.0, "roughnessFactor": rug,
            "metallicRoughnessTexture": {"index": premiere + 2}}, "normalTexture": {"index": premiere + 1, "scale": relief},
            "occlusionTexture": {"index": premiere + 2, "strength": 0.55}}


CARTE = HERBE = PIERRE = None


def carreau_pierre(cartes):
    """Images de la roche répétée. L'alpha suit la hauteur des éclats : multiplié par la part de pierre du
    sommet puis découpé à 0,5, il donne un bord d'herbe irrégulier, éclat par éclat."""
    lin = lineaire(cartes["couleur"][..., :3] / 255.0)
    plafond = 0.42 * lin.mean((0, 1)) / lin.mean()
    lin = np.clip((lin / lin.mean((0, 1))) ** 1.5 * plafond, 0, 1)     # creux plus sombres : lisible à 50 m
    s = np.where(lin <= 0.0031308, lin * 12.92, 1.055 * lin ** (1 / 2.4) - 0.055)
    # Hauteur retrouvée d'après l'occlusion et la couleur, ramenée à une répartition égale de 0,5 à 1.
    haut = nd.gaussian_filter(lin.mean(-1) / lin.mean() + cartes["orm"][..., 0] / 255.0, 5, mode="wrap") + 0.12 * BRUITS[2] + 0.06 * BRUITS[4]
    rang = np.empty(haut.size, F)
    rang[np.argsort(haut, axis=None)] = np.linspace(0.5, 1, haut.size)
    n = COTE_PIERRE
    r = lambda a: np.asarray(Image.fromarray(a).resize((n, n), Image.LANCZOS)) / 255.0
    q = np.dstack([r(np.uint8(s * 255)), r(np.uint8(np.round(rang.reshape(haut.shape) * 255)))])
    f = io.BytesIO()
    # Un pas de 4/255 divise par deux le poids du PNG, sans effet visible.
    Image.fromarray(np.uint8(np.minimum(np.round(q * 63.75) * 4, 255))).save(f, "PNG", optimize=True)
    nor = r(cartes["normale"]) * 2 - 1
    nor /= np.linalg.norm(nor, axis=-1, keepdims=True)
    return [f.getvalue(), jpeg(nor * 0.5 + 0.5, 82, True), jpeg(r(cartes["orm"]) * [1, 1, 0], 78)], plafond, cartes["rugosite"]


def prepare():
    global CARTE, HERBE, PIERRE
    if CARTE is None:
        CARTE = Carte()
        import matieres
        c = matieres.cartes("sol_prairie", 1024)
        # L'herbe répétée ne garde que son contraste : la teinte vient des sommets.
        lin = lineaire(c["couleur"][..., :3] / 255.0)
        moy = lin.mean((0, 1))
        rel = lin / moy
        gris = rel.mean(-1, keepdims=True)
        rel = gris + (rel - gris) * 0.4
        plafond = 0.34                     # luminance moyenne de l'image ; la teinte du sommet la complète
        lin = np.clip(rel * plafond, 0, 1)
        plafond = lin.mean((0, 1))
        s = np.where(lin <= 0.0031308, lin * 12.92, 1.055 * lin ** (1 / 2.4) - 0.055)
        images = {}
        for n in (512, 256):
            r = lambda a: np.asarray(Image.fromarray(a).resize((n, n), Image.LANCZOS)) / 255.0
            nor = r(c["normale"]) * 2 - 1
            nor /= np.linalg.norm(nor, axis=-1, keepdims=True)
            images[n] = [jpeg(r(np.uint8(s * 255)), 78), jpeg(nor * 0.5 + 0.5, 76, True), jpeg(r(c["orm"]) * [1, 1, 0], 75)]
        petit = np.asarray(Image.fromarray(np.uint8(s * 255)).resize((32, 32), Image.BOX)) / 255.0
        PIERRE = carreau_pierre(matieres.cartes("roche", 1024))
        HERBE = images, plafond, c["rugosite"], (petit / petit.mean((0, 1))).astype(F)
    return CARTE, HERBE


def moyenne(x, z, champ):
    """Moyenne de `champ(x, z)` sur 9 points autour de chaque sommet : les bancs fins ne tachent pas les triangles."""
    d = PAS / 3
    lus = [champ(x + a, z + b) for a in (-d, 0, d) for b in (-d, 0, d)]
    return [sum(v) / 9 for v in zip(*lus)]


def morceau(cle):
    carte, (herbes, plafond, rug_herbe, petit) = prepare()
    cx, cz = map(int, cle.split("_"))
    k = TAILLE // PAS
    i0, j0 = cx * k, cz * k
    s = np.s_[j0:j0 + k + 1, i0:i0 + k + 1]
    z, x = np.mgrid[j0:j0 + k + 1, i0:i0 + k + 1].astype(float) * PAS - BORD
    h = carte.h[s]
    nor = np.stack([carte.nx[s], np.ones_like(h), carte.nz[s]], -1)
    nor /= np.linalg.norm(nor, axis=-1, keepdims=True)
    pos = np.stack([x, h, z], -1)

    # Quels carrés ont besoin de leurs propres images ?  Calculé avec une marge, pareil chez le voisin.
    m = 3
    zz, xx = np.mgrid[j0 - m:j0 + k + 1 + m, i0 - m:i0 + k + 1 + m].astype(float) * PAS - BORD
    _, _, _, autre = aspect(xx, zz, carte.lire(xx, zz))
    propre = nd.binary_dilation(autre > 0.12, iterations=1)[m:-m, m:-m]
    coins = lambda a, f: f.reduce([a[:-1, :-1], a[1:, :-1], a[:-1, 1:], a[1:, 1:]])
    # Près du jeu, la pierre est une roche répétée, plaquée selon la pente et posée sur l'herbe. L'image vue de
    # dessus (`carre`) ne sert plus que pour les versants lointains ; les deux se fondent entre ces distances.
    d = carte.d[s]
    sol, pierre, part = moyenne(x, z, lambda x, z: aspect(x, z, carte.lire(x, z), fin=False, couches=True))
    part = np.clip(1.3 * part, 0, 1) * (1 - lisse(d, *FONDU))
    carre = coins(propre, np.logical_or) & (coins(d, np.maximum) > FONDU[0])
    pose = coins(part, np.maximum) > 0.5
    dessous = ~carre & (coins(part, np.minimum) < 0.999)
    n = k + 1
    v = np.arange(n * n).reshape(n, n)
    tri = np.stack([v[:-1, :-1], v[1:, :-1], v[:-1, 1:], v[:-1, 1:], v[1:, :-1], v[1:, 1:]], -1)
    coul = aspect(x, z, carte.lire(x, z), fin=False)[0]
    parties, mats, images, info = [], [], [], {"morceau": cle, "pixels": 0}

    def ajoute(quels, uv, col, mat, dalle=None, releve=0.0):
        t = tri[quels].ravel()
        if dalle is not None:
            t = t + n * n * np.broadcast_to(dalle[..., None], tri.shape)[quels].ravel()
        u, inv = np.unique(t, return_inverse=True)
        uv = np.stack([uv[..., 0].ravel()[u % (n * n)] + u // (n * n), uv[..., 1].ravel()[u % (n * n)]], -1)
        u = u % (n * n)
        plat = lambda a: a.reshape(n * n, -1)[u]
        parties.append((plat(pos) + releve * plat(nor), plat(nor), uv, None if col is None else plat(col), inv, mat))

    pres = carte.d[s].min()
    if dessous.any():
        cote = 512 if pres < 60 and ECHELLE == 1 else 256
        images += herbes[cote]
        mats.append(matiere("pre", 0, rug_herbe))
        # La réduction automatique du moteur gomme les sommets des zones plates, donc leur teinte. Elle garde
        # ceux d'une couture : dalles de 16 m en damier, décalées d'un carreau entier (invisible).
        a, b = np.meshgrid(np.arange(k) // 8, np.arange(k) // 8)
        dalle = (a + b) % 2
        ajoute(dessous, np.stack([x / CARREAU, z / CARREAU], -1), np.clip(1.07 * lineaire(sol) / plafond, 0, 1), 0, dalle)
        info["pixels"] += 3 * cote * cote
    if pose.any():
        imgs, plafond, rug = PIERRE
        mats.append(matiere("pierre", len(images), rug, 1.6) | {"alphaMode": "MASK", "alphaCutoff": 0.5})
        images += imgs
        teinte = np.concatenate([np.clip(0.85 * lineaire(pierre) / plafond, 0, 1), part[..., None]], -1)
        # Projection selon la pente : u suit la courbe de niveau, au huitième de tour près, v la hauteur.
        gx, gz = (nd.gaussian_filter(a, 3)[s][:-1, :-1] for a in (carte.nx, carte.nz))
        sens = np.round(np.arctan2(gz, gx) / (np.pi / 4)).astype(int) % 4
        for q in range(4):
            a = q * np.pi / 4
            u = (z * np.cos(a) - x * np.sin(a)) / METRES_PIERRE + 0.37 * q
            if (pose & (sens == q)).any():
                ajoute(pose & (sens == q), np.stack([u, -1.4 * h / METRES_PIERRE], -1), teinte, len(mats) - 1, releve=0.04)
        info["pixels"] += 3 * COTE_PIERRE ** 2
    if carre.any():
        jj, ii = np.nonzero(carre)
        dq = np.percentile(carte.d[s][:-1, :-1][carre], 4)
        fin = next(f for lim, f in FINESSE if dq < lim) / ECHELLE
        ax, az = x[0, 0] + ii.min() * PAS, z[0, 0] + jj.min() * PAS
        lx, lz = (ii.max() + 1 - ii.min()) * PAS, (jj.max() + 1 - jj.min()) * PAS
        marge = 5
        dims = [min(int(2048 * ECHELLE), max(128, int(np.ceil((l / fin + 2 * marge) / 64)) * 64)) for l in (lx, lz)]
        px, pz = lx / (dims[0] - 2 * marge), lz / (dims[1] - 2 * marge)
        Z, X = np.meshgrid(az + (np.arange(dims[1]) + 0.5 - marge) * pz, ax + (np.arange(dims[0]) + 0.5 - marge) * px, indexing="ij")
        c, fine, rug, autre = aspect(X, Z, carte.lire(X, Z))
        # L'herbe des talus porte le même motif que l'herbe répétée d'à côté.
        motif = lit(petit, X / CARREAU * 32 - 0.5, Z / CARREAU * 32 - 0.5)
        c = c * (1 + (motif - 1) * (1 - np.clip(autre, 0, 1))[..., None])
        gz, gx = np.gradient(fine, pz, px)
        gx, gz = np.clip(gx, -1.6, 1.6), np.clip(gz, -1.6, 1.6)
        nm = np.stack([-gx, gz, np.ones_like(gx)], -1)
        nm /= np.linalg.norm(nm, axis=-1, keepdims=True)
        creux = np.clip((nd.gaussian_filter(fine, 0.5 / px) - fine) * 2.2, 0, 1)
        orm = np.stack([1 - 0.75 * creux, rug, np.zeros_like(rug)], -1)
        orm = orm.reshape(dims[1] // 4, 4, dims[0] // 4, 4, 3).mean((1, 3))
        p = len(images)
        images += [jpeg(c, 84), jpeg(nm * 0.5 + 0.5, 78, True), jpeg(orm, 72)]
        mats.append(matiere("relief", p, 1.0))
        uv = np.stack([((x - ax) / px + marge) / dims[0], ((z - az) / pz + marge) / dims[1]], -1)
        ajoute(carre, uv, None, len(mats) - 1)
        info["pixels"] += int(dims[0] * dims[1] * 2.0625)
        info["image"], info["finesse"] = dims, round(px, 3)
    glb(CUIT / f"chunk_{cle}_lod0.glb", parties, mats, images)
    info["triangles"] = 2 * k * k
    # Niveaux 1 et 2 : couleur seule.
    for lod in (1, 2):
        pas = 1 << lod
        q = np.s_[::pas, ::pas]
        nn = k // pas + 1
        w = np.arange(nn * nn).reshape(nn, nn)
        t = np.stack([w[:-1, :-1], w[1:, :-1], w[:-1, 1:], w[:-1, 1:], w[1:, :-1], w[1:, 1:]], -1)
        cote = 256 >> (lod - 1)
        im = np.asarray(Image.fromarray(np.uint8(coul * 255)).resize((cote, cote), Image.BICUBIC)) / 255.0
        uv = np.stack([(x - x[0, 0]) / TAILLE, (z - z[0, 0]) / TAILLE], -1) * (1 - 1 / cote) + 0.5 / cote
        r = lambda a: a[q].reshape(nn * nn, -1)
        glb(CUIT / f"chunk_{cle}_lod{lod}.glb", [(r(pos), r(nor), r(uv), None, t, 0)],
            [{"name": "terrain", "pbrMetallicRoughness": {"baseColorTexture": {"index": 0}, "metallicFactor": 0.0, "roughnessFactor": 0.95}}], [jpeg(im, 85)])
    return info


if __name__ == "__main__":
    cles = sys.argv[1:] or [f"{a}_{b}" for b in range(7) for a in range(7)]
    prepare()
    with multiprocessing.get_context("fork").Pool(2) as p:
        infos = []
        for i in p.imap_unordered(morceau, cles):
            infos.append(i)
            if len(sys.argv) > 1:
                print(i)
    if len(cles) == 49:
        img = np.concatenate([aspect(*(lambda z, x: (x, z, CARTE.lire(x, z)))(*np.mgrid[a:a + 100, 0:1024] * (1400 / 1024) - 700), fin=False)[0] for a in range(0, 1000, 100)]
                             + [aspect(*(lambda z, x: (x, z, CARTE.lire(x, z)))(*np.mgrid[1000:1024, 0:1024] * (1400 / 1024) - 700), fin=False)[0]])
        Image.fromarray(np.uint8(img * 255)).save(CUIT / "overview.png")
    pix = sum(i["pixels"] for i in infos)
    poids = sum(f.stat().st_size for f in CUIT.iterdir())
    print(len(infos), "morceaux ; textures :", round(pix * 4 / 3 / 1e6), "Mo compressées (1 octet/pixel), images réduites comprises ; dossier :",
          round(poids / 1e6, 1), "Mo ; finesses :", sorted((i.get("finesse", 0), i["morceau"]) for i in infos)[-49:][::6])
