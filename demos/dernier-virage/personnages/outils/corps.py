"""Pièces d'un personnage habillé, en volumes ([`volumes`]). Numpy seul.

Repère Blender : Z vers le haut, le personnage regarde +Y, son côté droit est +X (l'os « .G » :
convention du moteur). Les tailles sont celles d'un corps de 1,76 m, mis à l'échelle à la fin.

Une [`Piece`] porte sa forme, sa matière, ses os et sa peinture ; [`pieces`] assemble celles
d'une fiche de `distribution.py`.
"""

from dataclasses import dataclass
from typing import Callable

import numpy as np
import volumes as v

F = np.float32
# Articulations (m), partagées avec le squelette de `animations.py`.
BASSIN_Z, TORSE_Z, COU_Z, TAILLE = 0.93, 1.08, 1.47, 1.765
BAISSE = 0.032  # la tête, sculptée à part, descend de 3 cm sur le cou
EPAULE = (0.195, 1.42)
COUDE_Z, POIGNET_Z, DOIGTS_Z = 1.135, 0.875, 0.79
HANCHE_X, GENOU_Z, CHEVILLE_Z = 0.092, 0.495, 0.08


@dataclass
class Piece:
    nom: str
    matiere: str  # peau, tissu, cuir, metal, cheveux, oeil, caoutchouc
    forme: Callable
    boite: tuple
    pas: float
    triangles: int
    os: Callable  # points → {os: poids}
    peinture: Callable  # (points, normales) → (couleur sRGB, rugosité, métal, relief en m)
    miroir: bool = False  # aussi de l'autre côté
    lissages: int = 1


def rgb(h):
    """« #rrggbb » → triplet sRGB de 0 à 1."""
    return np.array([int(h[i : i + 2], 16) / 255 for i in (1, 3, 5)], dtype=F)


def uni(p, couleur):
    return np.tile(rgb(couleur) if isinstance(couleur, str) else np.asarray(couleur, F), (len(p), 1))


def melange(a, b, t):
    return a * (1 - t[:, None]) + b * t[:, None]


def cote(x):
    return np.where(x >= 0, 1.0, -1.0)


# --- Poids des os ----------------------------------------------------------------------------
def os_tronc(p):
    z = p[:, 2]
    haut = v.marche(TORSE_Z - 0.10, TORSE_Z + 0.10, z)
    cou = v.marche(COU_Z - 0.015, COU_Z + 0.05, z) * v.marche(0.12, 0.085, np.abs(p[:, 0]))
    # L'épaule du vêtement suit un peu le bras levé, la fesse suit un peu la cuisse.
    epaule = 0.55 * v.marche(0.125, 0.2, np.abs(p[:, 0])) * v.marche(1.28, 1.40, z)
    cuisse = 0.45 * v.marche(0.98, 0.84, z) * v.marche(0.02, 0.07, np.abs(p[:, 0]))
    droite = p[:, 0] >= 0
    torse = haut * (1 - cou) * (1 - epaule)
    return {
        "bassin": (1 - haut) * (1 - cuisse),
        "torse": torse,
        "tete": haut * cou,
        "bras.G": haut * (1 - cou) * epaule * droite,
        "bras.D": haut * (1 - cou) * epaule * ~droite,
        "cuisse.G": (1 - haut) * cuisse * droite,
        "cuisse.D": (1 - haut) * cuisse * ~droite,
    }


def os_bras(p):
    z, c = p[:, 2], "G"
    torse = 0.6 * v.marche(1.385, 1.47, z) * v.marche(0.215, 0.15, p[:, 0])
    bas = v.marche(COUDE_Z + 0.05, COUDE_Z - 0.05, z)
    main = v.marche(POIGNET_Z + 0.03, POIGNET_Z - 0.03, z)
    return {
        "torse": torse,
        f"bras.{c}": (1 - torse) * (1 - bas),
        f"avant-bras.{c}": (1 - torse) * bas * (1 - main),
        f"main.{c}": (1 - torse) * bas * main,
    }


def os_main(p):
    z = p[:, 2]
    avant = v.marche(POIGNET_Z - 0.012, POIGNET_Z + 0.028, z)
    pouce = v.marche(0.034, 0.045, p[:, 1])
    doigts = v.marche(DOIGTS_Z + 0.014, DOIGTS_Z - 0.012, z) * (1 - pouce)
    return {
        "avant-bras.G": avant,
        "main.G": (1 - avant) * (1 - doigts),
        "doigts.G": (1 - avant) * doigts,
    }


def os_jambes(p):
    z, droite = p[:, 2], p[:, 0] >= 0
    haut = v.marche(0.80, 0.99, z + 0.25 * (np.abs(p[:, 0]) - 0.09))
    tibia = v.marche(GENOU_Z + 0.07, GENOU_Z - 0.07, z)
    pied = v.marche(CHEVILLE_Z + 0.045, CHEVILLE_Z - 0.01, z) * 0.6
    out = {"bassin": haut}
    for c, ici in (("G", droite), ("D", ~droite)):
        out[f"cuisse.{c}"] = (1 - haut) * (1 - tibia) * ici
        out[f"tibia.{c}"] = (1 - haut) * tibia * (1 - pied) * ici
        out[f"pied.{c}"] = (1 - haut) * tibia * pied * ici
    return out


def os_pied(p):
    tibia = v.marche(0.085, 0.16, p[:, 2])
    return {"pied.G": 1 - tibia, "tibia.G": tibia}


def os_tete(p):
    torse = v.marche(COU_Z + 0.045, COU_Z - 0.02, p[:, 2])
    return {"torse": torse, "tete": 1 - torse}


def os_longs(p):
    """Cheveux longs : la pointe repose sur le dos."""
    torse = 0.75 * v.marche(1.56, 1.40, p[:, 2])
    return {"torse": torse, "tete": 1 - torse}


def os_seul(nom):
    return lambda p: {nom: np.ones(len(p), dtype=F)}


# --- Visage ----------------------------------------------------------------------------------
def visage(fiche):
    """Tête et cou. Réglages de 0 à 1 (0,5 = moyen) : machoire, nez, levres, joues, arcade."""
    g = {"machoire": 0.5, "nez": 0.5, "levres": 0.5, "joues": 0.5, "arcade": 0.5, "menton": 0.5}
    femme = fiche.get("femme", False)
    if femme:
        g.update(machoire=0.05, nez=0.30, levres=0.7, arcade=0.05, menton=0.20)
    g.update(fiche.get("visage", {}))
    m, nez, lev, jou, arc, men = (g[k] - 0.5 for k in ("machoire", "nez", "levres", "joues", "arcade", "menton"))
    if femme:
        jou += 0.35
    cou = 0.0455 if femme else 0.0525 + 0.006 * fiche.get("carrure", 0)

    def forme(p):
        q = p.copy()
        q[:, 0] = np.abs(q[:, 0])  # symétrique
        d = v.ellipsoide(q, (0, -0.014, 1.697), (0.0755, 0.0965, 0.087))
        d = v.union(d, v.ellipsoide(q, (0, 0.026, 1.640), (0.0605 + 0.004 * jou, 0.0640, 0.082)), 0.022)
        # Mâchoire : de l'angle, sous l'oreille, au menton.
        d = v.union(
            d,
            v.capsule(q, (0.0475 + 0.012 * m, 0.004, 1.598), (0.014 + 0.012 * m, 0.068, 1.572), 0.0165, 0.0135),
            0.028,
        )
        d = v.union(d, v.ellipsoide(q, (0, 0.0735 + 0.010 * men, 1.5705), (0.0205 + 0.008 * m, 0.0165, 0.0150)), 0.020)
        # Pommette, joue, arcade, tempe.
        d = v.union(d, v.ellipsoide(q, (0.0455, 0.0530, 1.6385), (0.0185, 0.0190, 0.0125 + 0.006 * jou)), 0.022)
        d = v.union(d, v.ellipsoide(q, (0.0330, 0.0560, 1.6080), (0.0200 + 0.008 * jou, 0.0230, 0.0210)), 0.020)
        d = v.union(d, v.capsule(q, (0.010, 0.0840, 1.6735), (0.0440, 0.0660, 1.6775), 0.0082 + 0.004 * arc, 0.0060), 0.014)
        d = v.creux(d, v.ellipsoide(q, (0.0790, 0.0340, 1.6750), (0.0120, 0.0260, 0.0260)), 0.016)
        # Orbite, puis paupières autour de l'œil.
        d = v.creux(d, v.ellipsoide(q, (0.0315, 0.0960, 1.6540), (0.0190, 0.0160, 0.0125)), 0.012)
        paupiere = v.ellipsoide(q, OEIL, (0.0142, 0.0142, 0.0136))
        fente = v.ellipsoide(
            q - F([0, 0, 1]) * (0.0016 * np.clip((q[:, :1] - OEIL[0]) / 0.012, -1, 1)),
            (OEIL[0], OEIL[1] + 0.012, OEIL[2] - 0.0010),
            (0.0142, 0.0140, 0.0047 if femme else 0.0040),
        )
        d = v.union(d, paupiere, 0.0055)
        d = v.creux(d, fente, 0.0012)
        d = v.creux(d, v.ellipsoide(q, OEIL, (0.0121, 0.0121, 0.0121)))
        # Nez.
        l = 0.004 * nez
        bosse = 0.0030 * g.get("bosse", 0.0)
        d = v.union(d, v.capsule(q, (0, 0.0850, 1.6660), (0, 0.1030 + l + bosse, 1.6330), 0.0062, 0.0074 + l), 0.011)
        d = v.union(d, v.capsule(q, (0, 0.1000 + bosse, 1.6400), (0, 0.1085 + 2 * l, 1.6215), 0.0070, 0.0088 + l), 0.007)
        d = v.union(d, v.ellipsoide(q, (0.0108 + l, 0.0965 + l, 1.6185), (0.0068, 0.0098, 0.0066)), 0.0055)
        d = v.creux(d, v.ellipsoide(q, (0.0058, 0.1035 + 1.5 * l, 1.6125), (0.0030, 0.0052, 0.0044)), 0.002)
        # Bouche : volume, sillon, lèvres, commissures.
        d = v.union(d, v.ellipsoide(q, (0, 0.0720, 1.5955), (0.0270, 0.0210, 0.0190)), 0.014)
        d = v.creux(d, v.capsule(q, (0, 0.0985, 1.6110), (0, 0.0975, 1.6050), 0.0022), 0.004)
        e = 0.0022 * lev
        courbe = 0.0016 * (q[:, 0] / 0.02) ** 2
        r = q.copy()
        r[:, 2] += courbe * 0.8
        d = v.union(d, v.ellipsoide(r, (0.0065, 0.0878, 1.5990 + e * 0.5), (0.0165, 0.0082 + e, 0.0044 + e)), 0.0035)
        d = v.union(d, v.ellipsoide(q, (0, 0.0870, 1.5895 - e * 0.5), (0.0195, 0.0090 + e, 0.0052 + e)), 0.0038)
        r = q.copy()
        r[:, 2] += 0.0009 * np.cos(q[:, 0] * 260) - courbe * 0.3
        d = v.creux(d, v.capsule(r, (0, 0.0975, 1.5950), (0.0225, 0.0855, 1.5950), 0.0011, 0.0009), 0.0022)
        d = v.creux(d, v.ellipsoide(q, (0, 0.0935, 1.5795), (0.0140, 0.0050, 0.0038)), 0.006)
        # Oreille : pavillon, ourlet, conque, lobe.
        o = q - F([0.0755, -0.012, 1.645])
        c, s = np.cos(0.22), np.sin(0.22)
        o = np.stack([o[:, 0] + 0.35 * o[:, 1], c * o[:, 1] + s * o[:, 2], -s * o[:, 1] + c * o[:, 2]], 1)
        pavillon = v.ellipsoide(o, (0.004, 0, 0.002), (0.0062, 0.0175, 0.0300))
        pavillon = v.creux(pavillon, v.ellipsoide(o, (0.0120, 0.0035, 0.004), (0.0088, 0.0118, 0.0215)), 0.0015)
        pavillon = v.union(pavillon, v.ellipsoide(o, (0.004, 0.006, -0.0240), (0.0045, 0.0080, 0.0085)), 0.005)
        pavillon = v.union(pavillon, v.ellipsoide(o, (0.004, 0.0125, -0.0030), (0.0040, 0.0040, 0.0060)), 0.002)
        pavillon = v.union(pavillon, v.ellipsoide(o, (0.0035, -0.0040, 0.0020), (0.0032, 0.0030, 0.0140)), 0.002)
        if fiche["cheveux"][0] not in ("long", "mi-long"):  # sinon, cachée par les cheveux
            d = v.union(d, pavillon, 0.005)
        # Cou : muscles qui descendent vers la clavicule, pomme d'Adam.
        d = v.union(
            d,
            v.colonne(
                q,
                [
                    (1.400, 0, -0.022, cou + 0.045, cou + 0.022, cou + 0.022),
                    (1.450, 0, -0.022, cou + 0.016, cou + 0.004, cou + 0.010),
                    (1.500, 0, -0.018, cou, cou, cou + 0.004),
                    (1.555, 0, -0.022, cou - 0.002, cou * 0.86, cou + 0.004),
                    (1.640, 0, -0.026, cou - 0.004, cou * 0.6, cou + 0.006),
                ],
            ),
            0.016,
        )
        d = v.union(d, v.capsule(q, (0.050, -0.018, 1.600), (0.014, 0.030, 1.440), 0.009, 0.008), 0.018)
        if not femme:
            d = v.union(d, v.ellipsoide(q, (0, 0.0365, 1.515), (0.005, 0.0060, 0.012)), 0.020)
        return d

    return forme


