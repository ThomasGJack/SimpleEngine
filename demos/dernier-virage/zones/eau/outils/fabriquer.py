"""Écrit eau.sescene : python zones/eau/outils/fabriquer.py (aucune dépendance).

La zone est construite autour de (0, 0, 0), l'entrée vers +Z. La dalle a son dessus à y = 0 et
1,6 m d'épaisseur : posée sur un sol qui varie d'un mètre, elle le recouvre.
"""
import json
import pathlib

OUT = pathlib.Path(__file__).resolve().parent.parent / "eau.sescene"
entities = []

BETON = [0.46, 0.46, 0.44]
PAVE = [0.30, 0.29, 0.28]
BOIS = [0.36, 0.22, 0.12]


def mat(color, rough=0.85, metal=0.0):
    return {"base_color": [*color, 1.0], "roughness": rough, "metallic": metal}


def add(name, **components):
    entities.append({"components": {"Name": name, **components}})


def place(at, scale=(1, 1, 1), rot=(0, 0, 0)):
    return {"translation": list(at), "rotation": list(rot), "scale": list(scale)}


def box(name, at, size, color, rot=(0, 0, 0), solid=True, rough=0.85, metal=0.0, **more):
    c = {
        "Transform3d": place(at, size, rot),
        "Model3d": {"model": "@cube"},
        "Material3d": mat(color, rough, metal),
        **more,
    }
    if solid:
        c.setdefault("Collider3d", {"shape": {"box": {"half_extents": [0.5, 0.5, 0.5]}}, "friction": 0.7})
    add(name, **c)


# Repère, règles et réglages : le script part de là.
add("eau/origine", Transform3d=place((0, 0, 0)), Data={"zone": "eau"})
add(
    "eau/regles",
    Transform3d=place((0, 1, 0)),
    Zone={"size": [60.0, 14.0, 66.0], "offset": [0.0, 0.0, 0.0]},
    Data={"phase": "attente", "time": 0, "best": 0, "saved": 0, "houses": []},
)

# Dalle, parapets et rampe d'entrée.
box("eau/dalle", (0, -0.8, -2), (54, 1.6, 52), PAVE)
box("eau/parapet_o", (-26.8, 0.55, 5.5), (0.4, 1.1, 37), BETON)
box("eau/parapet_e", (26.8, 0.55, 5.5), (0.4, 1.1, 37), BETON)
box("eau/parapet_so", (-15, 0.55, 23.8), (24, 1.1, 0.4), BETON)
box("eau/parapet_se", (15, 0.55, 23.8), (24, 1.1, 0.4), BETON)
box("eau/parapet_no", (-21.5, 0.55, -12.8), (11, 1.1, 0.4), BETON)
box("eau/parapet_ne", (21.5, 0.55, -12.8), (11, 1.1, 0.4), BETON)
box("eau/rampe", (0, -0.93, 27.4), (6, 0.3, 6.3), PAVE, rot=(14.5, 0, 0))
# Allée centrale plus claire et lignes de pavés : elles se voient à travers l'eau.
box("eau/allee", (0, 0.005, 5.5), (5, 0.03, 36), [0.42, 0.40, 0.36], solid=False)
for i in range(9):
    box(f"eau/joint_{i}", (0, 0.02, -11 + 4 * i), (5, 0.03, 0.12), [0.2, 0.2, 0.19], solid=False)

# Fontaine : elle coupe la vague en deux et la jette sur les maisons.
for n, y, r, h, color in (("socle", 0.55, 4.4, 1.1, BETON), ("colonne", 1.6, 1.3, 2.2, [0.5, 0.48, 0.44]),
                          ("vasque", 2.75, 2.4, 0.3, BETON)):
    add(f"eau/fontaine_{n}", Transform3d=place((0, y, -3), (r, h, r)), Model3d={"model": "@cylindre"},
        Material3d=mat(color, 0.7),
        Collider3d={"shape": {"cylinder": {"half_height": 0.5, "radius": 0.5}}, "friction": 0.6})
# Seuil de l'entrée : il garde l'eau dans la rue ; une marche basse de chaque côté pour le passer.
box("eau/seuil", (0, 0.2, 23.8), (6, 0.4, 0.5), BETON)
box("eau/seuil_bande", (0, 0.405, 23.8), (6, 0.012, 0.3), [0.85, 0.55, 0.05], solid=False)
for z in (23.35, 24.25):
    box(f"eau/seuil_marche_{z}", (0, 0.1, z), (6, 0.2, 0.4), BETON)

# Retenue : trois murs, deux ailes et le panneau qui cède.
box("eau/retenue_o", (-15.3, 1.8, -20.2), (0.6, 3.6, 14.8), BETON)
box("eau/retenue_e", (15.3, 1.8, -20.2), (0.6, 3.6, 14.8), BETON)
box("eau/retenue_n", (0, 1.8, -27.3), (30, 3.6, 0.6), BETON)
box("eau/aile_o", (-9.65, 1.8, -13), (11.3, 3.6, 0.7), BETON)
box("eau/aile_e", (9.65, 1.8, -13), (11.3, 3.6, 0.7), BETON)
for x in (-14, -10.5, -7, 7, 10.5, 14):
    box(f"eau/contrefort_{x}", (x, 1.4, -12.2), (0.6, 2.8, 1.0), [0.40, 0.40, 0.38])
