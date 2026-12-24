"""Construit la scène « La soufflerie » par le MCP de SimpleEngine.

usage, depuis un dossier qui contient zones/ et .simpleengine/mcp.toml :
    python3 construire.py PORT DOSSIER_DE_SE_PY
Le client doit tourner en pause (--headless --mcp --paused) avec les modèles de modeles.py dans
models/vetements/ de ses assets.

Repère de la zone : origine au centre, entrée à l'est (+X). Le terrain va du but bleu (nord, -Z)
au but rouge (sud, +Z), le podium est au nord-est.
"""
import math
import sys

sys.path.insert(0, sys.argv[2])
from se import Mcp  # noqa: E402

m = Mcp(int(sys.argv[1]))
M = "models/vetements/"
RED, BLUE = [0.72, 0.045, 0.03], [0.02, 0.13, 0.62]
CREAM, GOLD, DARK = [0.85, 0.78, 0.62], [0.9, 0.5, 0.06], [0.05, 0.052, 0.06]
CX = -9  # axe du terrain
count = 0


def add(name, at, rot=(0, 0, 0), scale=(1, 1, 1), **parts):
    global count
    parts["Name"] = name if "/" in name else "vetements/" + name
    parts["Transform3d"] = {"translation": list(at), "rotation": list(rot), "scale": list(scale)}
    count += 1
    return m("create_entity", components=parts)["id"]


def mat(color, rough=0.7, metal=0.0, glow=None):
    d = {"base_color": [*color, 1], "roughness": rough, "metallic": metal}
    if glow:
        d["emissive"] = glow
    return d


def solid(hx, hy, hz, offset=(0, 0, 0)):
    return {"shape": {"box": {"half_extents": [hx, hy, hz]}}, "offset": list(offset)}


def block(name, at, size, color, rot=(0, 0, 0), collide=True, **kw):
    parts = {"Model3d": {"model": "@cube"}, "Material3d": mat(color, **kw)}
    if collide:
        parts["Collider3d"] = solid(0.5, 0.5, 0.5)
    return add(name, at, rot, size, **parts)


def pole(name, x, z, height, radius=0.06, color=(0.5, 0.5, 0.52), y=0, collide=True):
    parts = {"Model3d": {"model": "@cylindre"}, "Material3d": mat(color, 0.35, 0.8)}
    if collide:
        parts["Collider3d"] = solid(0.5, 0.5, 0.5)
    return add(name, (x, y + height / 2, z), scale=(2 * radius, height, 2 * radius), **parts)


def cloth(name, at, size, color, yaw=0, pins="top", density=0.15, stripes=()):
    c = {"size": list(size), "pins": pins, "density": density, "color": list(color)}
    if stripes:
        c["stripes"] = [list(s) for s in stripes]
    return add(name, at, (0, yaw, 0), WindCloth=c)


def lamp(name, at, color=(1, 0.78, 0.5), intensity=14, reach=16):
    return add(name, at, PointLight={"color": list(color), "intensity": intensity, "range": reach, "shadows": False})


def lever(name, x, z, color, yaw, y=0.0):
    """Levier (E), sur un boîtier de la couleur de l'équipe, avec son voyant."""
    a = math.radians(yaw)
    ux, uz = math.cos(a), -math.sin(a)  # axe X local
    block(f"boitier_{name}", (x + 0.24 * ux, y + 0.55, z + 0.24 * uz), (0.2, 1.1, 0.24), DARK, (0, yaw, 0), rough=0.5)
    block(f"levier_{name}", (x, y + 0.75, z), (0.28, 0.5, 0.08), color, (0, yaw, 0), rough=0.35,)
    m("set_component", id=last(f"levier_{name}"), name="RigidBody3d", value={"kind": "kinematic"})
    m("set_component", id=last(f"levier_{name}"), name="NavDoor",
      value={"half_extents": [0.14, 0.25, 0.04], "motion": "swing", "open_seconds": 0.3, "hold_seconds": 0.3})
    add(f"voyant_{name}", (x + 0.24 * ux, y + 1.2, z + 0.24 * uz), scale=(0.2, 0.2, 0.2),
        Model3d={"model": "@sphere"}, Material3d=mat([0.12, 0.12, 0.12], 0.3))