OEIL = (0.0315, 0.0735, 1.6545)
RAYON_OEIL = 0.0123


def teint_peau(fiche):
    base = rgb(fiche["peau"])
    femme, barbe = fiche.get("femme", False), fiche.get("barbe", 0.0)
    poil = rgb(fiche["cheveux"][1])
    levre = base * F([0.90, 0.70, 0.68]) if not femme else base * F([0.90, 0.52, 0.54])
    ride = fiche.get("rides", 0.15)

    def peindre(p, n):
        x, y, z = np.abs(p[:, 0]), p[:, 1], p[:, 2]
        c = uni(p, base)
        # Sang sous la peau : joues, nez, oreilles, menton ; front plus jaune.
        rouge = 0.55 * v.bosse(x, 0.040, 0.020) * v.bosse(z, 1.622, 0.020) * (y > 0.03)
        rouge += 0.6 * v.bosse(x, 0, 0.014) * v.bosse(z, 1.620, 0.012) * (y > 0.085)
        rouge += 0.6 * (x > 0.072) * v.bosse(z, 1.645, 0.03) * (y < 0.03)
        rouge += 0.25 * v.bosse(x, 0, 0.02) * v.bosse(z, 1.572, 0.012) * (y > 0.05)
        c = c * (1 - F([0.02, 0.16, 0.17]) * np.clip(rouge, 0, 1)[:, None])
        c = c * (1 + 0.045 * v.nuage(p, 0.02, 3)[:, None] + 0.03 * v.bruit(p, 0.0016, 5)[:, None])
        # Orbite plus sombre, cerne léger.
        orbite = v.bosse(x, OEIL[0], 0.020) * v.bosse(z, OEIL[2], 0.013) * (y > 0.05)
        c = c * (1 - F([0.16, 0.22, 0.20]) * orbite[:, None])
        # Lèvres.
        haut = 1.5950 + 0.0085 - 0.0050 * (x / 0.024) ** 2 - 0.0012 * v.bosse(x, 0, 0.004)
        bas = 1.5950 - 0.0110 + 0.0085 * (x / 0.024) ** 2
        bouche = v.marche(haut + 0.0012, haut - 0.0008, z) * v.marche(bas - 0.0012, bas + 0.0008, z)
        bouche *= v.marche(0.0262, 0.0235, x) * (y > 0.07)
        c = melange(c, uni(p, levre) * (1 + 0.08 * v.bruit(p, (0.0012, 0.004, 0.01), 9))[:, None], 0.85 * bouche)
        trait = v.bosse(z, 1.5950 + 0.0009 * np.cos(x * 260), 0.0011) * (x < 0.0245) * (y > 0.075)
        c = c * (1 - 0.6 * trait[:, None])
        # Sourcils : poils couchés vers la tempe.
        arc = 1.6725 + 0.0055 * np.sin(np.clip((x - 0.010) / 0.042, 0, 1) * 2.2)
        epais = (0.0030 if femme else 0.0042) * v.marche(0.055, 0.030, x) + 0.0010
        sourcil = v.marche(epais * 1.5, epais * 0.5, np.abs(z - arc)) * v.marche(0.009, 0.014, x)
        sourcil *= v.marche(0.056, 0.048, x) * (y > 0.03)
        sourcil *= 0.72 + 0.35 * v.bruit(p + p[:, [2, 0, 1]] * 0.5, (0.0030, 0.003, 0.0009), 21)
        c = melange(c, uni(p, poil * 0.8), np.clip(sourcil, 0, 1) * 0.9)
        # Cils et bord des paupières.
        e = np.sqrt(((x - OEIL[0]) / 0.0142) ** 2 + ((z - OEIL[2] + 0.0010) / (0.0056 if femme else 0.0047)) ** 2)
        cils = v.marche(1.28, 1.10, e) * (y > 0.070) * (0.95 if femme else 0.55)
        c = melange(c, uni(p, "#1a100c"), np.clip(cils * v.marche(-0.6, 0.4, (z - OEIL[2]) / 0.006), 0, 1))
        # Barbe : de l'ombre d'un jour (0,2) à la barbe pleine (1).
        zone = zone_barbe(p) * (1 - bouche)
        if barbe > 0:
            grain = 0.5 + 0.5 * v.bruit(p, (0.0011, 0.0011, 0.0022), 31)
            force = zone * np.clip(barbe * (0.55 + 0.75 * grain), 0, 1)
            c = melange(c, uni(p, poil * 0.7 + 0.12 * base), force * min(1, 0.35 + barbe))
        # Rides du front et du coin des yeux.
        plis = np.zeros(len(p), dtype=F)
        for k in range(3):
            plis += v.bosse(z, 1.703 + 0.010 * k + 0.0015 * np.sin(x * 90 + k), 0.0009) * (x < 0.035)
        plis += v.bosse(z - 1.618, -0.55 * (x - 0.030) - 0.004, 0.0013) * v.bosse(x, 0.0275, 0.008)
        plis *= (y > 0.04) * ride
        c = c * (1 - 0.25 * plis[:, None])
        rug = 0.52 + 0.05 * v.bruit(p, 0.004, 8) - 0.05 * bouche
        rug -= 0.10 * v.bosse(x, 0, 0.012) * (y > 0.08)
        relief = 0.00010 * v.nuage(p, 0.0022, 12, 2) - 0.0005 * plis
        return np.clip(c, 0, 1), rug, np.zeros(len(p), F), relief

    return peindre


def zone_barbe(p):
    x, y, z = np.abs(p[:, 0]), p[:, 1], p[:, 2]
    haut = 1.608 + 0.034 * v.marche(0.036, 0.066, x) + 0.004 * v.marche(0.02, 0.0, x)
    zone = v.marche(haut + 0.004, haut - 0.005, z) * v.marche(1.532, 1.553, z)
    return zone * v.marche(-0.004, 0.016, y)


def oeil(fiche):
    iris = rgb(fiche.get("yeux", "#5a3a22"))

    def peindre(p, n):
        q = p - F([OEIL[0], OEIL[1], OEIL[2]])
        r = np.hypot(q[:, 0], q[:, 2])
        a = np.arctan2(q[:, 2], q[:, 0])
        c = uni(p, "#d8cdc4") * (1 - 0.30 * v.marche(0.006, 0.011, r))[:, None]
        rayon = 0.8 + 0.35 * v.bruit(np.stack([np.cos(a) * 3, np.sin(a) * 3, r * 40], 1), 0.35, 4)
        ir = uni(p, iris) * (rayon * (0.55 + 0.55 * v.marche(0.0018, 0.0052, r)))[:, None]
        ir = ir * (1 - 0.7 * v.marche(0.0050, 0.0060, r))[:, None]
        c = melange(c, ir, v.marche(0.0063, 0.0057, r) * (q[:, 1] > 0))
        c = melange(c, uni(p, "#050505"), v.marche(0.0024, 0.0019, r) * (q[:, 1] > 0))
        return np.clip(c, 0, 1), np.full(len(p), 0.08, F), np.zeros(len(p), F), np.zeros(len(p), F)

    def forme(p):
        d = v.ellipsoide(p, OEIL, (RAYON_OEIL,) * 3)
        return v.union(d, v.ellipsoide(p, (OEIL[0], OEIL[1] + 0.0058, OEIL[2]), (0.0072, 0.0072, 0.0072)), 0.002)

    b = np.asarray(OEIL)
    return Piece("oeil", "oeil", forme, (b - 0.016, b + 0.016), 0.0016, 220, os_seul("tete"), peindre, True)