for s, x in (("o", -4.35), ("e", 4.35)):
    box(f"eau/pile_{s}", (x, 2.1, -13), (0.8, 4.2, 1.2), [0.38, 0.38, 0.37])
    box(f"eau/bande_{s}", (x, 3.7, -12.38), (0.82, 0.5, 0.04), [0.85, 0.55, 0.05], solid=False)
box(
    "eau/barrage", (0, 1.6, -13), (7.9, 3.2, 0.55), [0.50, 0.47, 0.42],
    Collider3d={"shape": {"box": {"half_extents": [0.5, 0.5, 0.5]}}, "friction": 0.6, "density": 2300.0},
    RealMaterial={"material": "concrete", "finish": "raw", "wet": False},
    Breakable={"pieces": 34, "anchors": "bottom", "strength": 60.0, "seed": 161},
)

# Quai et rampe pour monter dans la barque.
box("eau/quai", (-17, 3.45, -22), (2.8, 0.3, 9), BOIS)
for i, z in enumerate((-26, -22, -18)):
    box(f"eau/quai_pied_{i}", (-18, 1.65, z), (0.25, 3.3, 0.25), BOIS)
box("eau/quai_rampe", (-17, 1.72, -14.4), (1.8, 0.2, 7.4), BOIS, rot=(27.5, 0, 0))

# Maisons : porte vers la rue, seuil au ras du sol.
HOUSES = [
    ("bleue", -1, -4, [0.16, 0.30, 0.52]),
    ("rouge", 1, -4, [0.52, 0.14, 0.11]),
    ("jaune", -1, 9, [0.66, 0.48, 0.12]),
    ("verte", 1, 9, [0.17, 0.38, 0.20]),
]
W, D, H, T, DOOR = 7.0, 6.0, 2.9, 0.25, 1.4
for name, side, z, color in HOUSES:
    x = side * 18.5
    n = f"eau/maison_{name}"
    face = x - side * W / 2
    box(f"{n}_fond", (x + side * W / 2, H / 2, z), (T, H, D + T), color)
    box(f"{n}_nord", (x, H / 2, z - D / 2), (W, H, T), color)
    box(f"{n}_sud", (x, H / 2, z + D / 2), (W, H, T), color)
    part = (D - DOOR) / 2
    for s in (-1, 1):
        zz = z + s * (DOOR / 2 + part / 2)
        box(f"{n}_facade_{'n' if s < 0 else 's'}", (face, H / 2, zz), (T, H, part), color)
        # Fenêtre éclairée, montants de porte.
        box(f"{n}_fenetre_{s}", (face - side * 0.14, 1.6, zz), (0.04, 0.9, 1.0), [0.9, 0.7, 0.4],
            solid=False, rough=0.2)
        entities[-1]["components"]["Material3d"]["emissive"] = [0.9, 0.55, 0.2]
        box(f"{n}_montant_{s}", (face - side * 0.15, 1.1, z + s * (DOOR / 2 + 0.06)), (0.1, 2.2, 0.12),
            [0.8, 0.78, 0.72], solid=False)
    box(f"{n}_linteau", (face, (2.2 + H) / 2, z), (T, H - 2.2, DOOR), color)
    for s in (-1, 1):
        box(f"{n}_toit_{s}", (x, H + 0.85, z + s * 1.72), (W + 0.9, 0.16, 4.0), [0.24, 0.12, 0.09],
            rot=(s * 28, 0, 0))
    for s in (-1, 1):
        # Pignons : trois lames de plus en plus étroites.
        for k in range(3):
            box(f"{n}_pignon_{s}_{k}", (x + s * (W / 2 - 0.05), H + 0.25 + 0.5 * k, z),
                (0.2, 0.5, D - 1.9 * (k + 0.5)), color, solid=False)
    # Ce que l'eau menace, et ce qu'un joueur voit par la porte.
    box(f"{n}_tapis", (x, 0.02, z), (3.2, 0.04, 2.2), [0.45, 0.08, 0.10], solid=False)
    box(f"{n}_table", (x + side * 1.8, 0.75, z), (1.0, 0.08, 1.8), BOIS)
    for dx in (-0.4, 0.4):
        box(f"{n}_table_pied_{dx}", (x + side * 1.8 + dx, 0.36, z), (0.08, 0.72, 1.5), BOIS, solid=False)
    add(f"{n}_lampe", Transform3d=place((x, 2.3, z)),
        PointLight={"color": [1.0, 0.72, 0.42], "intensity": 4.0, "range": 7.0, "shadows": False})
    # Repère de la porte : le script y range les sacs et mesure l'eau à l'intérieur.
    add(f"eau/porte_{name}", Transform3d=place((face - side * 0.42, 0, z)),
        Data={"label": name, "side": side, "door": [face - side * 0.42, z], "inside": [x, z], "peak": 0})
    # Témoin sur la façade : vert tant que la maison est sèche.
    box(f"eau/temoin_{name}", (face - side * 0.2, 2.5, z), (0.1, 0.28, 0.9), [0.1, 0.5, 0.15], solid=False)