def last(name):
    for e in m("query_entities", name_contains=name)["entities"]:
        if e["name"] == "vetements/" + name:
            return e["id"]
    raise SystemExit(name)


m("new_scene", confirm=True)

# --- décor d'essai, retiré à l'assemblage
add("essai/sol", (0, -0.25, 0), scale=(200, 0.5, 200), Model3d={"model": "@cube"}, Material3d=mat([0.2, 0.25, 0.15], 0.95),
    Collider3d=solid(0.5, 0.5, 0.5))
m("create_entity", components={"Name": "essai/ciel", "Environment": {"time_of_day": 16.0, "day_length": 0.0, "weather": "clear", "wind": [0, 0], "season": "summer"}})
add("essai/camera", (27, 8, 4), Camera3d={"fov": 55, "near": 0.1, "far": 500, "target": [6, 0, -8]})

# --- origine, règles
add("origine", (0, 0, 0), Data={"zone": "vetements"})
add("regles", (0, 1, 0), Zone={"size": [70, 14, 60]}, Data={
    "phase": "attente", "time": 0, "red": 0, "blue": 0, "best": 0, "tornado": 0, "podium": 0, "calm": 0})

# --- terrain : deux moitiés, ligne médiane, rond central
block("terrain_rouge", (CX, 0.0, 9), (18, 0.04, 18), [0.27, 0.075, 0.05], collide=False, rough=0.9)
block("terrain_bleu", (CX, 0.0, -9), (18, 0.04, 18), [0.04, 0.085, 0.24], collide=False, rough=0.9)
block("ligne", (CX, 0.01, 0), (18, 0.05, 0.16), CREAM, collide=False)
add("rond", (CX, 0.012, 0), scale=(5, 0.05, 5), Model3d={"model": "@cylindre"}, Material3d=mat(CREAM))
add("rond_dedans", (CX, 0.016, 0), scale=(4.7, 0.05, 4.7), Model3d={"model": "@cylindre"}, Material3d=mat([0.22, 0.2, 0.22], 0.9))
block("allee", (16.5, 0.0, 0), (33, 0.03, 3.2), [0.42, 0.37, 0.3], collide=False, rough=0.95)
block("place", (17, 0.0, -11), (20, 0.02, 10), [0.33, 0.3, 0.27], collide=False, rough=0.95)

# --- rambardes ; un passage de 0,9 m au milieu de chaque côté (un ballon n'y passe pas)
n = 0
for team, sign in (("rouge", 1), ("bleue", -1)):
    model = {"model": f"{M}rambarde_{team}.glb"}
    wall = {"shape": {"box": {"half_extents": [2, 0.68, 0.1]}}, "offset": [0, 0.68, 0]}

    def panel(x, z, yaw, length):
        global n
        n += 1
        add(f"rambarde_{n}", (x, 0, z), (0, yaw, 0), (length / 4, 1, 1), Model3d=model, Collider3d=wall)
    step = 17.55 / 4
    for side in (CX - 9, CX + 9):
        for i in range(4):
            panel(side, sign * (0.45 + step * (i + 0.5)), 90, step)
    for side in (-1, 1):
        for i in range(2):
            panel(CX + side * (3.2 + 1.45 + 2.9 * i), sign * 18, 0, 2.9)
        panel(CX + side * 3.2, sign * 19.5, 90, 3)
        panel(CX + side * 1.6, sign * 21, 0, 3.2)
    name = "rouge" if sign > 0 else "bleu"
    add(f"but_{name}", (CX, 0, sign * 18), (0, 0 if sign > 0 else 180, 0), Model3d={"model": f"{M}but_{name}.glb"},
        Collider3d={"shape": {"compound": {"parts": [
            {"shape": {"box": {"half_extents": [0.32, 1.5, 0.32]}}, "offset": [-2.85, 1.5, 0]},
            {"shape": {"box": {"half_extents": [0.32, 1.5, 0.32]}}, "offset": [2.85, 1.5, 0]},
            {"shape": {"box": {"half_extents": [2.6, 0.3, 0.32]}}, "offset": [0, 3.05, 0]}]}}})
    cloth(f"filet_{name}", (CX - 2.5, 2.7, sign * 20.4), (5, 2.0), RED if sign > 0 else BLUE, density=0.12,
          stripes=[CREAM, RED if sign > 0 else BLUE, CREAM, RED if sign > 0 else BLUE])
    lamp(f"lampe_but_{name}", (CX, 3.6, sign * 16.6), (1, 0.45, 0.3) if sign > 0 else (0.4, 0.6, 1), 24, 15)

