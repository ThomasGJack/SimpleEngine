"""Modèles de la ferme du col, faits avec Blender (module bpy). Usage : python3 modeles.py DOSSIER_DE_SORTIE
Repère Blender : Z en haut, l'avant regarde +Y (−Z dans le moteur). Origine au sol ; tout descend sous
le sol, parce que le terrain de la carte varie un peu."""
import math, os, random, sys
import bpy
from mathutils import Matrix, Vector

OUT = sys.argv[1]
random.seed(7)
MATS = {
    # nom : couleur linéaire, rugosité, métal, lumière propre
    "rouge1": ((0.30, 0.045, 0.030), .85, 0, 0), "rouge2": ((0.24, 0.035, 0.026), .85, 0, 0),
    "rouge3": ((0.35, 0.060, 0.038), .85, 0, 0), "blanc": ((0.66, 0.62, 0.54), .8, 0, 0),
    "bois1": ((0.23, 0.125, 0.060), .85, 0, 0), "bois2": ((0.17, 0.088, 0.042), .88, 0, 0),
    "bois3": ((0.30, 0.175, 0.088), .82, 0, 0), "sombre": ((0.045, 0.028, 0.018), .95, 0, 0),
    "tuile1": ((0.085, 0.080, 0.085), .7, 0, 0), "tuile2": ((0.120, 0.105, 0.100), .75, 0, 0),
    "pierre1": ((0.30, 0.28, 0.25), .92, 0, 0), "pierre2": ((0.21, 0.20, 0.185), .92, 0, 0),
    "pierre3": ((0.39, 0.36, 0.31), .9, 0, 0), "paille": ((0.62, 0.43, 0.13), .95, 0, 0),
    "paille2": ((0.50, 0.33, 0.09), .95, 0, 0), "zinc": ((0.42, 0.47, 0.50), .35, .85, 0),
    "bleu": ((0.035, 0.22, 0.36), .4, .1, 0), "laiton": ((0.80, 0.50, 0.14), .28, .95, 0),
    "fer": ((0.055, 0.055, 0.06), .55, .7, 0), "terre": ((0.20, 0.115, 0.062), 1, 0, 0),
    "dalle1": ((0.17, 0.16, 0.14), .95, 0, 0), "dalle2": ((0.13, 0.125, 0.11), .95, 0, 0), "dalle3": ((0.21, 0.195, 0.165), .95, 0, 0), "herbe": ((0.085, 0.118, 0.036), 1, 0, 0), "tissu": ((0.10, 0.17, 0.36), .95, 0, 0),
    "tissu2": ((0.45, 0.09, 0.05), .95, 0, 0), "osier": ((0.42, 0.25, 0.10), .85, 0, 0),
    "tomate": ((0.62, 0.030, 0.018), .35, 0, 0), "orange": ((0.75, 0.21, 0.025), .5, 0, 0),
    "vert": ((0.09, 0.28, 0.04), .7, 0, 0), "coupe": ((0.52, 0.35, 0.18), .85, 0, 0),
    "goutte": ((0.015, 0.20, 0.85), .2, 0, .9), "or": ((0.95, 0.36, 0.01), .35, 0, .45),
    "alerte": ((0.95, 0.04, 0.02), .4, 0, 1.6), "verre": ((1.0, 0.62, 0.24), .3, 0, 5.0),
}
parts = []

def mat(name):
    m = bpy.data.materials.get(name)
    if m:
        return m
    c, rough, metal, glow = MATS[name]
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    b = m.node_tree.nodes["Principled BSDF"]
    b.inputs["Base Color"].default_value = (*c, 1)
    b.inputs["Roughness"].default_value = rough
    b.inputs["Metallic"].default_value = metal
    if glow:
        b.inputs["Emission Color"].default_value = (*c, 1)
        b.inputs["Emission Strength"].default_value = glow
    return m

