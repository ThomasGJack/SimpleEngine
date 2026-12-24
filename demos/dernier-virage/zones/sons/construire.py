#!/usr/bin/env python3
"""Refait la zone « sons » par les outils MCP de SimpleEngine.
usage : python3 construire.py PORT   (depuis le dossier où tourne le client --headless ; se.py doit être importable)"""
import json, math, sys
from se import Mcp

m = Mcp(int(sys.argv[1]))
while found := m("query_entities")["entities"]:  # 200 au plus à la fois
    for e in found:
        try: m("delete_entity", id=e["id"], confirm=True)
        except RuntimeError: pass
count = {}
REAL = {"chene": "wood_oak_white_white", "verre": "glass", "acier": "steel", "brique": "brick", "beton": "concrete",
        "laine": "mineral_wool", "granite": "granite", "moquette": "carpet", "carrelage": "ceramic_tile"}
LOOK = {  # couleur, rugosité, métal, motif, couleur du motif, échelle
    "chene": ((.40, .21, .09), .55, 0, "wood", (.22, .10, .04), 3), "verre": ((.42, .68, .70), .12, 0, None, None, 1),
    "acier": ((.30, .36, .42), .38, .75, None, None, 1), "brique": ((.44, .15, .09), .85, 0, None, None, 1),
    "beton": ((.42, .42, .40), .9, 0, None, None, 1), "laine": ((.28, .13, .34), .98, 0, None, None, 1),
    "granite": ((.40, .33, .33), .5, 0, None, None, 1), "moquette": ((.20, .08, .24), 1.0, 0, None, None, 1),
    "carrelage": ((.66, .72, .70), .25, 0, None, None, 1)}

def look(name, **over):
    c, r, me, pat, pc, ps = LOOK[name]
    d = {"base_color": [*c, 1], "roughness": r, "metallic": me}
    if pat: d.update(pattern=pat, pattern_color=list(pc), pattern_scale=ps, pattern_amount=.6)
    d.update(over)
    return d

def plain(c, r=.6, me=0., glow=None, **over):
    d = {"base_color": [*c, 1], "roughness": r, "metallic": me}
    if glow: d["emissive"] = list(glow)
    d.update(over)
    return d

def make(name, at, size=(1, 1, 1), mat=None, model="@cube", solid=False, real=None, yaw=0., numbered=True, **more):
    if numbered:
        count[name] = count.get(name, 0) + 1
        name = f"{name}_{count[name]}"
    c = {"Name": name if name.startswith("essai/") else "sons/" + name,
         "Transform3d": {"translation": list(at), "rotation": [0, yaw, 0], "scale": list(size)}}
    if model: c["Model3d"] = {"model": model}
    if mat: c["Material3d"] = mat
    if solid: c["Collider3d"] = {"shape": {"box": {"half_extents": [.5, .5, .5]}}, "friction": .6}
    if real: c["RealMaterial"] = {"material": REAL[real]}
    c.update(more)
    return m("create_entity", components=c)

# --- Décor d'essai, retiré à l'assemblage -------------------------------------------------------
make("essai/sol", (0, -.25, 0), (220, .5, 220), plain((.20, .23, .15), .95), solid=True, numbered=False)
make("essai/ciel", (0, 0, 0), model=None, numbered=False, Environment={"time_of_day": 14.5, "day_length": 0., "weather": "clear", "season": "summer"})
make("essai/camera", (24, 16, 26), model=None, numbered=False, Camera3d={"fov": 55., "near": .1, "far": 500., "target": [-6, 0, -1]})

# --- Règles -------------------------------------------------------------------------------------
make("origine", (0, 0, 0), model=None, numbered=False, Data={"zone": "sons"})
make("regles", (0, 0, 0), model=None, numbered=False, Data={"phase": "attente", "time": 0, "best": 0, "best_name": "", "source": 0, "found": 0})

