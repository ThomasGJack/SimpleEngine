"""Écrit les écrans du jeu : écran central du break (ui/ecran.seui), affichage (ui/hud.seui) et repères de recul.

    python ecrans.py [dossier assets]
"""

import json
import sys
from pathlib import Path

from PIL import Image, ImageDraw

ASSETS = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(__file__).resolve().parents[1] / "assets"
FOND, CARTE, ORANGE, TEXTE, DOUX = "#0a0d12", "#161b23", "#f2782a", "#f3f5f8", "#a9b3c0"


def texte(t, taille=15, couleur=TEXTE, **k):
    return {"type": "text", "text": t, "size": taille, "color": couleur} | k


def lie(champ, taille=15, couleur=TEXTE, modele="{}", **k):
    return texte(modele, taille, couleur, bind=f"Jeu.Data.{champ}", **k)


def cadre(enfants, **k):
    return {"type": "panel", "children": enfants} | k


def ligne(enfants, **k):
    return cadre(enfants, direction="row", align="center") | k


def bouton(t, action, **k):
    return {"type": "button", "text": t, "action": action, "height": 40} | k


def page(nom, enfants, **k):
    return cadre(enfants, absolute=True, left=108, top=0, width=532, height=360, padding=16, gap=10,
                 background=FOND, visible_if=f"Jeu.Data.page == {nom}") | k


def ecran(nom, racine, **k):
    (ASSETS / "ui").mkdir(parents=True, exist_ok=True)
    (ASSETS / f"ui/{nom}.seui").write_text(
        json.dumps({"version": 1, "name": nom, "root": racine, "transition": "none"} | k, ensure_ascii=False, indent=1) + "\n")


PAGES = [("carte", "Carte"), ("musique", "Musique"), ("etat", "Voiture"), ("commandes", "Commandes"), ("recul", "Recul")]


def onglets():
    out = []
    for nom, titre in PAGES:
        for actif in (True, False):
            out.append(cadre([bouton(titre, f"page_{nom}", variant="primary" if actif else "ghost", width=92, height=44)],
                             visible_if=f"Jeu.Data.page {'==' if actif else '!='} {nom}"))
    return cadre([lie("speed", 34, align="center"), texte("km/h", 12, DOUX), *out], absolute=True, left=0, top=0, width=108,
                 height=360, padding=[10, 8, 8, 8], gap=8, background=CARTE)


def roue(cle, titre):
    return cadre([
        ligne([texte(titre, 13, DOUX), lie(f"temp_{cle}", 13, TEXTE, "{} °C"), lie(f"air_{cle}", 13, TEXTE, "{} bar")],
              justify="between"),
        {"type": "bar", "bind": f"Jeu.Data.bar_{cle}", "max": 240, "height": 12, "width": 218, "color": ORANGE},
        lie(f"travel_{cle}", 13, TEXTE, "Suspension : {} mm"),
    ], width=240, padding=[8, 11, 8, 11], gap=6, background=CARTE, radius=10)


def commandes():
    portes = [("Avant gauche", "fl"), ("Avant droite", "fr"), ("Arrière gauche", "rl"), ("Arrière droite", "rr")]
    rang = lambda t, prefixe: cadre([texte(t, 13, DOUX), ligne([  # noqa: E731
        bouton(n, f"car_{prefixe}_{c}", width=117, height=36) for n, c in portes], gap=8)], gap=5)
    bas = lambda liste: ligne([bouton(n, f"car_{c}" if c[0] != "@" else c[1:], width=l, height=38) for n, c, l in liste], gap=8)  # noqa: E731
    return [rang("Portières", "door"), rang("Vitres", "window"),
            bas([("Tout ouvrir", "@windows_down", 117), ("Tout fermer", "@windows_up", 117), ("Coffre", "trunk", 117), ("Capot", "hood", 117)]),
            bas([("Phares", "lights", 117), ("Détresse", "hazard", 117), ("Essuie-glaces", "wipers", 117), ("Moteur", "start", 117)])]