# --- six ventilateurs : la tête (jet, +Z) balaie, l'hélice suit, le pied ne bouge pas
FANS = [  # équipe, x, z, cap, levier dx, dz
    ("rouge", CX - 6.6, 15.8, 166, 2.1, 0.9), ("rouge", CX + 6.6, 15.8, 194, -2.1, 0.9), ("rouge", CX + 7.4, 6.6, 201, -0.2, 2.3),
    ("bleu", CX + 6.6, -15.8, 346, -2.1, -0.9), ("bleu", CX - 6.6, -15.8, 14, 2.1, -0.9), ("bleu", CX - 7.4, -6.6, 21, 0.2, -2.3),
]
for i, (team, x, z, yaw, dx, dz) in enumerate(FANS, 1):
    red = team == "rouge"
    a = math.radians(yaw)
    add(f"pied_{i}", (x - 0.0 * math.sin(a), 0, z), (0, yaw, 0), Model3d={"model": M + "pied.glb"},
        Collider3d={"shape": {"box": {"half_extents": [0.75, 0.9, 0.35]}}, "offset": [0, 0.9, -0.75]})
    add(f"ventilateur_{i}", (x, 1.62, z), (4, yaw, 0), Model3d={"model": f"{M}ventilateur_{team}.glb"},
        WindSource={"kind": "fan", "radius": 1.3, "speed": 15, "on": False},
        Data={"team": team, "yaw": yaw, "heat": 0, "hot": False, "by": 0, "speed": 15})
    add(f"helice_{i}", (x, 1.62, z), (4, yaw, 0), Model3d={"model": M + "helice.glb"}, Animator={"clip": "tourne", "speed": 0})
    lever(str(i), x + dx, z + dz, RED if red else BLUE, 0)

# --- ballons : quatre de plage, un doré qui vaut trois points
BALLS = [(-4.8, 0), (4.8, 0), (0, 3.4), (0, -3.4), (0, 0)]
for i, (x, z) in enumerate(BALLS, 1):
    gold = i == 5
    add(f"ballon_{i}", (CX + x, 0.5, z), Model3d={"model": M + ("ballon_or.glb" if gold else "ballon_plage.glb")},
        Collider3d={"shape": {"sphere": {"radius": 0.5}}, "density": 2.0, "friction": 0.5, "restitution": 0.6},
        RigidBody3d={"kind": "dynamic", "angular_damping": 0.3},
        Data={"home": [CX + x, 0.5, z], "points": 3 if gold else 1, "by": 0, "out": 0})

# --- linge et voiles au-dessus du terrain
PALETTE = [[0.86, 0.82, 0.74], [0.75, 0.22, 0.12], [0.12, 0.42, 0.45], [0.9, 0.6, 0.15], [0.32, 0.2, 0.45], [0.55, 0.68, 0.35]]
for line, z in enumerate((9.5, -9.5)):
    for x in (CX - 9.5, CX + 9.5):
        pole(f"mat_linge_{line}_{x}", x, z, 3.7)
    add(f"corde_{line}", (CX, 3.55, z), (0, 0, 90), (0.03, 19, 0.03), Model3d={"model": "@cylindre"}, Material3d=mat([0.7, 0.66, 0.55]))
    for k in range(3):
        w, h = ((1.9, 2.1), (1.4, 1.7), (2.3, 2.2))[(k + line) % 3]
        x = CX - 5.4 + 5.4 * k
        cloth(f"linge_{line}_{k}", (x - w / 2, 3.54, z), (w, h), PALETTE[(k + 3 * line) % 6], density=0.16)