# --- Cheveux ---------------------------------------------------------------------------------
def cheveux(fiche):
    style, couleur = fiche["cheveux"]
    if style == "rase":
        return []
    base = rgb(couleur)
    # Direction des mèches : du sommet vers le bas, avec une raie sur le côté.
    raie = F([0.022, 0.045, 1.80])

    def angle(p):
        q = p - raie
        return np.stack([np.arctan2(q[:, 0], q[:, 1] + 1e-6), np.linalg.norm(q, axis=1)], 1)

    def meches(p, finesse, graine):
        a = angle(p)
        s = np.stack([np.cos(a[:, 0]), np.sin(a[:, 0]), a[:, 1] * 2.2], 1)
        s[:, :2] += 0.10 * v.bruit(p, 0.035, graine + 1)[:, None]
        return v.bruit(s, finesse, graine)

    front = {"court": 1.731, "mi-long": 1.725, "queue": 1.732, "long": 1.745, "meche": 1.724}[style]
    epais = {"court": 0.0095, "mi-long": 0.018, "queue": 0.0070, "long": 0.013, "meche": 0.0110}[style]
    nuque = {"court": 1.590, "mi-long": 1.545, "queue": 1.585, "long": 1.560, "meche": 1.590}[style]

    def lisiere(p):
        """Positif là où poussent les cheveux (m)."""
        x, y, z = np.abs(p[:, 0]), p[:, 1], p[:, 2]
        devant = front - 0.030 * v.marche(0.045, 0.072, x)
        # Contourne l'oreille, puis descend à la nuque.
        cote_ = 1.655 + 0.030 * v.bosse(y, -0.010, 0.022) - 0.012 * v.bosse(y, 0.030, 0.010)
        limite = np.where(y > 0.038, devant + (cote_ - devant) * v.marche(0.060, 0.038, y), cote_)
        derriere = v.marche(-0.022, -0.055, y)
        return z - (limite * (1 - derriere) + nuque * derriere)

    def forme(p):
        crane = v.ellipsoide(p, (0, -0.016, 1.700), (0.0775, 0.0975, 0.0880))
        nuq = v.ellipsoide(p, (0, -0.040, 1.625), (0.0600, 0.0560, 0.0700))
        d = v.union(crane, nuq, 0.03)
        haut = v.marche(1.70, 1.77, p[:, 2])
        e = epais * ((0.22 if style in ("court", "meche") else 0.55) + 0.85 * haut)
        if style in ("court", "meche"):
            e = e + 0.010 * v.marche(1.72, 1.78, p[:, 2]) * v.marche(-0.02, 0.07, p[:, 1])
        if style == "meche":
            e = e + 0.012 * v.bosse(p[:, 0], -0.02, 0.04) * v.marche(0.03, 0.09, p[:, 1])
        e = e + (0.0010 + epais * 0.30 * (0.3 + haut)) * meches(p, 0.13, 40) + 0.0014 * meches(p, 0.040, 41)
        # Épis : la surface n'est jamais un casque lisse.
        e = e + 0.0030 * haut * v.nuage(p, (0.016, 0.022, 0.016), 47, 2)
        # Vers la lisière, les cheveux s'amincissent et rejoignent la peau.
        d = d - e + (0.006 + 0.5 * e) * v.marche(0.013, 0.0, lisiere(p) + 0.003 * meches(p, 0.05, 43))
        d = v.inter(d, -lisiere(p) + 0.0050 * meches(p, 0.05, 43) + 0.0020 * v.bruit(p, 0.004, 48), 0.010)
        if style == "queue":
            d = v.union(d, v.capsule(p, (0, -0.108, 1.735), (0, -0.128, 1.740), 0.016, 0.013), 0.010)
            t = np.clip((1.745 - p[:, 2]) / 0.25, 0, 1)
            axe = np.stack([np.zeros(len(p)), -0.128 - 0.050 * np.sin(t * 2.6) , p[:, 2]], 1)
            r = 0.027 * np.maximum(np.sin(np.clip(0.18 + 0.86 * t, 0, 1) * np.pi), 0) ** 0.6 + 0.002
            ondule = 0.0035 * v.bruit(p, (0.006, 0.006, 0.12), 44)
            queue = np.hypot(p[:, 0] - axe[:, 0], p[:, 1] - axe[:, 1]) - r - ondule
            queue = np.maximum(queue * 0.8, np.maximum(p[:, 2] - 1.752, 1.505 - p[:, 2]))
            d = v.union(d, queue, 0.006)
        if style in ("long", "mi-long"):
            # Elle couvre l'oreille.
            if style == "long":
                profil = [
                    (1.400, 0, -0.072, 0.086, 0.022, 0.028),
                    (1.430, 0, -0.068, 0.098, 0.036, 0.038),
                    (1.560, 0, -0.050, 0.100, 0.064, 0.050),
                    (1.640, 0, -0.030, 0.101, 0.062, 0.074),
                    (1.720, 0, -0.018, 0.084, 0.060, 0.086),
                ]
            else:  # carré, un peu plus ample en bas
                profil = [
                    (1.520, 0, -0.030, 0.076, 0.044, 0.052),
                    (1.534, 0, -0.030, 0.096, 0.064, 0.070),
                    (1.570, 0, -0.030, 0.104, 0.070, 0.078),
                    (1.640, 0, -0.026, 0.102, 0.066, 0.082),
                    (1.720, 0, -0.018, 0.086, 0.062, 0.088),
                ]
            nappe = v.colonne(p, profil)
            nappe = nappe + 0.0040 * v.bruit(p, (0.011, 0.011, 0.20), 45) + 0.0015 * v.bruit(p, (0.004, 0.004, 0.12), 46)
            d = v.union(d, nappe, 0.012)
            # Dégage le visage et le cou.
            d = v.creux(d, v.ellipsoide(p, (0, 0.070, 1.610), (0.071, 0.085, 0.105)), 0.010)
        return d

    def peindre(p, n):
        fin = meches(p, 0.030, 50) if style not in ("long", "mi-long") else v.bruit(p, (0.0026, 0.0026, 0.09), 50)
        gros = meches(p, 0.16, 40)
        c = uni(p, base) * (1 + 0.42 * fin + 0.25 * gros)[:, None]
        bas = v.marche(1.76, 1.60, p[:, 2])
        c = c * (1 - 0.22 * bas)[:, None]
        if style == "queue":
            c = melange(c, uni(p, "#1c1c20"), v.bosse(p[:, 1], -0.118, 0.005) * (p[:, 2] > 1.70))
        return np.clip(c, 0, 1), 0.60 + 0.10 * fin, np.zeros(len(p), F), 0.0007 * fin

    fond = 1.38 if style == "long" else 1.49
    boite = ((-0.13, -0.225, fond), (0.13, 0.13, 1.83))
    os = os_longs if style in ("long", "mi-long") else os_tete
    return [Piece("cheveux", "cheveux", forme, boite, 0.0032, 5200, os, peindre)]


def barbe(fiche):
    """Barbe pleine : un volume de poils sur la mâchoire."""
    force = fiche.get("barbe", 0.0)
    if force < 0.7:
        return []
    tete, couleur = visage(fiche), rgb(fiche["cheveux"][1])

    def forme(p):
        x, y, z = np.abs(p[:, 0]), p[:, 1], p[:, 2]
        e = 0.0085 * force * (0.6 + 0.6 * v.marche(1.61, 1.565, z) * v.marche(0.0, 0.06, y))
        e = e + 0.0012 * v.bruit(p, (0.004, 0.004, 0.02), 61)
        # Elle s'amincit au bord et s'enfonce sous la peau : pas de marche.
        d = tete(p) - (e + 0.0022) * v.marche(0.12, 0.85, zone_barbe(p)) + 0.0022
        bouche = v.ellipsoide(p, (0, 0.095, 1.5945), (0.0265, 0.030, 0.0120))
        return v.creux(d, bouche, 0.003)

    def peindre(p, n):
        fin = v.bruit(p, (0.0016, 0.0016, 0.012), 62)
        c = uni(p, couleur * 0.85) * (1 + 0.35 * fin)[:, None]
        return np.clip(c, 0, 1), np.full(len(p), 0.62, F), np.zeros(len(p), F), 0.0006 * fin

    return [Piece("barbe", "cheveux", forme, ((-0.09, -0.02, 1.52), (0.09, 0.12, 1.66)), 0.0028, 1500, os_seul("tete"), peindre)]


# --- Mains -----------------------------------------------------------------------------------
def main(fiche):
    gant = fiche.get("gants")
    fine = 0.90 if fiche.get("femme") else 1.0
    gros = 0.0014 if gant else 0.0
    x0 = EPAULE[0]

    def forme(p):
        q = p - F([x0, 0, 0])
        d = v.colonne(
            q,
            [
                (0.784, -0.003, 0.002, 0.0125 * fine, 0.042 * fine, 0.040 * fine),
                (0.815, -0.002, 0.002, 0.0145 * fine, 0.043 * fine, 0.040 * fine),
                (0.848, 0, 0.002, 0.0165 * fine, 0.036 * fine, 0.034 * fine),
                (0.880, 0, 0, 0.0195 * fine, 0.0280 * fine, 0.0275 * fine),
                (0.930, 0, 0, 0.0230 * fine, 0.0300 * fine, 0.0300 * fine),
                (0.985, 0, 0, 0.0245 * fine, 0.0275 * fine, 0.0275 * fine),
            ],
            n=2.4,
        ) - gros
        for y, l, r in ((0.031, 0.074, 0.0086), (0.0105, 0.083, 0.0089), (-0.0105, 0.077, 0.0085), (-0.030, 0.060, 0.0076)):
            y, r = y * fine, r * fine
            a = (-0.003, y, 0.792)
            b = (-0.007, y * 1.02, 0.792 - l * 0.46)
            c = (-0.016, y * 1.0, 0.792 - l * 0.76)
            e = (-0.026, y * 0.97, 0.792 - l * 0.99)
            doigt = v.union(v.capsule(q, a, b, r * 1.05, r), v.capsule(q, b, c, r, r * 0.92), 0.002)
            doigt = v.union(doigt, v.capsule(q, c, e, r * 0.92, r * 0.80), 0.002)
            doigt = v.union(doigt, v.ellipsoide(q, a, (r * 1.15, r, r)), 0.004)  # jointure
            d = v.union(d, doigt - gros, 0.0035)
        pouce = v.union(
            v.capsule(q, (-0.006, 0.026, 0.855), (-0.013, 0.050, 0.822), 0.0135 * fine, 0.0110 * fine),
            v.capsule(q, (-0.013, 0.050, 0.822), (-0.019, 0.057, 0.790), 0.0102 * fine, 0.0086 * fine),
            0.004,
        )
        pouce = v.union(pouce, v.capsule(q, (-0.019, 0.057, 0.790), (-0.024, 0.058, 0.768), 0.0088 * fine, 0.0072 * fine), 0.002)
        d = v.union(d, pouce - gros, 0.008)
        if gant:
            d = v.union(d, v.colonne(q, [(0.895, 0, 0, 0.027, 0.034, 0.034), (0.925, 0, 0, 0.030, 0.037, 0.037)]), 0.004)
        return d

    peau = rgb(fiche["peau"])

    def peindre(p, n):
        q = p - F([x0, 0, 0])
        zero = np.zeros(len(p), F)
        if gant:
            grain = v.nuage(p, 0.004, 71)
            c = uni(p, gant) * (1 + 0.10 * grain)[:, None]
            c = melange(c, uni(p, "#c9c6bf"), 0.9 * v.bosse(q[:, 2], 0.893, 0.0016))
            return np.clip(c, 0, 1), 0.52 + 0.08 * grain, zero, 0.0004 * grain
        c = uni(p, peau) * (1 - F([0.015, 0.05, 0.06]) * v.marche(0.94, 0.88, q[:, 2])[:, None])
        paume = v.marche(0.0, -0.010, q[:, 0]) * (q[:, 2] < 0.865)
        c = c * (1 + F([0.05, 0.0, 0.01]) * paume[:, None])
        jointure = 0.0
        for z in (0.790, 0.756, 0.734):
            jointure = jointure + v.bosse(q[:, 2], z, 0.005) * (n[:, 0] > 0.2)
        c = c * (1 - F([0.05, 0.13, 0.13]) * np.clip(jointure, 0, 1)[:, None])
        c = c * (1 + 0.05 * v.nuage(p, 0.015, 72)[:, None])
        ongle = (q[:, 2] < 0.734) * v.marche(0.35, 0.6, n[:, 0]) * v.marche(0.728, 0.722, q[:, 2])
        c = c + F([0.05, 0.03, 0.03]) * ongle[:, None]
        rug = 0.58 - 0.2 * ongle
        return np.clip(c, 0, 1), rug, zero, 0.00012 * v.nuage(p, 0.0025, 73, 2)

    matiere = "cuir" if gant else "peau"
    return Piece("main", matiere, forme, ((x0 - 0.055, -0.065, 0.69), (x0 + 0.05, 0.085, 0.985)), 0.0030, 1500, os_main, peindre, True)


