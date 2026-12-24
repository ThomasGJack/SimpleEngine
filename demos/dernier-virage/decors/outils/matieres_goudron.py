"""Matières du goudron : enrobé au grain fin, peinture usée et planche des marques au sol.

`marques` est une seule image de 8 m × 8 m, à transparence fondue : une matière, donc un appel de
dessin, pour toutes les fissures, taches, traces, flaques et peintures. `modeles/goudron.py` y
découpe ses cases ; `CASES` et `BANDES` donnent leur place, en pixels pour une image de 2 048.
"""
import math
import random

import numpy as np
from matieres import bruit, flou, lisse, matiere, melange
from PIL import Image, ImageDraw, ImageFont
from scipy.spatial import cKDTree

COTE = 2048
METRES = 8.0
# Bandes répétées sur toute la largeur (8 m) : (haut, hauteur). Le motif est au milieu.
BANDES = {"ligne": (0, 48), "bande": (48, 144), "derapage": (192, 80), "trace": (272, 80),
          "joint": (352, 64), "fissure": (416, 96), "bord": (512, 256)}
# Cases : (gauche, haut, largeur, hauteur).
CASES = {"ramifiee_1": (0, 768, 512, 512), "faience": (512, 768, 512, 512), "reprise": (1024, 768, 512, 512),
         "flaque_1": (1536, 768, 512, 512), "flaque_2": (0, 1280, 512, 512), "ramifiee_2": (512, 1280, 512, 512),
         "huile_1": (1024, 1280, 512, 512), "fleche": (1536, 1280, 256, 512), "huile_2": (1792, 1280, 256, 256),
         "stop": (1792, 1536, 256, 256), "plaque": (1280, 1792, 256, 256), "grille": (1536, 1792, 256, 256),
         "huile_3": (1792, 1792, 256, 256), **{f"c{k}": (k * 128, 1792, 128, 256) for k in range(10)}}


def _enrobe(n, r, metres):
    """Granulats de 6 à 12 mm serrés dans un liant gris. Aucune tache large : elle se verrait à
    chaque carreau. Les grandes nuances viennent des couleurs de sommets, qui ne font qu'assombrir."""
    k = int(metres / 0.0105)
    nombre = k * k
    # Germes sur une grille secouée : au hasard pur, ils feraient des paquets et des trous de 5 cm.
    y, x = np.mgrid[0:k, 0:k]
    germes = (np.c_[x.ravel(), y.ravel()] + r.uniform(0.08, 0.92, (nombre, 2))) / k
    y, x = np.mgrid[0:n, 0:n] / n
    d, i = cKDTree(germes, boxsize=1.0000001).query(np.c_[x.ravel(), y.ravel()], k=1)
    d, i = d.reshape(n, n, 1) * k, i.reshape(n, n)
    t = r.random(nombre)
    grain = np.clip(1.15 - d[..., 0] * 1.2, 0, 1)
    ton, rare = t[i], lisse(0.93, 0.99, r.random(nombre)[i])
    motte = bruit(n, r, 3 * metres, 14 * metres, 0.3)
    c = melange((0.225, 0.225, 0.23), (0.47, 0.465, 0.45), np.clip(grain * (0.52 + 0.48 * ton), 0, 1))
    c = melange(c, (0.62, 0.60, 0.56), 0.40 * rare * grain)
    c = melange(c, (0.40, 0.33, 0.27), 0.35 * lisse(0.86, 0.93, ton) * grain)
    c = c * (0.96 + 0.08 * motte)[..., None]
    return c, grain * 0.0011 * (0.6 + 0.4 * ton) + motte * 0.0004, 0.90 - 0.10 * grain * ton


@matiere("goudron", 4.0, taille=1024)
def _goudron(n, r):
    return _enrobe(n, r, 4.0)


@matiere("goudron_route", 2.0, taille=512)
def _goudron_route(n, r):
    return _enrobe(n, r, 2.0)


@matiere("peinture_usee", 2.0, taille=256)
def _peinture_usee(n, r):
    """Peinture routière ternie : elle s'écaille et laisse voir l'enrobé."""
    fin, moyen = bruit(n, r, 22, None, 0.3), bruit(n, r, 3, 30, 0.8)
    use = lisse(0.53, 0.64, 0.62 * fin + 0.46 * moyen)
    c = np.array([0.78, 0.765, 0.71]) * (0.80 + 0.14 * moyen + 0.14 * fin)[..., None]
    return melange(c, np.array([0.36, 0.355, 0.35]) * (0.6 + 0.8 * fin)[..., None], 0.94 * use), (1 - use) * 0.0012, 0.66 + 0.22 * use


