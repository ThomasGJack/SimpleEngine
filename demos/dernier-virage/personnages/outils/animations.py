"""Squelette et animations des personnages de Dernier Virage, calculés (aucune capture).

Le squelette reprend les os du moteur (« bassin », « torse », « tete », « bras.G »…) : pieds au
sol, chutes physiques, regard et mains du moteur marchent sans réglage. Un os de plus par main,
« doigts », la ferme sur un volant ou un téléphone.

Repère Blender : Z en haut, le personnage regarde +Y, « .G » est du côté +X (convention du
moteur). Une pose est un dictionnaire (voir [`debout`]) ; un clip, une fonction du temps.
"""

import numpy as np
from corps import (
    BASSIN_Z,
    CHEVILLE_Z,
    COU_Z,
    COUDE_Z,
    DOIGTS_Z,
    EPAULE,
    GENOU_Z,
    HANCHE_X,
    POIGNET_Z,
    TAILLE,
    TORSE_Z,
)

IPS = 30
CUISSE, TIBIA = BASSIN_Z - GENOU_Z, GENOU_Z - CHEVILLE_Z
BRAS, AVANT_BRAS = EPAULE[1] - COUDE_Z, COUDE_Z - POIGNET_Z
PIED = np.array([0.0, 0.13, -0.05])
TALON_Y, POINTE_Y = -0.075, 0.125  # appuis de la semelle, depuis la cheville
X, Y, Z = np.eye(3)


def os_du_squelette():
    """{nom: (tête, queue, parent)}, parents d'abord."""
    ex, ez = EPAULE
    out = {
        "bassin": ((0, 0, BASSIN_Z), (0, 0, TORSE_Z), None),
        "torse": ((0, 0, TORSE_Z), (0, 0, COU_Z), "bassin"),
        "tete": ((0, 0, COU_Z), (0, 0, TAILLE), "torse"),
    }
    for c, s in (("G", 1), ("D", -1)):
        x, h = s * ex, s * HANCHE_X
        out[f"bras.{c}"] = ((x, 0, ez), (x, 0, COUDE_Z), "torse")
        out[f"avant-bras.{c}"] = ((x, 0, COUDE_Z), (x, 0, POIGNET_Z), f"bras.{c}")
        out[f"main.{c}"] = ((x, 0, POIGNET_Z), (x, 0, DOIGTS_Z), f"avant-bras.{c}")
        out[f"doigts.{c}"] = ((x, 0, DOIGTS_Z), (x, 0, DOIGTS_Z - 0.08), f"main.{c}")
        out[f"cuisse.{c}"] = ((h, 0, BASSIN_Z), (h, 0, GENOU_Z), "bassin")
        out[f"tibia.{c}"] = ((h, 0, GENOU_Z), (h, 0, CHEVILLE_Z), f"cuisse.{c}")
        out[f"pied.{c}"] = ((h, 0, CHEVILLE_Z), (h, PIED[1], CHEVILLE_Z + PIED[2]), f"tibia.{c}")
    return out


# --- Outils ----------------------------------------------------------------------------------
def rx(a):
    c, s = np.cos(a), np.sin(a)
    return np.array([[1, 0, 0], [0, c, -s], [0, s, c]])


def ry(a):
    c, s = np.cos(a), np.sin(a)
    return np.array([[c, 0, s], [0, 1, 0], [-s, 0, c]])


def rz(a):
    c, s = np.cos(a), np.sin(a)
    return np.array([[c, -s, 0], [s, c, 0], [0, 0, 1]])


def tourne(angles):
    """(tangage + vers l'avant, roulis + vers +X, lacet + vers la gauche), en radians."""
    t, r, l = angles
    return rz(l) @ ry(r) @ rx(-t)


def unit(u):
    return u / (np.linalg.norm(u) + 1e-12)


def lisse(t):
    t = np.clip(t, 0, 1)
    return t * t * (3 - 2 * t)


def plier(racine, cible, l1, l2, pole, sens):
    """Membre à deux os : milieu, bout atteint, et rotations depuis le repos (vers le bas)."""
    vers = cible - racine
    d = np.clip(np.linalg.norm(vers), abs(l1 - l2) + 1e-3, (l1 + l2) * 0.9985)
    axe = unit(vers)
    pli = pole - axe * (pole @ axe)
    pli = unit(pli if np.linalg.norm(pli) > 1e-5 else Y * sens)
    a = (l1 * l1 - l2 * l2 + d * d) / (2 * d)
    h = np.sqrt(max(l1 * l1 - a * a, 0))
    milieu, bout = racine + axe * a + pli * h, racine + axe * d
    charniere = unit(np.cross(axe, pli)) * sens

    def repere(u):
        # Au repos : os vers −Z, charnière +X.
        c = unit(charniere - u * (u @ charniere))
        return np.stack([c, np.cross(-u, c), -u], axis=1)

    return milieu, bout, repere(unit(milieu - racine)), repere(unit(bout - milieu))


