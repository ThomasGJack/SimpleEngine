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
from matieres import cartes, matiere
from PIL import Image, ImageDraw, ImageFilter, ImageFont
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
    ("terre", "TERRE ET BOUE", "ornières, vagues, trous"),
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


@matiere("bac_acier", 1.0, taille=512)
def _bac_acier(n, r):
    """Bardage en acier laqué anthracite : nervures verticales de 20 cm, un peu de poussière."""
    from matieres import bruit
    u = np.tile((np.arange(n) + .5) / n * 5 % 1, (n, 1))
    haut = np.clip((np.abs(u - .5) - .18) / .08, 0, 1)
    sale = bruit(n, r, 2, 40, 1.0)
    c = np.array([.17, .185, .20]) * (.88 + .18 * haut + .16 * sale)[..., None]
    return c, haut * .022, .42 + .22 * sale


@matiere("enduit_net", 3.0, taille=1024)
def _enduit_net(n, r):
    """Enduit gris clair entretenu : grain fin, nuances larges, à peine sali au pied."""
    from matieres import bruit
    large, fin = bruit(n, r, 1, 10, 1.1), bruit(n, r, 40, None, .4)
    v = np.tile(((np.arange(n) + .5) / n)[:, None], (1, n))
    pied = np.clip(1 - np.minimum(v, 1 - v) / .10, 0, 1) * (.4 + .6 * bruit(n, r, 6, 60, .9))
    c = np.array([.66, .655, .63]) * (.90 + .12 * large + .08 * fin - .16 * pied)[..., None]
    return c, fin * .003, .88 - .05 * large