# --- Planche des marques ---
def _lignes(cote, chemins, sur=2):
    """Masque (0-1) de chemins [(x, y, demi-épaisseur en pixels)…]."""
    im = Image.new("L", (cote[0] * sur, cote[1] * sur))
    d = ImageDraw.Draw(im)
    for ch in chemins:
        for (x0, y0, e0), (x1, y1, _) in zip(ch, ch[1:]):
            d.line((x0 * sur, y0 * sur, x1 * sur, y1 * sur), fill=255, width=max(1, round(2 * e0 * sur)))
            d.ellipse([(x1 - e0) * sur, (y1 - e0) * sur, (x1 + e0) * sur, (y1 + e0) * sur], fill=255)
    return np.asarray(im.resize(cote, Image.BOX)).astype(float) / 255


def _branche(g, x, y, cap, long, ep, sortie, rang=0):
    """Fissure qui zigzague, s'amincit et se divise."""
    ch, fait, bas = [(x, y, ep)], 0.0, cap
    while fait < long:
        pas = g.uniform(4, 13)
        cap = bas + g.gauss(0, 0.55)
        bas += g.gauss(0, 0.10)
        x, y, fait = x + math.cos(cap) * pas, y + math.sin(cap) * pas, fait + pas
        e = ep * (1 - 0.75 * fait / long) * g.uniform(0.7, 1.3)
        ch.append((x, y, max(e, 0.35)))
        if rang < 3 and g.random() < 0.115 and long - fait > 25:
            _branche(g, x, y, bas + g.choice((-1, 1)) * g.uniform(0.5, 1.25), (long - fait) * g.uniform(0.35, 0.85), e * 0.75, sortie, rang + 1)
    sortie.append(ch)


def _texte(t, taille, boite):
    """Texte de chaussée : étroit et haut, tassé dans `boite` (largeur, hauteur)."""
    im = Image.new("L", (1600, 700))
    ImageDraw.Draw(im).text((800, 350), t, font=ImageFont.load_default(taille), fill=255, anchor="mm", stroke_width=9)
    return np.asarray(im.crop(im.getbbox()).resize(boite, Image.LANCZOS)).astype(float) / 255