racine = cadre([
    page("carte", [
        {"type": "map", "id": "ecran.carte", "follow": "Cévenne", "rotate": True, "shape": "square", "value": 95, "width": 532, "height": 360},
        cadre([lie("lane", 17)], absolute=True, left=14, top=14, padding=[7, 12, 7, 12], background="#0a0d12@0.85", radius=8),
        cadre([lie("top", 14, TEXTE, "Vitesse maximale : {} km/h")], absolute=True, left=14, bottom=14, padding=[6, 11, 6, 11],
              background="#0a0d12@0.85", radius=8),
    ], padding=0),
    page("musique", [
        texte("Musique", 22), cadre([], height=22),
        lie("title", 30, ORANGE), texte("Composée et jouée par la démo", 14, DOUX), cadre([], height=26),
        ligne([bouton("Lecture", "music_play", variant="primary", width=170, height=52, visible_if="!Jeu.Data.playing"),
               bouton("Pause", "music_play", variant="primary", width=170, height=52, visible_if="Jeu.Data.playing"),
               bouton("Morceau suivant", "music_next", width=200, height=52)], gap=14)]),
    page("etat", [
        ligne([cadre([{"type": "gauge", "bind": "Jeu.Data.rpm", "max": 5000, "step": 1000, "unit": 1000, "red": 4600,
                       "needle": True, "width": 116, "height": 116, "color": ORANGE}]),
               cadre([lie("rpm", 24, TEXTE, "{} tr/min"), lie("gear_text", 17, TEXTE, "Rapport {}"), lie("box", 14, DOUX),
                      lie("fuel", 14, DOUX, "Gazole : {} L")], gap=6)], gap=22),
        ligne([roue("fl", "Avant gauche"), roue("fr", "Avant droite")], gap=12),
        ligne([roue("rl", "Arrière gauche"), roue("rr", "Arrière droite")], gap=12)], gap=9),
    page("commandes", commandes(), gap=12),
    page("recul", [
        *[{"type": "image", "path": f"ui/recul_{k + 2}.png", "alt": "", "absolute": True, "left": 0, "top": 0, "width": 532, "height": 360,
           "visible_if": f"Jeu.Data.guide == {k}"} for k in range(-2, 3)],
        cadre([texte("Caméra de recul", 14)], absolute=True, left=14, top=12, padding=[5, 10, 5, 10], background="#0a0d12@0.8", radius=8),
    ], background="#000000@0.0", padding=0),
    onglets(),
], width="100%", height="100%")
ecran("ecran", racine)

# Le rapport engagé, entre le compteur de vitesse et le compte-tours.
ecran("rapport", cadre([lie("gear_text", 52, "#ff8a2b")], width="100%", height="100%", align="center", justify="center"))

AIDE = [("Z Q S D", "Conduire"), ("Espace", "Frein à main"), ("E / A", "Rapport + / −"), ("G", "Boîte manuelle ou automatique"),
        ("C", "Changer de vue"), ("X", "Carrosserie transparente"), ("V", "Ralentir la mécanique"),
        ("1 à 4", "Portières"), ("5 à 8", "Vitres"), ("9 / 0", "Coffre / capot"), ("L / H / W", "Phares / détresse / essuie-glaces"),
        ("F", "Appuyer sur le bouton regardé"), ("Clic droit", "Tourner la tête (poste de conduite)"),
        ("I / M / R", "Moteur / musique / remettre en place"), ("Tab", "Cacher cette aide")]
hud = cadre([
    cadre([ligne([lie("speed", 54), texte("km/h", 16, DOUX)], gap=8, align="end"),
           ligne([texte("Rapport", 14, DOUX), lie("gear_text", 26, ORANGE), lie("rpm", 14, DOUX, "{} tr/min")], gap=10),
           {"type": "bar", "bind": "Jeu.Data.rpm", "max": 5000, "width": 210, "height": 7, "color": ORANGE},
           texte("Moteur coupé : I pour démarrer", 13, "#ffb38a", visible_if="!Jeu.Data.engine")],
          absolute=True, right=24, bottom=22, padding=[10, 18, 14, 18], gap=6, background="#0a0d12@0.72", radius=14, visible_if="Jeu.Data.view != ecran"),
    cadre([lie("lane", 20), ligne([lie("view_name", 13, DOUX), lie("slow_text", 13, ORANGE)], gap=12)],
          absolute=True, left=24, top=20, padding=[9, 16, 10, 16], gap=3, background="#0a0d12@0.72", radius=12),
    cadre([ligne([texte(k, 14, ORANGE, width=86), texte(v, 14)], gap=8) for k, v in AIDE], absolute=True, left=24, bottom=22,
          padding=[12, 18, 12, 16], gap=5, background="#0a0d12@0.72", radius=14, visible_if="Jeu.Data.tips"),
    cadre([cadre([], width=6, height=6, radius=3, background="#ffffff@0.75")], absolute=True, left=0, top=0, width="100%", height="100%",
          align="center", justify="center", visible_if="Jeu.Data.view == conducteur"),
    cadre([cadre([lie("target", 15, TEXTE, "F : {}")], padding=[5, 12, 5, 12], background="#0a0d12@0.8", radius=8)], absolute=True, left=0,
          top="54%", width="100%", align="center", visible_if="Jeu.Data.target"),
], width="100%", height="100%")
ecran("hud", hud, hud=True, overlay=True)

# Repères de recul : la largeur de la voiture à 0,5, 1,2 et 2,5 m, courbés selon le volant.
for k in range(5):
    g = 3
    im = Image.new("RGBA", (532 * g, 360 * g))
    d = ImageDraw.Draw(im)
    courbe = (k - 2) * 34

    def point(cote, t):
        """t : 0 au pare-chocs, 1 au loin."""
        demi = 205 * (1 - t) + 74 * t
        return ((266 + cote * demi + courbe * t * t) * g, (330 - 200 * t) * g)

    for a, b, couleur in ((0, .34, (235, 60, 40)), (.34, .66, (245, 180, 40)), (.66, 1, (80, 210, 110))):
        for cote in (-1, 1):
            d.line([point(cote, a + (b - a) * i / 12) for i in range(13)], fill=couleur + (235,), width=5 * g, joint="curve")
        d.line([point(-1, b), point(1, b)], fill=couleur + (235,), width=4 * g)
    im.resize((532 * 2, 360 * 2), Image.LANCZOS).save(ASSETS / f"ui/recul_{k}.png", optimize=True)
