"""Images générées (Higgsfield, dossier `images/`) → matières du moteur : bords raccordés, relief,
occlusion et rugosité déduits de la couleur."""

import os
from functools import lru_cache
from pathlib import Path

import numpy as np
from PIL import Image
from scipy.ndimage import gaussian_filter

from outils import ICI, Matiere, octets, relief_normale

BRUT = Path(os.environ.get("BRUT", ICI / "images"))

# nom : largeur réelle (m), taille gardée, creux (m), rugosité (sombre, clair), force du relief
FICHES = {
    "pre": (2.0, 1024, .03, (.95, .8), 1.0),
    "sentier": (2.0, 1024, .02, (.95, .85), 1.0),
    "galets": (2.0, 1024, .05, (.9, .55), 1.0),
    "sousbois": (2.0, 1024, .035, (.95, .85), 1.0),
    "granit": (2.0, 1024, .03, (.92, .75), 1.2),
    "bardage": (2.0, 1024, .012, (.85, .6), 1.0),
    "planches": (1.5, 1024, .012, (.9, .7), 1.0),
    "ardoise": (2.6, 1024, .016, (.75, .45), 1.0),
    "paves": (2.0, 1024, .022, (.92, .5), 1.0),
    "pierre": (2.4, 1024, .05, (.95, .75), 1.0),
    "crepi": (3.0, 1024, .010, (.95, .85), 1.2),
    "ecorce": (.9, 1024, .02, (.97, .85), 1.0),
    "ecorce_bouleau": (.8, 512, .008, (.9, .65), 1.0),
    "peint": (1.2, 512, .004, (.7, .45), 1.0),
    "falaise": (200., 1024, 8., (.98, .85), 1.0),
}


def raccord(a, m=.12):
    """Fond les bords l'un dans l'autre pour que l'image se répète sans trait."""
    n = a.shape[0]
    k = int(n * m)
    for axe in (0, 1):
        a = np.moveaxis(a, axe, 0)
        w = np.linspace(0, 1, k)[:, None, None]
        w = w * w * (3 - 2 * w)
        fin, debut = a[-k:].copy(), a[:k].copy()
        tete = fin * (1 - w) + debut * w
        a = np.concatenate([tete, a[k:-k]])
        a = np.moveaxis(a, 0, axe)
    return a


@lru_cache(None)
def brute(nom, taille):
    im = Image.open(BRUT / f"{nom}.webp").convert("RGB")
    a = np.asarray(im, np.float32) / 255
    if nom not in ("bardage", "planches", "ardoise"):
        a = raccord(a)
    elif nom == "planches":  # les planches se suivent déjà de gauche à droite
        a = raccord(np.concatenate([a] * 1), .06)
    im = Image.fromarray(octets(a)).resize((taille, taille), Image.LANCZOS)
    return np.asarray(im)


@lru_cache(None)
def hauteur_de(nom, taille):
    """Hauteur (0 à 1) lue dans la clarté : grandes taches retirées, grain fin adouci."""
    a = brute(nom, taille).astype(np.float32) / 255
    g = a @ np.array([.3, .6, .1], np.float32)
    s = taille / 1024
    b = .5 * gaussian_filter(g, 1.0 * s, mode="wrap") + .3 * gaussian_filter(g, 3 * s, mode="wrap") \
        + .2 * gaussian_filter(g, 8 * s, mode="wrap")
    b -= gaussian_filter(g, 40 * s, mode="wrap")
    lo, hi = np.percentile(b, [2, 98])
    return np.clip((b - lo) / (hi - lo), 0, 1)


@lru_cache(None)
def matiere(nom, teinte=(1., 1., 1.), extras=None):
    metres, taille, creux, (r0, r1), force = FICHES[nom]
    h = hauteur_de(nom, taille)
    occ = np.clip(1 - 1.6 * np.clip(gaussian_filter(h, 10, mode="wrap") - h, 0, 1), .25, 1)
    orm = octets(np.stack([occ, r0 + (r1 - r0) * h, np.zeros_like(h)], -1))
    m = Matiere(nom + ("" if teinte == (1., 1., 1.) else str(teinte)), brute(nom, taille),
                relief_normale(h * creux, metres / taille, force), orm, teinte=teinte, qualite=88)
    m.metres = metres
    return m


@lru_cache(None)
def decoupe(nom, taille, bord=.45, cadre=None):
    """Image découpée : la couleur déborde sous le vide, pour des bords propres de loin."""
    im = Image.open(BRUT / f"{nom}.webp").convert("RGBA")
    if cadre:
        im = im.crop(cadre)
    im = im.resize(taille if isinstance(taille, tuple) else (taille, taille), Image.LANCZOS)
    a = np.asarray(im, np.float32) / 255
    rgb, al = a[..., :3].copy(), a[..., 3].copy()
    plein = (al > .6).astype(np.float32)
    acc, poids = rgb * plein[..., None], plein.copy()
    fond = None
    for s in (1.5, 4, 12, 40):
        c = np.stack([gaussian_filter(acc[..., k], s) for k in range(3)], -1)
        p = gaussian_filter(poids, s)[..., None]
        couche = c / np.maximum(p, 1e-5)
        ok = np.clip(p * 30, 0, 1)
        fond = couche * ok if fond is None else fond + couche * ok * (1 - total)
        total = ok if s == 1.5 else total + ok * (1 - total)
    fond += (rgb[plein > 0].mean(0) if plein.any() else .3) * (1 - total)
    rgb = np.where(plein[..., None] > 0, rgb, fond)
    im8 = octets(np.concatenate([rgb, al[..., None]], -1))
    g = rgb.mean(-1)
    n = relief_normale(gaussian_filter(g, .8) * .02, 1 / im8.shape[0], .12)
    orm = octets(np.stack([np.ones_like(g), np.full_like(g, .86), np.zeros_like(g)], -1))
    return Matiere(nom, im8, n, orm[::8, ::8].copy(), decoupe=bord, deux_faces=True)


@lru_cache(None)
def interieur(k, force):
    im = Image.open(BRUT / "interieurs.webp").convert("RGB")
    d = im.width // 2
    im = im.crop((k % 2 * d + 6, k // 2 * d + 6, k % 2 * d + d - 6, k // 2 * d + d - 6)).resize((512, 512), Image.LANCZOS)
    a = np.asarray(im)
    m = Matiere(f"interieur_{k}_{force}", a, teinte=(.6, .6, .6), rugosite=.9)
    m.lueur = force
    return m