# --- Le bâtiment : murs à hauteur d'épaule surmontés de vitres. Un mur invisible plein, nommé
#     « acou_<matière> », arrête le joueur et le son ; pas de plafond : porte fermée, le son
#     passe par-dessus les murs, étouffé. L'écho de chaque salle est un réglage du moteur (« salle_... »).
H, T = 2.4, .2
def wall(mat, axis, fixed, a, b, gaps=()):
    """Mur le long de « axis » (x ou z), à la coordonnée « fixed », de a à b, sauf dans les passages (centre, largeur)."""
    cuts, start = [], a
    for c, w in sorted(gaps):
        cuts.append((start, c - w / 2)); start = c + w / 2
    cuts.append((start, b))
    for s, e in cuts:
        n, mid = e - s, (s + e) / 2
        def place(y, h, t, extra=0.):
            return ((mid, y, fixed), (n + extra, h, t)) if axis == "x" else ((fixed, y, mid), (t, h, n + extra))
        at, size = place(H / 2, H, T)
        make("acou_" + mat, at, size, None, model=None, solid=True, real=mat)
        at, size = place(.55, 1.1, T); make("mur", at, size, look(mat))
        at, size = place(1.13, .06, T + .06, .03); make("lisse", at, size, plain((.10, .09, .08), .4, .5))
        at, size = place(1.74, 1.16, .03); make("vitre", at, size, plain((.55, .75, .8), .05, 0, shading="glass", opacity=.10, ior=1.05))
        at, size = place(2.36, .08, T, .02); make("lisse", at, size, plain((.10, .09, .08), .4, .5))
    for c, w in gaps:  # montants des passages
        for s in (-1, 1):
            p = c + s * (w / 2 + .05)
            make("montant", (p, H / 2, fixed) if axis == "x" else (fixed, H / 2, p), (.12, H, .24) if axis == "x" else (.24, H, .12), plain((.10, .09, .08), .4, .5))

D = 1.10  # passage d'une porte battante
wall("chene", "x", -10, -6, 4);  wall("verre", "x", -10, -16, -6); wall("acier", "x", -10, -26, -16)
wall("chene", "x", -2, -6, 4, [(1.5, D)]); wall("verre", "x", -2, -16, -6, [(-11, D)]); wall("acier", "x", -2, -26, -16, [(-18.5, D)])
wall("brique", "x", 2, -6, 4, [(-3, D)]); wall("laine", "x", 2, -16, -6, [(-8.5, D)]); wall("beton", "x", 2, -26, -16, [(-22.5, D)])
wall("brique", "x", 10, -6, 4);  wall("beton", "x", 10, -16, -6); wall("beton", "x", 10, -26, -16)
wall("chene", "z", 4, -10, -2);  wall("brique", "z", 4, 2, 10)
wall("verre", "z", -6, -10, -2, [(-7.5, 1.5)]); wall("brique", "z", -6, 2, 10, [(5, 1.5)])
wall("verre", "z", -16, -10, -2, [(-4.2, 1.5)]); wall("beton", "z", -16, 2, 10, [(7.8, 1.5)])
wall("acier", "z", -26, -10, -2, [(-5, D)]); wall("beton", "z", -26, 2, 10)

ECHO = {"chene": "room", "verre": "bathroom", "acier": "hall", "brique": "room", "laine": "none", "beton": "cave", "couloir": "room", "conteneur": "bathroom"}
ROOMS = [("chene", "chene", -1, -6), ("verre", "carrelage", -11, -6), ("acier", "acier", -21, -6),
         ("brique", "granite", -1, 6), ("laine", "moquette", -11, 6), ("beton", "beton", -21, 6)]
for mat, floor, x, z in ROOMS:
    make("sol_" + floor, (x, .01, z), (10, .04, 8), look(floor, base_color=[*(v * .45 for v in LOOK[floor][0]), 1]), solid=True, real=floor)
    make("salle_" + mat, (x, 1.3, z), (10, 2.6, 8), None, model=None, ReverbZone={"size": [1, 1, 1], "preset": ECHO[mat]})