def bras_ballant(balance=0.0, pli=0.22, ecart=0.05):
    """Poignet d'un bras qui pend, depuis l'épaule (repère du torse, côté +X)."""
    haut = unit(np.array([ecart, np.sin(balance), -np.cos(balance)]))
    bas = unit(np.array([ecart * 0.4, np.sin(balance + pli), -np.cos(balance + pli)]))
    return haut * BRAS + bas * AVANT_BRAS


def debout():
    """Pose neutre. Le côté −X s'écrit comme le côté +X : les x y sont comptés vers l'extérieur."""
    return {
        "bassin": np.array([0, 0, BASSIN_Z - 0.008]),
        "r_bassin": np.zeros(3),
        "r_torse": np.zeros(3),
        "r_tete": np.zeros(3),
        # Cheville : (extérieur, avant, hauteur) ; pied : (tangage + pointe en bas, lacet extérieur)
        "cheville.G": np.array([HANCHE_X, 0, CHEVILLE_Z]),
        "cheville.D": np.array([HANCHE_X, 0, CHEVILLE_Z]),
        "pied.G": np.array([0.0, 0.10]),
        "pied.D": np.array([0.0, 0.10]),
        "genou.G": np.array([0.10, 1.0, 0.0]),
        "genou.D": np.array([0.10, 1.0, 0.0]),
        # Poignet depuis l'épaule, dans le repère du torse.
        "main.G": bras_ballant(),
        "main.D": bras_ballant(),
        "coude.G": np.array([0.35, -1.0, -0.2]),
        "coude.D": np.array([0.35, -1.0, -0.2]),
        # Rotation propre de la main : (flexion vers la paume, inclinaison vers le pouce, vrille)
        "poignet.G": np.zeros(3),
        "poignet.D": np.zeros(3),
        "doigts.G": np.array([0.25]),
        "doigts.D": np.array([0.25]),
    }


def pose(**changements):
    p = debout()
    for nom, valeur in changements.items():
        cle = nom.replace("_G", ".G").replace("_D", ".D") if nom[-2:] in ("_G", "_D") else nom
        if cle not in p and cle + ".G" in p:  # les deux côtés
            p[cle + ".G"] = p[cle + ".D"] = np.asarray(valeur, dtype=float)
        else:
            p[cle] = np.asarray(valeur, dtype=float)
    return p


def entre(a, b, t):
    return {k: a[k] * (1 - t) + b[k] * t for k in a}


def suite(*cles):
    """Clip fait de poses clés (temps, pose), passages adoucis."""

    def f(t):
        for (t0, a), (t1, b) in zip(cles, cles[1:]):
            if t <= t1:
                return entre(a, b, lisse((t - t0) / (t1 - t0)))
        return cles[-1][1]

    return f


def poser(p):
    """Pose → {os: (rotation depuis le repos, position de sa tête)}."""
    out = {}
    b = p["bassin"]
    rb = tourne(p["r_bassin"])
    rt = tourne(p["r_bassin"] + p["r_torse"])
    t0 = b + rb @ (Z * (TORSE_Z - BASSIN_Z))
    cou = t0 + rt @ (Z * (COU_Z - TORSE_Z))
    out["bassin"], out["torse"] = (rb, b), (rt, t0)
    out["tete"] = (tourne(p["r_bassin"] + p["r_torse"] + p["r_tete"]), cou)
    for c, s in (("G", 1), ("D", -1)):
        m = np.array([s, 1, 1])
        hanche = b + rb @ np.array([s * HANCHE_X, 0, 0])
        genou, cheville, r1, r2 = plier(hanche, p[f"cheville.{c}"] * m, CUISSE, TIBIA, rb @ (p[f"genou.{c}"] * m), 1)
        tangage, lacet = p[f"pied.{c}"]
        out[f"cuisse.{c}"], out[f"tibia.{c}"] = (r1, hanche), (r2, genou)
        out[f"pied.{c}"] = (rz(-s * lacet) @ rx(-tangage), cheville)
        epaule = t0 + rt @ np.array([s * EPAULE[0], 0, EPAULE[1] - TORSE_Z])
        cible = epaule + rt @ (p[f"main.{c}"] * m)
        coude, poignet, r1, r2 = plier(epaule, cible, BRAS, AVANT_BRAS, rt @ (p[f"coude.{c}"] * m), -1)
        flexion, pouce, vrille = p[f"poignet.{c}"]
        rm = r2 @ rz(s * vrille) @ ry(s * flexion) @ rx(pouce)
        out[f"bras.{c}"], out[f"avant-bras.{c}"], out[f"main.{c}"] = (r1, epaule), (r2, coude), (rm, poignet)
        noeud = poignet + rm @ (Z * (DOIGTS_Z - POIGNET_Z))
        out[f"doigts.{c}"] = (rm @ ry(s * p[f"doigts.{c}"][0]), noeud)
    return out