# --- drapeaux aux coins et le long de l'allée
for i, (x, z, c) in enumerate([(CX - 9.8, 19, RED), (CX + 9.8, 19, RED), (CX - 9.8, -19, BLUE), (CX + 9.8, -19, BLUE)]):
    pole(f"mat_{i}", x, z, 6.5)
    cloth(f"drapeau_{i}", (x + 0.06, 6.4, z), (2.4, 1.5), c, pins="side", density=0.12, stripes=[CREAM, c])

# --- entrée : portique et enseigne, à l'est
for z in (-4.6, 4.6):
    pole(f"portique_{z}", 31, z, 5.6, 0.14, (0.25, 0.2, 0.12))
add("enseigne", (31, 4.6, 0), (0, 90, 0), Model3d={"model": M + "enseigne.glb"})
for z, c in ((-5.4, BLUE), (5.4, RED)):
    pole(f"mat_banniere_{z}", 29.5, z * 1.0, 5.2, 0.05)
    cloth(f"banniere_{z}", (29.5, 5.1, z + (0.06 if z > 0 else -0.06)), (1.1, 3.2), GOLD, yaw=-90 if z > 0 else 90, density=0.15, stripes=[c, GOLD])
lamp("lampe_entree", (32.5, 4.2, 0), intensity=26, reach=16)

# --- podium du défilé, vent venu de l'ouest
PZ, PY = -19, 0.6
block("podium", (17.5, PY / 2, PZ), (17, PY, 4), [0.1, 0.09, 0.1], rough=0.35)
for z in (PZ - 1.92, PZ + 1.92):
    block(f"liseré_{z}", (17.5, PY + 0.01, z), (17, 0.05, 0.12), GOLD, collide=False, glow=[1.4, 0.8, 0.25])
for i in range(2):
    block(f"marche_{i}", (24 , 0.15 + 0.15 * i, PZ + 2.75 - 0.35 * i), (3, 0.3 + 0.3 * i, 0.5), [0.2, 0.17, 0.15])
for i, dz in enumerate((-1.55, 1.55), 7):
    block(f"socle_{i}", (6.6, 0.35, PZ + dz), (1.5, 0.7, 2.6), DARK, rough=0.6)
    add(f"pied_{i}", (6.6, 0.55, PZ + dz), (0, 90, 0), Model3d={"model": M + "pied.glb"})
    add(f"ventilateur_{i}", (6.6, 2.15, PZ + dz), (2, 90, 0), Model3d={"model": M + "ventilateur_or.glb"},
        WindSource={"kind": "fan", "radius": 1.3, "speed": 8, "on": False}, Data={"team": "podium"})
    add(f"helice_{i}", (6.6, 2.15, PZ + dz), (2, 90, 0), Model3d={"model": M + "helice.glb"}, Animator={"clip": "tourne", "speed": 0})
lever("podium", 9.6, PZ + 2.9, GOLD, 0)
add("panneau_defile", (17.55, 5.35, PZ - 2.7), Model3d={"model": M + "panneau_defile.glb"})
# rideaux de fond
for x in (9, 14.7, 20.4, 26.1):
    pole(f"mat_rideau_{x}", x, PZ - 2.7, 4.6, 0.07, (0.25, 0.2, 0.12))
add("tringle", (17.55, 4.5, PZ - 2.7), (0, 0, 90), (0.07, 17.2, 0.07), Model3d={"model": "@cylindre"}, Material3d=mat([0.25, 0.2, 0.12], 0.4, 0.8))
for k in range(3):
    cloth(f"rideau_{k}", (9.3 + 5.7 * k, 4.45, PZ - 2.7), (5.1, 3.7), [0.35, 0.02, 0.05], density=0.3,
          stripes=[[0.28, 0.015, 0.04], [0.35, 0.02, 0.05], [0.28, 0.015, 0.04], [0.35, 0.02, 0.05]])