make("sol_beton", (-11, .01, 0), (30, .04, 4), look("beton", base_color=[.15, .145, .14, 1]), solid=True, real="beton")
make("salle_couloir", (-11, 1.3, 0), (30, 2.6, 4), None, model=None, ReverbZone={"size": [1, 1, 1], "preset": ECHO["couloir"]})
# La salle feutrée : panneaux de laine contre les murs, qui boivent le son.
for at, size in [((-11, .75, 9.8), (9.4, 1.3, .16)), ((-15.8, .75, 4.2), (.16, 1.3, 3.6)), ((-6.2, .75, 7.9), (.16, 1.3, 3.6))]:
    make("panneau_laine", at, size, look("laine", base_color=[.36, .16, .42, 1]), solid=True, real="laine")
def door(at, yaw=0.):
    make("porte", at, (1, 1, 1), None, model="models/sons/porte.glb", yaw=yaw, RealMaterial={"material": REAL["chene"]},
         Collider3d={"shape": {"box": {"half_extents": [.55, 1.19, .03]}}, "friction": .5}, RigidBody3d={"kind": "kinematic"},
         NavDoor={"half_extents": [.55, 1.19, .03], "motion": "swing", "open_seconds": .5, "hold_seconds": 1.5})
for x, z in [(1.5, -2), (-11, -2), (-18.5, -2), (-3, 2), (-8.5, 2), (-22.5, 2)]: door((x, 1.22, z))
door((-26, 1.22, -5), 90.)

# --- Les conteneurs de la cour (ouverts sur le dessus pour la caméra) --------
def container(x, z, color):
    for at, size in [((x - 1.22, 1.25, z), (.08, 2.5, 6)), ((x + 1.22, 1.25, z), (.08, 2.5, 6)), ((x, 1.25, z - 3), (2.5, 2.5, .08))]:
        make("acou_acier", at, size, None, model=None, solid=True, real="acier")
    make("salle_conteneur", (x, 1.3, z), (2.4, 2.6, 6), None, model=None, ReverbZone={"size": [1, 1, 1], "preset": ECHO["conteneur"]})
    make("sol_acier", (x, .02, z), (2.4, .06, 6), plain((.22, .20, .17), .7, .3), solid=True, real="acier")
    make("conteneur", (x, .02, z), (1, 1, 1), plain(color, .5, .3), model="models/sons/conteneur.glb")
make("sol_beton", (-31.2, .0, 0), (10.4, .04, 20), look("beton", base_color=[.13, .125, .12, 1]), solid=True, real="beton")
for x, z in [(-27.2, -8.8), (-27.9, -7.8), (-34.9, 2.4)]:
    make("tonneau", (x, .02, z), (1, 1, 1), None, model="models/tonneau.glb", Collider3d={"shape": {"cylinder": {"half_height": .45, "radius": .3}}, "offset": [0, .45, 0]})
container(-32, -6.5, (.55, .13, .06)); container(-30.5, 7, (.06, .24, .36))

# --- Les quatorze cachettes ---------------------------------------------------------------------
SPOTS = [(-4.6, -9.35), (2.9, -9.35), (-14.6, -9.35), (-8.6, -9.35), (-24.9, -9.35), (-17.3, -9.35), (3.1, 2.65), (-.6, 7.2),
         (-14.9, 2.65), (-11.2, 6.6), (-17.4, 2.65), (-24.2, 7), (-32, -8.8), (-30.5, 4.7)]