# --- Vêtements -------------------------------------------------------------------------------
def tissage(p, pas=0.0011):
    """Trame fine d'un tissu, de −1 à 1."""
    return np.sin(p[:, 2] * 2 * np.pi / pas) * np.sin((p[:, 0] + p[:, 1]) * 2 * np.pi / pas)


def plis_manche(p, force):
    """Plis serrés au coude et au poignet."""
    z = p[:, 2]
    a = np.arctan2(p[:, 1], p[:, 0] - EPAULE[0])
    onde = np.sin((z + 0.014 * np.sin(a * 2 + 1) + 0.008 * np.sin(a * 3) + 0.016 * v.bruit(p, 0.06, 82)) * 2 * np.pi / 0.040)
    ou = 0.9 * v.bosse(z, COUDE_Z, 0.050) + 0.8 * v.bosse(z, POIGNET_Z + 0.055, 0.032) + 0.05
    return force * ou * onde * np.clip(0.45 + 0.9 * v.bruit(p, 0.05, 80), 0, 1.2)


def plis_jambe(p, force):
    """Plis derrière le genou, en bas du pantalon et à l'aine."""
    x, y, z = np.abs(p[:, 0]) - HANCHE_X, p[:, 1], p[:, 2]
    a = np.arctan2(y, x)
    onde = np.sin((z + 0.018 * np.sin(a * 2 + 0.5) + 0.010 * np.sin(a * 3 + cote(p[:, 0])) + 0.020 * v.bruit(p, 0.08, 83)) * 2 * np.pi / 0.052)
    genou = v.bosse(z, GENOU_Z, 0.060) * (0.45 + 0.55 * (y < 0))
    bas = 1.15 * v.bosse(z, 0.135, 0.055)
    aine = 0.22 * v.bosse(z + 0.35 * np.abs(x), 0.84, 0.05) * (y > 0)
    d = force * (genou + bas + 0.03) * onde * np.clip(0.45 + 0.9 * v.bruit(p, 0.06, 81), 0, 1.2)
    return d + force * aine * np.sin((z - 0.8 * np.abs(p[:, 0])) * 2 * np.pi / 0.035)


def buste(fiche, jeu):
    """Tronc habillé, à `jeu` mètres du corps."""
    femme, carr, ventre = fiche.get("femme", False), fiche.get("carrure", 0.0), fiche.get("ventre", 0.0)
    if femme:
        lignes = [
            (0.840, 0, -0.010, 0.166, 0.092, 0.112),
            (0.920, 0, -0.010, 0.175, 0.096, 0.122),
            (1.000, 0, -0.006, 0.156, 0.094, 0.098),
            (1.100, 0, -0.004, 0.128, 0.088, 0.078),
            (1.200, 0, -0.006, 0.136, 0.096, 0.086),
            (1.290, 0, -0.010, 0.152, 0.102, 0.096),
            (1.360, 0, -0.016, 0.162, 0.092, 0.094),
            (1.405, 0, -0.022, 0.148, 0.074, 0.082),
            (1.440, 0, -0.024, 0.102, 0.059, 0.068),
            (1.465, 0, -0.024, 0.066, 0.052, 0.059),
            (1.490, 0, -0.022, 0.052, 0.050, 0.055),
        ]
    else:
        lignes = [
            (0.840, 0, -0.008, 0.160, 0.092, 0.106),
            (0.920, 0, -0.008, 0.166, 0.098, 0.114),
            (1.000, 0, -0.004, 0.156, 0.098, 0.096),
            (1.100, 0, -0.002, 0.146, 0.098, 0.084),
            (1.200, 0, -0.004, 0.153, 0.104, 0.092),
            (1.290, 0, -0.010, 0.166, 0.114, 0.104),
            (1.360, 0, -0.018, 0.176, 0.108, 0.104),
            (1.405, 0, -0.024, 0.160, 0.086, 0.092),
            (1.440, 0, -0.024, 0.114, 0.068, 0.076),
            (1.465, 0, -0.024, 0.074, 0.058, 0.066),
            (1.492, 0, -0.022, 0.058, 0.055, 0.060),
        ]
    lignes = np.array(lignes)
    haut = v.marche(1.05, 1.35, lignes[:, 0])
    lignes[:, 3] += carr * (0.004 + 0.012 * haut) * (lignes[:, 0] < 1.44)
    lignes[:, 4] += ventre * 0.055 * v.bosse(lignes[:, 0], 1.08, 0.13) + carr * 0.008 * haut
    lignes[:, 3] += ventre * 0.026 * v.bosse(lignes[:, 0], 1.05, 0.13)

    def forme(p):
        d = v.colonne(p, lignes, n=2.25)
        if femme:
            q = p.copy()
            q[:, 0] = np.abs(q[:, 0])
            d = v.union(d, v.ellipsoide(q, (0.070, 0.070, 1.285), (0.060, 0.052, 0.060)), 0.030)
        elif carr > 0:
            q = p.copy()
            q[:, 0] = np.abs(q[:, 0])
            d = v.union(d, v.ellipsoide(q, (0.075, 0.078, 1.335), (0.075, 0.030, 0.045)), 0.035)
        return d - jeu

    return forme


def bras(fiche, jeu, bouffe=0.0):
    fin = 0.84 if fiche.get("femme") else 1.0 + 0.10 * fiche.get("carrure", 0)
    x0 = EPAULE[0]
    lignes = [
        (0.880, x0, 0.000, 0.0265, 0.0300, 0.0300),
        (0.940, x0, 0.000, 0.0300, 0.0340, 0.0340),
        (1.040, x0, 0.000, 0.0385, 0.0410, 0.0410),
        (1.110, x0, 0.002, 0.0420, 0.0420, 0.0420),
        (1.150, x0, 0.000, 0.0410, 0.0420, 0.0430),
        (1.240, x0, 0.000, 0.0425, 0.0500, 0.0465),
        (1.320, x0 - 0.004, -0.004, 0.0445, 0.0530, 0.0520),
        (1.370, x0 - 0.013, -0.010, 0.0415, 0.0510, 0.0520),
        (1.398, x0 - 0.026, -0.014, 0.0350, 0.0430, 0.0450),
        (1.414, x0 - 0.046, -0.017, 0.0270, 0.0310, 0.0340),
        (1.425, x0 - 0.068, -0.018, 0.0140, 0.0170, 0.0190),
    ]
    lignes = np.array(lignes)
    lignes[:, 3:] *= fin
    lignes[:, 3:] += jeu * (1 - 0.45 * v.marche(1.30, 1.43, lignes[:, 0]))[:, None]
    lignes[:, 3:] += bouffe * v.bosse(lignes[:, 0], 1.0, 0.09)[:, None]
    return lambda p: v.colonne(p, lignes)


def jambes(fiche, jeu, bas, coupe):
    """Pantalon : bassin et deux jambes. `coupe` : m ajoutés au bas de la jambe."""
    femme, carr = fiche.get("femme", False), fiche.get("carrure", 0.0)
    f = 0.97 if femme else 1.0 + 0.05 * carr
    x0 = HANCHE_X
    lignes = np.array(
        [
            (bas, x0, -0.006, 0.040, 0.046, 0.050),
            (0.160, x0, -0.008, 0.042, 0.046, 0.054),
            (0.330, x0, -0.014, 0.053, 0.050, 0.066),
            (0.420, x0, -0.008, 0.053, 0.052, 0.058),
            (0.500, x0, 0.000, 0.056, 0.060, 0.054),
            (0.600, x0, 0.000, 0.066, 0.070, 0.066),
            (0.720, x0, 0.000, 0.078, 0.082, 0.080),
            (0.820, x0, -0.002, 0.086, 0.090, 0.094),
            (0.920, x0 - 0.010, -0.006, 0.084, 0.088, 0.102),
        ]
    )
    lignes[:, 3:] *= f
    lignes[:, 3:] += jeu + coupe * v.marche(0.60, 0.15, lignes[:, 0])[:, None]
    tronc = buste(fiche, jeu)

    def forme(p):
        q = p.copy()
        q[:, 0] = np.abs(q[:, 0])
        d = v.colonne(q, lignes)
        # Un sillon garde les deux jambes séparées jusqu'à l'entrejambe.
        d = np.maximum(d, np.where(q[:, 2] < 0.80, 0.0035 - q[:, 0], -1.0))
        haut = np.maximum(tronc(p), 0.800 - p[:, 2] + 0.10 * np.clip(np.abs(p[:, 0]) - 0.02, 0, 1))
        return v.union(d, haut, 0.020)

    return forme


