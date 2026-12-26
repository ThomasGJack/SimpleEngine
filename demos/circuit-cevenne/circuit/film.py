"""Film de la course : images calculées une à une, donc fluides sur toute machine.

    python film.py CLIENT DOSSIER

Écrit DOSSIER/images/00000.jpg… à 30 images par seconde. L'ordinateur tient le volant ; la partie est la même
à chaque lancement. Réglages : TAILLE (1920x1080), QUALITE (high), PAS (1 ; 15 = deux images par
seconde, pour un essai), FENETRE (1 ; 0 = sans fenêtre). Demande pillow.
"""

import json
import math
import os
import subprocess
import sys
import time
from pathlib import Path

from PIL import Image

ICI = Path(__file__).resolve().parent
JEU = ICI.parent
IPS = 30
client, sortie = Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve()
images = sortie / "images"
images.mkdir(parents=True, exist_ok=True)
os.environ["SE_DEMO_SORTIE"] = str(sortie)
sys.path.insert(0, str(JEU.parent / "dernier-virage/outils"))
large, haut = (int(k) for k in os.environ.get("TAILLE", "1920x1080").split("x"))
pas = int(os.environ.get("PAS", "1"))


def doux(k):
    return k * k * (3 - 2 * k)


def glisse(oeil0, oeil1, cible0, cible1):
    """Caméra attachée à la voiture (x à droite, y en haut, -z devant)."""
    def vue(k, voiture, _depart):
        q = math.radians(voiture["heading_deg"])
        c, s, p = math.cos(q), math.sin(q), voiture["position"]

        def place(a, b):
            x, y, z = (m + (n - m) * doux(k) for m, n in zip(a, b))
            return [p[0] + x * c + z * s, p[1] + y, p[2] - x * s + z * c]
        return place(oeil0, oeil1), place(cible0, cible1)
    return vue


def bord(devant, cote, dessus):
    """Caméra posée au bord de la route, `devant` mètres plus loin que la voiture au début du plan."""
    def vue(_k, voiture, depart):
        q = math.radians(depart["heading_deg"])
        p, v = depart["position"], voiture["position"]
        oeil = [p[0] - math.sin(q) * devant + math.cos(q) * cote, p[1] + dessus, p[2] - math.cos(q) * devant - math.sin(q) * cote]
        return oeil, [v[0], v[1] + .4, v[2]]
    return vue


# (instant de la course en secondes, durée, caméra ; None : celle du jeu)
PLANS = [
    (.3, 3.2, glisse([3.6, .5, -5.2], [1.6, .7, -5.6], [-.6, .3, .5], [-1.2, .3, 3])),
    (3.6, 5.0, None),
    (14.0, 2.6, glisse([1.9, .1, 1.9], [1.8, .05, 1.0], [.6, -.05, -3.5], [.6, -.05, -3.5])),
    (24.0, 3.2, bord(38, 7.5, .5)),
    (33.0, 4.0, None),
    (44.0, 3.0, glisse([-1.2, 1.5, -7.5], [1.4, 1.2, -7.0], [0, .2, 4], [0, .2, 4])),
    (56.0, 3.0, glisse([-.38, .62, .34], [-.38, .62, .34], [-.30, .37, -1.0], [-.30, .37, -1.0])),
    (66.0, 3.0, glisse([9, 7, 11], [-3, 6, 12], [0, 0, -8], [0, 0, -8])),
    (92.0, 3.6, None),
]

args = [str(client), "--project", str(JEU), "--paused", "--tick-rate", str(IPS), "--quality", os.environ.get("QUALITE", "high"),
        "--mcp", "--mcp-port", "7899", "--mcp-config", str(sortie / "mcp.toml")]
if os.environ.get("FENETRE", "1") == "0":
    args.append("--headless")
jeu = subprocess.Popen(args, stdout=open(sortie / "jeu.log", "w"), stderr=subprocess.STDOUT)


def outil(nom, **a):
    r = m.call(nom, a)
    if r.startswith("ERREUR"):
        sys.exit(f"{nom} : {r[:400]}")
    return r


try:
    for _ in range(180):
        time.sleep(1)
        sys.modules.pop("client_mcp", None)
        try:
            import client_mcp as m
            m.start()
            m.call("vehicle_status")
            break
        except Exception:
            continue
    else:
        sys.exit(f"le jeu ne répond pas : voir {sortie / 'jeu.log'}")
    outil("race_control", action="start")
    outil("race_control", action="autopilot", on=True)
    fait, numero = 0, 0
    for debut, duree, camera in PLANS:
        vise = round(debut * IPS)
        while fait < vise:                                     # par petits bouts : un appel reste court
            n = min(150, vise - fait)
            outil("step", n=n)
            fait += n
        joueur = json.loads(outil("vehicle_status"))["vehicles"][0]
        depart, total = joueur, round(duree * IPS)
        for i in range(total):
            outil("step", n=1)
            fait += 1
            numero += 1
            if i % pas:
                continue
            vue = {}
            if camera:
                joueur = json.loads(outil("vehicle_status"))["vehicles"][0]
                vue["eye"], vue["look_at"] = camera(i / max(total - 1, 1), joueur, depart)
            r = outil("screenshot", width=large, height=haut, **vue)
            image = Path(r.split("IMAGE ")[1].split("\n")[0])
            with Image.open(image) as im:
                im.convert("RGB").save(images / f"{numero - 1:05d}.jpg", quality=95)
            image.unlink()
        print(debut, "s :", total, "images", flush=True)
finally:
    jeu.terminate()
    jeu.wait()
