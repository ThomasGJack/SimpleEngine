"""Fabrique les personnages de Dernier Virage : une fiche de `distribution.py` → trois `.glb`.

    python3 fabriquer.py malo                 # python3.11 avec « pip install bpy »
    blender --background --python fabriquer.py -- malo ines
    python3 fabriquer.py                      # tous

Pour chacun : `<nom>_lod0.glb` (détaillé), `_lod1`, `_lod2`, dans `assets/models/personnages/`,
avec squelette, animations et textures (couleur, relief, occlusion-rugosité-métal). Même
fiche, même fichier : rien n'est aléatoire.
"""

import json
import struct
import sys
import time
from pathlib import Path

ICI = Path(__file__).resolve().parent
sys.path.insert(0, str(ICI))

import animations  # noqa: E402
import bpy  # noqa: E402
import corps  # noqa: E402
import numpy as np  # noqa: E402
import volumes as v  # noqa: E402
from distribution import PERSONNAGES  # noqa: E402
from mathutils import Matrix, Quaternion, Vector  # noqa: E402

SORTIE = ICI.parents[1] / "assets/models/personnages"
F = np.float32
TEXTURE = 2048
# Part de la texture : plus grande pour ce que l'on regarde de près.
NETTETE = {"tete": 1.9, "oeil": 2.6, "main": 1.35, "cheveux": 0.95, "barbe": 0.9, "chaussure": 1.0, "lunettes": 1.0, "col": 0.9, "dessous": 0.6, "capuche": 0.75}
# (part des triangles, côté de la texture) ; tout est calculé à `TEXTURE`, puis réduit.
NIVEAUX = [(1.0, 1024), (0.30, 512), (0.09, 256)]
# Rugosité maximale de chaque matière ; la texture la module.
RUGOSITE = {"peau": 0.65, "tissu": 0.95, "cuir": 0.62, "nylon": 0.55, "cheveux": 0.70, "oeil": 0.40, "verre": 0.30}
# Force des creux sombres ; entière, elle ternit le visage et le blanc des yeux.
OCCLUSION = {"peau": 0.6, "oeil": 0.4}


def objet(nom, sommets, faces):
    m = bpy.data.meshes.new(nom)
    m.from_pydata(sommets.tolist(), [], faces.tolist())
    m.update()
    o = bpy.data.objects.new(nom, m)
    bpy.context.scene.collection.objects.link(o)
    return o


def activer(objets):
    bpy.ops.object.select_all(action="DESELECT")
    for o in objets:
        o.select_set(True)
    bpy.context.view_layer.objects.active = objets[0]


def alleger(o, part):
    """Réduit le nombre de triangles, en gardant la forme."""
    m = o.modifiers.new("d", "DECIMATE")
    m.ratio = min(part, 1.0)
    m.use_collapse_triangulate = True
    activer([o])
    bpy.ops.object.modifier_apply(modifier=m.name)


def lire(o):
    """Sommets, triangles et UV par coin."""
    m = o.data
    m.calc_loop_triangles()
    s = np.empty(len(m.vertices) * 3, F)
    m.vertices.foreach_get("co", s)
    t = np.empty(len(m.loop_triangles) * 3, np.int32)
    m.loop_triangles.foreach_get("vertices", t)
    l = np.empty(len(m.loop_triangles) * 3, np.int32)
    m.loop_triangles.foreach_get("loops", l)
    uv = None
    if m.uv_layers:
        uv = np.empty(len(m.loops) * 2, F)
        m.uv_layers[0].uv.foreach_get("vector", uv)
        uv = uv.reshape(-1, 2)[l].reshape(-1, 3, 2)
    return s.reshape(-1, 3), t.reshape(-1, 3), uv