def mesh(verts, faces, material, smooth=False, at=(0, 0, 0), rot=(0, 0, 0)):
    me = bpy.data.meshes.new("m")
    me.from_pydata(verts, [], faces)
    me.materials.append(mat(material))
    ob = bpy.data.objects.new("o", me)
    bpy.context.collection.objects.link(ob)
    for p in me.polygons:
        p.use_smooth = smooth
    turn = Matrix.Rotation(math.radians(rot[2]), 4, "Z") @ Matrix.Rotation(math.radians(rot[1]), 4, "Y") @ Matrix.Rotation(math.radians(rot[0]), 4, "X")
    me.transform(Matrix.Translation(at) @ turn)
    parts.append(ob)
    return ob

def box(size, at, material, rot=(0, 0, 0), jitter=0.0):
    x, y, z = (s / 2 for s in size)
    v = [(sx * x, sy * y, sz * z) for sx in (-1, 1) for sy in (-1, 1) for sz in (-1, 1)]
    if jitter:
        v = [tuple(c + random.uniform(-jitter, jitter) for c in p) for p in v]
    f = [(0, 1, 3, 2), (4, 6, 7, 5), (0, 4, 5, 1), (2, 3, 7, 6), (0, 2, 6, 4), (1, 5, 7, 3)]
    return mesh(v, f, material, False, at, rot)

def lathe(profile, material, at=(0, 0, 0), rot=(0, 0, 0), n=16, smooth=True):
    """Forme tournée autour de Z : liste de (rayon, hauteur), de bas en haut."""
    v, f = [], []
    for r, z in profile:
        for i in range(n):
            a = 2 * math.pi * i / n
            v.append((r * math.cos(a), r * math.sin(a), z))
    for k in range(len(profile) - 1):
        for i in range(n):
            j = (i + 1) % n
            f.append((k * n + i, k * n + j, (k + 1) * n + j, (k + 1) * n + i))
    f.append(tuple(reversed(range(n))))
    f.append(tuple((len(profile) - 1) * n + i for i in range(n)))
    return mesh(v, f, material, smooth, at, rot)

def rod(a, b, r, material, n=8, r2=None):
    a, b = Vector(a), Vector(b)
    d = b - a
    q = d.to_track_quat("Z", "Y").to_euler()
    ob = lathe([(r, 0), (r2 or r, d.length)], material, n=n, smooth=n > 6)
    ob.data.transform(Matrix.Translation(a) @ q.to_matrix().to_4x4())
    return ob

def ring(r, tube, at, material, rot=(0, 0, 0), arc=(0, 360), n=14):
    pts = []
    for i in range(n + 1):
        t = math.radians(arc[0] + (arc[1] - arc[0]) * i / n)
        pts.append(Vector((r * math.cos(t), 0, r * math.sin(t))))
    m = Matrix.Translation(at) @ Matrix.Rotation(math.radians(rot[2]), 4, "Z") @ Matrix.Rotation(math.radians(rot[1]), 4, "Y") @ Matrix.Rotation(math.radians(rot[0]), 4, "X")
    pts = [m @ p for p in pts]
    for a, b in zip(pts, pts[1:]):
        rod(a, b, tube, material, 6)

def text(body, size, depth, at, material, rot=(90, 0, 180)):
    c = bpy.data.curves.new("t", "FONT")
    c.body, c.size, c.extrude, c.align_x, c.align_y = body, size, depth, "CENTER", "CENTER"
    c.resolution_u = 3
    o = bpy.data.objects.new("t", c)
    bpy.context.collection.objects.link(o)
    bpy.context.view_layer.update()
    me = bpy.data.meshes.new_from_object(o.evaluated_get(bpy.context.evaluated_depsgraph_get()))
    bpy.data.objects.remove(o)
    me.materials.clear()
    me.materials.append(mat(material))
    ob = bpy.data.objects.new("o", me)
    bpy.context.collection.objects.link(ob)
    me.transform(Matrix.Translation(at) @ Matrix.Rotation(math.radians(rot[2]), 4, "Z") @ Matrix.Rotation(math.radians(rot[0]), 4, "X"))
    parts.append(ob)

