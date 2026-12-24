"""Outils communs aux décors : matières Blender, formes, collisions, export et contrôle.

Repère de travail : celui de Blender (Z en haut, avant = +Y, mètres). L'export convertit vers le
moteur (Y en haut, avant = −Z). Origine d'un modèle : au sol, au centre de sa base.

Un modèle se décrit ainsi, dans `modeles/<famille>.py` :

    from commun import *

    @modele("banc", "Banc en bois du parking")
    def banc(m):
        bois = m.matiere("bois_gris")
        m.boite((0, 0, 0.44), (1.6, 0.4, 0.05), bois, biseau=0.006)
        m.choc_boite((0, 0, 0.24), (1.6, 0.4, 0.47))

Puis : /tmp/bpyenv/bin/python decors/fabriquer.py banc
"""

import json
import math
import pathlib
import random
import struct
import sys
import tempfile

import bpy  # avant bmesh et mathutils, que le module bpy apporte
import bmesh
import numpy as np
from mathutils import Matrix, Vector
from mathutils.bvhtree import BVHTree
from mathutils.geometry import convex_hull_2d  # noqa: F401  (utile aux familles)

sys.path.insert(0, str(pathlib.Path(__file__).parent))
import matieres  # noqa: E402

DECORS = pathlib.Path(__file__).resolve().parents[1]
SORTIE = DECORS.parent / "assets/models/decors"
FICHES = DECORS / "fiches"
MODELES = {}
TAU = math.tau


def modele(nom, description, **options):
    """Déclare un modèle. Options :
    - `tolerance` : écart admis (m) entre collision et image, 0,06 par défaut ;
    - `hauteur_joueur` : on vérifie qu'on ne traverse rien sous cette hauteur (2 m) ;
    - `plein` : objet plein (tronc) ; ce que la collision cache À L'INTÉRIEUR ne compte pas ;
    - `lisser` : angle (degrés) sous lequel une arête est lissée, 35 par défaut."""
    def deco(f):
        if nom in MODELES:
            raise SystemExit(f"modèle « {nom} » déclaré deux fois")
        MODELES[nom] = (f, description, options)
        return f
    return deco


def moteur(p):
    """Point de Blender vers le moteur."""
    return [round(float(p[0]), 4), round(float(p[2]), 4), round(-float(p[1]), 4)]


class Matiere:
    """Matière du modèle ; `echelle` agrandit le carreau (2 = motif deux fois plus grand)."""

    def __init__(self, mat, metres, traversable):
        self.mat, self.metres, self.traversable = mat, metres, traversable