def panneaux(sommets, faces):
    """Découpe une surface en grands panneaux, un par direction du regard (±X, ±Y, ±Z), comme un
    patron de couture. Peu d'îlots : rien ne scintille quand la texture est vue de loin."""
    a, b, c = (sommets[faces[:, i]] for i in range(3))
    normale = np.cross(b - a, c - a)
    aire = np.linalg.norm(normale, axis=1) + 1e-12
    # Arêtes partagées par deux triangles.
    aretes = np.sort(np.concatenate([faces[:, [0, 1]], faces[:, [1, 2]], faces[:, [2, 0]]]), axis=1)
    qui = np.tile(np.arange(len(faces)), 3)
    ordre = np.lexsort((aretes[:, 1], aretes[:, 0]))
    pareil = (aretes[ordre[1:]] == aretes[ordre[:-1]]).all(axis=1)
    g, d = qui[ordre[:-1][pareil]], qui[ordre[1:][pareil]]
    lisse = normale.copy()
    for _ in range(12):
        somme = lisse.copy()
        for k in range(3):
            somme[:, k] += np.bincount(g, lisse[d, k], len(faces)) + np.bincount(d, lisse[g, k], len(faces))
        lisse = somme * 0.3
    # Les bouts (±Z) ne comptent que s'ils sont francs : une manche garde deux ou quatre panneaux.
    score = np.concatenate([lisse, -lisse], axis=1) * F([1, 1, 0.8, 1, 1, 0.8])
    cote = score.argmax(axis=1)
    for _ in range(40):
        # Composantes connexes : chaque triangle prend le plus petit numéro de ses voisins.
        ilot = np.arange(len(faces))
        uni = cote[g] == cote[d]
        gu, du = g[uni], d[uni]
        while True:
            bas = np.minimum(ilot[gu], ilot[du])
            suivant = ilot.copy()
            np.minimum.at(suivant, gu, bas)
            np.minimum.at(suivant, du, bas)
            suivant = suivant[suivant]
            if (suivant == ilot).all():
                break
            ilot = suivant
        surface = np.bincount(ilot, aire, len(faces))
        petit = surface[ilot] < 0.03 * aire.sum()
        # Un petit morceau prend la direction du voisin avec lequel il partage le plus d'arêtes.
        votes = np.zeros((len(faces), 6), F)
        for x, y in ((g, d), (d, g)):
            bord = petit[x] & (cote[x] != cote[y]) & (surface[ilot[y]] > surface[ilot[x]])
            np.add.at(votes, (ilot[x[bord]], cote[y[bord]]), 1)
        change = petit & (votes[ilot].sum(axis=1) > 0)
        if not change.any():
            break
        cote[change] = votes[ilot[change]].argmax(axis=1)
    axes = np.array([[1, 2], [0, 2], [0, 1]])[cote % 3]
    coins = sommets[faces]
    uv = np.take_along_axis(coins, np.repeat(axes[:, None, :], 3, axis=1), axis=2).copy()
    _, numero = np.unique(ilot, return_inverse=True)
    return uv, numero


def deplier(objets, pieces):
    """UV de toutes les pièces dans un seul carré, à l'échelle de `NETTETE`."""
    total = 0
    for o, piece in zip(objets, pieces):
        s, t, _ = lire(o)
        uv, ilot = panneaux(s, t)
        uv = uv * NETTETE.get(piece.nom, 0.8)
        # Écartés : deux panneaux voisins ne sont pas pris pour un seul.
        uv[..., 0] += (total + ilot)[:, None] * 5.0
        total += ilot.max() + 1
        couche = o.data.uv_layers.new(name="uv").uv
        boucles = np.empty(len(t) * 3, np.int32)
        o.data.loop_triangles.foreach_get("loops", boucles)
        tout = np.empty((len(couche), 2), F)
        tout[boucles] = uv.reshape(-1, 2)
        couche.foreach_set("vector", tout.ravel())
    print(f"    {total} panneaux")
    activer(objets)
    bpy.ops.object.mode_set(mode="EDIT")
    bpy.ops.mesh.select_all(action="SELECT")
    bpy.ops.uv.select_all(action="SELECT")
    bpy.ops.uv.pack_islands(margin=8 / TEXTURE, margin_method="FRACTION", rotate=True)
    bpy.ops.object.mode_set(mode="OBJECT")


