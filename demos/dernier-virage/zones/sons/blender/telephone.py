"""Téléphone rouge à cadran, modelé par script. usage : python3 telephone.py SORTIE.glb
Origine au centre de la base, 24 cm de large ; le cadran regarde vers +Y dans Blender (−Z dans le moteur)."""
import math, sys
import bpy

bpy.ops.wm.read_factory_settings(use_empty=True)

def material(name, color, rough, metal=0.0):
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    b = m.node_tree.nodes["Principled BSDF"]
    b.inputs["Base Color"].default_value = (*color, 1)
    b.inputs["Roughness"].default_value = rough
    b.inputs["Metallic"].default_value = metal
    return m

RED = material("bakelite_rouge", (0.55, 0.02, 0.015), 0.22)
BLACK = material("noir", (0.015, 0.015, 0.018), 0.35)
IVORY = material("ivoire", (0.86, 0.80, 0.66), 0.4)
CHROME = material("chrome", (0.8, 0.8, 0.82), 0.12, 1.0)

def done(o, mat, bevel=0.0, seg=3, sub=0):
    o.data.materials.append(mat)
    if bevel:
        m = o.modifiers.new("b", "BEVEL"); m.width, m.segments, m.limit_method = bevel, seg, "ANGLE"
    if sub:
        m = o.modifiers.new("s", "SUBSURF"); m.levels = m.render_levels = sub
    for p in o.data.polygons: p.use_smooth = True
    return o

def mesh(name, verts, faces):
    d = bpy.data.meshes.new(name); d.from_pydata(verts, [], faces); d.update()
    o = bpy.data.objects.new(name, d); bpy.context.collection.objects.link(o); return o

def cyl(r, h, at, rot=(0, 0, 0), n=40):
    bpy.ops.mesh.primitive_cylinder_add(radius=r, depth=h, location=at, rotation=rot, vertices=n)
    return bpy.context.object

# Corps : tronc de pyramide dont la face avant est très inclinée.
base, top = [(-.12, -.10), (.12, -.10), (.12, .11), (-.12, .11)], [(-.075, -.065), (.075, -.065), (.075, .0), (-.075, .0)]
v = [(x, y, 0.012) for x, y in base] + [(x, y, 0.045) for x, y in base] + [(x, y, 0.125) for x, y in top]
f = [(3, 2, 1, 0)] + [(a + i, a + (i + 1) % 4, a + 4 + (i + 1) % 4, a + 4 + i) for a in (0, 4) for i in range(4)] + [(8, 9, 10, 11)]
done(mesh("corps", v, f), RED, 0.012, 5)
for x in (-.09, .09):
    for y in (-.075, .085):
        done(cyl(0.012, 0.014, (x, y, 0.007), n=20), BLACK)
# Cadran, posé sur la face inclinée.
slope = math.atan2(0.08, 0.11)
n = (0, math.sin(slope), math.cos(slope))
u = (0, math.cos(slope), -math.sin(slope))
c = (0, 0.058, 0.087)
def on(a, b, h): return (c[0] + a, c[1] + u[1] * b + n[1] * h, c[2] + u[2] * b + n[2] * h)
rot = (-slope, 0, 0)
done(cyl(0.058, 0.008, on(0, 0, 0.002), rot, 64), IVORY, 0.002)
done(cyl(0.052, 0.006, on(0, 0, 0.008), rot, 64), CHROME, 0.0015)
done(cyl(0.021, 0.006, on(0, 0, 0.012), rot, 48), IVORY, 0.001)
for i in range(10):
    a = math.radians(-20 + i * 31)
    done(cyl(0.0068, 0.004, on(0.037 * math.cos(a), 0.037 * math.sin(a), 0.0105), rot, 20), BLACK)
# Fourche et combiné.
for x in (-.055, .055):
    bpy.ops.mesh.primitive_cube_add(size=1, location=(x, -.034, 0.135)); o = bpy.context.object
    o.scale = (0.018, 0.05, 0.03); bpy.ops.object.transform_apply(scale=True); done(o, CHROME, 0.004)
bpy.ops.curve.primitive_bezier_curve_add(); o = bpy.context.object
s = o.data.splines[0]; s.bezier_points.add(1)
for p, (co, h) in zip(s.bezier_points, [((-.10, -.034, .158), .03), ((0, -.034, .183), .05), ((.10, -.034, .158), .03)]):
    p.co = co; p.handle_left = (co[0] - h, co[1], co[2] - (0.008 if co[0] < 0 else -0.008 if co[0] > 0 else 0)); p.handle_right = (co[0] + h, co[1], co[2] + (0.008 if co[0] < 0 else -0.008 if co[0] > 0 else 0))
o.data.bevel_depth, o.data.bevel_resolution, o.data.resolution_u, o.data.use_fill_caps = 0.014, 6, 12, True
bpy.ops.object.convert(target="MESH"); done(bpy.context.object, RED)
for x in (-.105, .105):
    done(cyl(0.031, 0.034, (x, -.034, 0.146), n=40), RED, 0.009, 4)
    done(cyl(0.024, 0.006, (x, -.034, 0.128), n=32), BLACK, 0.002)
bpy.ops.export_scene.gltf(filepath=sys.argv[1], export_format="GLB", export_yup=True, export_apply=True)