class Modele:
    def __init__(self, nom, description, options):
        self.nom, self.description, self.options = nom, description, options
        self.objets, self.matieres, self.chocs = [], {}, []
        self.lumieres, self.points, self.choc_maille = [], {}, None
        self.hasard = random.Random(nom)
        self.dossier = tempfile.mkdtemp(prefix="decor_")

    # --- Matières ---
    def matiere(self, nom, teinte=None, echelle=1.0, rugosite=None, metal=None, emission=None,
                opacite=1.0, taille=None, traversable=False, decoupe=None):
        """Matière texturée de `matieres.py`. `teinte` : couleur RGB linéaire multipliée.
        `emission` : RGB linéaire. `opacite` < 1 : vitre. `traversable` : pas de collision
        attendue (feuillage, câble, marquage) ; le contrôle l'ignore. Matière à transparence
        (`matieres.py`, quatrième carte) : fondue sur ce qui est derrière, ou découpée net au seuil
        `decoupe` (0 à 1), à préférer pour le feuillage."""
        cle = (nom, teinte, echelle, rugosite, metal, emission, opacite, taille, traversable, decoupe)
        if cle in self.matieres:
            return self.matieres[cle]
        c = matieres.cartes(nom, taille)
        mat = bpy.data.materials.new(f"{nom}_{len(self.matieres)}")
        mat.use_nodes = True
        nt = mat.node_tree
        bsdf = nt.nodes["Principled BSDF"]
        rug = c["rugosite"] if rugosite is None else rugosite
        met = c["metal"] if metal is None else metal
        mat["facteurs"] = json.dumps({
            "couleur": [*(teinte or (1, 1, 1)), opacite], "rugosite": rug, "metal": met,
            "emission": emission and [min(v, 1.0) for v in emission],
            "alpha": ("MASK" if decoupe else "BLEND") if c["couleur"].shape[2] == 4 else None, "seuil": decoupe})

        def image(quoi, couleurs):
            chemin = f"{self.dossier}/{nom}_{taille or 0}_{quoi}.png"
            if not pathlib.Path(chemin).exists():
                from PIL import Image
                Image.fromarray(c[quoi]).save(chemin)
            noeud = nt.nodes.new("ShaderNodeTexImage")
            noeud.image = bpy.data.images.load(chemin, check_existing=True)
            noeud.image.colorspace_settings.name = couleurs
            return noeud

        def fois(source, facteur):
            n = nt.nodes.new("ShaderNodeMath")
            n.operation = "MULTIPLY"
            n.inputs[1].default_value = facteur
            nt.links.new(source, n.inputs[0])
            return n.outputs[0]

        img = image("couleur", "sRGB")
        col = img.outputs["Color"]
        if c["couleur"].shape[2] == 4:
            nt.links.new(img.outputs["Alpha"], bsdf.inputs["Alpha"])
        if teinte:
            mix = nt.nodes.new("ShaderNodeMix")
            mix.data_type, mix.blend_type = "RGBA", "MULTIPLY"
            mix.inputs[0].default_value = 1.0
            nt.links.new(col, mix.inputs[6])
            mix.inputs[7].default_value = (*teinte, 1)
            col = mix.outputs[2]
        nt.links.new(col, bsdf.inputs["Base Color"])
        sep = nt.nodes.new("ShaderNodeSeparateColor")
        nt.links.new(image("orm", "Non-Color").outputs["Color"], sep.inputs[0])
        nt.links.new(fois(sep.outputs["Green"], rug), bsdf.inputs["Roughness"])
        nt.links.new(fois(sep.outputs["Blue"], met), bsdf.inputs["Metallic"])
        relief = nt.nodes.new("ShaderNodeNormalMap")
        nt.links.new(image("normale", "Non-Color").outputs["Color"], relief.inputs["Color"])
        nt.links.new(relief.outputs[0], bsdf.inputs["Normal"])
        if emission:
            bsdf.inputs["Emission Color"].default_value = (*emission, 1)
            bsdf.inputs["Emission Strength"].default_value = 1.0
        if opacite < 1:
            bsdf.inputs["Alpha"].default_value = opacite
        m = Matiere(mat, c["metres"] * echelle, traversable)
        self.matieres[cle] = m
        return m

    # --- Formes : chacune renvoie l'objet Blender ---
    def maille(self, sommets, faces, mat, uv="boite", lisse=True, nom="maille", uvs=None):
        """Maillage libre. `uvs` : une UV par sommet, en MÈTRES ; sinon projection en boîte."""
        me = bpy.data.meshes.new(nom)
        me.from_pydata([tuple(p) for p in sommets], [], [tuple(f) for f in faces])
        me.update()
        if uvs is not None:
            couche = me.uv_layers.new(name="UVMap")
            for boucle in me.loops:
                u, v = uvs[boucle.vertex_index]
                couche.data[boucle.index].uv = (u / mat.metres, v / mat.metres)
        return self.ajoute(me, mat, uv=None if uvs is not None else uv, lisse=lisse)

    def ajoute(self, me, mat, uv="boite", lisse=True):
        o = bpy.data.objects.new(me.name, me)
        bpy.context.scene.collection.objects.link(o)
        me.materials.clear()
        me.materials.append(mat.mat)
        if uv:
            uv_boite(me, mat.metres, uv)
        o["traversable"], o["lisse"] = mat.traversable, lisse
        self.objets.append(o)
        return o

    def teinter(self, objet, f):
        """Couleur de sommets, qui multiplie la matière : `f(x, y, z)` donne (r, v, b) linéaire,
        de 0 à 1, ou (r, v, b, a) pour fondre un bord avec une matière à transparence."""
        me = objet.data
        c = me.color_attributes.get("Couleur") or me.color_attributes.new("Couleur", "FLOAT_COLOR", "POINT")
        me.color_attributes.active_color = c
        for v in me.vertices:
            q = tuple(f(*v.co))
            c.data[v.index].color = q if len(q) == 4 else (*q, 1.0)
        return objet

    def boite(self, centre, taille, mat, biseau=0.0, rot=(0, 0, 0), uv="boite", segments=1):
        """`rot` en degrés (X, Y, Z). `uv` : « boite », ou « x »/« y »/« z » pour coucher le fil
        du bois (u) le long de cet axe de l'objet avant rotation."""
        bm = bmesh.new()
        bmesh.ops.create_cube(bm, size=1)
        bmesh.ops.scale(bm, vec=taille, verts=bm.verts)
        if biseau:
            bmesh.ops.bevel(bm, geom=list(bm.edges), offset=min(biseau, min(taille) * 0.45),
                            segments=segments, affect="EDGES", profile=0.5)
        return self._bm(bm, centre, rot, mat, uv)

    def cylindre(self, centre, rayon, hauteur, mat, cotes=16, haut=None, rot=(0, 0, 0), biseau=0.0,
                 uv="tour"):
        """Cylindre d'axe Z avant rotation ; `haut` : rayon du sommet (cône tronqué)."""
        bm = bmesh.new()
        haut = rayon if haut is None else haut
        bmesh.ops.create_cone(bm, cap_ends=True, segments=cotes, radius1=rayon, radius2=max(haut, 1e-4),
                              depth=hauteur)
        if biseau:
            bords = [e for e in bm.edges if abs(e.verts[0].co.z - e.verts[1].co.z) < 1e-6]
            bmesh.ops.bevel(bm, geom=bords, offset=biseau, segments=1, affect="EDGES")
        return self._bm(bm, centre, rot, mat, uv)

    def _bm(self, bm, centre, rot, mat, uv):
        me = bpy.data.meshes.new("forme")
        bm.normal_update()
        bm.to_mesh(me)
        bm.free()
        o = self.ajoute(me, mat, uv)
        me.transform(Matrix.Translation(centre) @ rotation(rot))
        return o

    def poutre(self, a, b, largeur, epaisseur, mat, biseau=0.004, roulis=0.0):
        """Pièce droite de `a` à `b`, fil dans la longueur. `largeur` à l'horizontale."""
        a, b = Vector(a), Vector(b)
        o = self.boite((0, 0, 0), (largeur, (b - a).length, epaisseur), mat, biseau, uv="y")
        o.data.transform(Matrix.Translation((a + b) / 2) @ vers(b - a) @ Matrix.Rotation(math.radians(roulis), 4, "Y"))
        return o

    def tube(self, chemin, rayon, mat, cotes=10, ferme=False, bouts=True):
        """Tube le long d'une suite de points ; `rayon` : nombre ou un par point."""
        pts = [Vector(p) for p in chemin]
        rayons = rayon if isinstance(rayon, (list, tuple)) else [rayon] * len(pts)
        profils = []
        n, long = len(pts), 0.0
        cadre = None
        for i, p in enumerate(pts):
            av = pts[(i + 1) % n] if ferme or i < n - 1 else p
            ar = pts[i - 1] if ferme or i else p
            d = (av - ar).normalized()
            if cadre is None:
                x = d.cross(Vector((0, 0, 1)) if abs(d.z) < 0.9 else Vector((1, 0, 0))).normalized()
            else:
                x = (cadre - d * cadre.dot(d)).normalized()
            cadre, y = x, d.cross(x)
            if i:
                long += (p - pts[i - 1]).length
            profils.append([(p + (x * math.cos(TAU * k / cotes) + y * math.sin(TAU * k / cotes)) * rayons[i],
                             (TAU * k / cotes * rayons[i], long)) for k in range(cotes + 1)])
        return self.nappe(profils, mat, ferme_v=ferme, bouts=bouts and not ferme)

    def nappe(self, rangs, mat, ferme_v=False, bouts=False, lisse=True):
        """Surface tendue sur une grille : `rangs[i][j] = (point, (u, v) en mètres)`.
        Sert aux routes, glissières, falaises : UV continues, sommets partagés."""
        larg = len(rangs[0])
        sommets = [p for r in rangs for p, _ in r]
        uvs = [t for r in rangs for _, t in r]
        faces = []
        for i in range(len(rangs) - (0 if ferme_v else 1)):
            a, b = i * larg, ((i + 1) % len(rangs)) * larg
            faces += [(a + j, a + j + 1, b + j + 1, b + j) for j in range(larg - 1)]
        if bouts:
            faces += [tuple(reversed(range(larg - 1))), tuple(range((len(rangs) - 1) * larg, len(rangs) * larg - 1))]
        return self.maille(sommets, faces, mat, uvs=uvs, lisse=lisse)

    def extrude(self, contour, hauteur, mat, plan="xy", centre=(0, 0, 0), rot=(0, 0, 0)):
        """Prisme : contour 2D (sens direct) extrudé de `hauteur`. `plan` : « xy » extrude vers +Z,
        « xz » vers −Y, « yz » vers +X (contour = pignon, profil de poutrelle…)."""
        bm = bmesh.new()
        bas = [bm.verts.new((x, y, 0)) for x, y in contour]
        f = bm.faces.new(bas)
        g = bmesh.ops.extrude_face_region(bm, geom=[f])
        bmesh.ops.translate(bm, vec=(0, 0, hauteur), verts=[v for v in g["geom"] if isinstance(v, bmesh.types.BMVert)])
        bmesh.ops.triangulate(bm, faces=[f for f in bm.faces if len(f.verts) > 4])
        base = {"xy": Matrix(), "xz": Matrix.Rotation(math.pi / 2, 4, "X"),
                "yz": Matrix(((0, 0, 1, 0), (1, 0, 0, 0), (0, 1, 0, 0), (0, 0, 0, 1)))}[plan]
        bmesh.ops.transform(bm, matrix=base, verts=bm.verts)
        bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
        return self._bm(bm, centre, rot, mat, "boite")

    # --- Collisions : formes simples, posées SUR ce qu'on voit ---
    def choc_boite(self, centre, taille, rot=(0, 0, 0)):
        if tuple(rot) == (0, 0, 0):
            c = moteur(centre)
            self.chocs.append(({"box": {"half_extents": [round(taille[0] / 2, 4), round(taille[2] / 2, 4), round(taille[1] / 2, 4)]}},
                               c, _coins(centre, taille, rot)))
        else:
            self.choc_convexe(_coins(centre, taille, rot))

    def choc_poutre(self, a, b, largeur, epaisseur):
        a, b = Vector(a), Vector(b)
        m = Matrix.Translation((a + b) / 2) @ vers(b - a)
        self.choc_convexe([m @ p for p in _coins((0, 0, 0), (largeur, (b - a).length, epaisseur), (0, 0, 0))])

    def choc_cylindre(self, centre, rayon, hauteur):
        """Cylindre vertical ; pour un cylindre couché, `choc_convexe`."""
        pts = [Vector(centre) + Vector((rayon * math.cos(TAU * k / 24), rayon * math.sin(TAU * k / 24), s * hauteur / 2))
               for k in range(24) for s in (-1, 1)]
        self.chocs.append(({"cylinder": {"half_height": round(hauteur / 2, 4), "radius": round(rayon, 4)}}, moteur(centre), pts))

    def choc_convexe(self, points):
        """Enveloppe convexe de points (256 au plus)."""
        pts = _enveloppe(points)
        if len(pts) > 256:
            raise SystemExit(f"{self.nom} : {len(pts)} points convexes, 256 au plus")
        self.chocs.append(({"convex": {"points": [moteur(p) for p in pts]}}, [0, 0, 0], pts))

    def choc_objet(self, objet, points=48):
        """Enveloppe convexe d'un objet déjà créé, simplifiée à environ `points` sommets."""
        self.choc_convexe(_simplifie(_enveloppe([objet.matrix_world @ v.co for v in objet.data.vertices]), points))

    def choc_triangles(self, objets, garder=1.0):
        """Triangles exacts (décor fixe seulement) d'un ou de plusieurs objets, réduits à la part
        `garder`. Remplace les formes simples : à réserver aux falaises, routes et tunnels."""
        bm = bmesh.new()
        for o in objets if isinstance(objets, (list, tuple)) else [objets]:
            bm.from_mesh(o.data)
        bmesh.ops.remove_doubles(bm, verts=bm.verts, dist=0.001)
        me = bpy.data.meshes.new("choc")
        bm.to_mesh(me)
        bm.free()
        if garder < 1:
            o = bpy.data.objects.new("choc", me)
            bpy.context.scene.collection.objects.link(o)
            d = o.modifiers.new("d", "DECIMATE")
            d.ratio = garder
            me = bpy.data.meshes.new_from_object(o.evaluated_get(bpy.context.evaluated_depsgraph_get()))
            bpy.data.objects.remove(o)
        me.calc_loop_triangles()
        self.choc_maille = ([v.co.copy() for v in me.vertices], [tuple(t.vertices) for t in me.loop_triangles])

    # --- Repères pour l'assemblage ---
    def lumiere(self, nom, position, **reglages):
        """Lampe à poser par le MCP : position du modèle et réglages libres (portée, couleur…)."""
        self.lumieres.append({"nom": nom, "position": moteur(position), **reglages})

    def point(self, nom, position):
        """Point d'accroche (porte, siège, tuyau de pompe)."""
        self.points[nom] = moteur(position)

    # --- Sortie ---
    def collider(self):
        if self.choc_maille:
            s, t = self.choc_maille
            return {"shape": {"mesh": {"vertices": [moteur(p) for p in s], "triangles": [list(x) for x in t]}}, "friction": 0.8}
        if not self.chocs:
            return None
        if len(self.chocs) == 1:
            forme, centre, _ = self.chocs[0]
            return {"shape": forme, "offset": centre, "friction": 0.7}
        return {"shape": {"compound": {"parts": [{"shape": f, "offset": c} for f, c, _ in self.chocs]}}, "friction": 0.7}

    def controle(self):
        """Compare collision et image. `vide` : de combien la collision dépasse de ce qu'on voit
        (chocs dans le vide) ; `traverse` : profondeur visible sans collision, à hauteur d'homme."""
        som, tri = [], []
        solides = []
        for o in self.objets:
            o.data.calc_loop_triangles()
            base = len(som)
            som += [v.co.copy() for v in o.data.vertices]
            t = [tuple(base + i for i in x.vertices) for x in o.data.loop_triangles]
            tri += t
            if not o["traversable"]:
                solides += t
        bilan = {"vide_max": 0.0, "vide_ou": None, "traverse_max": 0.0, "traverse_ou": None}
        if not self.chocs and not self.choc_maille:
            return bilan
        vu = BVHTree.FromPolygons(som, solides or tri)
        r = random.Random(3)
        formes = [self.choc_maille] if self.choc_maille else [_coque(p) for _, _, p in self.chocs]
        plans = [] if self.choc_maille else [_plans(*f) for f in formes]
        for i, (s, t) in enumerate(formes):
            for p in _semis(s, t, r, 4000 if self.choc_maille else 500):
                if p.z < 0.03 or any(j != i and _dedans(q, p, 0.002) for j, q in enumerate(plans)):
                    continue
                d = vu.find_nearest(p)[3]
                if self.options.get("plein") and all(vu.ray_cast(p, Vector(a))[0] for a in ((1, 0, 0), (-1, 0, 0), (0, 1, 0), (0, -1, 0))):
                    continue
                if d > bilan["vide_max"]:
                    bilan["vide_max"], bilan["vide_ou"] = d, [round(v, 2) for v in p]
        haut = self.options.get("hauteur_joueur", 2.0)
        arbres = [BVHTree.FromPolygons(s, t) for s, t in formes]
        for p in _semis(som, solides, r, 5000):
            if not 0.15 < p.z < haut or any(_dedans(q, p, 0.0) for q in plans):
                continue
            d = min(a.find_nearest(p)[3] for a in arbres)
            if d > bilan["traverse_max"]:
                bilan["traverse_max"], bilan["traverse_ou"] = d, [round(v, 2) for v in p]
        bilan["vide_max"], bilan["traverse_max"] = round(bilan["vide_max"], 3), round(bilan["traverse_max"], 3)
        return bilan

    def exporte(self):
        for o in self.objets:
            me = o.data
            if o.get("normales"):  # normales déjà posées par la famille (feuillage)
                continue
            if o["lisse"]:
                me.shade_smooth()
                me.set_sharp_from_angle(angle=math.radians(self.options.get("lisser", 35)))
            else:
                me.shade_flat()
        bilan = self.controle()
        teintes = any("Couleur" in o.data.color_attributes for o in self.objets)
        for o in self.objets if teintes else []:   # sans couleur, la réunion les rendrait noirs
            if "Couleur" not in o.data.color_attributes:
                self.teinter(o, lambda *_: (1, 1, 1))
        for o in bpy.context.scene.objects:
            o.select_set(o in self.objets)
        bpy.context.view_layer.objects.active = self.objets[0]
        if len(self.objets) > 1:
            bpy.ops.object.join()
        o = bpy.context.view_layer.objects.active
        o.name = o.data.name = self.nom
        self.objets = [o]
        o.data.calc_loop_triangles()
        SORTIE.mkdir(parents=True, exist_ok=True)
        fichier = SORTIE / f"{self.nom}.glb"
        bpy.ops.export_scene.gltf(filepath=str(fichier), export_format="GLB", use_selection=True, export_yup=True,
                                  export_apply=True, export_animations=False, export_materials="EXPORT",
                                  export_vertex_color="ACTIVE" if teintes else "NONE",
                                  export_image_format="AUTO", export_tangents=False, export_extras=False)
        _facteurs(fichier, {m.mat.name: json.loads(m.mat["facteurs"]) for m in self.matieres.values()})
        pts = np.array([v.co for v in o.data.vertices])
        bas, haut = pts.min(0), pts.max(0)
        fiche = {
            "modele": f"models/decors/{self.nom}.glb", "description": self.description,
            "taille": [round(float(v), 3) for v in (haut - bas)[[0, 2, 1]]],
            "bas": moteur((bas[0], haut[1], bas[2])), "haut": moteur((haut[0], bas[1], haut[2])),
            "triangles": len(o.data.loop_triangles), "matieres": len([s for s in o.data.materials]),
            "ko": fichier.stat().st_size // 1024, "controle": bilan,
            "lumieres": self.lumieres, "points": self.points, "collider": self.collider(),
        }
        FICHES.mkdir(exist_ok=True)
        (FICHES / f"{self.nom}.json").write_text(_ecrit(fiche), encoding="utf8")
        return fiche