def peindre(objets, pieces, taille):
    """Calcule les trois textures : chaque texel est placé en 3D, puis peint par sa pièce."""
    couleur = np.zeros((taille, taille, 3), F)
    relief = np.tile(F([0.5, 0.5, 1.0]), (taille, taille, 1))
    orm = np.tile(F([1, 1, 0]), (taille, taille, 1))
    couvert = np.zeros((taille, taille), bool)

    def tout(p):
        d = np.full(len(p), 1.0, F)
        for q in pieces:
            bas, haut = np.asarray(q.boite[0]) - 0.08, np.asarray(q.boite[1]) + 0.08
            for miroir in (1, -1) if q.miroir else (1,):
                r = p * F([miroir, 1, 1])
                ici = ((r > bas) & (r < haut)).all(axis=1)
                if ici.any():
                    d[ici] = np.minimum(d[ici], q.forme(r[ici]))
        return d

    for o, piece in zip(objets, pieces):
        s, t, uv = lire(o)
        n = v.gradient(piece.forme, s)
        ombres = v.ombre_douce(tout, s, n)
        lignes, colonnes, tri, w = v.texels(uv.reshape(-1, 2), np.arange(len(t) * 3).reshape(-1, 3), taille)
        w = w.astype(F)
        for i in range(0, len(tri), 300_000):
            tranche = slice(i, i + 300_000)
            k, ww = tri[tranche], np.clip(w[tranche], 0, 1)
            ww /= ww.sum(axis=1, keepdims=True)
            coins = s[t[k]]
            p = np.einsum("ij,ijk->ik", ww, coins)
            base = np.einsum("ij,ijk->ik", ww, n[t[k]])
            base /= np.linalg.norm(base, axis=1, keepdims=True)
            # Sur la vraie surface, avec sa vraie normale : le détail perdu par l'allègement.
            p = p - base * np.clip(piece.forme(p), -0.004, 0.004)[:, None]
            fin = v.gradient(piece.forme, p, 0.0012)
            c, rug, metal, h = piece.peinture(p, fin)
            # Relief peint (coutures, trame) : pente de la hauteur le long de la surface.
            e = F(0.0007)
            pente = np.zeros_like(p)
            for a in range(3):
                d = np.zeros(3, F)
                d[a] = e
                pente[:, a] = (piece.peinture(p + d, fin)[3] - h) / e
            pente -= fin * (pente * fin).sum(axis=1)[:, None]
            fin = fin - np.clip(pente, -0.7, 0.7)
            fin /= np.linalg.norm(fin, axis=1, keepdims=True)
            # Repère de la texture, d'après les UV du triangle.
            a, b = coins[:, 1] - coins[:, 0], coins[:, 2] - coins[:, 0]
            u = uv[k]
            du, dv = u[:, 1] - u[:, 0], u[:, 2] - u[:, 0]
            det = du[:, 0] * dv[:, 1] - dv[:, 0] * du[:, 1]
            tan = (a * dv[:, 1:2] - b * du[:, 1:2]) * np.sign(det)[:, None]
            tan -= base * (tan * base).sum(axis=1)[:, None]
            tan /= np.linalg.norm(tan, axis=1, keepdims=True) + 1e-12
            bit = np.cross(base, tan) * np.sign(det)[:, None]
            tn = np.stack([(fin * tan).sum(1), (fin * bit).sum(1), np.maximum((fin * base).sum(1), 0.05)], 1)
            tn /= np.linalg.norm(tn, axis=1, keepdims=True)
            ombre = (ww * ombres[t[k]]).sum(axis=1)
            y, x = lignes[tranche], colonnes[tranche]
            # Un peu d'ombre dans la couleur : les plis se lisent aussi sans carte d'occlusion.
            couleur[y, x] = c * (0.62 + 0.38 * ombre)[:, None]
            relief[y, x] = tn * 0.5 + 0.5
            orm[y, x] = np.stack([ombre, np.clip(rug / RUGOSITE[piece.matiere], 0, 1), metal], 1)
            couvert[y, x] = True
    print(f"    texture couverte à {couvert.mean():.0%}")
    return [v.deborder(i, couvert) for i in (couleur, relief, orm)]


