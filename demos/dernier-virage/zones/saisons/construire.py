"""Construit la scène de la ferme du col par le MCP. À lancer dans le dossier où tourne le client :
    python3 zones/saisons/construire.py PORT
Le client doit tourner sur la scène avec le MCP (voir le BRIEF) ; `se.py` doit être dans le PYTHONPATH.
Les coordonnées sont celles de la zone, centrée sur (0, 0, 0) ; l'entrée est au sud (+Z)."""
import math, random, sys
from se import Mcp

m = Mcp(int(sys.argv[1]))
random.seed(11)
Z = "saisons/"

def make(name, model=None, at=(0, 0, 0), turn=0, scale=1, **more):
    s = [scale] * 3 if isinstance(scale, (int, float)) else list(scale)
    c = {"Name": name if name.startswith("essai/") else Z + name,
         "Transform3d": {"translation": list(at), "rotation": [0, turn, 0], "scale": s}}
    if model:
        c["Model3d"] = {"model": model if model.startswith("@") else f"models/saisons/{model}.glb"}
    c.update(more)
    r = m("create_entity", components=c)
    return r["id"]

def wall(name, at, half, turn=0):
    """Forme solide sans image."""
    make(name, None, at, turn, Collider3d={"shape": {"box": {"half_extents": list(half)}}})

m("new_scene", confirm=True)

# --- Essai seul : sol, soleil, ciel, date. Retiré à l'assemblage.
make("essai/sol", "@plan", scale=(240, 1, 240), Material3d={"base_color": [0.085, 0.115, 0.035, 1], "roughness": 0.97},
     Collider3d={"shape": {"box": {"half_extents": [0.5, 0.5, 0.5]}}, "offset": [0, -0.5, 0]})
make("essai/soleil", None, DirectionalLight={"direction": [-0.45, -0.8, -0.5]})
year = m("season_set", climate="mountain", month=7, day=5, year_minutes=60)
m("set_component", id=year.get("result", year)["environment"], name="Name", value="essai/environnement")
m("set_time_of_day", hour=15.5, day_length=1200)
make("essai/camera", None, (0, 9, 44), 0, Camera3d={})

# --- Repères et règles
make("origine")
make("regles", None, Zone={"radius": 40.0}, Data={"phase": "attente", "mode": "ete", "dressed": "", "time": 0, "score": 0, "best": 0, "best_winter": 0, "raid": "", "fear": 0, "next_raid": 0})
for name, at in {"champ": (0, 0, 2.3), "lisiere": (-7, 0, -34), "mare": (-20, 0, -17), "pre": (20.5, 0, -17),
                 "loups_loin": (24, 0, -36)}.items():
    make("repere_" + name, None, at)

# --- Entrée et allée
make("arche", "arche", (0, 0, 33))
wall("arche_g", (-2.7, 1.5, 33), (.2, 1.6, .2)); wall("arche_d", (2.7, 1.5, 33), (.2, 1.6, .2))
i = 0
for x0, z0, x1, z1 in ((0, 32, 0, 13), (1.5, 11.6, 13, 11.6), (-1.5, 11.6, -14, 11.6)):
    n = max(1, int(math.hypot(x1 - x0, z1 - z0) / 1.75))
    for k in range(n + 1):
        i += 1
        make(f"dalles_{i}", "dalles", (x0 + (x1 - x0) * k / n + random.uniform(-.2, .2), 0, z0 + (z1 - z0) * k / n + random.uniform(-.2, .2)), random.uniform(0, 360))
make("cloche", "cloche", (2.4, 0, 15.2), 150)
wall("cloche_corps", (2.4, 1, 15.2), (.2, 1.2, .2))

# --- Champ : huit parcelles de 5 m sur deux rangs
crops = ["corn", "tomato", "wheat", "sunflower", "tomato", "sunflower", "corn", "wheat"]
for i, kind in enumerate(crops):
    x, z = -10.8 + 7.2 * (i % 4), (6.2 if i < 4 else -1.6)
    make(f"cadre_{i+1}", "cadre", (x, 0, z), 90 * (i % 2))
    make(f"terre_{i+1}", "terre", (x, 0, z), 0, Material3d={"base_color": [0.2, 0.115, 0.062, 1], "roughness": 1.0})
    dens = {"corn": .42, "tomato": .85, "wheat": 1.0, "sunflower": .45, "potato": .75}[kind]
    p = m("plants_create", kind="garden", x=x, y=.05, z=z, width=4.7, length=4.7, species=[kind], density=dens, seed=i + 3,
          rows=.72 if kind != "wheat" else .36, regrows=False, name=f"{Z}parcelle_{i+1}")
    pid = p.get("result", p)["entity"]
    m("set_component", id=pid, name="Data", value={"state": "repos", "t": 0, "kind": kind})
    make(f"signe_{i+1}", None, (x, 3.1 if kind in ("corn", "sunflower") else 2.0, z), 0)
make("epouvantail", "epouvantail", (0, 0, 2.3), 180)