# --- Calculs ---
def rotation(rot):
    return (Matrix.Rotation(math.radians(rot[2]), 4, "Z") @ Matrix.Rotation(math.radians(rot[1]), 4, "Y")
            @ Matrix.Rotation(math.radians(rot[0]), 4, "X"))


def vers(direction):
    """Rotation qui couche l'axe +Y sur `direction`, en gardant X à l'horizontale."""
    d = Vector(direction).normalized()
    x = d.cross(Vector((0, 0, 1)))
    x = x.normalized() if x.length > 1e-5 else Vector((1, 0, 0))
    return Matrix((x, d, x.cross(d))).transposed().to_4x4()


def uv_boite(me, metres, mode="boite"):
    """UV en mètres selon la face dominante. « boite » : u horizontal, v vers le haut (vers le nord
    sur le dessus). « x », « y », « z » : u le long de cet axe. « tour » : autour de l'axe Z."""
    couche = me.uv_layers.get("UVMap") or me.uv_layers.new(name="UVMap")
    axe = {"x": 0, "y": 1, "z": 2}.get(mode)
    for f in me.polygons:
        n = f.normal
        k = max(range(3), key=lambda i: abs(n[i]))
        tour = mode == "tour" and k != 2
        centre = math.atan2(f.center.y, f.center.x)
        for b in f.loop_indices:
            p = me.vertices[me.loops[b].vertex_index].co
            if tour:
                a = math.atan2(p.y, p.x)
                a += TAU * round((centre - a) / TAU)
                u, v = a * max(math.hypot(f.center.x, f.center.y), 1e-3), p.z
            elif axe is not None:
                autres = [i for i in range(3) if i != axe]
                v = p[autres[0]] if autres[0] != k else p[autres[1]]
                u = p[axe] if axe != k else p[autres[1]]
            else:
                u, v = {0: (p.y, p.z), 1: (p.x, p.z), 2: (p.x, p.y)}[k]
            couche.data[b].uv = (u / metres, v / metres)


