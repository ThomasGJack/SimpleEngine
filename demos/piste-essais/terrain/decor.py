"""Bâtiment, atelier, panneaux, glissières, arbres et voiture du centre d'essai."""

import json
import math
import random
import shutil
import struct
import tomllib
from pathlib import Path

import numpy as np
import relief as R
from glb import Glb, Matiere
from matieres import cartes
from PIL import Image, ImageDraw, ImageFont
from shapely import Point

DECORS = Path(__file__).resolve().parents[2] / "dernier-virage/assets/models/decors"
POLICE = "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf"
CUBE = np.array([[x, y, z] for x in (-.5, .5) for y in (-.5, .5) for z in (-.5, .5)])
FACES = np.array([[0, 1, 3], [0, 3, 2], [4, 6, 7], [4, 7, 5], [0, 4, 5], [0, 5, 1], [2, 3, 7], [2, 7, 6],
                  [0, 2, 6], [0, 6, 4], [1, 5, 7], [1, 7, 3]])
PANNEAUX = [
    ("ville", "VILLE", "dos-d'âne, coussins, plateau"), ("alternees", "BOSSES ALTERNÉES", "torsion de la caisse"),
    ("paves", "PAVÉS ET TÔLE", "vibrations, nids-de-poule"), ("sauts", "TREMPLINS", "50 puis 70 km/h"),
    ("pente", "PENTE 30 %", "montée, descente à 20 %"), ("gue", "GUÉ ET GRAVIER", "eau : 32 cm"),
    ("cercle", "CERCLE DE DÉRAPAGE", "rayons 14, 24 et 37 m"), ("anneau", "ANNEAU", "virage relevé à 24°")]


def enseignes():
    """Planche des panneaux, 512 × 192 pixels chacun, et l'enseigne du bâtiment en bas."""
    im = Image.new("RGB", (1024, 192 * 4 + 160), (16, 62, 120))
    d = ImageDraw.Draw(im)
    for k, (_, titre, sous) in enumerate(PANNEAUX):
        x, y = k % 2 * 512, k // 2 * 192
        d.rounded_rectangle([x + 8, y + 8, x + 503, y + 183], 16, outline=(240, 240, 240), width=6)
        t = 60
        while d.textlength(titre, font=ImageFont.truetype(POLICE, t)) > 450:
            t -= 2
        d.text((x + 256, y + 78), titre, (245, 245, 245), ImageFont.truetype(POLICE, t), anchor="mm")
        d.text((x + 256, y + 138), sous, (205, 220, 240), ImageFont.truetype(POLICE, 25), anchor="mm")
    d.rectangle([0, 768, 1024, 928], fill=(200, 78, 22))
    d.text((512, 848), "CENTRE D'ESSAI", (250, 246, 240), ImageFont.truetype(POLICE, 96), anchor="mm")
    return np.asarray(im)


def boite(g, m, centre, taille, yaw=0., pente=0.):
    a, p = math.radians(yaw), math.radians(pente)
    v = CUBE * taille
    v = v @ np.array([[1, 0, 0], [0, math.cos(p), math.sin(p)], [0, -math.sin(p), math.cos(p)]])
    v = v @ np.array([[math.cos(a), 0, -math.sin(a)], [0, 1, 0], [math.sin(a), 0, math.cos(a)]]) + centre
    g.ajouter("decor", m, v, FACES)
    return v, FACES


def image(g, m, centre, large, haut, cadre, yaw=0.):
    """Rectangle debout qui montre `cadre` (x0, y0, x1, y1 en pixels) de la planche."""
    a = math.radians(yaw)
    droite, devant = np.array([math.cos(a), 0, -math.sin(a)]), np.array([math.sin(a), 0, math.cos(a)])
    c = np.asarray(centre) + devant * .001
    coins = [c + droite * x * large / 2 + np.array([0, y * haut / 2, 0]) for x, y in ((-1, -1), (1, -1), (1, 1), (-1, 1))]
    h, w = m.image.shape[:2]
    x0, y0, x1, y1 = cadre
    uv = np.array([(x0 / w, y1 / h), (x1 / w, y1 / h), (x1 / w, y0 / h), (x0 / w, y0 / h)])
    g.ajouter("decor", m, coins, [[0, 1, 2], [0, 2, 3]], uv)