for i, (x, z) in enumerate(SPOTS, 1):
    make(f"cachette_{i}", (x, .04, z), (1, 1, 1), None, model="models/sons/armoire.glb", numbered=False,
         Collider3d={"shape": {"box": {"half_extents": [.45, .575, .45]}}, "offset": [0, .575, 0], "friction": .5}, RealMaterial={"material": REAL["acier"]})
    make(f"trappe_{i}", (x, .64, z + .47), (.86, 1.05, .04), plain((.80, .40, .06), .45, .2), numbered=False,
         Collider3d={"shape": {"box": {"half_extents": [.5, .5, .5]}}, "friction": .5}, RigidBody3d={"kind": "kinematic"},
         RealMaterial={"material": REAL["acier"]},
         NavDoor={"half_extents": [.43, .525, .02], "motion": "swing", "open_seconds": .3, "hold_seconds": .5})

# --- La place d'entrée, à l'est -----------------------------------------------------------------
make("sol_beton", (18, .0, -1.5), (28, .04, 19), look("beton", base_color=[.17, .165, .16, 1]), solid=True, real="beton")
make("bande", (18, .025, 2.1), (28, .012, .12), plain((.85, .55, .10), .6)); make("bande", (18, .025, -2.1), (28, .012, .12), plain((.85, .55, .10), .6))
make("titre", (17, 5.0, -10.2), (1, 1, 1), None, model="models/sons/lettres_titre.glb", numbered=False)
make("fond_titre", (17, 5.0, -10.5), (10, 1.9, .25), plain((.05, .05, .07), .7))
for x in (12.6, 21.4): make("mat_titre", (x, 2.05, -10.5), (.25, 4.1, .25), plain((.12, .11, .10), .5, .6), solid=True)
make("socle", (8.6, .35, -6.5), (3.4, .7, 2.6), look("granite"), solid=True)
make("telephone_geant", (8.6, .7, -6.5), (10, 10, 10), None, model="models/sons/telephone.glb", yaw=180., numbered=False)
def lever(name, x, z, color=(.8, .08, .05)):
    make("pied", (x, .55, z - .12), (.22, 1.1, .16), plain((.12, .11, .10), .5, .6), solid=True)
    make(name, (x, .85, z), (.30, .55, .06), plain(color, .35), numbered=False, model="models/building/cube.glb",
         Collider3d={"shape": {"box": {"half_extents": [.5, .5, .5]}}}, RigidBody3d={"kind": "kinematic"},
         NavDoor={"half_extents": [.15, .275, .03], "motion": "swing"})
lever("levier_depart", 8.6, -4.2)
lever("levier_aide", 6.0, -4.2, (.08, .35, .75))
make("lettres_aide", (6.0, 1.75, -4.32), (1, 1, 1), None, model="models/sons/lettres_aide.glb", numbered=False)
make("lettres_depart", (8.6, 1.75, -4.32), (1, 1, 1), None, model="models/sons/lettres_depart.glb", numbered=False)

# --- L'orchestre de casse : quatre râteliers de six barres qui tombent l'une après l'autre ------
DENSITY = {"acier": 7872., "chene": 762., "verre": 2400., "granite": 2690.}
NOTES = [1, 9 / 8, 5 / 4, 3 / 2, 5 / 3, 2]  # gamme pentatonique : une barre libre sonne en 1/longueur²
for k, (mat, base, thick) in enumerate([("acier", .95, .035), ("chene", .95, .05), ("verre", .95, .035), ("granite", .80, .045)], 1):
    cx, cz = 13.6 + (k - 1) * 4.6, -6.6
    make("lit", (cx, .15, cz), (3.2, .3, 2.2), look("beton"), solid=True, real="beton")
    for s in (-1, 1):
        make("rebord", (cx + s * 1.6, .28, cz), (.1, .56, 2.3), plain((.12, .11, .10), .5, .4), solid=True)
        make("rebord", (cx, .28, cz + s * 1.12), (3.3, .56, .1), plain((.12, .11, .10), .5, .4), solid=True)
        make("poteau", (cx + s * 1.6, 1.35, cz), (.12, 2.7, .12), plain((.12, .11, .10), .5, .6), solid=True)
    make("traverse", (cx, 2.7, cz), (3.4, .14, .14), plain((.12, .11, .10), .5, .6))
    make("nom_" + mat, (cx, 3.0, cz), (1, 1, 1), None, model=f"models/sons/lettres_{mat}.glb", numbered=False)
    for i, r in enumerate(NOTES, 1):
        x = cx - 1.15 + (i - 1) * .46
        make(f"barre_{k}_{i}", (x, 2.05, cz), (.09, thick, base / math.sqrt(r)), look(mat, **({"shading": "glass", "opacity": .5} if mat == "verre" else {})), numbered=False,
             Collider3d={"shape": {"box": {"half_extents": [.5, .5, .5]}}, "friction": .4, "restitution": .25, "density": DENSITY[mat]},
             RigidBody3d={"kind": "kinematic"}, RealMaterial={"material": REAL[mat]}, ContactSound={"volume": .4}, Data={})
        make("fil", (x, 2.36, cz), (.014, .56, .014), plain((.7, .7, .7), .3, .8))
    lever(f"levier_{k}", cx, -4.6, (.85, .55, .08))