def _coins(centre, taille, rot):
    m = Matrix.Translation(centre) @ rotation(rot)
    return [m @ Vector((x * taille[0] / 2, y * taille[1] / 2, z * taille[2] / 2)) for x in (-1, 1) for y in (-1, 1) for z in (-1, 1)]


def _bm_coque(points):
    bm = bmesh.new()
    for p in points:
        bm.verts.new(p)
    bmesh.ops.remove_doubles(bm, verts=bm.verts, dist=1e-4)
    g = bmesh.ops.convex_hull(bm, input=bm.verts)
    libres = [v for v in bm.verts if not v.link_faces]
    bmesh.ops.delete(bm, geom=libres, context="VERTS")
    del g
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    return bm


def _enveloppe(points):
    bm = _bm_coque(points)
    pts = [v.co.copy() for v in bm.verts]
    bm.free()
    return pts


def _simplifie(points, voulu):
    """Garde les points extrêmes dans `voulu` directions régulières."""
    if len(points) <= voulu:
        return points
    a = np.array(points)
    k = np.arange(voulu) + 0.5
    phi, theta = np.arccos(1 - 2 * k / voulu), np.pi * (1 + 5 ** 0.5) * k
    d = np.stack([np.cos(theta) * np.sin(phi), np.sin(theta) * np.sin(phi), np.cos(phi)], 1)
    return [points[i] for i in sorted(set((a @ d.T).argmax(0)))]