# --- Locomotion ------------------------------------------------------------------------------
def cycle(cles, u):
    """Valeur d'un cycle décrit par des clés (temps, valeur), sans à-coup."""
    u %= 1.0
    cles = [(cles[-1][0] - 1, cles[-1][1]), *cles, (cles[0][0] + 1, cles[0][1])]
    for (u0, v0), (u1, v1) in zip(cles, cles[1:]):
        if u0 <= u <= u1:
            return v0 + (v1 - v0) * lisse((u - u0) / (u1 - u0))
    raise ValueError(u)


def pied_roule(tangage):
    """Déplacement de la cheville quand le pied roule sur sa pointe (+) ou son talon (−)."""
    pivot = np.array([0, POINTE_Y if tangage > 0 else TALON_Y, -CHEVILLE_Z])
    return pivot - rx(-tangage) @ pivot


def allure(
    vitesse, periode, appui, levee, baisse, rebond, bras, coude, roule, penche, hanches=1.0, accroupi=0.0, recule=0.0
):
    """Cycle de marche ou de course.

    Pendant l'appui (part `appui` du cycle), la semelle recule exactement à `vitesse` : le pied
    ne glisse pas. `recule` : la foulée part d'autant moins loin devant et finit plus loin derrière,
    sur la pointe. `rebond` > 0 : bassin haut au milieu de l'appui (marche), < 0 : bas (course).
    """
    portee = vitesse * periode * appui / 2

    def pied(u):
        u %= 1.0
        tangage = np.radians(cycle(roule, u))
        if u < appui:
            plat = np.array([0, portee - recule - 2 * portee * u / appui, CHEVILLE_Z])
        else:
            s = (u - appui) / (1 - appui)
            y = -portee - recule + 2 * portee * (0.5 - 0.5 * np.cos(np.pi * s))
            plat = np.array([0, y, CHEVILLE_Z + levee * np.sin(np.pi * s) ** 1.2 * (1.25 - 0.5 * s)])
        return plat + pied_roule(tangage), tangage

    def f(t):
        u = t / periode
        centre = u - appui / 2
        saut = -rebond * np.cos(4 * np.pi * (centre + 0.25))
        onde = np.sin(2 * np.pi * (centre + 0.25))  # + : jambe G devant… en appui G au milieu = 1
        appuiG = np.cos(2 * np.pi * centre)
        (cg, tg), (cd, td) = pied(u), pied(u + 0.5)
        ecart = HANCHE_X * (0.72 if vitesse > 2.5 else 0.85)
        lacet = 0.09 * np.sin(2 * np.pi * (centre + 0.25)) * hanches
        p = pose(
            bassin=[0.014 * appuiG * hanches, 0, BASSIN_Z - baisse + saut],
            r_bassin=[0.35 * penche, 0.035 * appuiG * hanches, lacet],
            r_torse=[0.65 * penche, -0.055 * appuiG * hanches, -2.0 * lacet],
            r_tete=[-0.8 * penche, 0.020 * appuiG * hanches, 1.0 * lacet],
        )
        p["cheville.G"], p["cheville.D"] = cg + X * ecart, cd + X * ecart
        p["pied.G"], p["pied.D"] = np.array([tg, 0.07]), np.array([td, 0.07])
        phase = np.sin(2 * np.pi * (u + 0.25 - appui / 2) - 0.15)
        for c, s in (("G", -1), ("D", 1)):
            avant = max(s * phase, 0)
            balance, pli = s * bras * phase - 0.05 - accroupi * 0.2, coude * (1 + 0.45 * avant)
            p[f"main.{c}"] = bras_ballant(balance, pli, 0.07)
            # Le coude reste derrière l'avant-bras, où que soit le bras.
            p[f"coude.{c}"] = np.array([0.20, -np.cos(balance + pli / 2), -np.sin(balance + pli / 2)])
            p[f"main.{c}"][0] -= 0.10 * avant * bras  # la main passe devant le corps
            p[f"doigts.{c}"] = np.array([0.35 if vitesse < 2.5 else 0.95])
        return p

    return f