def bas(fiche):
    genre, couleur = fiche["bas"][:2]
    c0 = rgb(couleur)
    femme = fiche.get("femme", False)
    cfg = {
        "jean": (0.004, 0.055, 0.006, 0.0042),
        "slim": (0.001, 0.075, 0.003, 0.0034),
        "cargo": (0.010, 0.060, 0.012, 0.0062),
        "chino": (0.005, 0.070, 0.003, 0.0038),
        "combinaison": (0.009, 0.060, 0.008, 0.0060),
        "jogging": (0.010, 0.080, -0.004, 0.0060),
    }[genre]
    jeu, fin, coupe, pli = cfg
    base = jambes(fiche, jeu, fin, coupe)
    ceinture = 0.990

    def forme(p):
        d = base(p) + plis_jambe(p, pli) * 0.9
        if genre == "cargo":
            q = p.copy()
            q[:, 0] = np.abs(q[:, 0])
            poche = v.boite(q, (HANCHE_X + 0.076, -0.010, 0.610), (0.014, 0.056, 0.080), 0.011)
            rabat = v.boite(q, (HANCHE_X + 0.080, -0.010, 0.675), (0.0145, 0.059, 0.022), 0.008)
            d = v.union(d, v.union(poche, rabat), 0.004)
        if genre == "jogging":
            d = d - 0.004 * v.bosse(p[:, 2], fin + 0.012, 0.014)
        d = np.maximum(d, p[:, 2] - ceinture)
        return np.maximum(d, fin - p[:, 2])

    def peindre(p, n):
        x, y, z = np.abs(p[:, 0]), p[:, 1], p[:, 2]
        xl = x - HANCHE_X
        zero = np.zeros(len(p), F)
        gros, trame = v.nuage(p, 0.09, 90), tissage(p, 0.0016)
        c = uni(p, c0) * (1 + 0.05 * gros)[:, None]
        relief = 0.00012 * trame
        cout = np.zeros(len(p), F)
        # Coutures : côtés, entrejambe, ourlet, ceinture, braguette, poches.
        a = np.arctan2(y, xl)
        cote_ = np.minimum(np.abs(a), np.abs(np.abs(a) - np.pi)) * 0.07
        cout = np.maximum(cout, v.bosse(cote_, 0, 0.0016) * (z < 0.96))
        cout = np.maximum(cout, v.bosse(z, fin + 0.020, 0.0014))
        cout = np.maximum(cout, v.bosse(z, ceinture - 0.040, 0.0016))
        poche = np.hypot((x - 0.165) / 0.075, (z - 0.965) / 0.075)
        cout = np.maximum(cout, v.bosse(poche, 1, 0.022) * (y > 0) * (x < 0.17))
        cout = np.maximum(cout, v.bosse(p[:, 0], 0.022, 0.0015) * (y > 0) * (z > 0.845) * (z < 0.95))
        cout = np.maximum(cout, v.bosse(p[:, 0], 0, 0.0016) * (z > 0.80) * (z < 0.95))
        carre = np.maximum(np.abs(x - 0.075) / 0.050, np.abs(z - 0.895) / 0.055)
        cout = np.maximum(cout, v.bosse(carre, 1, 0.030) * (y < -0.03))
        rug = np.full(len(p), 0.86, F)
        if genre in ("jean", "slim"):
            # Denim délavé sur les cuisses et les genoux, fil clair en diagonale, usure.
            use = 0.75 * v.bosse(xl, 0.005, 0.045) * v.marche(0.05, 0.02, -y) * v.bosse(z, 0.68, 0.17)
            use += 0.5 * v.bosse(z, 0.50, 0.06) * (y > 0.02) + 0.3 * (y < -0.05) * v.bosse(z, 0.88, 0.07)
            use = np.clip(use * (0.75 + 0.5 * v.nuage(p, 0.03, 91)), 0, 1)
            diag = np.sin((z + x + y) * 2 * np.pi / 0.0021)
            c = c * (1 + 0.10 * diag + 0.10 * v.bruit(p, (0.002, 0.002, 0.02), 92))[:, None]
            c = melange(c, c * 0.45 + F([0.50, 0.55, 0.60]) * 0.62, 0.62 * use)
            fil = "#b9854a" if c0.mean() > 0.12 else "#4a4a4e"
            piqure = 0.55 + 0.45 * np.sign(np.sin((x + y + z) * 2 * np.pi / 0.0052))
            c = c * (1 - 0.35 * np.clip(cout, 0, 1))[:, None]
            double = np.maximum(v.bosse(cote_, 0.0045, 0.0011) * (z < 0.96), v.bosse(z, fin + 0.022, 0.0011))
            double = np.maximum(double, np.maximum(v.bosse(carre, 0.93, 0.014) * (y < -0.03), v.bosse(poche, 1.05, 0.012) * (y > 0) * (x < 0.17)))
            c = melange(c, uni(p, fil), np.clip(double * piqure, 0, 1) * 0.85)
            relief = relief + 0.00018 * diag
        else:
            c = c * (1 - 0.32 * np.clip(cout, 0, 1))[:, None]
            c = c * (1 + 0.05 * trame + 0.05 * v.bruit(p, 0.004, 93))[:, None]
        relief = relief + 0.0010 * cout
        # Bas de jambe un peu sali.
        sale = v.marche(0.22, 0.06, z) * (0.5 + 0.5 * v.nuage(p, 0.03, 94))
        c = melange(c, c * 0.72 + F([0.10, 0.085, 0.07]) * 0.5, 0.45 * np.clip(sale, 0, 1))
        return np.clip(c, 0, 1), rug, zero, relief

    r = 0.205
    return [Piece("bas", "tissu", forme, ((-r, -0.17, fin - 0.012), (r, 0.19, 1.0)), 0.0060, 9000, os_jambes, peindre, lissages=2)]


