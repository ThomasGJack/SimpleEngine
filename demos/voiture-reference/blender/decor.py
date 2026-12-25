"""Sol quadrillé, cônes et obstacles des cinq essais : `python3 decor.py <dossier de sortie>`."""

import math
import sys
from pathlib import Path

import bpy

out = Path((sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else sys.argv[1:])[0])
out.mkdir(parents=True, exist_ok=True)


def neuf():
    bpy.ops.wm.read_factory_settings(use_empty=True)


def matiere(nom, couleur, rugosite):
    m = bpy.data.materials.new(nom)
    m.use_nodes = True
    b = next(n for n in m.node_tree.nodes if n.type == "BSDF_PRINCIPLED")
    b.inputs["Base Color"].default_value = (*couleur, 1)
    b.inputs["Roughness"].default_value = rugosite
    return m


def objet(nom, verts, faces, mat):
    mesh = bpy.data.meshes.new(nom)
    mesh.from_pydata(verts, [], faces)
    mesh.materials.append(mat)
    o = bpy.data.objects.new(nom, mesh)
    bpy.context.scene.collection.objects.link(o)
    return o


def ecrire(nom):
    bpy.ops.export_scene.gltf(filepath=str(out / f"{nom}.glb"), export_format="GLB", export_yup=True)


# Sol : `shaders/sol.wgsl` y dessine le quadrillage.
neuf()
cote, rang = 100, 12
verts, faces = [], []
for i in range(2 * rang + 1):
    for j in range(2 * rang + 1):
        x, y = (i - rang) * cote, (j - rang) * cote
        verts.append((x, y, 0))
for i in range(2 * rang):
    for j in range(2 * rang):
        k = i * (2 * rang + 1) + j
        faces.append((k, k + 2 * rang + 1, k + 2 * rang + 2, k + 1))
objet("sol", verts, faces, matiere("sol", (.4, .4, .4), .85))
ecrire("sol")

# Horizon : un mur gris clair autour de la caméra, assez bas pour laisser passer le soleil.
neuf()
rayon, hauteur, pas = 240, 330, 64
verts = [(rayon * math.cos(2 * math.pi * k / pas), rayon * math.sin(2 * math.pi * k / pas), z) for z in (-2, hauteur) for k in range(pas)]
faces = [(k, pas + k, pas + (k + 1) % pas, (k + 1) % pas) for k in range(pas)]
fond = objet("horizon", verts, faces, matiere("horizon", (1, 1, 1), 1))
for p in fond.data.polygons:
    p.use_smooth = True
ecrire("horizon")

# Cône de chantier : 46 cm, semelle carrée.
neuf()
tours, pas = [(.150, .030), (.140, .040), (.030, .450), (.018, .460), (0, .460)], 28
verts = [(r * math.cos(2 * math.pi * k / pas), r * math.sin(2 * math.pi * k / pas), z) for r, z in tours for k in range(pas)]
faces = [(i * pas + k, i * pas + (k + 1) % pas, (i + 1) * pas + (k + 1) % pas, (i + 1) * pas + k) for i in range(len(tours) - 1) for k in range(pas)]
corps = objet("cone", verts, faces, matiere("cone", (.80, .085, .015), .55))
for p in corps.data.polygons:
    p.use_smooth = True
s = .19
objet("semelle", [(x, y, z) for z in (0, .030) for x, y in ((-s, -s), (s, -s), (s, s), (-s, s))],
      [(3, 2, 1, 0), (4, 5, 6, 7), (0, 1, 5, 4), (1, 2, 6, 5), (2, 3, 7, 6), (3, 0, 4, 7)], matiere("semelle", (.02, .02, .022), .7))
ecrire("cone")

# Bosses en cosinus : 0,80 × 0,11 m, celles de `se_vehicle::real::reference::BUMP`.
for nom, x0, x1 in (("dos_dane", -1.5, 1.5), ("bosse_droite", .25, 1.5)):
    neuf()
    rangs = 24
    verts = [(x, .8 * (k / rangs - .5), .055 * (1 - math.cos(2 * math.pi * k / rangs)) + .002) for x in (x0, x1) for k in range(rangs + 1)]
    faces = [(k, rangs + 1 + k, rangs + 2 + k, k + 1) for k in range(rangs)]
    o = objet(nom, verts, faces, matiere("obstacle", (.80, .36, .03), .6))
    for p in o.data.polygons:
        p.use_smooth = True
    for side, x in ((0, x0), (1, x1)):
        pts = [(x, .8 * (k / rangs - .5), z) for z in (0,) for k in range(rangs + 1)] + [verts[side * (rangs + 1) + k] for k in range(rangs + 1)]
        f = [(k, k + 1, rangs + 2 + k, rangs + 1 + k) for k in range(rangs)]
        objet(f"{nom}_{side}", pts, f if side else [q[::-1] for q in f], o.data.materials[0])
    ecrire(nom)