ROULE_MARCHE = [(0.0, -17), (0.08, 0), (0.34, 0), (0.56, 36), (0.68, 44), (0.90, -8)]
ROULE_TROT = [(0.0, -4), (0.08, 0), (0.24, 4), (0.38, 48), (0.60, 58), (0.90, 2)]
ROULE_COURSE = [(0.0, -6), (0.06, 0), (0.16, 6), (0.28, 50), (0.52, 72), (0.88, 6)]
ROULE_ACCROUPI = [(0.0, -6), (0.10, 0), (0.40, 2), (0.62, 30), (0.75, 34), (0.92, -2)]


def repos(t, duree=4.0):
    """Debout, respire et passe d'un pied sur l'autre."""
    a = 2 * np.pi * t / duree
    souffle = np.sin(2 * a)
    cote = np.sin(a)
    p = pose(
        bassin=[0.018 * cote, -0.004, BASSIN_Z - 0.014 - 0.004 * cote * cote],
        r_bassin=[0, 0.022 * cote, 0.02 * cote],
        r_torse=[0.012 * souffle - 0.02, -0.030 * cote, -0.02 * cote],
        r_tete=[0.02 * np.sin(a + 1), 0, 0.16 * np.sin(a + 0.6)],
        cheville_G=[HANCHE_X + 0.012, 0.02, CHEVILLE_Z],
        cheville_D=[HANCHE_X + 0.012, -0.02, CHEVILLE_Z],
        pied=[0.0, 0.16],
    )
    p["main.G"] = bras_ballant(0.02 + 0.015 * souffle, 0.26, 0.07)
    p["main.D"] = bras_ballant(-0.02 + 0.015 * souffle, 0.22, 0.07)
    return p


def accroupi(t):
    s = np.sin(2 * np.pi * t / 3.0)
    p = pose(
        bassin=[0, -0.14, 0.53 + 0.006 * s],
        r_bassin=[0.45, 0, 0],
        r_torse=[0.30 + 0.012 * s, 0, 0],
        r_tete=[-0.65, 0, 0.12 * np.sin(2 * np.pi * t / 3.0 + 0.5)],
        cheville_G=[HANCHE_X + 0.02, 0.13, CHEVILLE_Z],
        genou=[0.35, 1.0, 0.0],
        coude=[0.9, -0.5, -0.3],
        poignet=[0.2, 0.0, 0.8],
        doigts=[0.7],
    )
    # Les mains reposent sur les genoux.
    p["main.G"] = vers_epaule(p, "G", [0.225, 0.20, 0.565])
    p["main.D"] = vers_epaule(p, "D", [-0.215, 0.18, 0.470])
    p["cheville.D"] = np.array([HANCHE_X + 0.02, -0.15, CHEVILLE_Z]) + pied_roule(0.45)
    p["pied.D"] = np.array([0.45, 0.10])
    return p


def marche_accroupie(t):
    base = allure(1.1, 1.0, 0.62, 0.07, 0.34, 0.010, 0.22, 0.9, ROULE_ACCROUPI, 0.0, 0.8)(t)
    base["bassin"][1] = -0.10
    base["r_bassin"] = base["r_bassin"] + np.array([0.40, 0, 0])
    base["r_torse"] = base["r_torse"] + np.array([0.28, 0, 0])
    base["r_tete"] = np.array([-0.60, 0, 0])
    for c in "GD":
        base[f"genou.{c}"] = np.array([0.25, 1.0, 0])
        base[f"main.{c}"] = base[f"main.{c}"] + np.array([0, 0.16, 0.04])
    return base