def haut(fiche):
    genre, couleur = fiche["haut"][:2]
    second = fiche["haut"][2] if len(fiche["haut"]) > 2 else "#d8d4cc"
    c0, c1 = rgb(couleur), rgb(second)
    femme = fiche.get("femme", False)
    # jeu, bas du vêtement, bas de la manche, plis
    jeu, fin, manche, pli = {
        "tshirt": (0.006, 0.900, 1.215, 0.0030),
        "chemise": (0.009, 0.885, 0.895, 0.0044),
        "sweat": (0.015, 0.905, 0.885, 0.0058),
        "blouson": (0.013, 0.925, 0.885, 0.0050),
        "doudoune": (0.017, 0.915, 0.890, 0.0030),
        "combinaison": (0.011, 0.940, 0.885, 0.0052),
        "gilet": (0.015, 0.905, 1.215, 0.0030),
    }[genre]
    tronc = buste(fiche, jeu)
    col = 1.472 if genre in ("tshirt", "sweat") else 1.478
    epais = genre in ("sweat", "blouson", "doudoune", "combinaison", "chemise")

    def plis_tronc(p):
        x, y, z = p[:, 0], p[:, 1], p[:, 2]
        a = np.arctan2(y, x)
        taille = v.bosse(z, 1.04, 0.09)
        onde = np.sin((z + 0.020 * np.sin(a * 2 + 0.7) + 0.011 * np.sin(a * 5)) * 2 * np.pi / 0.050)
        # Plis en étoile depuis l'aisselle.
        ax = np.abs(x) - 0.150
        rayons = np.sin(np.arctan2(z - 1.33, -ax) * 11 + 1.3 * cote(x))
        aisselle = rayons * v.bosse(np.hypot(ax, z - 1.33), 0.055, 0.045)
        return pli * v.marche(1.45, 1.37, z) * (0.6 * taille * onde * np.clip(0.4 + v.bruit(p, 0.07, 84), 0, 1.2) + 0.28 * aisselle + 0.5 * v.nuage(p, 0.10, 100, 2))

    def boudins(p, pas):
        return np.abs(np.sin(p[:, 2] * np.pi / pas)) ** 0.6

    def forme(p):
        x, y, z = p[:, 0], p[:, 1], p[:, 2]
        d = tronc(p)
        if genre in ("doudoune", "gilet"):
            d = d - 0.013 * (boudins(p, 0.062) - 0.5) * v.marche(1.47, 1.40, z)
        d = d + plis_tronc(p)
        if genre in ("sweat", "blouson"):  # bord-côte serré
            serre = v.bosse(z, fin + 0.020, 0.026)
            d = d + 0.011 * serre - 0.007 * v.bosse(z, fin + 0.072, 0.030)
        if genre == "tshirt" or genre == "chemise":
            d = d - 0.004 * v.marche(1.02, fin, z) - 0.009 * v.marche(1.03, 0.97, z)  # par-dessus le pantalon
        if genre == "sweat":  # poche kangourou
            bord = 0.112 - 0.55 * np.clip(z - 1.005, 0, 1)
            d = d - 0.006 * v.marche(bord + 0.004, bord - 0.004, np.abs(x)) * v.marche(1.082, 1.074, z) * v.marche(0.944, 0.952, z) * (y > 0)
        d = np.maximum(d, fin - z)
        d = np.maximum(d, z - col - 0.02 * v.marche(0.04, -0.05, y))
        # Encolure : le vêtement est creux autour du cou.
        encolure = v.colonne(
            p,
            [
                (1.435, 0, 0.000, 0.052, 0.052, 0.050),
                (1.465, 0, -0.012, 0.066, 0.068, 0.062),
                (1.530, 0, -0.018, 0.084, 0.092, 0.074),
            ],
        )
        if genre in ("tshirt", "sweat", "gilet"):
            d = v.creux(d, encolure, 0.004)
        return d

    def ouverture(p):
        """Distance à la fermeture, devant."""
        return np.where(p[:, 1] > 0, np.abs(p[:, 0]), 1.0)

    def peindre(p, n):
        x, y, z = p[:, 0], p[:, 1], p[:, 2]
        ax = np.abs(x)
        en_manche = p[:, 3] > 0.5 if p.shape[1] > 3 else np.zeros(len(p), bool)  # 4e colonne : manche
        gros, trame = v.nuage(p[:, :3], 0.08, 110), tissage(p, 0.0015)
        q = p[:, :3]
        c = uni(q, c0) * (1 + 0.045 * gros)[:, None]
        rug, metal, relief = np.full(len(p), 0.88, F), np.zeros(len(p), F), 0.00010 * trame
        ourlet = np.where(en_manche, z - manche, z - fin)
        cout = v.bosse(ourlet, 0.020, 0.0013) if genre in ("tshirt", "chemise") else np.zeros(len(p), F)
        ferm = np.where(en_manche, 1.0, ouverture(q))
        if genre == "tshirt":
            motif = fiche.get("motif")
            if motif:
                m = motifs(motif, x, z) * (y > 0) * ~en_manche
                c = melange(c, uni(q, c1) * (1 + 0.12 * v.nuage(q, 0.01, 111))[:, None], m * 0.92)
            c = melange(c, c * 0.80, v.marche(0.012, 0.010, np.abs(z - 1.452 - 0.35 * (y < 0) * 0.02)) * ~en_manche * (ax < 0.10) * 0.6)
        elif genre == "chemise":  # carreaux
            u = np.where(en_manche, np.arctan2(y, x - EPAULE[0] * cote(x)) * 0.05, np.arctan2(x, y + 1e-6) * 0.14)
            def bandes(t, pas):
                f_ = np.abs(((t / pas) % 1) - 0.5) * 2
                return v.marche(0.48, 0.52, f_)
            h_, l_ = bandes(z, 0.056), bandes(u, 0.056)
            fil = np.maximum(v.bosse(((z / 0.056) % 1), 0.5, 0.03), v.bosse(((u / 0.056) % 1), 0.5, 0.03))
            sombre = c1
            c = uni(q, c0) * (1 - 0.0 * h_)[:, None]
            c = melange(c, uni(q, sombre), 0.5 * h_ + 0.5 * l_)
            c = melange(c, uni(q, "#e4ddcf"), 0.55 * fil)
            c = c * (1 + 0.05 * trame + 0.04 * gros)[:, None]
            cout = np.maximum(cout, 0.8 * v.bosse(ferm, 0.016, 0.0014))
            bouton = v.marche(0.0062, 0.0050, np.hypot(ferm, ((z - 0.93 + 0.0425) % 0.085) - 0.0425)) * (z < 1.45)
            c = melange(c, uni(q, "#efe9dd"), bouton)
            rug = rug - 0.4 * bouton
        elif genre == "sweat":
            cotes = np.sin(np.where(en_manche, np.arctan2(y, ax - EPAULE[0]) * 34, np.arctan2(y, x) * 110))
            bord = v.marche(0.046, 0.042, ourlet)
            c = c * (1 - 0.14 * bord * (cotes > 0) - 0.06 * bord)[:, None]
            relief = relief + 0.0009 * bord * cotes
            cout = np.maximum(cout, v.bosse(ourlet, 0.045, 0.0016))
            motif = fiche.get("motif")
            if motif:
                m = motifs(motif, x, z) * (y > 0) * ~en_manche
                c = melange(c, uni(q, c1), m * 0.92)
            c = c * (1 + 0.05 * v.bruit(q, 0.0022, 112))[:, None]
        elif genre == "blouson":  # cuir
            grain = v.nuage(q, 0.0035, 113)
            use = np.clip(v.marche(0.15, 0.75, v.nuage(q, 0.045, 114) + 0.35), 0, 1)
            c = c * (1 + 0.10 * grain)[:, None]
            c = melange(c, c * 1.5 + 0.03, 0.35 * use)
            rug = 0.46 + 0.12 * grain - 0.06 * use
            relief = relief * 0 + 0.0003 * grain
            bord = v.marche(0.046, 0.042, ourlet)
            cotes = np.sin(np.arctan2(y, np.where(en_manche, ax - EPAULE[0], x)) * np.where(en_manche, 34, 110))
            c = melange(c, uni(q, c0 * 0.55) * (1 - 0.2 * (cotes > 0))[:, None], bord)
            rug = np.where(bord > 0.5, 0.9, rug)
            relief = relief + 0.0008 * bord * cotes
            empiece = v.bosse(z, 1.375 + 0.05 * ax, 0.0016) * ~en_manche + v.bosse(ax, 0.118, 0.0016) * (z < 1.37) * ~en_manche
            biais = v.bosse((z - 1.02) - 0.9 * (ax - 0.085), 0, 0.0022) * (np.abs(ax - 0.085) < 0.035) * (y > 0) * ~en_manche
            cout = np.maximum(cout, np.clip(empiece, 0, 1))
            metal = np.maximum(metal, np.clip(biais, 0, 1))
        elif genre in ("doudoune", "gilet"):
            sur = ~en_manche if genre == "gilet" else np.ones(len(p), bool)
            creux_ = v.marche(0.40, 0.05, np.abs(np.sin(z * np.pi / 0.062)))
            c = c * (1 - 0.35 * creux_ * sur)[:, None]
            froisse = v.nuage(q, (0.012, 0.012, 0.03), 115)
            relief = 0.0011 * froisse * sur - 0.0016 * creux_ * sur
            rug = np.where(sur, 0.42 + 0.08 * froisse, 0.9)
            if genre == "gilet":  # manches du t-shirt dessous
                c = np.where(sur[:, None], c, uni(q, c1) * (1 + 0.04 * gros)[:, None])
        elif genre == "combinaison":
            bande = v.marche(0.030, 0.027, np.abs(ax - 0.108)) * ~en_manche * (y > -1)
            bm = v.marche(0.45, 0.38, np.abs(np.arctan2(y, ax - EPAULE[0]))) * en_manche
            c = melange(c, uni(q, c1), np.clip(bande * (z < 1.44) + bm, 0, 1))
            c = c * (1 + 0.05 * trame)[:, None]
            cout = np.maximum(cout, v.bosse(z, 1.375, 0.0016) * ~en_manche)
            ecusson = v.marche(0.0, -0.002, v.boite(np.stack([x - 0.0, z - 1.31, z * 0], 1), (0.062, 0, 0), (0.030, 0.016, 1), 0.004))
            c = melange(c, uni(q, "#e9e6df"), ecusson * (y > 0) * ~en_manche)
        if genre in ("blouson", "doudoune", "gilet", "combinaison"):  # fermeture éclair
            z_ = v.marche(0.0032, 0.0026, ferm)
            dents = 0.5 + 0.5 * np.sign(np.sin(z * 2 * np.pi / 0.0036))
            c = melange(c, uni(q, "#1b1b1d"), v.marche(0.0078, 0.0068, ferm))
            c = melange(c, uni(q, "#a9a69e") * (0.55 + 0.45 * dents)[:, None], z_)
            metal = np.maximum(metal, z_ * dents)
            rug = np.where(z_ > 0.5, 0.35, rug)
            relief = relief + 0.0010 * z_ * dents
            cout = np.maximum(cout, 0.8 * v.bosse(ferm, 0.017, 0.0014))
        c = melange(c, uni(q, "#a9a69e"), metal * (genre == "blouson"))
        c = c * (1 - 0.32 * np.clip(cout, 0, 1))[:, None]
        relief = relief - 0.0009 * np.clip(cout, 0, 1)
        return np.clip(c, 0, 1), np.clip(rug, 0.05, 1), metal.astype(F), relief

    matiere = {"blouson": "cuir", "doudoune": "nylon", "gilet": "nylon"}.get(genre, "tissu")
    larg = 0.235 + 0.02 * fiche.get("carrure", 0)
    prof = 0.19 + 0.07 * fiche.get("ventre", 0)
    out = [
        Piece("haut", matiere, forme, ((-larg, -0.19, fin - 0.012), (larg, prof, 1.515)), 0.0060, 8500, os_tronc, peindre, lissages=2)
    ]

    # Manches : une pièce chacune, qui entre dans l'emmanchure.
    jm = jeu + (0.004 if epais else 0.006 if genre == "tshirt" else 0.004)
    if genre == "gilet":
        jm = 0.010
    corps_bras = bras(fiche, jm, 0.006 if genre == "sweat" else 0.0)

    def manches(p):
        z = p[:, 2]
        d = corps_bras(p)
        if genre == "doudoune":
            d = d - 0.010 * (boudins(p, 0.062) - 0.6) * v.marche(1.40, 1.28, z)
        if manche > 1.1:  # manche courte évasée
            a = np.arctan2(p[:, 1], p[:, 0] - EPAULE[0])
            d = d - 0.006 * v.marche(1.36, manche, z) + 0.0025 * np.sin(a * 3 + z * 40)
        else:
            d = d + plis_manche(p, pli)
        if genre in ("sweat", "blouson"):
            d = d + 0.010 * v.bosse(z, manche + 0.018, 0.026) - 0.004 * v.bosse(z, manche + 0.068, 0.028)
        d = np.maximum(d, manche - z)
        # Creuse le bout de la manche : on voit le tissu, pas un bouchon.
        trou = v.capsule(p, (EPAULE[0], 0, manche - 0.02), (EPAULE[0], 0, manche + 0.016), 0.030 if manche < 1.1 else 0.0425 * (0.84 if femme else 1.0) + jm - 0.0035)
        return v.creux(d, trou, 0.002)

    def peindre_manche(p, n):
        return peindre(np.concatenate([p, np.ones((len(p), 1), F)], axis=1), n)

    b = ((0.10, -0.115, manche - 0.012), (0.30, 0.10, 1.485))
    out.append(
        Piece("manche", "tissu" if genre == "gilet" else matiere, manches, b, 0.0052, 1400 if manche > 1.1 else 3000, os_bras, peindre_manche, True, 2)
    )
    if manche > 1.1:
        out.append(avant_bras(fiche))
    if genre == "sweat":
        out.append(capuche(fiche, c0, jeu))
    if genre in ("chemise", "blouson", "combinaison", "doudoune"):
        out.append(col_(fiche, genre, c0, c1, jeu))
    if genre in ("blouson", "chemise") or genre == "gilet":
        out.append(encolure_tshirt(fiche, second if genre == "gilet" else fiche.get("dessous", "#d9d6cf")))
    return out


def motifs(nom, x, z):
    """Imprimés originaux, sur la poitrine."""
    if nom == "virage":  # route en lacet et soleil
        r = np.hypot(x, z - 1.285)
        disque = v.marche(0.072, 0.070, r)
        route = v.marche(0.012, 0.010, np.abs(x - 0.030 * np.sin((z - 1.21) * 55) * (1 - (z - 1.21) * 3)))
        monts = z < 1.262 + 0.030 * np.abs(((x * 14) % 1) - 0.5) * 2
        return disque * np.where(monts, 1 - route, v.marche(0.030, 0.032, np.hypot(x - 0.02, z - 1.315)))
    if nom == "bandes":
        return ((np.abs(z - 1.300) < 0.013) | (np.abs(z - 1.262) < 0.006)).astype(F)
    if nom == "eclair":
        t = (z - 1.22) / 0.13
        axe = np.where(t > 0.5, 0.024 * (t - 0.5) * 2 - 0.012, 0.024 * t * 2 - 0.012)
        return ((np.abs(x - axe) < 0.014 * (0.35 + t * 0.9)) & (t > 0) & (t < 1)).astype(F)
    raise ValueError(f"motif « {nom} » inconnu ; motifs : virage, bandes, eclair")