def _coque(points):
    bm = _bm_coque(points)
    bmesh.ops.triangulate(bm, faces=bm.faces)
    bm.verts.index_update()
    r = [v.co.copy() for v in bm.verts], [tuple(v.index for v in f.verts) for f in bm.faces]
    bm.free()
    return r


def _plans(sommets, triangles):
    c = sum(sommets, Vector()) / len(sommets)
    plans = []
    for t in triangles:
        a, b, d = (sommets[i] for i in t)
        n = (b - a).cross(d - a)
        if n.length > 1e-9:
            n.normalize()
            plans.append((n, a) if n.dot(c - a) <= 0 else (-n, a))
    return plans


def _dedans(plans, p, marge):
    return all(n.dot(p - a) < -marge + 1e-6 for n, a in plans)


def _semis(sommets, triangles, r, nombre):
    """Points au hasard sur une surface, en proportion des aires."""
    if not triangles:
        return []
    s, t = np.array(sommets), np.array(triangles)
    a, b, c = s[t[:, 0]], s[t[:, 1]], s[t[:, 2]]
    aire = np.linalg.norm(np.cross(b - a, c - a), axis=1)
    if aire.sum() <= 0:
        return []
    g = np.random.default_rng(r.randrange(1 << 30))
    i = g.choice(len(t), nombre, p=aire / aire.sum())
    u, v = np.sqrt(g.random(nombre))[:, None], g.random(nombre)[:, None]
    return [Vector(p) for p in a[i] * (1 - u) + b[i] * u * (1 - v) + c[i] * u * v]