for i, x in enumerate((12, 18, 24)):
    lamp(f"lampe_podium_{i}", (x, 4.3, PZ + 1.2), (1, 0.85, 0.7), 20, 11)

# Mannequins. Le serveur refuse le composant « Character » : ce sont des modèles animés simples,
# habillés de tissus « WindCloth » accrochés à leurs os. Ces modèles regardent vers +Z.
def wear(body, bone, at, size, color, yaw=180, pins="top", density=0.2, stripes=()):
    global count
    count += 1
    c = {"size": list(size), "pins": pins, "density": density, "color": list(color)}
    if stripes:
        c["stripes"] = [list(x) for x in stripes]
    m("create_entity", components={
        "Name": f"vetements/etoffe_{count}", "Transform3d": {"translation": [0, 0, 0]}, "BoneSocket": {"bone": bone},
        "Parent": {"id": body, "local": {"translation": list(at), "rotation": [0, yaw, 0]}}, "WindCloth": c})


def cape(body, color, stripes=(), width=0.56, length=1.15):
    wear(body, "torse", (width / 2, 0.36, -0.2), (width, length), color, density=0.22, stripes=stripes)


def hair(body, color, length=0.5):
    wear(body, "tete", (0.11, 0.13, -0.12), (0.22, length), color, density=0.35)


def skirt(body, color, length=0.85, stripes=()):
    for yaw, at in ((0, (-0.22, 0.03, 0.17)), (180, (0.22, 0.03, -0.17)), (90, (0.22, 0.03, 0.17)), (-90, (-0.22, 0.03, -0.17))):
        wear(body, "bassin", at, (0.44 if yaw in (0, 180) else 0.34, length), color, yaw, density=0.25, stripes=stripes)


def coat(body, color, length=0.8):
    for yaw, at in ((90, (0.22, 0.12, 0.17)), (-90, (-0.22, 0.12, -0.19))):
        wear(body, "bassin", at, (0.38, length), color, yaw, density=0.35)


def scarf(body, color, stripe):
    wear(body, "torse", (0.02, 0.44, -0.16), (0.95, 0.2), color, pins="side", density=0.15, stripes=[stripe, color, stripe, color])


bodies = []
for i in range(1, 6):
    walks = i % 2
    at = [11 + 2.8 * i, PY, PZ + 1.25] if walks else [9.5 + 2.4 * i, PY, PZ]
    bodies.append(add(f"mannequin_{i}", at, (0, 0, 0), Model3d={"model": f"{M}mannequin_{i}.glb"},
                      Animator={"clip": "marche" if walks else "repos"}, RigidBody3d={"kind": "kinematic"},
                      Collider3d={"shape": {"capsule": {"half_height": 0.5, "radius": 0.3}}, "offset": [0, 0.82, 0], "layer": "character"}))
ada, bastien, chloe, driss, elise = bodies
hair(ada, [0.15, 0.03, 0.006])
cape(ada, [0.42, 0.015, 0.03])
coat(bastien, [0.022, 0.04, 0.1])
scarf(bastien, [0.8, 0.55, 0.12], [0.55, 0.06, 0.03])
hair(chloe, [0.7, 0.38, 0.04], 0.6)
cape(chloe, [0.12, 0.03, 0.3], [[0.75, 0.6, 0.3], [0.12, 0.03, 0.3]])
hair(driss, [0.006, 0.005, 0.004])
cape(driss, [0.01, 0.16, 0.1], width=0.66, length=1.25)
skirt(elise, [0.7, 0.26, 0.012])
scarf(elise, [0.05, 0.3, 0.33], [0.85, 0.8, 0.7])

