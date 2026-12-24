"""Construit la scène du port par MCP, comme le ferait une IA.

Le moteur tourne avec le dossier `assets` du jeu et `--mcp --mcp-port 7899` :
    SE_DEMO_SORTIE=sortie python port.py <chemin de port.sescene>

Repère de la zone : quai à y = 0, eau à y = -0,9, fond à y = -12. Le bassin va de x = -75 à 75 et de
z = -40 (quai d'accueil) à 60 (phare et digue)."""
import json
import math
import pathlib
import random
import shutil
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[3] / "outils"))
import client_mcp as mcp  # noqa: E402

JEU = pathlib.Path(__file__).resolve().parents[3]
M = "models/port/"
EAU, FOND = -0.9, -12.0
mcp.start()


def c(outil, **a):
    r = mcp.call(outil, a)
    if r.startswith("ERREUR"):
        raise SystemExit(f"{outil} {json.dumps(a, ensure_ascii=False)[:300]}\n{r}")
    try:
        return json.JSONDecoder().raw_decode(r)[0]
    except ValueError:
        return r


def pose(nom, lieu, yaw=0, modele=None, taille=(1, 1, 1), tourne=None, **reste):
    comp = {"Name": f"port/{nom}", "Transform3d": {"translation": list(lieu), "rotation": tourne or [0, yaw, 0], "scale": list(taille)}}
    if modele:
        comp["Model3d"] = {"model": modele if "@" in modele or "/" in modele else f"{M}{modele}.glb"}
    comp.update(reste)
    return c("create_entity", components=comp)["id"]


def matiere(r, g, b, rugosite=0.9, metal=0.0):
    return {"base_color": [r, g, b, 1], "roughness": rugosite, "metallic": metal}


def bloc(nom, centre, taille, couleur=None, tourne=None):
    """Boîte solide ; sans couleur, elle est invisible."""
    reste = {"Collider3d": {"shape": {"box": {"half_extents": [0.5, 0.5, 0.5]}}, "friction": 0.8}}
    if couleur:
        reste["Material3d"] = matiere(*couleur)
    return pose(nom, centre, 0, "@cube" if couleur else None, taille, tourne, **reste)


c("new_scene", confirm=True)
c("create_entity", components={"Name": "essai/ciel", "Environment": {"time_of_day": 17.2, "day_length": 0, "weather": "clear", "season": "summer", "wind": [5.5, 1.5]}})
c("create_entity", components={"Name": "essai/soleil", "Transform3d": {"translation": [0, 30, 0], "rotation": [-32, 40, 0]}, "DirectionalLight": {"intensity": 3.0, "shadows": True}})
c("create_entity", components={"Name": "port/origine", "Transform3d": {"translation": [0, 0, 0]}, "Data": {"zone": "port"}})
c("create_entity", components={"Name": "port/regles", "Transform3d": {"translation": [0, 0, 10]}, "Zone": {"size": [190, 60, 140], "offset": [0, 0, 0]},
                               "Data": {"phase": "attente", "time": 0, "saved": 0, "total": 6, "best": 0}})

# Bassin : fond, quatre rives solides, eau.
bloc("fond", (0, FOND - 0.5, 10), (166, 1, 116), (0.30, 0.27, 0.19))
bloc("rive_nord", (0, -6.25, -48), (166, 12.5, 16))
bloc("rive_sud", (0, -6.25, 70.5), (166, 12.5, 16))
bloc("rive_ouest", (-85.5, -6.25, 10), (16, 12.5, 136))
bloc("rive_est", (85.5, -6.25, 10), (16, 12.5, 136))
for nom, x, z, w, d in (("nord", 0, -76, 250, 64), ("sud", 0, 96.5, 250, 64), ("ouest", -109.5, 10, 63, 109), ("est", 109.5, 10, 63, 109)):
    bloc(f"essai_sol_{nom}", (x, -0.56, z), (w, 1, d), (0.17, 0.22, 0.09))
pose("eau", (0, EAU, 10), Water={"size": [158, 108], "wave_height": 0.05, "depth": EAU - FOND, "liquid": "water"})

# Quai d'accueil au nord, digues de rochers ailleurs.
for i in range(16):
    pose(f"quai_{i}", (-75 + 10 * i, 0, -40), 180, "quai")