def rock(r, at, material, flat=0.7):
    bpy.ops.mesh.primitive_ico_sphere_add(subdivisions=2, radius=r, location=at)
    ob = bpy.context.object
    for v in ob.data.vertices:
        v.co *= random.uniform(.82, 1.12)
        v.co.z *= flat
    ob.data.materials.append(mat(material))
    parts.append(ob)

def save(name):
    for o in bpy.context.selected_objects:
        o.select_set(False)
    for o in parts:
        o.select_set(True)
    bpy.context.view_layer.objects.active = parts[0]
    bpy.ops.object.join()
    ob = bpy.context.object
    ob.name = name
    bpy.ops.export_scene.gltf(filepath=os.path.join(OUT, name + ".glb"), export_format="GLB", use_selection=True, export_yup=True, export_apply=True)
    print(name, len(ob.data.polygons), "faces")
    bpy.data.objects.remove(ob)
    parts.clear()

def pick(prefix, n=3):
    return prefix + str(random.randint(1, n))

bpy.ops.wm.read_factory_settings(use_empty=True)

# ---------------------------------------------------------------- grange : 9 m de large (X), 7 m de long (Y), porte sur +Y
W, L, H, TOP = 4.5, 3.5, 3.4, 6.0
for i in range(26):  # soubassement en pierres
    x = -W + (i + .5) * 2 * W / 26
    for y in (-L, L):
        if y > 0 and abs(x) < 1.75:
            continue
        box((2 * W / 26 + .02, .36, 1.1), (x, y, -.12), pick("pierre"), jitter=.025)
for i in range(20):
    y = -L + (i + .5) * 2 * L / 20
    for x in (-W, W):
        box((.36, 2 * L / 20 + .02, 1.1), (x, y, -.12), pick("pierre"), jitter=.025)
def roof_z(x):
    return TOP - (TOP - H) * abs(x) / W
step = .25
for i in range(int(2 * W / step)):  # planches des pignons
    x = -W + (i + .5) * step
    for y in (-L, L):
        low = 3.0 if (y > 0 and abs(x) < 1.7) else .4
        top = roof_z(abs(x) + step / 2)
        if y > 0 and abs(x) < .5:  # lucarne du grenier
            box((step - .012, .1, 3.75 - low), (x, y, (3.75 + low) / 2), pick("rouge"))
            box((step - .012, .1, top - 4.75), (x, y, (4.75 + top) / 2), pick("rouge"))
            continue
        box((step - .012, .1, top - low), (x, y, (top + low) / 2), pick("rouge"))
for i in range(int(2 * L / step)):
    y = -L + (i + .5) * step
    for x in (-W, W):
        box((.1, step - .012, H - .4), (x, y, (H + .4) / 2), pick("rouge"))
for x in (-W, W):  # poteaux d'angle et bandeaux blancs
    for y in (-L, L):
        box((.22, .22, H + .5), (x, y, H / 2 - .2), "blanc")
for x in (-1.75, 1.75):
    box((.18, .2, 3.4), (x, L + .03, 1.4), "blanc")
box((3.7, .2, .2), (0, L + .03, 3.05), "blanc")
for x in (-.55, .55):
    box((.12, .18, 1.1), (x, L + .03, 4.25), "blanc")
for z in (3.72, 4.78):
    box((1.2, .18, .12), (0, L + .03, z), "blanc")
for s in (-1, 1):  # portes ouvertes à croisillon
    for k in range(7):
        box((.1, .235, 2.85), (s * 1.85, L + .22 + k * .24, 1.5), pick("rouge"))
    for z in (.2, 1.5, 2.8):
        box((.16, 1.66, .13), (s * 1.85, L + .94, z), "blanc")
    ang = math.degrees(math.atan2(1.2, 1.55))
    for z in (.85, 2.15):
        box((.15, 1.95, .1), (s * 1.85, L + .94, z), "blanc", rot=(s * ang, 0, 0))