# --- Lampes : tubes lumineux et lumières ponctuelles --------------------------------------------
# La couleur est aussi dans client/hud.luau : le serveur n'envoie pas les PointLight.
LAMPS = [(-1, -6, "chene", (1, .72, .42)), (-11, -6, "verre", (.55, .9, 1)), (-21, -6, "acier", (1, .55, .3)), (-1, 6, "brique", (1, .66, .4)),
         (-11, 6, "laine", (.8, .45, 1)), (-21, 6, "beton", (.75, .85, 1)), (-3, 0, "couloir", (1, .8, .55)), (-19, 0, "couloir", (1, .8, .55)),
         (-31, 0, "couloir", (1, .8, .55)), (8.6, -3, "couloir", (1, .8, .55)), (15.9, -3, "couloir", (1, .8, .55)), (25.1, -3, "couloir", (1, .8, .55))]
for x, z, room, c in LAMPS:
    lamp = z in (0, -3) and (x < -30 or x > 5)
    top = 3.4 if lamp else 2.3
    back = z if lamp else (z - 3.7 if abs(z) == 6 else -1.75)
    if lamp and x > 10: back = -3.2
    if lamp: make("mat_lampe", (x + 1.5, 1.7, back), (.1, 3.4, .1), plain((.12, .11, .10), .5, .6), solid=True)
    make("tube", (x + (1.5 if lamp else 0), top, back), (1.2 if not lamp else .5, .09, .09 if not lamp else .3), plain(c, .4, 0, [v * 2.5 for v in c]))
    make("lampe_" + room, (x + (1.5 if lamp else 0), top - .15, back + .4), model=None, PointLight={"color": list(c), "intensity": 4., "range": 9., "shadows": False})
# Quelques objets de studio
for x, z in [(29.5, -8.5), (29.5, 4.8), (6.3, 6.5)]:
    make("enceinte", (x, 1.1, z), (1.1, 2.2, .9), plain((.06, .06, .07), .7), solid=True)
    for y, r in [(.7, .8), (1.5, .5), (1.95, .22)]:
        make("membrane", (x, y, z + .45), (r, .06, r), plain((.02, .02, .02), .5), model="@cylindre")
        e = m("query_entities", name_contains=f"sons/membrane_{count['membrane']}")["entities"][-1]["id"]
        m("set_component", id=e, name="Transform3d", value={"translation": [x, y, z + .45], "rotation": [90, 0, 0], "scale": [r, .06, r]})
for x in (12, 18, 24): make("banc", (x, .25, 4.4), (2.4, .5, .55), look("chene"), solid=True, real="chene")
print(m("save_scene", path=sys.argv[2] if len(sys.argv) > 2 else "zones/sons/sons.sescene", confirm=True), sum(count.values()))