for i in range(16):
    pose(f"digue_sud_{i}", (-75 + 10 * i, 0, 62.5), 0, "rochers")
for i in range(10):
    pose(f"digue_ouest_{i}", (-77.5, 0, -35 + 10 * i), -90, "rochers", (1 if i % 2 else -1, 1, 1))
    pose(f"digue_est_{i}", (77.5, 0, -35 + 10 * i), 90, "rochers", (1 if i % 2 else -1, 1, 1))
pose("phare", (62, 0.1, 68), 180, "phare", Collider3d={"shape": {"cylinder": {"half_height": 7, "radius": 2.4}}})

# Deux pontons, chacun avec sa rampe.
for nom, x in (("a", -12), ("b", 14)):
    pose(f"ponton_{nom}", (x, -0.35, -40), 180, "ponton")
    bloc(f"ponton_{nom}_solide", (x, -0.65, -28), (3.1, 0.6, 24))
    bloc(f"rampe_{nom}", (x, -0.20, -39.4), (2.4, 0.06, 2.1), (0.42, 0.44, 0.46, 0.5, 0.9), [9.6, 0, 0])
pose("panneau", (1, 0, -44.5), 180, "panneau")
pose("depot", (-3, 0, -43.2), Data={"radius": 17})
for i, (x, z) in enumerate(((-34, -8), (-34, 30), (30, 34), (44, -6))):
    pose(f"bouee_{i}", (x, EAU, z), 90 * i, "bouee")

# Fond : épave, rochers.
pose("epave", (-30, FOND - 0.35, 22), 35, "epave")
alea = random.Random(4)
for i in range(9):
    pose(f"rocher_{i}", (alea.uniform(-60, 60), FOND - alea.uniform(0.2, 1.2), alea.uniform(-20, 50)), alea.uniform(0, 360), "rochers", [alea.uniform(0.35, 0.7)] * 3)

# Bateaux : la forme vient de Blender, la physique des pièces.
types = {
    "mistral": dict(example="bateau", seats=4, parts={
        "sièges avant": {"position": [0.5, 0.2, 0.1]},
        "banquette": {"kind": "seat", "position": [0.45, 0.15, 2.0], "size": [0.5, 0.9, 0.5], "mass": 40, "mirror": True}}),
    "alize": dict(example="voilier", seats=4, parts={
        "équipiers": {"kind": "seat", "position": [0.6, 0.55, 3.0], "size": [0.5, 0.9, 0.5], "mass": 40, "mirror": True}}),
    "nautile": dict(example="sous-marin", seats=2, parts={
        "sièges": {"kind": "seat", "position": [0.36, 0.0, -1.7], "size": [0.5, 0.9, 0.5], "mass": 80, "mirror": True}}),
}
for nom, t in types.items():
    r = c("vehicle_design", name=nom, model=f"{M}{nom}.glb", confirm=True, **t)
    print(nom, r["masses"].get("total_kg", ""), json.dumps(r["masses"].get("stability"), ensure_ascii=False), r["advice"])
amarres = [("mistral", "Mistral 1", -15.6, -31, 180), ("mistral", "Mistral 2", -8.4, -31, 180), ("mistral", "Mistral 3", 32, -38.2, -90),
           ("alize", "Alizé", 17.9, -29, 180), ("nautile", "Nautile", 9.6, -28, 180)]
# Hauteur où chacun flotte à l'équilibre : posé là, il ne plonge pas en arrivant.
HAUTEUR = {"mistral": -1.17, "alize": -1.34, "nautile": -2.83}
for nom, titre, x, z, cap in amarres:
    c("vehicle_spawn", type=f"vehicles/{nom}.sevehicle", position=[x, HAUTEUR[nom], z], yaw=cap, name=f"port/{titre}")

c("save_scene", path="scenes/port.sescene", confirm=True)
if len(sys.argv) > 1:
    source = pathlib.Path(mcp.os.environ.get("SE_DEMO_ASSETS", JEU / "assets")) / "scenes/port.sescene"
    shutil.copy(source, sys.argv[1])
    print("scène copiée :", sys.argv[1])
