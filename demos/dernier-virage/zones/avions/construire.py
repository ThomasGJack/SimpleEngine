#!/usr/bin/env python3
"""Construit la scène de l'aérodrome par les outils MCP de SimpleEngine.
usage : construire.py PORT [DOSSIER_DE_se.py], avec un client lancé sur zones/avions/avions.sescene
et un dossier d'assets qui contient models/avions (voir CONSTATS.md)."""
import math
import sys

sys.path.insert(0, sys.argv[2] if len(sys.argv) > 2 else ".")
from se import Mcp  # noqa: E402

m = Mcp(int(sys.argv[1]))
A = "models/avions/"


def make(name, at, yaw=0.0, scale=(1, 1, 1), **c):
    return m("create_entity", components={"Name": name, "Transform3d": {"translation": list(at), "rotation": [0, yaw, 0], "scale": list(scale)}, **c})


def model(name, file, at, yaw=0.0, **c):
    return make(name, at, yaw, Model3d={"model": f"{A}{file}.glb"}, **c)


def wall(name, at, size, yaw=0.0):
    """Mur invisible : le décor vient de Blender, le choc de cette boîte."""
    make(name, at, yaw, size, Collider3d={"shape": {"box": {"half_extents": [0.5, 0.5, 0.5]}}})


found = m("query_entities")
old = [e["id"] for e in (found["entities"] if isinstance(found, dict) else found)]
for i in old:
    m("delete_entity", id=i, confirm=True)

# Ce qui sert à l'essai seul et sera retiré à l'assemblage.
make("essai/sol", (0, -0.5, 0), 0, (4096, 1, 4096), Collider3d={"shape": {"box": {"half_extents": [0.5, 0.5, 0.5]}}})
model("essai/campagne", "essai_campagne", (0, 0, 0))
model("essai/arbres", "essai_arbres", (0, 0, 0))
m("create_entity", components={"Name": "essai/ciel", "Environment": {"time_of_day": 16.0, "day_length": 0.0, "weather": "clear", "wind": [3.0, 0.8], "season": "summer", "snow": 0.0, "gusts": 1.0, "roughness": 0.05}})
m("create_entity", components={"Name": "essai/soleil", "DirectionalLight": {"direction": [-0.55, -0.62, -0.5], "color": [1.0, 0.95, 0.88], "intensity": 3.2, "ambient": [0.18, 0.2, 0.24], "shadows": True}})

make("avions/origine", (0, 0, 0), Data={"zone": "avions"})
make("avions/regles", (0, 20, 0), Zone={"size": [420, 60, 190], "offset": [0, 0, 0]}, Data={"phase": "attente", "time": 0, "best": 0, "best_name": "", "lap_avion": 0, "name_avion": "", "lap_helico": 0, "name_helico": ""})

model("avions/piste", "piste", (0, 0, 0))
model("avions/aire", "aire", (0, 0, -38.2))
model("avions/balises", "balises", (0, 0, 0))
model("avions/tour", "tour", (30, 0, -68))
wall("avions/mur_tour", (30, 8, -68), (5.8, 16, 5.8))
model("avions/hangar", "hangar", (-64, 0, -69))
for s in (1, -1):
    wall(f"avions/mur_hangar_{'est' if s > 0 else 'ouest'}", (-64 + s * 10.9, 2.5, -69), (0.5, 5, 18.4))
wall("avions/mur_hangar_fond", (-64, 3.5, -77.9), (22, 7, 0.4))
model("avions/club", "club", (-28, 0, -67))
wall("avions/mur_club", (-28, 1.8, -67), (15, 3.6, 6.5))
model("avions/portique", "portique", (0, 0, -61))
for s in (1, -1):
    wall(f"avions/pied_{'est' if s > 0 else 'ouest'}", (s * 7, 2.7, -61), (1.2, 5.4, 1.8))
model("avions/panneau_avions", "panneau_avions", (-14, 0, -57.3))
model("avions/panneau_helicos", "panneau_helicos", (15, 0, -57.3))
model("avions/panneau_piste", "panneau_piste", (-84, 0, -57.3))
model("avions/panneau_cibles", "panneau_cibles", (60, 0, -57.3))

for i, x in enumerate((-90, -44, -10, 12, 46, 80), 1):
    model(f"avions/lampadaire_{i}", "lampadaire", (x, 0, -56.6))
    make(f"avions/lampe_{i}", (x, 5.6, -55.1), PointLight={"color": [1.0, 0.8, 0.52], "intensity": 30, "range": 28, "shadows": False})
make("avions/lampe_hangar", (-64, 6.2, -68), PointLight={"color": [1.0, 0.88, 0.7], "intensity": 22, "range": 24, "shadows": False})
make("avions/lampe_club", (-28, 3.0, -61), PointLight={"color": [1.0, 0.75, 0.45], "intensity": 9, "range": 14, "shadows": False})