slope = math.degrees(math.atan2(TOP - H, W))
length = math.hypot(TOP - H, W) + .55
for s in (-1, 1):  # toit en rangs d'ardoises
    rows = 12
    for r in range(rows):
        d = (r + .5) * length / rows
        x, z = s * d * math.cos(math.radians(slope)), TOP + .1 - d * math.sin(math.radians(slope))
        cols = 14
        for c in range(cols):
            y = -L - .45 + (c + .5 + (.25 if r % 2 else 0)) * (2 * L + .9) / cols
            box((length / rows + .1, (2 * L + .9) / cols - .015, .055), (x, y, z + random.uniform(0, .02)), pick("tuile", 2), rot=(0, s * (slope - 3), 0))
    for y in (-L - .42, L + .42):
        box((length, .1, .2), (s * length / 2 * math.cos(math.radians(slope)), y, TOP - length / 2 * math.sin(math.radians(slope))), "blanc", rot=(0, s * slope, 0))
box((.3, 2 * L + 1, .12), (0, 0, TOP + .16), "tuile1")
box((2 * W - .1, 2 * L - .1, .5), (0, 0, -.22), "sombre")  # sol
box((2 * W - .1, 2.6, .12), (0, -L + 1.35, 3.3), "bois2")  # grenier
for x, y, z in [(-3.2, -2.6, .03), (-2, -2.6, .03), (-2.6, -2.6, .53), (3, -2.6, .03), (1.8, -2.5, .03), (-3, -2.5, 3.36), (-1.6, -2.4, 3.36), (1, -2.5, 3.36)]:
    box((1.1, .7, .5), (x, y, z + .25), random.choice(["paille", "paille2"]), rot=(0, 0, random.uniform(-6, 6)), jitter=.03)
box((1.9, .7, .08), (2.9, .4, .85), "bois3")
for dx in (-.85, .85):
    box((.1, .6, .85), (2.9 + dx, .4, .42), "bois2")
rod((0, L + .1, 5.35), (0, L + .75, 5.35), .06, "fer")  # potence et corde
rod((0, L + .65, 5.35), (0, L + .65, 4.4), .02, "paille2", 6)
text("GRANGE", .62, .05, (0, L + .2, 3.38), "blanc")
save("grange")

# ---------------------------------------------------------------- étal de dépôt : caisses et balance devant la grange
box((2.6, 1.1, .1), (0, 0, .82), "bois3")
for x in (-1.15, 1.15):
    for y in (-.42, .42):
        box((.11, .11, 1.3), (x, y, .17), "bois2")