def png(image, taille):
    """Octets PNG d'une image (origine en bas, comme les UV de Blender), réduite à `taille`."""
    pas = image.shape[0] // taille
    if pas > 1:
        image = image.reshape(taille, pas, taille, pas, 3).mean(axis=(1, 3))
    b = bpy.data.images.new("t", taille, taille, alpha=False)
    b.colorspace_settings.name = "Non-Color"
    pixels = np.ones((taille, taille, 4), F)
    pixels[..., :3] = np.round(np.clip(image, 0, 1) * 255) / 255
    b.pixels.foreach_set(pixels.ravel())
    chemin = Path(bpy.app.tempdir) / "t.png"
    b.filepath_raw, b.file_format = str(chemin), "PNG"
    b.save()
    bpy.data.images.remove(b)
    return chemin.read_bytes()


def squelette(echelle):
    donnees = bpy.data.armatures.new("squelette")
    rig = bpy.data.objects.new("personnage", donnees)
    bpy.context.scene.collection.objects.link(rig)
    activer([rig])
    bpy.ops.object.mode_set(mode="EDIT")
    for nom, (tete, queue, parent) in animations.os_du_squelette().items():
        b = donnees.edit_bones.new(nom)
        b.head, b.tail, b.roll = Vector(tete) * echelle, Vector(queue) * echelle, 0.0
        if parent:
            b.parent = donnees.edit_bones[parent]
    bpy.ops.object.mode_set(mode="OBJECT")
    return rig


def animer(rig, echelle):
    """Écrit chaque clip d'`animations` : une piste NLA par clip."""
    repos = {b.name: b.matrix_local.copy() for b in rig.data.bones}
    parents = {b.name: b.parent.name if b.parent else None for b in rig.data.bones}
    rig.animation_data_create()
    for nom, (duree, f) in animations.clips().items():
        images = round(duree * animations.IPS)
        cles = {b: [] for b in repos}
        for i in range(images + 1):
            t = duree * i / images
            poses = {
                b: Matrix.Translation(Vector(p) * echelle) @ Matrix(r.tolist()).to_4x4() @ repos[b].to_3x3().to_4x4()
                for b, (r, p) in animations.poser(f(t)).items()
            }
            for b, m in poses.items():
                pere = parents[b]
                if pere:
                    m = (repos[pere].inverted() @ repos[b]).inverted() @ poses[pere].inverted() @ m
                else:
                    m = repos[b].inverted() @ m
                lieu, tour, _ = m.decompose()
                if cles[b] and Quaternion(cles[b][-1][3:]).dot(tour) < 0:
                    tour.negate()
                cles[b].append((*lieu, *tour))
        action = bpy.data.actions.new(nom)
        rig.animation_data.action = action
        for b, valeurs in cles.items():
            os = rig.pose.bones[b]
            os.rotation_mode = "QUATERNION"
            valeurs = np.asarray(valeurs)
            chemins = [(f'pose.bones["{b}"].rotation_quaternion', valeurs[:, 3:])]
            if parents[b] is None:
                chemins.append((f'pose.bones["{b}"].location', valeurs[:, :3]))
            for chemin, tableau in chemins:
                for axe in range(tableau.shape[1]):
                    c = action.fcurve_ensure_for_datablock(rig, chemin, index=axe)
                    c.keyframe_points.add(images + 1)
                    points = np.stack([np.arange(images + 1), tableau[:, axe]], 1)
                    c.keyframe_points.foreach_set("co", points.ravel())
                    c.keyframe_points.foreach_set("interpolation", np.ones(images + 1, np.int32))
                    c.update()
        piste = rig.animation_data.nla_tracks.new()
        piste.name = nom
        piste.strips.new(nom, 0, action)
        rig.animation_data.action = None
    for os in rig.pose.bones:
        os.matrix_basis = Matrix.Identity(4)