def avant_bras(fiche):
    peau = rgb(fiche["peau"])
    forme_bras = bras(fiche, -0.004)

    def forme(p):
        return np.maximum(forme_bras(p), np.maximum(0.93 - p[:, 2], p[:, 2] - 1.30))

    tatoue = fiche.get("tatouage", False)

    def peindre(p, n):
        c = uni(p, peau) * (1 + 0.05 * v.nuage(p, 0.02, 120))[:, None]
        c = c * (1 - F([0.02, 0.08, 0.08]) * v.bosse(p[:, 2], COUDE_Z, 0.02)[:, None])
        poil = 0.0 if fiche.get("femme") else 0.10
        c = c * (1 - poil * (v.bruit(p, (0.0012, 0.0012, 0.006), 121) > 0.45) * v.marche(1.14, 1.05, p[:, 2]))[:, None]
        if tatoue:
            a = np.arctan2(p[:, 1], p[:, 0] - EPAULE[0])
            onde = np.sin(a * 3 + 6 * np.sin(p[:, 2] * 38)) + np.sin(p[:, 2] * 210 + 2 * a)
            encre = v.marche(0.25, 0.45, onde) * v.marche(0.94, 0.955, p[:, 2]) * v.marche(1.125, 1.11, p[:, 2])
            c = melange(c, uni(p, "#27323a"), 0.72 * encre)
        return np.clip(c, 0, 1), np.full(len(p), 0.55, F), np.zeros(len(p), F), 0.0001 * v.nuage(p, 0.003, 122, 2)

    return Piece("avant_bras", "peau", forme, ((0.13, -0.075, 0.92), (0.26, 0.075, 1.31)), 0.0050, 900, os_bras, peindre, True)


def capuche(fiche, c0, jeu):
    """Capuche posée sur le dos, et cordons."""

    def forme(p):
        q = p.copy()
        q[:, 0] = np.abs(q[:, 0])
        # Boudin autour du cou, qui remonte derrière.
        a = np.arctan2(q[:, 0], q[:, 1] + 0.020)
        t = a / np.pi  # 0 devant, 1 derrière
        rayon = 0.074 + 0.022 * t
        zc = 1.462 + 0.034 * v.marche(0.15, 0.8, t)
        ro = 0.017 + 0.020 * v.marche(0.2, 0.9, t)
        h = np.hypot(q[:, 0], q[:, 1] + 0.020)
        d = np.hypot(h - rayon, (q[:, 2] - zc) * 0.85) - ro
        poche = v.ellipsoide(q, (0, -0.128, 1.425), (0.105, 0.040, 0.085))
        d = v.union(d, poche, 0.030) + 0.0035 * v.nuage(p, (0.05, 0.05, 0.03), 130, 2)
        d = v.creux(d, v.ellipsoide(q, (0, -0.104, 1.505), (0.062, 0.026, 0.055)), 0.012)
        cordon = v.capsule(q, (0.040, 0.082 + jeu, 1.445), (0.046, 0.112 + jeu, 1.300), 0.0032)
        return v.union(d, cordon, 0.001)

    def peindre(p, n):
        cordon = (p[:, 1] > 0.05) & (p[:, 2] < 1.440)
        c = uni(p, c0) * (1 + 0.05 * v.nuage(p, 0.05, 131) + 0.04 * tissage(p))[:, None]
        c = np.where(cordon[:, None], uni(p, "#dcd8cf"), c)
        return np.clip(c, 0, 1), np.full(len(p), 0.9, F), np.zeros(len(p), F), 0.0001 * tissage(p)

    return Piece("capuche", "tissu", forme, ((-0.135, -0.185, 1.28), (0.135, 0.15, 1.56)), 0.0050, 3200, os_col, peindre)


def os_col(p):
    """Col et capuche : tiennent au torse, bougent un peu avec la tête."""
    tete = 0.35 * v.marche(1.46, 1.54, p[:, 2])
    return {"torse": 1 - tete, "tete": tete}


def col_(fiche, genre, c0, c1, jeu):
    droit = genre in ("blouson", "combinaison", "doudoune")
    haut_ = {"blouson": 1.520, "combinaison": 1.508, "doudoune": 1.535, "chemise": 1.505}[genre]
    e = {"doudoune": 0.0105, "blouson": 0.0050}.get(genre, 0.0034)

    def forme(p):
        x, y, z = p[:, 0], p[:, 1], p[:, 2]
        ferme = 0.0 if genre in ("combinaison", "doudoune") else 0.030
        t = (z - 1.45) / 0.07
        cx, cy = 0.0, -0.018 + 0.010 * t
        rx, ry = 0.071 - 0.004 * t, 0.072 + 0.004 * t
        h = np.sqrt((x / rx) ** 2 + ((y - cy) / ry) ** 2)
        d = np.abs(h - 1) * 0.071 - e
        pente = haut_ - 0.020 * v.marche(-0.02, 0.06, y)
        d = v.inter(d, np.maximum(1.425 - z, z - pente), 0.004)
        if ferme:
            ouvert = ferme * np.clip((z - 1.40) / 0.08, 0, 1.6)
            d = np.maximum(d, np.where(y > 0, ouvert - np.abs(x), -1))
        if genre == "chemise":  # rabats
            q = p.copy()
            q[:, 0] = np.abs(x)
            rabat = np.abs(np.sqrt((x / 0.083) ** 2 + ((y + 0.016) / 0.086) ** 2) - 1) * 0.083 - 0.0028
            bas_ = 1.462 - 0.030 * v.marche(0.0, 0.06, y) * v.marche(0.0, 0.035, np.abs(x))
            rabat = v.inter(rabat, np.maximum(bas_ - z, z - haut_ + 0.004), 0.003)
            d = v.union(d, np.maximum(rabat, np.where(y > 0, 0.012 - np.abs(x), -1)), 0.003)
        return d

    def peindre(p, n):
        z = p[:, 2]
        c = uni(p, c0 * (1.0 if genre != "chemise" else 0.5) + (c1 * 0.5 if genre == "chemise" else 0))
        if genre == "combinaison":
            c = uni(p, c1)
        grain = v.nuage(p, 0.004, 140)
        c = c * (1 + 0.08 * grain)[:, None]
        rug = {"blouson": 0.48, "doudoune": 0.45}.get(genre, 0.88) + 0.08 * grain
        return np.clip(c, 0, 1), rug, np.zeros(len(p), F), 0.0003 * grain

    matiere = {"blouson": "cuir", "doudoune": "nylon"}.get(genre, "tissu")
    return Piece("col", matiere, forme, ((-0.105, -0.115, 1.415), (0.105, 0.10, 1.545)), 0.0036, 1300, os_col, peindre)


def encolure_tshirt(fiche, couleur):
    """T-shirt aperçu sous un col ouvert."""
    tronc = buste(fiche, 0.0005)

    def forme(p):
        d = np.maximum(tronc(p), np.maximum(1.32 - p[:, 2], p[:, 2] - 1.470))
        trou = v.colonne(p, [(1.41, 0, 0, 0.045, 0.045, 0.045), (1.50, 0, -0.018, 0.074, 0.084, 0.070)])
        return v.creux(d, trou, 0.004)

    def peindre(p, n):
        c = uni(p, couleur) * (1 + 0.04 * v.nuage(p, 0.03, 141))[:, None]
        return np.clip(c, 0, 1), np.full(len(p), 0.9, F), np.zeros(len(p), F), 0.0001 * tissage(p)

    return Piece("dessous", "tissu", forme, ((-0.20, -0.13, 1.31), (0.20, 0.13, 1.48)), 0.0060, 700, os_tronc, peindre)


# --- Chaussures ------------------------------------------------------------------------------
def chaussure(fiche):
    genre, couleur = fiche["chaussures"][:2]
    c0 = rgb(couleur)
    semelle = rgb(fiche["chaussures"][2] if len(fiche["chaussures"]) > 2 else "#e8e4da")
    x0 = HANCHE_X
    haute = genre == "bottes"
    k = 0.92 if fiche.get("femme") else 1.0
    bord = 0.030 if genre == "baskets" else 0.026

    def semelle_(p):
        y = (p[:, 1] - 0.040) / k + 0.040
        w = v.courbe(y, [-0.085, -0.070, -0.030, 0.030, 0.090, 0.135, 0.165, 0.182], [0.004, 0.026, 0.0345, 0.0345, 0.0465, 0.0440, 0.0290, 0.004]) * k
        axe = x0 + 0.004 * v.marche(0.0, 0.16, y)
        d = np.abs(p[:, 0] - axe) - w
        d = np.maximum(d * 0.85, np.maximum(-0.086 - y, y - 0.183))
        fond = 0.006 * v.marche(0.12, 0.18, y)
        return v.inter(d, np.maximum(fond - p[:, 2], p[:, 2] - bord), 0.005)

    def tige(p):
        q = p.copy()
        q[:, 1] = (q[:, 1] - 0.040) / k + 0.040
        d = v.colonne(
            q,
            [
                (-0.080, x0, 0.030, 0.022, 0.040, 0.030),
                (-0.045, x0, 0.030, 0.0335 * k, 0.066, 0.030),
                (0.000, x0, 0.030, 0.0340 * k, 0.078, 0.030),
                (0.040, x0, 0.028, 0.0365 * k, 0.064, 0.030),
                (0.085, x0 + 0.002, 0.026, 0.0440 * k, 0.044, 0.026),
                (0.130, x0 + 0.003, 0.024, 0.0425 * k, 0.032, 0.022),
                (0.170, x0 + 0.004, 0.022, 0.0230 * k, 0.018, 0.018),
            ],
            axe=1,
            n=2.3,
        )
        sommet = 0.250 if haute else 0.112
        cheville = v.colonne(
            p,
            [
                (0.040, x0, -0.012, 0.0360, 0.050, 0.050),
                (0.085, x0, -0.014, 0.0375, 0.044, 0.046),
                (0.130, x0, -0.012, 0.0410, 0.044, 0.050),
                (0.260, x0, -0.012, 0.0520, 0.052, 0.062),
            ],
        )
        cheville = np.maximum(cheville, p[:, 2] - sommet - 0.10 * (p[:, 1] + 0.01) * (not haute))
        d = v.union(d, cheville, 0.018)
        d = np.maximum(d, 0.012 - p[:, 2])
        trou = v.capsule(p, (x0, -0.012, sommet - 0.018), (x0, -0.012, sommet + 0.04), 0.031 if not haute else 0.044)
        d = v.creux(d, trou, 0.004)
        # Languette et laçage.
        s = np.clip((p[:, 1] - 0.020) / 0.075, 0, 1)
        if not haute or fiche["chaussures"][0] == "bottes":
            lacet = np.sin((p[:, 1] + 0.5 * p[:, 2]) * 2 * np.pi / 0.0155)
            zone = v.marche(0.021, 0.016, np.abs(p[:, 0] - x0)) * v.bosse(s, 0.5, 0.45) * (p[:, 2] > 0.045)
            d = d - 0.0022 * zone * (lacet > 0.2)
        return d

    def forme(p):
        return v.union(semelle_(p), tige(p), 0.0015)

    def peindre(p, n):
        y, z = p[:, 1], p[:, 2]
        est_semelle = z < bord + 0.0005
        grain = v.nuage(p, 0.004, 150)
        c = uni(p, c0) * (1 + 0.08 * grain)[:, None]
        rug, relief = 0.55 + 0.1 * grain, 0.0002 * grain
        lacet = np.sin((y + 0.5 * z) * 2 * np.pi / 0.0155) > 0.2
        zone = (np.abs(p[:, 0] - x0) < 0.018) & (y > 0.012) & (y < 0.105) & (z > 0.045) & (n[:, 2] > 0.1)
        if genre == "baskets":
            bout = v.marche(0.118, 0.122, y) * (z > bord)
            c = c * (1 - 0.12 * bout)[:, None]
            bande = v.marche(0.010, 0.008, np.abs((y - 0.035) - 0.9 * (z - 0.055))) * (np.abs(n[:, 0]) > 0.35) * (z < 0.085)
            talon = v.marche(-0.062, -0.066, y) * (z > bord)
            c = melange(c, uni(p, semelle), np.clip(bande + talon, 0, 1))
        c = np.where((zone & lacet)[:, None], uni(p, "#ece8df" if genre == "baskets" else "#3a2c1e"), c)
        c = np.where((zone & ~lacet)[:, None], c * 0.55, c)
        cs = uni(p, semelle) * (1 - 0.25 * v.marche(0.012, 0.0, z))[:, None]
        cs = cs * (1 - 0.18 * v.bosse(z, bord * 0.62, 0.0012))[:, None]
        c = np.where(est_semelle[:, None], cs, c)
        rug = np.where(est_semelle, 0.82, rug)
        sale = v.marche(0.045, 0.0, z) * (0.45 + 0.5 * v.nuage(p, 0.02, 151))
        c = melange(c, uni(p, "#6d6154"), np.clip(sale, 0, 1) * 0.40)
        return np.clip(c, 0, 1), rug, np.zeros(len(p), F), relief

    fond = ((x0 - 0.062, -0.095, -0.006), (x0 + 0.062, 0.195, 0.27 if haute else 0.135))
    return Piece("chaussure", "cuir", forme, fond, 0.0036, 2100, os_pied, peindre, True)