# Sacs de sable : un tas de seize, à l'entrée de la rue.
for i in range(16):
    col, row, layer = i % 4, (i // 4) % 2, i // 8
    add(
        f"eau/sac_{i + 1:02}",
        Transform3d=place((-1.35 + 0.9 * col, 0.22 + 0.42 * layer, 15.4 + 0.75 * row), (0.74, 0.4, 0.5)),
        Model3d={"model": "models/eau/sac.glb"},
        Material3d=mat([0.62, 0.50, 0.31] if i % 3 else [0.56, 0.45, 0.27], 0.95),
        Collider3d={"shape": {"box": {"half_extents": [0.5, 0.5, 0.5]}}, "friction": 0.9, "density": 1500.0},
        RigidBody3d={"kind": "dynamic"},
        Grabbable={"reach": 0.8},
        Data={"slot": 0, "carried": False},
    )

# Ce que la vague emporte.
for i, (x, z) in enumerate([(-6, -6), (6.5, -7), (-7, 2), (7, 3), (-8, 14), (8.5, 15), (4.6, -2), (-5, 8)]):
    if i % 2 == 0:
        add(f"eau/flotte_{i}", Transform3d=place((x, 0.45, z), (0.9, 0.9, 0.9), (0, 17 * i, 0)),
            Model3d={"model": "@cube"}, Material3d=mat([0.45, 0.30, 0.16]),
            Collider3d={"shape": {"box": {"half_extents": [0.5, 0.5, 0.5]}}, "friction": 0.5, "density": 260.0},
            RigidBody3d={"kind": "dynamic"}, Data={"floats": True})
    else:
        add(f"eau/flotte_{i}", Transform3d=place((x, 0.45, z), (0.62, 0.9, 0.62)),
            Model3d={"model": "@cylindre"}, Material3d=mat([0.10, 0.24, 0.42], 0.4, 0.6),
            Collider3d={"shape": {"cylinder": {"half_height": 0.5, "radius": 0.5}}, "friction": 0.5, "density": 180.0},
            RigidBody3d={"kind": "dynamic"}, Data={"floats": True})

# Alarme : un levier rouge sur son pupitre.
box("eau/pupitre", (4.2, 0.45, 16), (0.6, 0.9, 0.5), [0.2, 0.2, 0.22])
box("eau/pupitre_bande", (4.2, 0.82, 15.74), (0.62, 0.16, 0.02), [0.85, 0.55, 0.05], solid=False)
add(
    "eau/levier", Transform3d=place((4.2, 1.35, 16), (0.12, 0.9, 0.12)),
    Model3d={"model": "models/building/cube.glb"}, Material3d=mat([0.8, 0.08, 0.05], 0.35),
    Collider3d={"shape": {"box": {"half_extents": [0.5, 0.5, 0.5]}}},
    RigidBody3d={"kind": "kinematic"},
    NavDoor={"half_extents": [0.06, 0.45, 0.06], "motion": "swing", "open_seconds": 0.6, "hold_seconds": 1.5},
)
for i, (x, z) in enumerate([(-3.6, -9), (3.6, -9), (-3.6, 3), (3.6, 3), (-3.6, 20), (3.6, 20)]):
    box(f"eau/mat_{i}", (x, 2.0, z), (0.12, 4.0, 0.12), [0.12, 0.12, 0.13], metal=0.7, rough=0.4)
    box(f"eau/globe_{i}", (x, 4.1, z), (0.3, 0.3, 0.3), [1.0, 0.85, 0.6], solid=False)
    entities[-1]["components"]["Material3d"]["emissive"] = [2.0, 1.4, 0.8]
    add(f"eau/lampe_{i}", Transform3d=place((x, 3.8, z)),
        PointLight={"color": [1.0, 0.8, 0.55], "intensity": 5.0, "range": 9.0, "shadows": False})

# Pour l'essai seul : l'assembleur laisse de côté ce qui commence par « essai/ ».
box("essai/sol", (0, -1.85, 0), (240, 0.5, 240), [0.20, 0.26, 0.13])
add("essai/ciel", Environment={"time_of_day": 17.6, "day_length": 0.0, "weather": "clear", "wind": [0.6, 0.2]})
add("essai/soleil", DirectionalLight={"direction": [-0.55, -0.6, -0.45], "color": [1.0, 0.95, 0.88],
                                      "intensity": 3.0, "ambient": [0.2, 0.22, 0.26], "shadows": True})
add("essai/camera", Transform3d=place((13, 9.5, 27)), Camera3d={"fov": 58.0, "near": 0.1, "far": 600.0,
                                                              "target": [0.0, 0.5, -4.0]})

OUT.write_text(json.dumps({"version": 2, "entities": entities}, ensure_ascii=False, indent=1) + "\n", encoding="utf8")
print(len(entities), "entités")