def assembler(objets, pieces, rig, echelle, part):
    """Un seul maillage relié au squelette : les pièces, leurs jumelles, leurs os."""
    morceaux = []
    for o, piece in zip(objets, pieces):
        copie = o.copy()
        copie.data = o.data.copy()
        bpy.context.scene.collection.objects.link(copie)
        if part < 1:
            # Le visage et les yeux gardent un peu plus de triangles ; de loin, les cheveux aussi (coque mince).
            plus = 1.25 if piece.nom in ("tete", "oeil") else 2.2 if part < 0.2 and piece.nom in ("cheveux", "barbe") else 1.0
            alleger(copie, part * plus)
        s, t, uv = lire(copie)
        bpy.data.objects.remove(copie)
        n = v.gradient(piece.forme, s)
        if part < 1 and piece.nom == "tete":
            # Sous les cheveux, le crâne rentre : les grands triangles ne le laissent plus percer.
            for dessus in pieces:
                if dessus.nom == "cheveux":
                    s = s - n * (0.012 * np.clip(-dessus.forme(s) / 0.003, 0, 1))[:, None].astype(F)
        for miroir in (1, -1) if piece.miroir else (1,):
            m = F([miroir, 1, 1])
            poids = piece.os(s)
            if miroir < 0:
                poids = {k[:-2] + ".D" if k.endswith(".G") else k: x for k, x in poids.items()}
            ordre = [0, 1, 2] if miroir > 0 else [0, 2, 1]
            morceaux.append((piece.matiere, s * m, t[:, ordre], uv[:, ordre], n * m, poids))
    total = sum(len(m[1]) for m in morceaux)
    s, n = np.concatenate([m[1] for m in morceaux]), np.concatenate([m[4] for m in morceaux])
    decalage = np.cumsum([0] + [len(m[1]) for m in morceaux])
    t = np.concatenate([m[2] + d for m, d in zip(morceaux, decalage)])
    uv = np.concatenate([m[3] for m in morceaux])
    # Triangles réduits à une ligne ou en double après l'allègement.
    trie = np.sort(t, axis=1)
    _, uniques = np.unique(trie, axis=0, return_index=True)
    garde = np.zeros(len(t), bool)
    garde[uniques] = True
    garde &= (trie[:, 0] != trie[:, 1]) & (trie[:, 1] != trie[:, 2])
    t, uv = t[garde], uv[garde]
    corps_ = objet("corps", s * echelle, t)
    couche = corps_.data.uv_layers.new(name="UV")
    couche.uv.foreach_set("vector", uv.reshape(-1))
    matieres = list(dict.fromkeys(m[0] for m in morceaux))
    for nom in matieres:
        mat = bpy.data.materials.new(nom)
        corps_.data.materials.append(mat)
    numeros = np.concatenate([np.full(len(m[2]), matieres.index(m[0]), np.int32) for m in morceaux])[garde]
    corps_.data.polygons.foreach_set("material_index", numeros)
    corps_.data.polygons.foreach_set("use_smooth", np.ones(len(t), bool))
    corps_.data.normals_split_custom_set_from_vertices((n / np.linalg.norm(n, axis=1, keepdims=True)).tolist())
    # Quatre os par sommet au plus, somme 1.
    noms = [b.name for b in rig.data.bones]
    poids = np.zeros((total, len(noms)), F)
    for m, d in zip(morceaux, decalage):
        for nom, w in m[5].items():
            poids[d : d + len(m[1]), noms.index(nom)] = w
    quatrieme = np.sort(poids, axis=1)[:, -4][:, None]
    poids = np.where((poids >= quatrieme) & (poids > 0.004), poids, 0)
    poids /= poids.sum(axis=1, keepdims=True)
    for j, nom in enumerate(noms):
        g = corps_.vertex_groups.new(name=nom)
        w = np.round(poids[:, j], 3)
        for valeur in np.unique(w[w > 0]):
            g.add(np.flatnonzero(w == valeur).tolist(), float(valeur), "REPLACE")
    corps_.parent = rig
    corps_.modifiers.new("squelette", "ARMATURE").object = rig
    return corps_, len(t)