def _facteurs(fichier, par_nom):
    """Écrit dans le .glb les facteurs de chaque matière. Le moteur qui ne lit pas encore les
    cartes prend ces valeurs seules ; celui qui les lit les multiplie."""
    d = fichier.read_bytes()
    long = struct.unpack_from("<I", d, 12)[0]
    g = json.loads(d[20:20 + long])
    for m in g.get("materials", []):
        f = par_nom[m["name"]]
        p = m.setdefault("pbrMetallicRoughness", {})
        p["baseColorFactor"], p["roughnessFactor"], p["metallicFactor"] = f["couleur"], f["rugosite"], f["metal"]
        if "metallicRoughnessTexture" in p:
            m["occlusionTexture"] = {"index": p["metallicRoughnessTexture"]["index"]}
        m.pop("extensions", None)
        m["doubleSided"] = True
        if f["emission"]:
            m["emissiveFactor"] = f["emission"]
        if f["alpha"] or f["couleur"][3] < 1:
            m["alphaMode"] = f["alpha"] or "BLEND"
        else:
            m.pop("alphaMode", None)
        m.pop("alphaCutoff", None)
        if f["alpha"] == "MASK":
            m["alphaCutoff"] = f["seuil"]
    g.pop("extensionsUsed", None)
    j = json.dumps(g, separators=(",", ":"), ensure_ascii=False).encode()
    j += b" " * (-len(j) % 4)
    reste = d[20 + long:]
    fichier.write_bytes(struct.pack("<4sIIII", b"glTF", 2, 20 + len(j) + len(reste), len(j), 0x4E4F534A) + j + reste)