# --- Saut ------------------------------------------------------------------------------------
ELAN = dict(
    bassin=[0, -0.05, 0.74], r_bassin=[0.30, 0, 0], r_torse=[0.22, 0, 0], r_tete=[-0.30, 0, 0],
    main=[0.06, -0.24, -0.42], doigts=[0.7],
)
POUSSE = dict(  # les bras passent le long du corps, le talon se lève
    bassin=[0, 0.0, 0.90], r_bassin=[0.10, 0, 0], r_torse=[0.08, 0, 0], r_tete=[-0.15, 0, 0],
    main=[0.10, 0.05, -0.53], doigts=[0.6],
    cheville_G=[HANCHE_X, 0.035, 0.135], cheville_D=[HANCHE_X, 0.035, 0.135], pied=[0.45, 0.07],
)
DETENTE = dict(
    bassin=[0, 0.02, 1.00], r_torse=[-0.06, 0, 0], main=[0.12, 0.34, -0.06], coude=[0.30, -0.4, -1.0], doigts=[0.4],
    cheville_G=[HANCHE_X, -0.05, 0.22], cheville_D=[HANCHE_X, 0.03, 0.17], pied=[0.75, 0.05],
)
EN_L_AIR = dict(
    bassin=[0, 0, 0.98], r_bassin=[0.10, 0, 0], r_torse=[0.08, 0, 0], main=[0.24, 0.16, -0.34], coude=[0.35, -1.0, -0.4], doigts=[0.4],
    cheville_G=[HANCHE_X + 0.02, 0.10, 0.36], cheville_D=[HANCHE_X, -0.18, 0.28], pied_G=[0.25, 0.05], pied_D=[0.60, 0.05],
)
CHUTE = dict(
    bassin=[0, 0, 0.96], r_bassin=[0.08, 0, 0], r_torse=[0.10, 0, 0], r_tete=[0.18, 0, 0],
    main=[0.34, 0.10, -0.20], coude=[0.2, -1.0, -0.6], doigts=[0.15],
    cheville_G=[HANCHE_X + 0.05, 0.10, 0.20], cheville_D=[HANCHE_X + 0.05, -0.06, 0.17], pied=[0.35, 0.10],
)


def chute(t):
    a = pose(**CHUTE)
    s, c = np.sin(2 * np.pi * t / 0.8), np.cos(2 * np.pi * t / 0.8)
    a["main.G"] = a["main.G"] + np.array([0, 0.09 * s, 0.05 * c])
    a["main.D"] = a["main.D"] + np.array([0, -0.09 * s, 0.05 * c])
    a["cheville.G"] = a["cheville.G"] + np.array([0, 0.05 * c, 0.02 * s])
    a["cheville.D"] = a["cheville.D"] + np.array([0, -0.05 * c, -0.02 * s])
    return a


RECEPTION = pose(
    bassin=[0, -0.10, 0.66], r_bassin=[0.42, 0, 0], r_torse=[0.28, 0, 0], r_tete=[-0.40, 0, 0],
    main=[0.16, 0.22, -0.36], cheville_G=[HANCHE_X + 0.03, 0.06, CHEVILLE_Z], cheville_D=[HANCHE_X + 0.03, -0.04, CHEVILLE_Z],
    genou=[0.25, 1, 0],
)

# --- En voiture ------------------------------------------------------------------------------
# Origine du personnage assis : 0,15 m au-dessus du sol, 0,10 m derrière le centre de la voiture.
VOLANT = np.array([0.0, 0.145, 0.600])  # centre du volant
RAYON_VOLANT, INCLINAISON = 0.180, 0.42
BRAQUAGE = 0.90  # rad : au-delà, une main lâcherait la jante


def vers_epaule(p, c, point):
    """Point du monde → cible de la main `c` (depuis l'épaule, repère du torse)."""
    s = 1 if c == "G" else -1
    rb, rt = tourne(p["r_bassin"]), tourne(p["r_bassin"] + p["r_torse"])
    t0 = p["bassin"] + rb @ (Z * (TORSE_Z - BASSIN_Z))
    epaule = t0 + rt @ np.array([s * EPAULE[0], 0, EPAULE[1] - TORSE_Z])
    return (rt.T @ (np.asarray(point) - epaule)) * np.array([s, 1, 1])


def assis():
    return pose(
        bassin=[0, -0.20, 0.265], r_bassin=[-0.38, 0, 0], r_torse=[0.04, 0, 0], r_tete=[0.30, 0, 0],
        cheville_G=[0.105, 0.545, 0.105], cheville_D=[0.125, 0.520, 0.105], pied=[-0.55, 0.10],
        genou=[0.16, 0.5, 1.0],
    )