# --- Grange à l'est, porte vers le champ (ouest) ; étal devant
make("grange", "grange", (24, 0, 11), 90)
for n, at, half in (("fond", (27.5, 1.7, 11), (.15, 2, 4.6)), ("nord", (24, 1.7, 6.5), (3.6, 2, .15)), ("sud", (24, 1.7, 15.5), (3.6, 2, .15)),
                    ("face_n", (20.5, 1.7, 7.85), (.15, 2, 1.4)), ("face_s", (20.5, 1.7, 14.15), (.15, 2, 1.4)), ("porte_n", (19.6, 1.5, 9.15), (.85, 1.5, .1)), ("porte_s", (19.6, 1.5, 12.85), (.85, 1.5, .1))):
    wall("grange_" + n, at, half)
make("etal", "etal", (17.2, 0, 13.9), 90)
wall("etal_corps", (17.2, .45, 13.9), (.6, .5, 1.3))
make("depot", None, (17.6, 0, 11))
make("brouette", "brouette", (16.6, 0, 7.2), 35)
make("bois_grange", "buches", (20.2, 0, 17), 20); make("bois_grange_2", "buches", (21.4, 0, 17.3), 75)

# --- Puits à l'ouest
make("puits", "puits", (-17.5, 0, 11), 60)
wall("puits_corps", (-17.5, .5, 11), (.95, .6, .95))

# --- Mare et berge ; six fagots pris dans la glace l'hiver
make("berge", "berge", (-20, 0, -17))
make("eau", None, (-20, .27, -17), Water={"size": [14, 10], "wave_height": .015, "depth": .5})
for i, (x, z) in enumerate(((-23.6, -18), (-21.6, -15), (-19.2, -18.8), (-17.6, -15.4), (-20.4, -17), (-16.2, -17.6))):
    make(f"buche_{i+1}", None, (x, .27, z), random.uniform(0, 180))

# --- Pré clos des moutons, quatre mangeoires autour
sides, r = 18, 8.6
for i in range(sides):
    a = 2 * math.pi * (i + .5) / sides
    x, z = 20.5 + r * math.cos(a), -17 + r * math.sin(a)
    make(f"cloture_{i+1}", "cloture", (x, 0, z), -math.degrees(a) + 90, (1.01, 1, 1),
         Collider3d={"shape": {"box": {"half_extents": [1.5, .75, .08]}}, "offset": [0, .6, 0]})
for i, deg in enumerate((95, 150, 205, 40)):
    a = math.radians(deg)
    x, z = 20.5 + (r + 1.0) * math.cos(a), -17 + (r + 1.0) * math.sin(a)
    t = -deg + 90
    make(f"mangeoire_{i+1}", "mangeoire", (x, 0, z), t, Data={"full": 0},
         Collider3d={"shape": {"box": {"half_extents": [1.05, .5, .35]}}, "offset": [0, .5, 0]})
    make(f"foin_{i+1}", None, (x, .48, z), t)
    make(f"signe_foin_{i+1}", None, (x, 1.9, z), 0)

# --- Lanternes (la lumière est posée chez chaque joueur par client/hud.luau)
for i, (x, z, t) in enumerate(((-3.4, 30, -90), (3.4, 21, 90), (-14.6, 9, -45), (15.2, 15.6, 45), (0, -6.2, 0), (-11.5, -11, 0), (9.6, -11.5, 0), (-3.4, 15, -90), (-7.2, 2.4, 180), (7.2, 2.4, 180))):
    make(f"lanterne_{i+1}", "lanterne", (x, 0, z), t)

# --- Nature vivante autour
def plant(name, **a):
    # Un peu d'arrosage : le décor survit même si la carte garde un ciel toujours sec.
    m("plants_create", name=Z + name, irrigation=4, **a)
plant("verger", kind="orchard", x=0, z=-18, width=15, length=13, density=.75, rows=4.6, maturity=.9, seed=5)
plant("bosquet_nord", kind="forest", species=["spruce", "birch", "maple", "bush"], x=0, z=-33.5, width=38, length=8, density=2.6, maturity=.17, seed=8)
plant("bosquet_ouest", kind="forest", species=["spruce", "birch", "maple", "bush"], x=-32.5, z=6, width=8, length=30, density=2.4, maturity=.15, seed=9)
plant("bosquet_est", kind="forest", species=["spruce", "birch", "maple", "bush"], x=34, z=4, width=7, length=24, density=2.4, maturity=.15, seed=10)
plant("pre_fleuri_ouest", kind="meadow", x=-12.5, z=24.5, width=17, length=15, density=.3, seed=12)
plant("pre_fleuri_est", kind="meadow", x=12.5, z=25.5, width=17, length=13, density=.3, seed=13)

# --- Bêtes : les groupes rôdent près de leur repère, le script les envoie au champ
for name, species, count, at in (("moutons", "sheep", 5, (20.5, -17)), ("cerfs", "deer", 4, (-7, -34)), ("oies", "goose", 6, (-20, -17))):
    m("animals_add", species=species, count=count, x=at[0], z=at[1], range=10, name=Z + "troupeau_" + name)

# La nature part de la saison de la carte : on n'enregistre pas son état calculé.
q = m("query_entities", **{"with": ["Planting"]})
for e in q["entities"]:
    for c in ("PlantLife", "PlantView"):
        try: m("remove_component", id=e["id"], name=c)
        except RuntimeError as err: print(err)
print(m("save_scene", path="zones/saisons/saisons.sescene", confirm=True) if len(sys.argv) < 3 else "non enregistrée")