# cartons à chapeau, si légers que le vent du podium les emporte
for i in range(6):
    x, y = 25.0, PY + 0.17 + 0.32 * (i // 2)
    at = [x, y, PZ - 1.0 + 0.55 * (i % 2) + 1.45 * (i // 2 % 2) * 0]
    add(f"carton_{i + 1}", at, scale=(0.42, 0.3, 0.42), Model3d={"model": "@cylindre"},
        Material3d=mat(PALETTE[i], 0.6), Collider3d={"shape": {"cylinder": {"half_height": 0.5, "radius": 0.5}}, "density": 9.0, "friction": 0.5},
        RigidBody3d={"kind": "dynamic"}, Data={"home": at})

# --- bancs et voile d'ombrage pour le public
for i, x in enumerate((13, 18, 23)):
    block(f"banc_{i}", (x, 0.45, -10.2), (3.4, 0.1, 0.5), [0.45, 0.26, 0.12])
    for dx in (-1.4, 1.4):
        block(f"banc_{i}_pied_{dx}", (x + dx, 0.2, -10.2), (0.12, 0.4, 0.42), DARK)

# --- jardin du linge, au sud-est, dans la brise d'un ventilateur
SX, SZ = 14, 13
for x in (SX - 5, SX + 5):
    for z in (SZ - 3.5, SZ + 3.5):
        pole(f"mat_voile_{x}_{z}", x, z, 3.6, 0.07, (0.25, 0.2, 0.12))
m("wind_cloth", name="vetements/voile", position=[SX - 5, 3.5, SZ + 3.5], size=[10, 7], pins="corners", density=0.25,
  colors=[CREAM, GOLD, CREAM, GOLD, CREAM])
v = last("voile")
m("set_component", id=v, name="Transform3d", value={"translation": [SX - 5, 3.55, SZ - 3.5], "rotation": [-90, 0, 0], "scale": [1, 1, 1]})
block("table", (SX, 0.72, SZ), (3.2, 0.08, 1.2), [0.5, 0.3, 0.14])
for x in (-1.4, 1.4):
    block(f"table_pied_{x}", (SX + x, 0.35, SZ), (0.1, 0.7, 1.0), DARK)
for z in (-1.3, 1.3):
    block(f"table_banc_{z}", (SX, 0.42, SZ + z), (3.0, 0.08, 0.4), [0.5, 0.3, 0.14])
    block(f"table_banc_pied_{z}", (SX, 0.2, SZ + z), (2.2, 0.4, 0.14), DARK)
lamp("lampe_jardin", (SX, 3.0, SZ), intensity=14, reach=12)
for z in (19.5,):
    for x in (9.5, 18.5):
        pole(f"mat_seche_{x}_{z}", x, z, 2.7, 0.05)
    add(f"corde_seche_{z}", (14, 2.6, z), (0, 0, 90), (0.025, 9, 0.025), Model3d={"model": "@cylindre"}, Material3d=mat([0.7, 0.66, 0.55]))
for k in range(2):
    cloth(f"drap_{k}", (10.6 + 3.8 * k, 2.6, 19.5), (2.6, 1.9), PALETTE[(k + 1) % 6], density=0.16)

# --- deux lampadaires sur le terrain
for i, z in enumerate((-6, 6)):
    x = CX - 10.4 if i else CX + 10.4
    pole(f"lampadaire_{i}", x, z, 5.2, 0.08, (0.12, 0.12, 0.13))
    add(f"globe_{i}", (x, 5.3, z), scale=(0.5, 0.5, 0.5), Model3d={"model": "@sphere"}, Material3d=mat([1, 0.9, 0.7], 0.4, 0, [2.2, 1.7, 1.0]))
    lamp(f"lampe_terrain_{i}", (x + (0.8 if i else -0.8), 5.1, z), intensity=60, reach=28)

# --- tornade, rangée sous la carte tant qu'elle ne souffle pas
add("tornade", (CX, -30, 0), Model3d={"model": M + "tornade.glb"}, Animator={"clip": "tourne", "speed": 1.6},
    WindSource={"kind": "tornado", "radius": 1.6, "speed": 15, "height": 9, "on": False})

print(m("save_scene", path="zones/vetements/vetements.sescene", confirm=True), count, "entités")