def interieurs():
    """Quatre bureaux vus à travers la vitre : sombres, avec plafonniers, stores et mobilier."""
    rnd = random.Random(5)
    im = Image.new("RGB", (2048, 512))
    d = ImageDraw.Draw(im)
    for k in range(4):
        x0 = 512 * k
        for y in range(512):                                   # la pièce s'assombrit vers le fond
            c = 20 + 26 * abs(y - 215) / 300
            d.line([(x0, y), (x0 + 511, y)], fill=(int(c), int(c * 1.05), int(c * 1.08)))
        d.rectangle([x0 + 90, 120, x0 + 420, 330], fill=(40, 42, 42))                      # mur du fond
        d.rectangle([x0 + 120 + 60 * (k % 3), 160, x0 + 200 + 60 * (k % 3), 330], fill=(27, 28, 30))
        for j in range(3):                                     # plafonniers en fuite
            e, y = 1 - .27 * j, 40 + 26 * j
            d.polygon([(x0 + 256 - 120 * e, y), (x0 + 256 + 120 * e, y), (x0 + 256 + 105 * e, y + 9), (x0 + 256 - 105 * e, y + 9)],
                      fill=(212, 214, 200))
        for _ in range(3):                                     # bureaux, écrans et sièges
            x, y = x0 + rnd.randrange(20, 380), rnd.randrange(330, 380)
            d.rectangle([x, y, x + 130, y + 12], fill=(96, 82, 66))
            d.rectangle([x + 34, y - 46, x + 96, y - 8], fill=(14, 16, 20))
            d.rectangle([x + 38, y - 42, x + 92, y - 12], fill=(44, 66, 92))
            d.rounded_rectangle([x + 46, y + 14, x + 88, y + 90], 10, fill=(18, 18, 20))
        if k % 2:                                              # store à moitié baissé
            for y in range(0, 150 + 60 * (k % 3), 9):
                d.rectangle([x0, y, x0 + 511, y + 6], fill=(134, 134, 128))
    return np.asarray(im.filter(ImageFilter.GaussianBlur(1.2)))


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
    murs = Matiere("murs", cartes=cartes("enduit_net", 1024))
    acier = Matiere("bardage", cartes=cartes("bac_acier", 512))
    dedans = Matiere("vitrage", rugosite=.05, image=interieurs())
    jaune = Matiere("protection", (.80, .50, .03), .5)
    gris = Matiere("structure", (.16, .17, .18), .5, .3)
    zinc = Matiere("zinc", (.62, .64, .66), .38, .9)
    orange = Matiere("orange", (.60, .17, .03), .45)
    dalle = Matiere("dalle", cartes=cartes("beton", 512))
    planche = Matiere("enseignes", rugosite=.5, image=enseignes())
    durs = []

    # Bâtiment de contrôle : deux niveaux vitrés, casquette orange et enseigne, face à la piste.
    def baie(x, y, z, large, haut, k):
        """Fenêtre en retrait dans son cadre, avec ce qu'on voit derrière la vitre."""
        image(g, dedans, (x, y, z - .02), large, haut, (512 * (k % 4), 0, 512 * (k % 4) + 512, 512), 180)
        for s in (-1, 1):
            boite(g, gris, (x + s * (large / 2 + .03), y, z - .04), (.07, haut + .13, .13))
            boite(g, gris, (x, y + s * (haut / 2 + .03), z - .04), (large + .13, .07, .13))
        boite(g, gris, (x, y + haut * .28, z - .035), (large, .045, .07))
        boite(g, zinc, (x, y - haut / 2 - .08, z - .10), (large + .2, .03, .24), pente=-6)

    bx, bz = -22., 166.
    durs.append(boite(g, murs, (bx, 2.0, bz), (30, 4.0, 10)))
    durs.append(boite(g, acier, (bx + 6, 5.5, bz + .5), (14, 3.0, 8)))
    boite(g, dalle, (bx, .16, bz), (30.1, .5, 10.1))                    # soubassement
    boite(g, dalle, (bx, .04, bz - 7.2), (33, .14, 4.4))                # trottoir
    boite(g, orange, (bx, 4.15, bz - .6), (31, .35, 11.6))
    boite(g, zinc, (bx, 4.35, bz - .6), (31.1, .05, 11.7))              # couvertine
    boite(g, gris, (bx, 3.95, bz - 5.7), (30.6, .05, 1.3))              # sous-face
    boite(g, gris, (bx + 6, 7.1, bz), (15.2, .25, 10))
    boite(g, zinc, (bx + 6, 7.24, bz), (15.3, .05, 10.1))
    for k in range(9):
        if k != 4:
            baie(bx - 13 + 3 * k, 2.0, bz - 5.0, 2.45, 2.1, k)
    for k in range(6):
        baie(bx + .3 + 2.28 * k, 5.6, bz - 3.5, 1.95, 1.9, k + 2)
    image(g, dedans, (bx - 1, 1.32, bz - 5.03), 1.8, 2.4, (512, 0, 1024, 512), 180)   # entrée vitrée
    for x in (-.93, 0, .93):
        boite(g, gris, (bx - 1 + x, 1.32, bz - 5.07), (.08, 2.5, .10))
    boite(g, gris, (bx - 1, 2.58, bz - 5.07), (1.95, .09, .10))
    for x in (-.12, .12):
        boite(g, zinc, (bx - 1 + x, 1.2, bz - 5.15), (.03, .7, .03))
    boite(g, gris, (bx - 1, 2.95, bz - 5.9), (3.0, .10, 1.8))           # auvent
    for x in (-14.7, 14.7):                                    # descentes d'eau
        boite(g, zinc, (bx + x, 2.0, bz - 5.07), (.09, 3.9, .09))
    for x in (-10, -3.4, 1.4, 11):                             # appliques
        boite(g, gris, (bx + x + .5, 3.45, bz - 5.1), (.16, .26, .18))
    for x, large in ((-9, 1.6), (-5.5, 1.1), (-12.5, 1.1)):    # climatiseurs et sortie de toit
        boite(g, zinc, (bx + x, 4.95, bz + 1), (large, 1.0, .9))
        for k in range(5):
            boite(g, gris, (bx + x, 4.65 + .15 * k, bz + .54), (large - .16, .05, .03))
    boite(g, zinc, (bx + 11, 8.7, bz + 2), (.05, 3.2, .05))             # mât d'antenne
    for k in range(4):
        boite(g, zinc, (bx + 11, 9.0 + .35 * k, bz + 2), (.9 - .15 * k, .025, .025))
    image(g, planche, (bx + 6, 7.95, bz - 4.4), 9.6, 1.5, (0, 768, 1024, 928), 180)
    boite(g, gris, (bx + 6, 7.95, bz - 4.36), (9.8, 1.6, .06))
    for x in (-4, 0, 4):
        boite(g, gris, (bx + 6 + x, 7.6, bz - 4.2), (.08, 1.2, .30))
    # Atelier ouvert à trois places.
    ax, az = 33., 156.
    for x in (-13.5, -4.5, 4.5, 13.5):
        durs.append(boite(g, gris, (ax + x, 2.3, az - 5), (.28, 4.6, .28)))
        boite(g, jaune, (ax + x, .6, az - 5), (.30, 1.2, .30))
    durs.append(boite(g, acier, (ax, 2.3, az + 5), (27.4, 4.6, .2)))
    durs.append(boite(g, acier, (ax - 13.6, 2.3, az), (.2, 4.6, 10.2)))
    durs.append(boite(g, acier, (ax + 13.6, 2.3, az), (.2, 4.6, 10.2)))
    boite(g, gris, (ax, 4.72, az), (28.4, .24, 11.6))
    boite(g, orange, (ax, 4.72, az - 5.85), (28.4, .5, .12))
    for k in range(7):                                         # poutres du toit
        boite(g, gris, (ax - 13.2 + 4.4 * k, 4.45, az), (.14, .32, 10))
    boite(g, dalle, (ax, .005, az), (27.2, .03, 10))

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
    # Atelier équipé, abords du bâtiment.
    for nom, x, z, yaw in (
            ("pont_elevateur", ax - 9, az, 0), ("pont_elevateur", ax, az, 0),
            ("etabli", ax - 9, az + 4.5, 180), ("etabli", ax + 9, az + 4.5, 180), ("rayonnage_garage", ax - 1.2, az + 4.6, 180),
            ("rayonnage_garage", ax + 1.2, az + 4.6, 180), ("servante_outils", ax - 6.2, az + 2, 200), ("servante_outils", ax + 5.6, az + 1, 160),
            ("compresseur", ax + 12.4, az + 3.6, 90), ("fut_huile", ax + 12.9, az + 1.6, 0), ("fut_huile", ax + 12.9, az + .9, 40),
            ("pile_pneus", ax - 12.7, az + 3, 90), ("pile_pneus", ax - 12.7, az + 1.4, 70), ("cric_rouleur", ax + 7, az - 1.5, 30),
            ("vie_presentoir_pneus", ax + 6.4, az + 4.4, 180),
            ("banc", bx + 3.4, bz - 5.7, 180), ("banc", bx - 6, bz - 5.7, 180), ("poubelle_bois", bx + 1.6, bz - 5.6, 180),
            ("vie_distributeur", bx + 7.4, bz - 5.6, 0), ("bac_fleurs", bx - 3.2, bz - 6.2, 0), ("bac_fleurs", bx + .2 + .8, bz - 6.9, 0),
            ("vie_borne_recharge", 24.6, 148.2, 180), ("vie_borne_recharge", 30.6, 148.2, 180),
            ("pile_pneus", R.VOIES["sauts"][0] - 6.4, 47, 0), ("pile_pneus", R.VOIES["sauts"][0] - 6.4, 45.8, 30),
            ("projecteur_chantier", R.VOIES["terre"][0] + 6.6, 60, 200)):
        entite(nom.replace("_", " ").capitalize(), Transform3d=place(x, .0 if z > 100 else .02, z, yaw), Model3d=modele(nom))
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

    def devant(nom, ecart):
        """Pose d'un panneau devant la pièce `nom` : elle regarde vers son +Y, lui vers son +Z."""
        piece = next(n for n in noeuds if n.get("name") == nom)
        tour = _tourner(piece["rotation"])
        pose = np.stack([tour[:, 0], -tour[:, 2], tour[:, 1]], 1)
        centre = np.array(piece["translation"]) + tour[:, 1] * ecart
        return {"translation": [round(float(k), 4) for k in centre], "rotation": _angles(pose)}

    depart = place(0, fiche["params"]["real_car"]["ride_height"], 128)
    auto = entite("Cévenne", Transform3d=depart, Model3d={"model": fiche["model"]},
                  Vehicle={"type_name": fiche["name"], "seats": fiche["seats"], "params": fiche["params"],
                           "cabin": fiche["cabin"]},
                  VehicleState={"position": depart["translation"], "velocity": [0, 0, 0]},
                  Seats={"occupants": [None] * fiche["seats"]},
                  VehicleEquipment={"gearbox": "manual", "gear": 0, "engine": True},
                  MapMarker={"label": "Cévenne", "shape": "arrow", "color": [.95, .35, .08, 1], "size": 12})
    entite("Écran central", Transform3d=place(0, 0, 128), Parent={"id": auto, "local": devant("interior.screen", .0016)},
        WorldPanel={"screen": "ecran", "size": [.264, .1486], "height": 360, "range": 6})
    entite("Rapport engagé", Transform3d=place(0, 0, 128), Parent={"id": auto, "local": devant("interior.gear", .0008)},
           WorldPanel={"screen": "rapport", "size": [.018, .013], "height": 72, "range": 4})
    entite("Caméra de recul", Transform3d=place(0, 0, 130),
           Parent={"id": auto, "local": {"translation": [0, .40, 2.44], "rotation": [-24, 180, 0]}})
    entite("Caméra", Transform3d=place(0, 2, 136), Camera3d={"fov": 55, "near": .05, "far": 1500})
    entite("Jeu", Script={"path": "scripts/essai.luau"})