def _ecrit(fiche):
    """JSON lisible : une clé par ligne, le collider compact."""
    lignes = [f"  {json.dumps(k)}: {json.dumps(v, ensure_ascii=False)}" for k, v in fiche.items()]
    return "{\n" + ",\n".join(lignes) + "\n}\n"


def fabrique(nom):
    f, description, options = MODELES[nom]
    bpy.ops.wm.read_factory_settings(use_empty=True)
    m = Modele(nom, description, options)
    f(m)
    return m, m.exporte()


def apercu(m, fichier, azimut=35, hauteur=18, taille=(960, 600), vue=None, zoom=1.0, echantillons=24, avec_sol=True):
    """Rendu de contrôle Cycles, posé sur un sol clair. `vue` = (œil, cible) en repère Blender."""
    s = bpy.context.scene
    pts = np.array([v.co for o in m.objets for v in o.data.vertices])
    centre, rayon = Vector((pts.min(0) + pts.max(0)) / 2), float(np.linalg.norm(pts.max(0) - pts.min(0))) / 2
    cam = bpy.data.objects.new("cam", bpy.data.cameras.new("cam"))
    s.collection.objects.link(cam)
    cam.data.angle = math.radians(38)
    cam.data.clip_end = 5000
    if vue:
        oeil, cible = Vector(vue[0]), Vector(vue[1])
    else:
        a, h = math.radians(azimut), math.radians(hauteur)
        cible = centre
        oeil = centre + Vector((math.sin(a) * math.cos(h), math.cos(a) * math.cos(h), math.sin(h))) * rayon * 3.1 / zoom
    cam.location = oeil
    cam.rotation_euler = (cible - oeil).to_track_quat("-Z", "Y").to_euler()
    s.camera = cam
    sol = bpy.data.meshes.new("sol")
    g = max(rayon * 40, 50)
    sol.from_pydata([(-g, -g, -.002), (g, -g, -.002), (g, g, -.002), (-g, g, -.002)], [], [(0, 1, 2, 3)])
    mat = bpy.data.materials.new("sol")
    mat.diffuse_color = (.3, .3, .3, 1)
    mat.use_nodes = True
    mat.node_tree.nodes["Principled BSDF"].inputs["Base Color"].default_value = (.25, .26, .24, 1)
    sol.materials.append(mat)
    if avec_sol:
        s.collection.objects.link(bpy.data.objects.new("sol", sol))
    soleil = bpy.data.objects.new("soleil", bpy.data.lights.new("soleil", "SUN"))
    soleil.data.energy, soleil.data.angle = 3.5, .01
    soleil.rotation_euler = (math.radians(48), 0, math.radians(azimut + 150))
    s.collection.objects.link(soleil)
    monde = bpy.data.worlds.new("ciel")
    monde.use_nodes = True
    monde.node_tree.nodes["Background"].inputs[0].default_value = (.5, .65, .9, 1)
    monde.node_tree.nodes["Background"].inputs[1].default_value = .7
    s.world = monde
    s.render.engine = "CYCLES"
    s.cycles.samples, s.cycles.use_denoising, s.cycles.max_bounces = echantillons, True, 4
    s.view_settings.view_transform = "AgX"
    s.render.resolution_x, s.render.resolution_y = taille
    s.render.filepath = str(fichier)
    bpy.ops.render.render(write_still=True)