def conduite(angle):
    """Mains à 9 h 15 sur le volant tourné de `angle` rad (+ vers la droite)."""

    def f(t):
        p = assis()
        a = angle + 0.025 * np.sin(2 * np.pi * t / 2.0) + 0.012 * np.sin(4 * np.pi * t / 2.0 + 1)
        p["r_tete"] = p["r_tete"] + np.array([0.01 * np.sin(2 * np.pi * t / 2), 0.05 * angle, -0.16 * angle])
        p["r_torse"] = p["r_torse"] + np.array([0.005 * np.sin(2 * np.pi * t / 2) + 0.16 * abs(angle), 0.05 * angle, 0.0])
        for c, s in (("G", 1), ("D", -1)):
            dans = np.array([s * np.cos(a), 0, -s * np.sin(a)]) * (RAYON_VOLANT + 0.045 - 0.035 * abs(np.sin(a)))
            jante = VOLANT + rx(INCLINAISON) @ dans
            # Paume contre l'extérieur de la jante, doigts refermés derrière elle.
            p[f"main.{c}"] = vers_epaule(p, c, jante + np.array([0, -0.050, -0.030]))
            p[f"coude.{c}"] = np.array([0.55, -0.45, -1.0])
            p[f"poignet.{c}"] = np.array([0.10, 0.22, 0.0])
            p[f"doigts.{c}"] = np.array([1.35])
        return p

    return f


def passager(t):
    p = assis()
    s = np.sin(2 * np.pi * t / 4.0)
    p["r_tete"] = p["r_tete"] + np.array([0.02 * s, 0, 0.25 * np.sin(2 * np.pi * t / 4.0 + 0.4)])
    p["cheville.G"], p["cheville.D"] = np.array([0.10, 0.50, 0.09]), np.array([0.13, 0.42, 0.09])
    p["pied.G"] = p["pied.D"] = np.array([-0.30, 0.12])
    for c, s in (("G", 1), ("D", -1)):
        p[f"main.{c}"] = vers_epaule(p, c, np.array([s * 0.105, 0.045, 0.485]))
        p[f"coude.{c}"] = np.array([0.6, -0.6, -0.6])
        p[f"poignet.{c}"] = np.array([0.15, 0.0, 1.1])
        p[f"doigts.{c}"] = np.array([0.30])
    return p


def decaler(p, d):
    """La pose, déplacée de `d` dans le repère du personnage."""
    d = np.asarray(d, dtype=float)
    q = {k: x.copy() for k, x in p.items()}
    q["bassin"] = q["bassin"] + d
    q["cheville.G"] = q["cheville.G"] + d
    q["cheville.D"] = q["cheville.D"] + d * np.array([-1, 1, 1])
    return q


# Le moteur pose le personnage qui descend à 0,8 m du flanc : environ 1,35 m à gauche du siège.
PORTIERE = np.array([-1.35, 0.10, -0.15])


def monter_en_voiture():
    """Le personnage est déjà placé sur le siège : le geste part d'à côté de la portière."""
    dehors = decaler(pose(r_tete=[0.1, 0, -0.5]), PORTIERE)
    poignee = decaler(pose(r_bassin=[0.08, 0, -0.5], r_torse=[0.05, 0, -0.3], main_G=[0.02, 0.36, -0.30], doigts_G=[1.1]), PORTIERE)
    pied_dedans = decaler(
        pose(bassin=[0.42, -0.10, 0.76], r_bassin=[0.10, 0.10, 0], r_torse=[0.40, 0.10, 0], main_G=[0.10, 0.36, -0.22], main_D=[0.26, 0.20, -0.20], doigts=[0.9]),
        PORTIERE,
    )
    pied_dedans["cheville.G"], pied_dedans["pied.G"] = np.array([-0.18, 0.33, 0.19]), np.array([-0.05, 0.05])
    glisse = assis()
    glisse["bassin"], glisse["r_bassin"] = np.array([-0.34, -0.20, 0.36]), np.array([-0.10, -0.12, 0.10])
    glisse["r_torse"], glisse["r_tete"] = np.array([0.28, 0.10, 0]), np.array([0.05, 0, 0])
    glisse["cheville.D"], glisse["pied.D"] = np.array([0.98, 0.22, -0.02]), np.array([0.15, 0.1])
    glisse["main.G"], glisse["doigts.G"] = np.array([0.02, 0.40, -0.10]), np.array([1.1])
    glisse["main.D"] = np.array([0.24, 0.26, -0.24])
    jambe = assis()
    jambe["bassin"] = np.array([-0.05, -0.20, 0.285])
    jambe["cheville.D"], jambe["pied.D"] = np.array([0.52, 0.34, 0.30]), np.array([0.25, 0.1])
    jambe["main.G"] = conduite(0)(0)["main.G"]
    jambe["doigts.G"] = np.array([1.25])
    jambe["main.D"] = np.array([0.20, 0.30, -0.26])
    return suite((0, dehors), (0.28, poignee), (0.62, pied_dedans), (0.95, glisse), (1.20, jambe), (1.50, conduite(0)(1.5)))