def poser(assets, entite, place, forme, colline, occupe):
    g = Glb()
    blanc = Matiere("bardage", (.78, .79, .80), .45)
    gris = Matiere("structure", (.16, .17, .18), .5, .3)
    zinc = Matiere("zinc", (.62, .64, .66), .38, .9)
    verre = Matiere("vitrage", (.03, .05, .06), .06)
    orange = Matiere("orange", (.60, .17, .03), .45)
    dalle = Matiere("dalle", cartes=cartes("beton", 512))
    planche = Matiere("enseignes", rugosite=.5, image=enseignes())
    durs = []

    # Bâtiment de contrôle : deux niveaux vitrés, casquette orange et enseigne, face à la piste.
    bx, bz = -22., 166.
    durs.append(boite(g, blanc, (bx, 2.0, bz), (30, 4.0, 10)))
    durs.append(boite(g, blanc, (bx + 6, 5.5, bz + .5), (14, 3.0, 8)))
    boite(g, orange, (bx, 4.15, bz - .6), (31, .35, 11.6))
    boite(g, gris, (bx + 6, 7.1, bz), (15.2, .25, 10))
    for k in range(9):
        boite(g, verre, (bx - 13 + 3 * k, 1.75, bz - 5.01), (2.7, 2.6, .06))
    for k in range(6):
        boite(g, verre, (bx + .3 + 2.28 * k, 5.6, bz - 3.52), (2.1, 2.1, .06))
    for x, z in ((bx - 7.01, 0),):
        boite(g, gris, (bx - 1, 1.2, bz - 5.06), (1.8, 2.4, .05))
    image(g, planche, (bx + 6, 7.95, bz - 4.4), 9.6, 1.5, (0, 768, 1024, 928), 180)
    boite(g, gris, (bx + 6, 7.95, bz - 4.36), (9.8, 1.6, .06))
    # Atelier ouvert à trois places.
    ax, az = 33., 156.
    for x in (-13.5, -4.5, 4.5, 13.5):
        durs.append(boite(g, gris, (ax + x, 2.3, az - 5), (.28, 4.6, .28)))
    durs.append(boite(g, blanc, (ax, 2.3, az + 5), (27.4, 4.6, .2)))
    durs.append(boite(g, blanc, (ax - 13.6, 2.3, az), (.2, 4.6, 10.2)))
    durs.append(boite(g, blanc, (ax + 13.6, 2.3, az), (.2, 4.6, 10.2)))
    boite(g, gris, (ax, 4.72, az), (28.4, .24, 11.6))
    boite(g, orange, (ax, 4.72, az - 5.85), (28.4, .5, .12))
    boite(g, dalle, (ax, .005, az), (27.2, .03, 10))
    for k in range(3):                                         # établis
        durs.append(boite(g, zinc, (ax - 9 + 9 * k, .45, az + 4.3), (4.5, .9, .8)))

    # Panneaux à l'entrée de chaque voie.
    lieux = {n: (x + d + .9, R.SUD - 1.5) for n, (x, d) in R.VOIES.items()}
    lieux |= {"cercle": (R.CERCLE[0] + 7, R.SUD - 1.5), "anneau": (R.DEDANS - 5, R.SUD - 1.5)}
    for k, (nom, *_) in enumerate(PANNEAUX):
        x, z = lieux[nom]
        for s in (-.9, .9):
            boite(g, zinc, (x + s, 1.15, z), (.07, 2.3, .07))
        boite(g, zinc, (x, 1.95, z - .045), (2.44, .94, .03))
        x0, y0 = k % 2 * 512, k // 2 * 192
        image(g, planche, (x, 1.95, z - .02), 2.4, .9, (x0, y0, x0 + 512, y0 + 192))

    # Glissières : crête du virage relevé, et les deux bords de la pente.
    def glissiere(points, pas):
        """`points` : positions du pied, tous les `pas` mètres."""
        for a, b in zip(points, points[1:]):
            m, d = (a + b) / 2, b - a
            long, plan = np.linalg.norm(d), math.hypot(d[0], d[2])
            yaw, pente = math.degrees(math.atan2(d[0], d[2])), -math.degrees(math.atan2(d[1], plan))
            durs.append(boite(g, zinc, m + [0, .62, 0], (.07, .31, long + .02), yaw, pente))
            boite(g, zinc, a + [0, .32, 0], (.10, .75, .10), yaw)

    a = np.linspace(.08, np.pi - .08, 100)
    r = R.DEHORS + .7
    glissiere(np.stack([r * np.cos(a), R.LARGE * np.tan(R.devers(a)), -R.DROITE - r * np.sin(a)], 1), 4)
    x, demi = R.VOIES["pente"]
    z = np.arange(74, 14, -4.)
    for s in (-1, 1):
        u = x + s * (demi - .12)
        glissiere(np.stack([np.full(len(z), u), R.pente(0, z), z], 1), 4)

    (assets / "models/piste").mkdir(parents=True, exist_ok=True)
    print("decor.glb", g.ecrire(assets / "models/piste/decor.glb"), "triangles")
    entite("Bâtiments et glissières", Transform3d=place(0, 0, 0), Model3d={"model": "models/piste/decor.glb"})
    base, vs, ts = 0, [], []
    for v, t in durs:
        vs.append(v), ts.append(t + base)
        base += len(v)
    entite("Murs et glissières", Transform3d=place(0, 0, 0), RigidBody3d={"kind": "fixed"},
           Collider3d={"layer": "building", "shape": forme(np.concatenate(vs), np.concatenate(ts))},
           RealMaterial={"material": "steel"})

    def modele(nom):
        shutil.copyfile(DECORS / f"{nom}.glb", assets / f"models/piste/{nom}.glb")
        return {"model": f"models/piste/{nom}.glb"}

    lampe = modele("lampadaire_parking")
    for x in (-100, -60, 10, 60, 100):
        entite("Lampadaire", Transform3d=place(x, 0, 151, 180), Model3d=lampe)
    cone = modele("cone")
    for k in range(12):                                        # slalom sur la ligne droite
        entite(f"Cône {k + 1}", Transform3d=place(R.RAYON, .0, 90 - 18 * k), Model3d=cone,
               Collider3d={"shape": {"box": {"half_extents": [.16, .38, .16]}}, "sensor": True})

    # Arbres : isolés près de la piste, bouquets sur les collines.
    rnd = random.Random(7)
    pris = []

    def semer(noms, combien, bon, ecart, echelle):
        fait = 0
        while fait < combien:
            x, z = rnd.uniform(-440, 440), rnd.uniform(-440, 440)
            if not bon(x, z) or any((x - a) ** 2 + (z - b) ** 2 < ecart * ecart for a, b in pris):
                continue
            pris.append((x, z))
            s = round(rnd.uniform(*echelle), 2)
            y = float(colline(np.array(x), np.array(z))) - .05
            entite("Arbre", Transform3d=place(x, y, z, rnd.randrange(360), [s, s, s]), Model3d=noms[fait % len(noms)])
            fait += 1

    def ecart_stade(x, z):
        return math.hypot(x, max(abs(z) - R.DROITE, 0))

    libre = occupe.buffer(7)
    dedans = lambda x, z: ecart_stade(x, z) < R.DEDANS - 6 and abs(z) > 160 and not libre.contains(Point(x, z)) and not (z > 0 and abs(x) < 60 and z < 185)  # noqa: E731
    semer([modele("bouleau")], 34, dedans, 9, (.75, 1.15))
    semer([modele("buisson_1")], 30, dedans, 5, (.8, 1.5))
    semer([modele("epicea_isole"), modele("bouleau")], 70, lambda x, z: 160 < ecart_stade(x, z) < 215, 10, (.7, 1.1))
    semer([modele("bouquet_meleze"), modele("bouquet_fond_1")], 260, lambda x, z: ecart_stade(x, z) > 215, 11, (.8, 1.3))