# --- Accessoires -----------------------------------------------------------------------------
def accessoires(fiche):
    out = []
    for nom, *reste in fiche.get("accessoires", []):
        couleur = rgb(reste[0]) if reste else rgb("#202226")
        out.append({"casquette": casquette, "bonnet": bonnet, "lunettes": lunettes, "casque_audio": casque_audio}[nom](couleur))
    return out


def casquette(c0):
    def forme(p):
        calotte = v.ellipsoide(p, (0, -0.014, 1.712), (0.0890, 0.1090, 0.0920))
        calotte = v.inter(calotte, 1.708 - 0.16 * (p[:, 1] - 0.05) * 0.4 - p[:, 2], 0.004)
        q = p.copy()
        courbe = 6.0 * p[:, 0] ** 2
        q[:, 2] += courbe - 0.10 * np.clip(p[:, 1] - 0.08, 0, 1) * -1.6
        visiere = v.ellipsoide(q, (0, 0.085, 1.708), (0.0740, 0.0830, 0.5))
        visiere = np.maximum(visiere, np.abs(q[:, 2] - 1.7105) - 0.0042)
        visiere = np.maximum(visiere, 0.055 - p[:, 1])
        d = v.union(calotte, visiere, 0.003)
        return v.union(d, v.ellipsoide(p, (0, -0.014, 1.804), (0.007, 0.007, 0.005)), 0.002)

    def peindre(p, n):
        a = np.arctan2(p[:, 0], p[:, 1] + 0.014)
        cote_ = np.abs(((a / (np.pi / 3) + 0.5) % 1) - 0.5) * (np.pi / 3) * 0.08
        sur = (p[:, 2] > 1.722) | (p[:, 1] < 0.08)
        cout = v.bosse(cote_, 0, 0.0014) * sur
        logo = v.marche(0.0, -0.002, v.boite(np.stack([p[:, 0], p[:, 2] - 1.752, 0 * a], 1), (0, 0, 0), (0.024, 0.013, 1), 0.006)) * (p[:, 1] > 0.05)
        c = uni(p, c0) * (1 + 0.05 * tissage(p, 0.0018) + 0.05 * v.nuage(p, 0.03, 160))[:, None]
        c = melange(c * (1 - 0.35 * cout)[:, None], uni(p, "#e6e1d6"), logo * 0.9)
        return np.clip(c, 0, 1), np.full(len(p), 0.88, F), np.zeros(len(p), F), 0.0002 * tissage(p, 0.0018) - 0.0006 * cout

    return Piece("casquette", "tissu", forme, ((-0.10, -0.135, 1.655), (0.10, 0.18, 1.815)), 0.0036, 2200, os_seul("tete"), peindre)


def bonnet(c0):
    def forme(p):
        a = np.arctan2(p[:, 0], p[:, 1] + 0.014)
        d = v.ellipsoide(p, (0, -0.018, 1.715), (0.0910, 0.1120, 0.1030)) - 0.0012 * np.cos(a * 48)
        bas_ = 1.690 - 0.30 * np.clip(0.06 - p[:, 1], 0, 0.14)
        revers = np.maximum(d - 0.0060, p[:, 2] - bas_ - 0.036)
        return v.inter(v.union(d, revers, 0.003), bas_ - p[:, 2], 0.004)

    def peindre(p, n):
        a = np.arctan2(p[:, 0], p[:, 1] + 0.014)
        maille = np.cos(a * 48) * 0.6 + 0.4 * np.sin(p[:, 2] * 2 * np.pi / 0.005)
        c = uni(p, c0) * (1 + 0.16 * maille + 0.05 * v.bruit(p, 0.003, 161))[:, None]
        return np.clip(c, 0, 1), np.full(len(p), 0.95, F), np.zeros(len(p), F), 0.0008 * maille

    return Piece("bonnet", "tissu", forme, ((-0.105, -0.145, 1.63), (0.105, 0.115, 1.83)), 0.0036, 2600, os_seul("tete"), peindre)


def lunettes(c0):
    """Lunettes de soleil."""

    def forme(p):
        q = p.copy()
        q[:, 0] = np.abs(q[:, 0])
        y0 = 0.1010 - 9.0 * np.clip(q[:, 0] - 0.012, 0, 1) ** 2
        verre = np.maximum(np.abs(q[:, 1] - y0) - 0.0014, 0)
        plan = v.boite(np.stack([q[:, 0], q[:, 2], 0 * y0], 1), (0.0345, 1.6530, 0), (0.0245, 0.0185, 1), 0.012)
        verres = np.hypot(np.maximum(plan, 0), verre) - 0.0006 + np.minimum(plan, 0) * 0.02
        monture = np.hypot(np.abs(plan) , q[:, 1] - y0) - 0.0022
        pont = v.capsule(q, (0, 0.1020, 1.6590), (0.0115, 0.1005, 1.6590), 0.0020)
        branche = v.capsule(q, (0.0590, 0.0815, 1.6600), (0.0795, 0.0100, 1.6600), 0.0022, 0.0022)
        crochet = v.capsule(q, (0.0795, 0.0100, 1.6600), (0.0810, -0.0250, 1.6430), 0.0022)
        return np.minimum(np.minimum(verres, monture), np.minimum(pont, np.minimum(branche, crochet)))

    def peindre(p, n):
        x = np.abs(p[:, 0])
        plan = v.boite(np.stack([x, p[:, 2], 0 * x], 1), (0.0345, 1.6530, 0), (0.0245, 0.0185, 1), 0.012)
        verre = (plan < -0.0024) & (p[:, 1] > 0.05)
        c = np.where(verre[:, None], uni(p, "#0c0d10") + 0.05 * v.marche(1.64, 1.67, p[:, 2])[:, None], uni(p, c0))
        return np.clip(c, 0, 1), np.where(verre, 0.05, 0.3), np.zeros(len(p), F), np.zeros(len(p), F)

    return Piece("lunettes", "verre", forme, ((-0.09, -0.034, 1.625), (0.09, 0.110, 1.682)), 0.0018, 1500, os_seul("tete"), peindre)


def casque_audio(c0):
    """Casque audio porté autour du cou."""

    def forme(p):
        q = p.copy()
        q[:, 0] = np.abs(q[:, 0])
        c, s = np.cos(0.5), np.sin(0.5)
        o = q - F([0.082, 0.040, 1.480])
        o = np.stack([c * o[:, 0] - s * o[:, 1], s * o[:, 0] + c * o[:, 1], o[:, 2]], 1)
        coque = v.ellipsoide(o, (0, 0, 0), (0.017, 0.031, 0.036))
        h = np.hypot(q[:, 0], q[:, 1] + 0.030)
        arceau = np.hypot(h - 0.098, (q[:, 2] - 1.500) * 0.5) - 0.0055
        arceau = np.maximum(arceau, q[:, 1] - 0.035)
        return v.union(coque, arceau, 0.004)

    def peindre(p, n):
        anneau = v.bosse(np.abs(p[:, 0]), 0.088, 0.003) * (p[:, 1] > 0.0)
        c = melange(uni(p, c0), uni(p, "#c8642a"), anneau)
        return np.clip(c, 0, 1), np.full(len(p), 0.40, F), np.zeros(len(p), F), np.zeros(len(p), F)

    return Piece("casque_audio", "nylon", forme, ((-0.125, -0.145, 1.435), (0.125, 0.085, 1.53)), 0.0040, 1500, os_seul("torse"), peindre)


# --- Assemblage ------------------------------------------------------------------------------
def pieces(fiche):
    forme = visage(fiche)
    tete = Piece(
        "tete", "peau", forme, ((-0.115, -0.130, 1.415), (0.115, 0.130, 1.80)), 0.0026, 9500, os_tete, teint_peau(fiche), lissages=2
    )
    out = [tete, oeil(fiche), main(fiche), chaussure(fiche)]
    couvre = {a[0] for a in fiche.get("accessoires", [])} & {"casquette", "bonnet"}
    mches = cheveux(fiche)
    if couvre:  # sous un couvre-chef, les cheveux ne dépassent que dessous
        for m in mches:
            brut = m.forme
            m.forme = lambda p, brut=brut: np.maximum(brut(p) + 0.006 * v.marche(1.69, 1.715, p[:, 2]), p[:, 2] - 1.728)
    portes = accessoires(fiche)
    for piece in [tete, out[1], *mches, *(b := barbe(fiche)), *(a for a in portes if a.nom != "casque_audio")]:
        baisser(piece)
    return out + mches + b + haut(fiche) + bas(fiche) + portes


def baisser(piece):
    h = F([0, 0, BAISSE])
    forme, os, peinture = piece.forme, piece.os, piece.peinture
    piece.forme = lambda p: forme(p + h)
    piece.os = lambda p: os(p + h)
    piece.peinture = lambda p, n: peinture(p + h, n)
    piece.boite = tuple(np.asarray(c) - h for c in piece.boite)