def descendre_de_voiture():
    """Le moteur a déjà posé le personnage au sol : le geste part du siège."""
    monte = monter_en_voiture()

    def f(t):
        return decaler(monte(1.5 * (1 - t / 1.3)), -PORTIERE)

    return f


# --- Gestes ----------------------------------------------------------------------------------
def geste(duree, haut, fondu=0.35):
    """Geste debout : `haut(t, pose)` change la pose de repos, avec fondu au départ et au retour."""

    def f(t):
        base = repos(t)
        q = {k: x.copy() for k, x in base.items()}
        haut(t, q)
        return entre(base, q, lisse(min(t / fondu, (duree - t) / fondu, 1)))

    return f


def salut(t, p):
    p["main.G"] = np.array([0.20 + 0.07 * np.sin(2 * np.pi * 2 * t), 0.16, 0.24])
    p["coude.G"] = np.array([1.0, -0.2, -0.8])
    p["poignet.G"] = np.array([0.0, 0.0, 0.4])  # paume vers l'avant
    p["doigts.G"] = np.array([0.02])
    p["r_tete"] = np.array([0, 0.06, -0.10])


def applaudir(t, p):
    a = 0.5 + 0.5 * np.cos(2 * np.pi * 3.2 * t)
    for c in "GD":
        p[f"main.{c}"] = np.array([-0.150 + 0.075 * a, 0.29, -0.13])
        p[f"coude.{c}"] = np.array([0.8, -0.4, -1.0])
        p[f"poignet.{c}"] = np.array([0.0, 0.25, 0.0])
        p[f"doigts.{c}"] = np.array([0.05])
    p["r_torse"] = p["r_torse"] + np.array([0.05, 0, 0])


def pouce(t, p):
    p["main.G"] = np.array([0.03, 0.36, -0.14 + 0.012 * np.sin(2 * np.pi * 1.5 * t)])
    p["coude.G"] = np.array([0.4, -0.5, -1.0])
    p["doigts.G"] = np.array([1.55])
    p["r_tete"] = np.array([0.08, 0, 0])


def telephone(t, p):
    """Filme les voitures, téléphone tenu à deux mains devant les yeux."""
    for c in "GD":
        p[f"main.{c}"] = np.array([-0.115, 0.32, -0.005 + 0.004 * np.sin(2 * np.pi * t / 2)])
        p[f"coude.{c}"] = np.array([0.7, -0.2, -1.0])
        p[f"poignet.{c}"] = np.array([0.15, 0.25, 0.0])
        p[f"doigts.{c}"] = np.array([0.85])
    p["r_tete"] = np.array([0.04, 0, 0.10 * np.sin(2 * np.pi * t / 4)])
    p["r_torse"] = np.array([-0.04, 0, 0.12 * np.sin(2 * np.pi * t / 4)])


def bras_croises(t, p):
    p["main.G"] = np.array([-0.245, 0.235, -0.185])
    p["main.D"] = np.array([-0.235, 0.185, -0.215])
    for c in "GD":
        p[f"coude.{c}"] = np.array([0.9, 0.1, -1.0])
        p[f"doigts.{c}"] = np.array([0.35])
    p["poignet.D"] = np.array([0.2, 0.2, 0.0])
    p["r_torse"] = p["r_torse"] + np.array([-0.05, 0, 0])


def montrer(t, p):
    p["main.G"] = np.array([0.10, 0.51, 0.02 + 0.01 * np.sin(2 * np.pi * t)])
    p["doigts.G"] = np.array([0.15])
    p["poignet.G"] = np.array([0, 0, 0.3])
    p["r_torse"] = np.array([0, 0, 0.18])
    p["r_tete"] = np.array([0, 0, -0.18])