for i, (x, z) in enumerate(((-120, -30), (90, -24.5), (-20, 30)), 1):
    model(f"avions/mat_{i}", "mat", (x, 0, z))
    m("wind_cloth", name=f"avions/manche_{i}", position=[x + 0.08, 6.0, z], size=[2.4, 0.75], pins="side", density=0.12,
      colors=[[0.9, 0.16, 0.02], [0.9, 0.88, 0.82], [0.9, 0.16, 0.02], [0.9, 0.88, 0.82], [0.9, 0.16, 0.02]])

# Cibles des hélicoptères, dans l'ordre.
for i, (x, z) in enumerate(((70, 48), (150, 110), (-60, 95), (-190, 60)), 1):
    model(f"avions/cible_{i}", "cible", (x, 0, z), Data={"order": i})

# Le tour tient dans la carte, dont le bord est à 500 m au sud de la piste.
# Anneaux du ciel : repères sans image ; chaque joueur voit le sien en doré (client/hud.luau).
east, r = (420, 235), 225
course = [(250, 24, -4), (420, 42, 10)]
course += [(east[0] + r * math.sin(a), 56, east[1] - r * math.cos(a)) for a in (math.radians(d) for d in (45, 90, 135, 180))]
course += [(20, 56, 460)]
course += [(-380 - r * math.sin(math.radians(d)), y, 235 + r * math.cos(math.radians(d))) for d, y in ((0, 54), (36, 52), (72, 48), (108, 42), (144, 33), (180, 24))]
for i, p in enumerate(course):
    q = course[i + 1] if i + 1 < len(course) else (0, 0, 11)
    b = course[i - 1] if i else (0, 0, -4)
    make(f"avions/anneau_{i + 1}", p, math.degrees(math.atan2(-(q[0] - b[0]), -(q[2] - b[2]))), Data={"order": i + 1, "radius": 22})

# Appareils : une place « caméra » derrière l'appareil. Le joueur assis, rendu invisible par le
# serveur, y porte la caméra (client/hud.luau) : la vue suit l'appareil à chaque image.
PLANE = {
    "sièges": None,
    "équipage": {"kind": "load", "position": [0, -0.1, -0.15], "size": [0.9, 1.0, 0.6], "mass": 120},
    "caméra": {"kind": "seat", "position": [0, 3.3, 13.0], "size": [0.1, 0.1, 0.1], "mass": 0.1},
    "caméra du passager": {"kind": "seat", "position": [5, 3.6, 13.0], "size": [0.1, 0.1, 0.1], "mass": 0.1},
    "moteur": {"power_kw": 230},
    "fuselage": {"drag": 1.0},
}
HELI = {
    "sièges avant": None,
    "équipage": {"kind": "load", "position": [0, -0.1, -0.9], "size": [1.1, 1.0, 0.6], "mass": 130},
    "caméra": {"kind": "seat", "position": [0, 3.6, 14.0], "size": [0.1, 0.1, 0.1], "mass": 0.1},
    "caméra du passager": {"kind": "seat", "position": [5, 3.9, 14.0], "size": [0.1, 0.1, 0.1], "mass": 0.1},
}
CRAFT = [
    ("avions/appareil_1", "avion", "avion_rouge", PLANE, (-58, -1.6), -90),
    ("avions/appareil_2", "avion", "avion_bleu", PLANE, (-58, -14.2), -90),
    ("avions/appareil_3", "avion", "avion_jaune", PLANE, (-58, -30.7), -90),
    ("avions/appareil_4", "helicoptere", "helico_vert", HELI, (24, -45.2), 180),
    ("avions/appareil_5", "helicoptere", "helico_orange", HELI, (46, -45.2), 180),
]
for index, (name, example, look, parts, (x, z), yaw) in enumerate(CRAFT, 1):
    r = m("vehicle_design", name=look, example=example, parts=parts, assist=1, wear=0, seats=2, position=[x, 0, z], yaw=yaw, confirm=True)
    ident = r.get("entity") or r.get("id") or r.get("spawned")
    if isinstance(ident, dict):
        ident = ident.get("id")
    print(name, ident, r["masses"]["mass_kg"], r["masses"]["top_speed_kmh"], r["advice"], r["bench"], sep="\n  ")
    m("set_component", id=ident, name="Name", value=name)
    m("set_component", id=ident, name="Model3d", value={"model": f"{A}{look}_lod0.glb"})
    m("set_component", id=ident, name="Animator", value={"clip": "repos", "speed": 1})
    m("set_component", id=ident, name="Data", value={"kind": "avion" if example == "avion" else "helico", "slot": f"place_{index}", "idle": 0, "broken": 0, "air": 0})
    m("set_component", id=ident, name="AudioEmitter", value={"sound": "audio/avions/" + ("helice.ogg" if example == "avion" else "rotor.ogg"), "caption": "Hélice d’avion" if example == "avion" else "Rotor d’hélicoptère", "bus": "effects", "volume": 0.7,
                                                                "looping": True, "min_distance": 12, "max_distance": 350, "playing": False, "pitch": 1.0})
    # Place de départ : l'appareil y revient, même si toute la zone est déplacée.
    make(f"avions/place_{index}", (x, 1.225 if example == "avion" else 1.04, z), yaw)
print(m("save_scene", path="zones/avions/avions.sescene", confirm=True))