def exporter(chemin, objets, images, taille):
    """Écrit le `.glb`, puis y range textures et matières (sans le graphe de nœuds de Blender)."""
    activer(objets)
    brut = Path(bpy.app.tempdir) / "brut.glb"
    bpy.ops.export_scene.gltf(
        filepath=str(brut), export_format="GLB", use_selection=True, export_yup=True, export_skins=True,
        export_animations=True, export_animation_mode="NLA_TRACKS", export_force_sampling=False,
        export_optimize_animation_size=True, export_materials="EXPORT",
    )
    octets = brut.read_bytes()
    long_json = struct.unpack("<I", octets[12:16])[0]
    doc = json.loads(octets[20 : 20 + long_json])
    donnees = bytearray(octets[28 + long_json :])
    doc["images"], doc["textures"] = [], []
    doc["samplers"] = [{"magFilter": 9729, "minFilter": 9987, "wrapS": 10497, "wrapT": 10497}]
    for nom, image in zip(("couleur", "relief", "orm"), images):
        while len(donnees) % 4:
            donnees.append(0)
        # L'occlusion et la rugosité varient lentement : deux fois moins fines.
        fichier = png(image, taille // 2 if nom == "orm" else taille)
        doc["bufferViews"].append({"buffer": 0, "byteOffset": len(donnees), "byteLength": len(fichier)})
        donnees += fichier
        doc["images"].append({"name": nom, "mimeType": "image/png", "bufferView": len(doc["bufferViews"]) - 1})
        doc["textures"].append({"sampler": 0, "source": len(doc["images"]) - 1})
    for m in doc["materials"]:
        m.pop("doubleSided", None)
        m["pbrMetallicRoughness"] = {
            "baseColorTexture": {"index": 0},
            "metallicRoughnessTexture": {"index": 2},
            "roughnessFactor": RUGOSITE[m["name"]],
            "metallicFactor": 1.0,  # la carte décide
        }
        m["normalTexture"], m["occlusionTexture"] = {"index": 1}, {"index": 2}
        if m["name"] in OCCLUSION:
            m["occlusionTexture"]["strength"] = OCCLUSION[m["name"]]
    while len(donnees) % 4:
        donnees.append(0)
    doc["buffers"][0]["byteLength"] = len(donnees)
    texte = json.dumps(doc, separators=(",", ":"), ensure_ascii=False).encode()
    texte += b" " * (-len(texte) % 4)
    chemin.parent.mkdir(parents=True, exist_ok=True)
    with open(chemin, "wb") as f:
        f.write(struct.pack("<4sII", b"glTF", 2, 28 + len(texte) + len(donnees)))
        f.write(struct.pack("<I4s", len(texte), b"JSON") + texte)
        f.write(struct.pack("<I4s", len(donnees), b"BIN\0") + donnees)


def fabriquer(nom, taille=TEXTURE):
    fiche = PERSONNAGES[nom]
    debut = time.time()
    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.context.scene.render.fps = animations.IPS
    echelle = fiche["taille"] / animations.TAILLE
    pieces = corps.pieces(fiche)
    objets = []
    for piece in pieces:
        s, q = v.mailler(piece.forme, *piece.boite, piece.pas, piece.lissages)
        o = objet(piece.nom, s, q)
        alleger(o, piece.triangles / (2 * len(q)))
        objets.append(o)
    deplier(objets, pieces)
    images = peindre(objets, pieces, taille)
    rig = squelette(echelle)
    animer(rig, echelle)
    for i, (part, cote) in enumerate(NIVEAUX):
        maillage, triangles = assembler(objets, pieces, rig, echelle, part)
        chemin = SORTIE / f"{nom}_lod{i}.glb"
        exporter(chemin, [rig, maillage], images, min(cote, taille))
        bpy.data.objects.remove(maillage)
        for m in list(bpy.data.materials):
            bpy.data.materials.remove(m)
        print(f"    {chemin.name} : {triangles} triangles, {chemin.stat().st_size / 1e6:.1f} Mo")
    print(f"  {nom} : {time.time() - debut:.0f} s", flush=True)


if __name__ == "__main__":
    arguments = sys.argv[sys.argv.index("--") + 1 :] if "--" in sys.argv else sys.argv[1:]
    taille = TEXTURE
    if "--brouillon" in arguments:  # textures réduites, pour essayer vite
        arguments.remove("--brouillon")
        taille = 512
    if "--sortie" in arguments:  # autre dossier, pour un essai
        i = arguments.index("--sortie")
        SORTIE = Path(arguments[i + 1])
        del arguments[i : i + 2]
    for nom in arguments or PERSONNAGES:
        if nom not in PERSONNAGES:
            sys.exit(f"personnage « {nom} » inconnu ; personnages : {', '.join(PERSONNAGES)}")
        fabriquer(nom, taille)