def danse(t):
    """Poings devant soi, en rythme (deux temps par seconde)."""
    p = repos(t)
    a = 2 * np.pi * t
    b = abs(np.sin(a))
    p["bassin"] = np.array([0.045 * np.sin(a), 0, BASSIN_Z - 0.035 - 0.045 * b])
    p["r_bassin"] = np.array([0.03, 0.09 * np.sin(a), 0.14 * np.sin(a)])
    p["r_torse"] = np.array([0.04 + 0.05 * b, -0.14 * np.sin(a), -0.22 * np.sin(a)])
    p["r_tete"] = np.array([0.12 * b - 0.04, 0, 0.10 * np.sin(a)])
    for c, s in (("G", 1), ("D", -1)):
        p[f"main.{c}"] = np.array([0.07 + 0.04 * s * np.sin(a), 0.29, -0.04 + 0.09 * np.sin(a + (s > 0) * np.pi)])
        p[f"coude.{c}"] = np.array([0.8, -0.4, -1.0])
        p[f"doigts.{c}"] = np.array([1.5])
        p[f"cheville.{c}"] = np.array([HANCHE_X + 0.05, 0, CHEVILLE_Z]) + pied_roule(0.35 * max(-s * np.sin(a), 0))
        p[f"pied.{c}"] = np.array([0.35 * max(-s * np.sin(a), 0), 0.18])
    return p


def appuye(t):
    """Adossé (à une voiture, un mur, 0,2 m derrière lui)."""
    p = repos(t)
    p["bassin"] = np.array([0, -0.11, BASSIN_Z - 0.085])
    p["r_bassin"] = np.array([-0.10, 0, 0])
    p["r_torse"] = np.array([-0.02 + 0.010 * np.sin(np.pi * t), 0, 0])
    p["r_tete"] = np.array([0.12, 0, 0.18 * np.sin(np.pi * t / 2)])
    p["cheville.G"], p["pied.G"] = np.array([0.02, 0.24, CHEVILLE_Z]), np.array([0.0, -0.10])
    p["cheville.D"], p["pied.D"] = np.array([HANCHE_X, 0.13, CHEVILLE_Z]), np.array([0.0, 0.12])
    bras_croises(t, p)
    return p


def poignee_de_main(t, p):
    p["main.G"] = np.array([-0.165, 0.33, -0.27 + 0.03 * np.sin(2 * np.pi * 2 * t)])
    p["doigts.G"] = np.array([0.6])
    p["r_torse"] = p["r_torse"] + np.array([0.06, 0, 0])


def clips():
    """{nom: (durée, pose au temps t)}. « repos » d'abord."""
    haut = lambda **k: pose(**k)  # noqa: E731
    elan, pousse, detente, air = haut(**ELAN), haut(**POUSSE), haut(**DETENTE), haut(**EN_L_AIR)
    return {
        "repos": (4.0, repos),
        "marche": (1.0, allure(1.5, 1.0, 0.58, 0.055, 0.040, 0.017, 0.38, 0.30, ROULE_MARCHE, 0.03, recule=0.07)),
        "trot": (22 / IPS, allure(3.2, 22 / IPS, 0.34, 0.17, 0.075, -0.028, 0.62, 1.35, ROULE_TROT, 0.12, 0.9, recule=0.09)),
        "course": (19 / IPS, allure(5.2, 19 / IPS, 0.25, 0.27, 0.085, -0.030, 0.88, 1.50, ROULE_COURSE, 0.22, 0.9, recule=0.08)),
        "recul": (1.1, lambda t: allure(0.9, 1.1, 0.60, 0.05, 0.040, 0.010, 0.18, 0.30, ROULE_ACCROUPI, 0.0)(1.1 - t)),
        "accroupi": (3.0, accroupi),
        "marche_accroupie": (1.0, marche_accroupie),
        "saut": (14 / IPS, suite((0, elan), (0.11, pousse), (0.24, detente), (14 / IPS, air))),
        "chute": (0.8, chute),
        "reception": (16 / IPS, suite((0, pose(**CHUTE)), (0.12, RECEPTION), (16 / IPS, repos(0)))),
        "conduite": (2.0, conduite(0.0)),
        "volant_gauche": (2.0, conduite(-BRAQUAGE)),
        "volant_droite": (2.0, conduite(BRAQUAGE)),
        "passager": (4.0, passager),
        "monter": (1.5, monter_en_voiture()),
        "descendre": (1.3, descendre_de_voiture()),
        "salut": (2.4, geste(2.4, salut)),
        "applaudir": (3.0, geste(3.0, applaudir)),
        "pouce": (1.8, geste(1.8, pouce)),
        "telephone": (4.0, geste(4.0, telephone, 0.5)),
        "bras_croises": (4.0, geste(4.0, bras_croises, 0.5)),
        "montrer": (1.8, geste(1.8, montrer)),
        "poignee_de_main": (3.0, geste(3.0, poignee_de_main)),
        "danse": (2.0, danse),
        "appuye": (4.0, appuye),
    }