box((2.4, .9, .06), (0, 0, .28), "bois2")
for x, fruit in ((-.8, "tomate"), (0, "orange"), (.8, "or")):
    for s in (-1, 1):
        box((.68, .035, .24), (x, s * .3, 1.0), "bois1")
        box((.035, .62, .24), (x + s * .33, 0, 1.0), "bois1")
    if fruit == "or":
        fruit = "paille"
    for i in range(16):
        rock(.075, (x - .24 + .16 * (i % 4), -.21 + .14 * (i // 4), 1.02 + random.uniform(0, .06)), fruit, 1)
save("etal")

# ---------------------------------------------------------------- puits
for k in range(5):
    n = 14
    for i in range(n):
        a = 2 * math.pi * (i + .5 * (k % 2)) / n
        box((.46, .3, .24), (.95 * math.cos(a), .95 * math.sin(a), -.42 + k * .25 + .1), pick("pierre"), rot=(0, 0, math.degrees(a) + 90), jitter=.02)
for i in range(14):
    a = 2 * math.pi * i / 14
    box((.48, .42, .1), (.97 * math.cos(a), .97 * math.sin(a), .87), "pierre3", rot=(0, 0, math.degrees(a) + 90), jitter=.012)
lathe([(.8, .3), (.8, .55)], "bleu", n=20)
for x in (-1.05, 1.05):
    box((.16, .16, 3.0), (x, 0, 1.0), "bois2")
rod((-1.3, 0, 1.75), (1.25, 0, 1.75), .09, "bois1", 10)
rod((1.25, 0, 1.75), (1.4, 0, 1.75), .03, "fer"); rod((1.4, 0, 1.75), (1.4, 0, 1.42), .025, "fer"); rod((1.4, 0, 1.42), (1.62, 0, 1.42), .035, "bois3")
ring(.13, .03, (0, 0, 1.75), "paille2", rot=(0, 0, 90)); rod((.12, 0, 1.75), (.12, 0, 1.2), .018, "paille2", 6)
lathe([(.13, .88), (.19, 1.2)], "zinc", (.12, 0, 0)); ring(.17, .012, (.12, 0, 1.2), "fer", arc=(0, 180))
for s in (-1, 1):
    for r in range(4):
        for c in range(8):
            box((.36, .39, .045), (-1.35 + c * .385, s * (.14 + r * .27), 2.72 - r * .19), pick("tuile", 2), rot=(-s * 35, 0, 0))
box((3.1, .18, .08), (0, 0, 2.86), "tuile1")
for x, y in ((-1.35, .9), (1.45, .8)):  # deux arrosoirs qui attendent
    lathe([(.15, 0), (.16, .3), (.13, .32)], "zinc", (x, y, .0))
save("puits")

# ---------------------------------------------------------------- arrosoir (origine : poignée)
lathe([(.115, -.36), (.13, -.34), (.13, -.12), (.10, -.09)], "bleu", n=18)
ring(.11, .013, (0, 0, -.11), "laiton", arc=(0, 180), rot=(0, 0, 90))
rod((0, .11, -.30), (0, .36, -.06), .026, "bleu", 10, .018)
lathe([(.02, 0), (.06, .05), (.058, .06)], "laiton", (0, .35, -.07), rot=(-50, 0, 0))
ring(.10, .012, (0, -.13, -.22), "laiton", arc=(-90, 90), rot=(0, 0, 90))
save("arrosoir")

# ---------------------------------------------------------------- panier plein (origine : anse)
def basket():
    for k in range(6):
        z, r = -.40 + k * .04, .15 + k * .012
        lathe([(r - .008, z), (r + .008, z + .02), (r - .008, z + .04)], "osier" if k % 2 else "bois3", n=16)
    ring(.2, .013, (0, 0, -.17), "osier", arc=(0, 180))
basket()
for i in range(9):
    a = i * 2.4
    rock(.052, (.028 * i ** .5 * 1.6 * math.cos(a), .028 * i ** .5 * 1.6 * math.sin(a), -.13), ["tomate", "orange", "paille"][i % 3], 1)
for a in (0, 2, 4):
    rod((.06 * math.cos(a), .06 * math.sin(a), -.15), (.12 * math.cos(a), .12 * math.sin(a), .02), .012, "vert", 5, .003)
save("panier")

# ---------------------------------------------------------------- parcelle : cadre de rondins, 5 × 5 m
for s in (-1, 1):
    rod((-2.75, s * 2.62, .02), (2.75, s * 2.62, .02), .13, pick("bois"), 8)
    rod((s * 2.62, -2.75, .02), (s * 2.62, 2.75, .02), .13, pick("bois"), 8)
    for t in (-1, 1):
        box((.2, .2, 1.1), (s * 2.62, t * 2.62, -.2), "bois2")
        box((.1, .1, .02), (s * 2.62, t * 2.62, .36), "coupe")
save("cadre")
nx, ny = 40, 14  # terre labourée, sillons le long de X
v, f = [], []
for j in range(ny * 4 + 1):
    for i in range(nx + 1):
        x, y = -2.55 + 5.1 * i / nx, -2.55 + 5.1 * j / (ny * 4)
        edge = min(1, (2.55 - max(abs(x), abs(y))) / .15)
        v.append((x, y, .03 + edge * (.055 + .045 * math.sin(y * 2 * math.pi / .72) + random.uniform(-.014, .014))))
for j in range(ny * 4):
    for i in range(nx):
        a = j * (nx + 1) + i
        f.append((a, a + 1, a + nx + 2, a + nx + 1))
mesh(v, f, "terre")
for s in (-1, 1):
    box((5.1, .04, .6), (0, s * 2.53, -.27), "terre"); box((.04, 5.1, .6), (s * 2.53, 0, -.27), "terre")
save("terre")

# ---------------------------------------------------------------- clôture, 3 m le long de X
for x in (-1.5, 0):
    rod((x, 0, -.6), (x, 0, 1.15), .075, "bois2", 7, .065)
    lathe([(.065, 1.15), (.02, 1.2)], "coupe", (x, 0, 0), n=7)
for z, m in ((.42, "bois1"), (.88, "bois3")):
    rod((-1.55, .07, z + random.uniform(-.04, .04)), (1.5, .07, z + random.uniform(-.04, .04)), .05, m, 6)
save("cloture")

# ---------------------------------------------------------------- mangeoire, botte, foin, bûches
for s in (-1, 1):
    box((2.1, .05, .5), (0, s * .33, .62), "bois1", rot=(s * -24, 0, 0))
    for x in (-.85, .85):
        rod((x, s * .42, -.5), (x, -s * .22, .8), .045, "bois2", 6)
box((2.0, .42, .05), (0, 0, .42), "bois2")
for x in (-1.03, 1.03):
    box((.05, .72, .46), (x, 0, .64), "bois3")
save("mangeoire")
def hay(w, d, h, z, count):
    lathe([(.5, 0), (.48, .25), (.3, .75), (.08, 1)], "paille", n=9, smooth=False)
    ob = parts[-1]
    ob.data.transform(Matrix.Translation((0, 0, z)) @ Matrix.Diagonal((w, d, h, 1)))
    for i in range(count):
        a, r = random.uniform(0, 6.28), random.uniform(0, .5)
        x, y = w * r * math.cos(a), d * r * math.sin(a)
        zz = z + h * (1 - r * 1.5)
        rod((x, y, zz - .02), (x + random.uniform(-.2, .2), y + random.uniform(-.14, .14), zz + random.uniform(.02, .16)), .009, random.choice(["paille", "paille2"]), 4)
hay(1.85, .58, .5, 0, 70)
save("foin")
box((.62, .36, .34), (0, 0, 0), "paille", jitter=.012)
for x in (-.17, .17):
    box((.025, .38, .36), (x, 0, 0), "bois2")
for i in range(40):
    s = random.choice([-1, 1]); x = random.uniform(-.3, .3)
    rod((x, s * .17, random.uniform(-.14, .15)), (x + random.uniform(-.08, .08), s * .225, random.uniform(-.17, .19)), .006, "paille2", 4)
save("botte")
for i, (x, z) in enumerate(((-.17, .12), (.17, .12), (0, .39))):
    rod((x, -.42, z), (x + .02, .42, z), .15, ["bois2", "bois1", "bois2"][i], 10)
    for y in (-.425, .425):
        lathe([(.128, -.006), (.128, .006)], "coupe", (x, y, z), rot=(90, 0, 0), n=10)
save("buches")
for i, (x, z) in enumerate(((-.09, -.08), (.09, -.08), (0, .07))):
    rod((x, -.26, z), (x, .26, z), .08, ["bois2", "bois1", "bois2"][i], 9)
    for y in (-.263, .263):
        lathe([(.068, -.004), (.068, .004)], "coupe", (x, y, z), rot=(90, 0, 0), n=9)
save("fagot")

# ---------------------------------------------------------------- berge de la mare : eau de 14 × 10 m, trou ovale
n, prof = 56, [(1.0, -.25), (1.0, .30), (1.05, .46), (1.18, .52), (1.44, .38), (1.66, -.02), (1.76, -.6)]
v, f = [], []
def out(a, k):
    wave = 1 + .045 * math.sin(3 * a + 1) + .03 * math.sin(5 * a)
    # Bord intérieur ovale, dans le rectangle d'eau ; bord extérieur au-delà de ses coins.
    c, s = math.cos(a), math.sin(a)
    e = 2.0 + 1.2 * min(1, max(0, k - 1) / .3)
    r = (abs(c) ** e + abs(s) ** e) ** (-1 / e)
    return 6.4 * k * wave * r * c, 4.5 * k * wave * r * s
for k, z in prof:
    for i in range(n):
        x, y = out(2 * math.pi * i / n, k)
        v.append((x, y, z + (random.uniform(-.03, .03) if z > .1 else 0)))
for k in range(len(prof) - 1):
    for i in range(n):
        j = (i + 1) % n
        f.append((k * n + i, k * n + j, (k + 1) * n + j, (k + 1) * n + i))
mesh(v, f[: 2 * n], "terre", True); mesh(v, f[2 * n :], "herbe", True)
bed = [(*out(2 * math.pi * i / n, 1.0), -.02) for i in range(n)]
mesh(bed, [tuple(range(n))], "sombre")
for i in range(46):
    a = 2 * math.pi * i / 46 + random.uniform(-.05, .05)
    x, y = out(a, random.uniform(1.0, 1.07))
    rock(random.uniform(.16, .36), (x, y, .34), pick("pierre"), .6)
save("berge")

# ---------------------------------------------------------------- cloche de départ
box((.5, .5, .5), (0, 0, -.1), "pierre2", jitter=.03)
box((.18, .18, 2.6), (0, 0, 1.2), "bois2"); box((.14, 1.0, .14), (0, .38, 2.4), "bois1")
rod((0, .05, 1.85), (0, .6, 2.36), .05, "bois1", 6)
lathe([(.27, 1.72), (.25, 1.78), (.18, 1.9), (.15, 2.08), (.07, 2.18), (.03, 2.24)], "laiton", (0, .72, 0), n=22)
rod((0, .72, 2.2), (0, .72, 2.36), .03, "fer"); rod((0, .72, 1.9), (0, .72, 1.25), .013, "paille2", 6)
rock(.06, (0, .72, 1.7), "fer", 1); rock(.05, (0, .72, 1.24), "tissu2", 1)
save("cloche")

# ---------------------------------------------------------------- épouvantail
rod((0, 0, -.5), (0, 0, 1.75), .05, "bois2", 7); rod((-.8, 0, 1.38), (.8, 0, 1.38), .04, "bois2", 7)
lathe([(.26, .72), (.24, 1.0), (.28, 1.35), (.1, 1.5)], "tissu", n=10)
for s in (-1, 1):
    rod((s * .2, 0, 1.38), (s * .7, 0, 1.34), .10, "tissu", 8, .08)
    for i in range(7):
        rod((s * .7, 0, 1.36), (s * .92, random.uniform(-.1, .1), 1.32 + random.uniform(-.12, .12)), .01, "paille", 4)
box((.16, .03, .16), (.1, .25, 1.12), "tissu2", rot=(0, 12, 0))
rock(.2, (0, 0, 1.68), "paille", 1.05)
for x in (-.07, .07):
    rock(.026, (x, .185, 1.72), "sombre", 1)
rod((0, .19, 1.66), (0, .33, 1.62), .03, "orange", 7, .004)
lathe([(.38, 1.78), (.37, 1.81), (.17, 1.83), (.13, 2.05), (.02, 2.12)], "osier", n=14)
save("epouvantail")

# ---------------------------------------------------------------- arche d'entrée, lisible des deux côtés
for x in (-2.7, 2.7):
    rod((x, 0, -.8), (x, 0, 3.9), .16, "bois2", 10, .14)
    for i in range(5):
        rock(random.uniform(.2, .3), (x + random.uniform(-.25, .25), random.uniform(-.25, .25), .05), pick("pierre"))
rod((-3.2, 0, 3.75), (3.2, 0, 3.75), .13, "bois1", 10)
for s in (-1, 1):
    rod((s * 2.7, 0, 2.9), (s * 1.9, 0, 3.7), .08, "bois1", 7)
    for y in (-.1, .1):
        rod((s * 1.9, 0, 3.7), (s * 1.9, 0, 3.4), .02, "fer", 6)
for k in range(3):
    box((4.3, .09, .31), (0, 0, 3.27 - k * .32), ["bois3", "bois1", "bois3"][k], jitter=.012)
text("LA FERME DU COL", .46, .02, (0, .07, 2.95), "blanc")
text("LA FERME DU COL", .46, .02, (0, -.07, 2.95), "blanc", rot=(90, 0, 0))
save("arche")

# ---------------------------------------------------------------- lanterne, dalle, brouette
rod((0, 0, -.6), (0, 0, 2.5), .07, "bois2", 8); rod((0, 0, 2.4), (0, .5, 2.4), .035, "bois1", 6)
rod((0, .45, 2.4), (0, .45, 2.25), .012, "fer", 5)
lathe([(.09, 1.93), (.09, 1.96)], "fer", (0, .45, 0), n=8); lathe([(.07, 1.96), (.07, 2.14)], "verre", (0, .45, 0), n=8)
lathe([(.12, 2.14), (.03, 2.25)], "fer", (0, .45, 0), n=8, smooth=False)
save("lanterne")
for i in range(5):
    a = i * 1.26 + .3
    nn = 7; r = random.uniform(.32, .46)
    x, y = (.62 * math.cos(a), .62 * math.sin(a)) if i else (0, 0)
    pts = [(x + r * random.uniform(.8, 1.05) * math.cos(6.283 * k / nn), y + r * random.uniform(.8, 1.05) * math.sin(6.283 * k / nn)) for k in range(nn)]
    v = [(px, py, .035) for px, py in pts] + [(px, py, -.25) for px, py in pts]
    mesh(v, [tuple(range(nn))] + [(k, k + nn, (k + 1) % nn + nn, (k + 1) % nn) for k in range(nn)], pick("dalle"))
save("dalles")
box((.75, 1.1, .05), (0, 0, .5), "bois1")
for s in (-1, 1):
    box((.05, 1.15, .32), (s * .39, 0, .64), "bois3", rot=(0, s * 14, 0))
    rod((s * .26, .6, .42), (s * .34, -1.15, .62), .03, "bois2", 6); rod((s * .3, -.42, .5), (s * .32, -.5, -.1), .03, "bois2", 6)
box((.75, .05, .32), (0, .56, .64), "bois3")
lathe([(.24, -.04), (.26, 0), (.24, .04)], "fer", (0, .85, .24), rot=(0, 90, 0), n=16)
for i in range(16):
    rock(.1, (random.uniform(-.28, .28), random.uniform(-.42, .42), .6 + random.uniform(0, .14)), random.choice(["orange", "tomate", "vert"]), 1)
save("brouette")

# ---------------------------------------------------------------- signes au-dessus des parcelles, lisibles de tous côtés
lathe([(.02, -.30), (.17, -.25), (.25, -.11), (.24, .03), (.15, .2), (.06, .36), (.005, .47)], "goutte", n=20)
save("signe_eau")
lathe([(.02, -.32), (.2, -.27), (.3, -.08), (.27, .12), (.12, .22), (.03, .2)], "or", n=20)
for i in range(6):
    a = i * math.pi / 3
    rod((0, 0, .2), (.2 * math.cos(a), .2 * math.sin(a), .4), .035, "vert", 6, .005)
save("signe_mur")
lathe([(.02, -.36), (.09, -.31), (.1, -.25), (.05, -.18), (.01, -.17)], "alerte", n=14)
lathe([(.03, -.1), (.07, -.08), (.13, .36), (.09, .44), (.01, .46)], "alerte", n=14)
save("signe_alerte")
hay(.62, .62, .5, -.2, 26)
for z in (-.02,):
    ring(.27, .025, (0, 0, z), "tissu2", rot=(90, 0, 0))
save("signe_foin")