def _tourner(q):
    x, y, z, w = q
    return np.array([[1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)],
                     [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)],
                     [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)]])


def _angles(m):
    """Rotation en degrés, dans l'ordre Y, X, Z du moteur."""
    return [round(math.degrees(k), 2) for k in (
        math.asin(-max(-1, min(1, m[1, 2]))), math.atan2(m[0, 2], m[2, 2]), math.atan2(m[1, 0], m[1, 1]))]


def voiture(entite, place):
    """Le break devant la piste, avec son écran central, sa caméra de recul et le script de jeu."""
    assets = Path(__file__).resolve().parents[1] / "assets"
    fiche = tomllib.loads((assets / "vehicles/cevenne.sevehicle").read_text())
    brut = (assets / fiche["model"]).read_bytes()
    noeuds = json.loads(brut[20:20 + struct.unpack("<I", brut[12:16])[0]])["nodes"]
    ecran = next(n for n in noeuds if n.get("name") == "interior.screen")
    tour = _tourner(ecran["rotation"])
    # L'écran du modèle regarde vers son +Y ; un panneau regarde vers son +Z.
    pose = np.stack([tour[:, 0], -tour[:, 2], tour[:, 1]], 1)
    centre = np.array(ecran["translation"]) + tour[:, 1] * .0016
    depart = place(0, fiche["params"]["real_car"]["ride_height"], 128)
    auto = entite("Cévenne", Transform3d=depart, Model3d={"model": fiche["model"]},
                  Vehicle={"type_name": fiche["name"], "seats": fiche["seats"], "params": fiche["params"],
                           "cabin": fiche["cabin"]},
                  VehicleState={"position": depart["translation"], "velocity": [0, 0, 0]},
                  Seats={"occupants": [None] * fiche["seats"]},
                  VehicleEquipment={"gearbox": "manual", "gear": 0, "engine": True},
                  MapMarker={"label": "Cévenne", "shape": "arrow", "color": [.95, .35, .08, 1], "size": 12})
    entite("Écran central", Transform3d=place(0, 0, 128), Parent={"id": auto, "local": {
        "translation": [round(float(k), 4) for k in centre], "rotation": _angles(pose)}},
        WorldPanel={"screen": "ecran", "size": [.264, .1486], "height": 360, "range": 6})
    entite("Caméra de recul", Transform3d=place(0, 0, 130),
           Parent={"id": auto, "local": {"translation": [0, .40, 2.44], "rotation": [-24, 180, 0]}})
    entite("Caméra", Transform3d=place(0, 2, 136), Camera3d={"fov": 55, "near": .05, "far": 1500})
    entite("Jeu", Script={"path": "scripts/essai.luau"})