@matiere("marques", METRES, taille=COTE)
def _marques(n, r):
    """Planche des marques au sol ; la couleur déborde sous la transparence, sans liseré au loin."""
    if n != COTE:
        raise SystemExit("la planche des marques se calcule en 2 048 pixels")
    g = random.Random(12)
    fin, moyen, large = bruit(n, r, 250, None, 0.2), bruit(n, r, 24, 260, 0.7), bruit(n, r, 6, 60, 1.0)
    ample = bruit(n, r, 5, 22, 1.4)
    traine = bruit(n, r, 6, 400, 0.4, (0.10, 1.0))      # long filet dans le sens de la bande (u)
    c, h, rug, a = np.zeros((n, n, 3)) + 0.2, np.zeros((n, n)), np.full((n, n), 0.85), np.zeros((n, n))
    y0, x0 = np.mgrid[0:n, 0:n]

    def pose(zone, coul, alpha, haut=0.0, r_=None):
        x, y, l, k = zone
        s = np.s_[y:y + k, x:x + l]
        c[s], a[s] = coul, np.clip(alpha, 0, 1)
        h[s] = haut
        if r_ is not None:
            rug[s] = r_

    bande = lambda nom: (0, BANDES[nom][0], n, BANDES[nom][1])
    ici = lambda t, z: t[z[1]:z[1] + z[3], z[0]:z[0] + z[2]]

    def peinture(z, forme, usure):
        f, m, l = ici(fin, z), ici(moyen, z), ici(large, z)
        use = lisse(usure, usure + 0.10, 0.50 * f + 0.38 * m + 0.26 * l)
        coul = np.array([0.80, 0.785, 0.73]) * (0.74 + 0.20 * m + 0.16 * f)[..., None]
        alpha = forme * (1 - 0.97 * use) * 0.96
        pose(z, coul, alpha, alpha * 0.0012, 0.62 + 0.2 * f)

    for nom, demi, usure in (("ligne", 15.5, 0.60), ("bande", 64, 0.595)):
        z = bande(nom)
        v = np.abs(np.arange(z[3]) - z[3] / 2 + 0.5)[:, None] + 3.0 * (ici(moyen, z) - 0.5)
        peinture(z, lisse(demi + 1, demi - 1, v), usure)
    # Gomme : dérapage noir en stries, puis simple passage répété.
    for nom, demi, force in (("derapage", 27, 0.95), ("trace", 34, 0.66)):
        z = bande(nom)
        v = (np.arange(z[3]) - z[3] / 2 + 0.5)[:, None] / demi
        corps = lisse(1.05, 0.80 if nom == "derapage" else 0.1, np.abs(v))
        t, f, m = ici(traine, z), ici(fin, z), ici(moyen, z)
        if nom == "derapage":
            rainure = 1 - 0.55 * lisse(0.72, 0.95, np.cos(v * 4 * np.pi))
            alpha = corps * rainure * (0.35 + 1.0 * t) * (0.62 + 0.75 * f) * (0.8 + 0.4 * m)
        else:
            alpha = corps * (0.5 + 0.7 * t) * (0.7 + 0.6 * f)
        pose(z, np.array([0.115, 0.113, 0.115]), alpha * force, 0, 0.90)
    # Joint de bitume coulé à la lance : il serpente, noir et un peu brillant.
    z = bande("joint")
    u = np.arange(n) / n * 2 * np.pi
    axe = z[3] / 2 + 4 * np.sin(3 * u + 1) + 3 * np.sin(7 * u) + 2 * np.sin(17 * u + 2) + 1.2 * np.sin(41 * u)
    ep = 7.0 + 1.3 * np.sin(5 * u + 0.5) + 0.8 * np.sin(23 * u) + 0.7 * np.sin(57 * u + 1)
    d = np.abs(np.arange(z[3])[:, None] - axe) / ep
    pose(z, np.array([0.105, 0.105, 0.11]) * (0.8 + 0.4 * ici(moyen, z))[..., None], lisse(1.08, 0.88, d) * 0.95, np.sqrt(np.clip(1 - d * d, 0, 1)) * 0.004, 0.70 + 0.2 * ici(moyen, z))
    # Fissure en long, avec quelques départs ; elle se raccorde au bout des 8 m.
    z = bande("fissure")
    chemins, x, y = [], 0.0, z[3] / 2
    ch = [(0, y, 1.3)]
    while x < n - 12:
        x += g.uniform(5, 12)
        y += g.uniform(-4.5, 4.5) + 0.10 * (z[3] / 2 - y)
        if x > n - 90:
            y += 0.3 * (z[3] / 2 - y)
        ch.append((x, y, g.uniform(0.6, 1.9)))
        if g.random() < 0.09 and 60 < x < n - 90:
            _branche(g, x, y, g.choice((-0.7, 0.7)) + g.uniform(-0.3, 0.3), g.uniform(20, 48), 0.9, chemins, 2)
    chemins.append(ch + [(n, z[3] / 2, 1.3)])
    m = _lignes((n, z[3]), chemins)

    def fendu(z, m):
        """Fente sombre, bords effrités et salis autour."""
        halo = flou(m, 5)
        alpha = np.clip(1.25 * m, 0, 0.94)
        alpha = np.maximum(alpha, np.clip(halo * 1.0, 0, 0.30) * (0.5 + ici(fin, z)))
        pose(z, np.array([0.105, 0.10, 0.095]), alpha, -m * 0.006, 0.95)

    fendu(z, m)
    # Bord : poussière et gravillons, serrés en haut de la bande, rares en bas.
    z = bande("bord")
    v = (np.arange(z[3]) / z[3])[:, None]
    nombre = 5200
    pts = np.c_[r.random(nombre) * n, r.random(nombre) * z[3]]
    q = np.c_[ici(x0, z).ravel(), ici(y0, z).ravel() - z[1]]
    d, i = cKDTree(np.r_[pts, pts + (n, 0), pts - (n, 0)]).query(q)
    i %= nombre
    d = d.reshape(z[3], n)
    ray, ton = r.uniform(1.5, 4.8, nombre)[i].reshape(d.shape), r.random(nombre)[i].reshape(d.shape)
    la = (r.random(nombre) < np.clip(1.10 - 1.35 * (pts[:, 1] / z[3]) ** 0.7, 0.0, 1))[i].reshape(d.shape)
    caillou = lisse(1.0, 0.70, d / ray) * la * lisse(0.0, 0.05, v)
    sable = lisse(0.42, 0.78, 1.0 - v * 1.15 + 0.9 * (ici(large, z) - 0.5) + 0.5 * (ici(moyen, z) - 0.5)) * lisse(0, 0.06, v) * (0.45 + 0.7 * ici(fin, z))
    coul = melange(np.array([0.40, 0.355, 0.295]), melange((0.40, 0.385, 0.36), (0.68, 0.655, 0.61), ton) * (0.70 + 0.45 * lisse(1.0, 0.2, d / ray))[..., None], caillou)
    pose(z, coul, np.maximum(caillou, 0.72 * sable), caillou * 0.006 * np.sqrt(np.clip(1 - (d / ray) ** 2, 0, 1)), 0.93)

    def rond(z, bruite=0.55, marge=0.86):
        """Distance au centre, déformée : 0 au milieu, 1 au bord de la tache."""
        k = z[2]
        x, y = (ici(x0, z) - z[0] + 0.5) / k * 2 - 1, (ici(y0, z) - z[1] + 0.5) / z[3] * 2 - 1
        return np.hypot(x, y) / marge + bruite * (ici(large, z) - 0.5) * 1.6 + 0.18 * (ici(moyen, z) - 0.5), np.hypot(x, y)

    for nom, nb, ep in (("ramifiee_1", 4, 2.1), ("ramifiee_2", 3, 1.7)):
        z, chemins = CASES[nom], []
        cap = g.uniform(0, 6)
        for k in range(nb):
            _branche(g, 256 + g.uniform(-20, 20), 256 + g.uniform(-20, 20), cap + k * 2 * math.pi / nb + g.uniform(-0.4, 0.4), g.uniform(190, 290), ep, chemins)
        _, bord = rond(z)
        fendu(z, _lignes((512, 512), chemins) * lisse(0.97, 0.88, bord))
    # Faïençage : un réseau de petites plaques, plus serré au centre.
    z = CASES["faience"]
    pts = np.array([(256 + 250 * rr * math.cos(t), 256 + 250 * rr * math.sin(t)) for rr, t in ((g.random() ** 0.62, g.uniform(0, 2 * math.pi)) for _ in range(520))])
    tors = 7
    q = np.c_[(ici(x0, z) - z[0] + tors * (ici(moyen, z) - 0.5) * 2).ravel(), (ici(y0, z) - z[1] + tors * (ici(large, z) - 0.5) * 2).ravel()]
    d, i = cKDTree(pts).query(q, k=2)
    ecart = (d[:, 1] - d[:, 0]).reshape(512, 512)
    dist, bord = rond(z, 0.5)
    ouvre = lisse(0.98, 0.45, dist) * lisse(0.98, 0.85, bord)
    m = lisse(0.6 + 2.4 * ouvre, 0.2, ecart) * lisse(0.0, 0.25, ouvre)
    plaque = r.random(520)[i[:, 0]].reshape(512, 512)
    fendu(z, m)
    s = np.s_[z[1]:z[1] + 512, z[0]:z[0] + 512]
    a[s] = np.maximum(a[s], ouvre * (0.10 + 0.22 * plaque))
    # Reprise découpée à la scie : enrobé plus noir, bord scellé au bitume.
    z = CASES["reprise"]
    x, y = ici(x0, z) - z[0], ici(y0, z) - z[1]
    bord = np.minimum(np.minimum(x, 511 - x), np.minimum(y, 511 - y)) - 9 + 5 * (ici(moyen, z) - 0.5)
    sceau = lisse(-3.5, -1.0, bord) * lisse(9.5, 5.5, bord)
    corps = lisse(-1, 1.5, bord)
    coul = melange(np.array([0.165, 0.165, 0.17]) * (0.7 + 0.6 * ici(fin, z))[..., None], (0.10, 0.10, 0.105), sceau)
    pose(z, coul, np.maximum(corps * (0.50 + 0.16 * ici(large, z) + 0.22 * (ici(fin, z) - 0.5)), 0.9 * sceau), corps * 0.002 + sceau * 0.002, 0.88 - 0.12 * sceau)
    # Flaques : bord humide mat, puis eau noire et lisse.
    for nom in ("flaque_1", "flaque_2"):
        z = CASES[nom]
        _, bord = rond(z)
        dist = bord / 0.80 + 1.5 * (ici(ample, z) - 0.5) + 0.16 * (ici(large, z) - 0.5)
        dedans = lisse(0.99, 0.90, bord)
        eau, humide = lisse(0.80, 0.70, dist) * dedans, lisse(1.06, 0.74, dist) * dedans
        coul = melange(np.array([0.135, 0.13, 0.125]), (0.115, 0.115, 0.115), eau)
        pose(z, coul, np.maximum(0.62 * humide, 0.93 * eau), 0.0, 0.55 - 0.52 * eau)
    # Huile : cœur noir et gras, auréole brune, gouttes autour.
    for nom, gouttes in (("huile_1", 40), ("huile_2", 14), ("huile_3", 30)):
        z = CASES[nom]
        k = z[2]
        dist, bord = rond(z, 0.95, 0.62 if nom != "huile_3" else 0.34)
        coeur = lisse(0.92, 0.35, dist)
        halo = lisse(1.12, 0.45, dist)
        xx, yy = ici(x0, z) - z[0], ici(y0, z) - z[1]
        pt = np.zeros((z[3], k))
        for _ in range(gouttes):
            t, d_ = g.uniform(0, 6.3), g.uniform(0.15, 0.84) * k / 2
            pt = np.maximum(pt, lisse(1.0, 0.6, np.hypot(xx - k / 2 - d_ * math.cos(t), yy - k / 2 - d_ * math.sin(t)) / g.uniform(1.6, 7.5)) * g.uniform(0.4, 0.9))
        noir = np.maximum(coeur, pt)
        pose(z, melange(np.array([0.155, 0.135, 0.115]), (0.075, 0.07, 0.07), noir),
             np.maximum(0.62 * halo * (0.75 + 0.5 * ici(fin, z)), 0.84 * noir) * lisse(0.98, 0.86, bord), 0.0, 0.88 - 0.14 * noir)
    # Peintures : flèche, STOP, chiffres.
    z = CASES["fleche"]
    im = Image.new("L", (256 * 4, 512 * 4))
    ImageDraw.Draw(im).polygon([(x * 4, y * 4) for x, y in ((108, 496), (108, 218), (52, 218), (128, 18), (204, 218), (148, 218), (148, 496))], fill=255)
    peinture(z, np.asarray(im.resize((256, 512), Image.BOX)).astype(float) / 255, 0.605)
    z = CASES["stop"]
    f = np.zeros((256, 256))
    f[14:242, 10:246] = _texte("STOP", 300, (236, 228))
    peinture(z, f, 0.61)
    for k in range(10):
        z = CASES[f"c{k}"]
        f = np.zeros((256, 128))
        l = 46 if k == 1 else 84
        f[28:228, 64 - l // 2:64 + l // 2] = _texte(str(k), 420, (l, 200))
        peinture(z, f, 0.60)
    # Fonte : regard rond et grille d'avaloir, dans leur cadre.
    z = CASES["plaque"]
    x, y = ici(x0, z) - z[0] - 127.5, ici(y0, z) - z[1] - 127.5
    d = np.hypot(x, y)
    pave = lisse(3.2, 4.8, np.abs((x + 11) % 22 - 11)) * lisse(3.2, 4.8, np.abs((y + 11) % 22 - 11)) * lisse(80, 76, d)
    cadre = lisse(88, 90, d) * lisse(106, 104, d)
    fente = lisse(82, 84, d) * lisse(90, 88, d)
    c_ = np.array([0.30, 0.285, 0.27]) * (0.45 + 0.65 * np.maximum(pave, cadre) - 0.35 * fente + 0.35 * (ici(moyen, z) - 0.5))[..., None]
    c_ = melange(c_, (0.36, 0.25, 0.17), 0.45 * lisse(0.55, 0.75, ici(moyen, z)))
    autour = lisse(126, 108, d + 10 * (ici(large, z) - 0.5)) * 0.62
    pose(z, melange(np.array([0.13, 0.13, 0.13]), c_, lisse(107, 105, d)), np.maximum(lisse(107, 105, d), autour), np.maximum(pave, cadre) * 0.004 - fente * 0.006, 0.60)
    z = CASES["grille"]
    x, y = np.abs(ici(x0, z) - z[0] - 127.5), np.abs(ici(y0, z) - z[1] - 127.5)
    dedans = lisse(1, -1, np.maximum(x - 100, y - 100))
    yy = ici(y0, z) - z[1]
    trou = lisse(4.2, 5.4, np.abs((yy - 27.5) % 25 - 12.5)) * lisse(86, 84, x) * lisse(8, 10, x) * lisse(86, 84, y)
    trou = lisse(6.5, 5.0, np.abs((yy - 27.5) % 25 - 12.5)) * lisse(86, 84, x) * lisse(7, 9, x) * lisse(88, 86, y)
    c_ = np.array([0.30, 0.285, 0.27]) * (0.85 + 0.4 * (ici(moyen, z) - 0.5))[..., None]
    c_ = melange(melange(c_, (0.36, 0.25, 0.17), 0.4 * lisse(0.55, 0.75, ici(moyen, z))), (0.035, 0.035, 0.035), trou)
    autour = lisse(126, 104, np.maximum(x, y) + 10 * (ici(large, z) - 0.5)) * 0.62
    pose(z, melange(np.array([0.13, 0.13, 0.13]), c_, dedans), np.maximum(dedans, autour), dedans * 0.003 - trou * 0.010, 0.60)
    return c, h, rug, a
