"""Coureur et vêtements de la référence 14b, réduits pour les essais de `se_cloth` (phase 189).

    python tools/tissu/reference_course.py /mnt/project-files/references/SimpleEngine-references

Écrit crates/cloth/tests/data/course.bin (petit-boutiste, voir `crates/cloth/src/living/trial.rs`) :
la peau sous les vêtements et ses quatre os par sommet, une foulée de poses à 120 images/s, le t-shirt et
le short retaillés à mailles de 4 cm dans le même patron, posés là où la référence les a au premier instant.
"""
import json
import struct
import sys
import types
from pathlib import Path

import numpy as np

REF = Path(sys.argv[1])
OUT = Path(__file__).resolve().parents[2] / "crates/cloth/tests/data/course.bin"
SCRIPTS = REF / "scripts/14_tissu"
MESH = 0.04
# Repères de la fiche (14b_sorties.py) : nom, pièce, point du patron.
MARKS = [("ourlet_dos", "haut", "dos", (0.0, 0.0)), ("ourlet_devant", "haut", "devant", (0.0, 0.0)),
         ("dos_bas", "haut", "dos", (0.0, 0.25)), ("ventre", "haut", "devant", (0.0, 0.25))]

sys.path.insert(0, str(SCRIPTS))
sys.modules.setdefault("cv2", types.ModuleType("cv2"))
from patron import Vetement  # noqa: E402


def body():
    c, d = np.load(REF / "commun/humain/corps.npz"), np.load(REF / "commun/humain/course.npz")
    bones = [str(o) for o in c["os"]]
    kept = np.array([o in ("Hips", "Spine", "Spine1", "Spine2", "Neck", "Neck1", "Head") or o.endswith(("Shoulder", "Arm", "UpLeg", "Leg"))
                     for o in bones])
    w = c["corps_poids"]
    faces = c["corps_triangles"]
    inside = (w[:, kept].sum(1) > 0.5) & (c["corps_sommets"][:, 1] < 1.62)
    faces = faces[inside[faces].all(1)]
    used, faces = np.unique(faces, return_inverse=True)
    faces = faces.reshape(-1, 3)
    order = np.argsort(-w[used], axis=1)[:, :4]
    weights = np.take_along_axis(w[used], order, 1)
    first, n = int(d["image_debut_boucle"]), int(d["images_par_cycle"])
    joints = c["os_position"]
    frames = []
    for f in range(first, first + n):
        turn, at = d["os_rotation"][f], d["os_position"][f]
        frames.append(np.concatenate([turn, (at - np.einsum("bij,bj->bi", turn, joints))[..., None]], -1))
    return c["corps_sommets"][used], order, weights, faces, np.array(frames)


def garments():
    fine = np.load(REF / "scenes/14b_vetement_cycle.npz")
    x0, names = fine["sommets_m"][0], [str(p) for p in fine["pieces"]]
    uv, corner, group = [], [], None
    with open(REF / "scenes/14b_vetement_repos.obj") as f:
        for line in f:
            if line.startswith("vt "):
                uv.append([float(v) for v in line.split()[1:3]])
            elif line.startswith("g "):
                group = line.split()[1]
            elif line.startswith("f "):
                corner.append((group, [[int(i) - 1 for i in p.split("/")[:2]] for p in line.split()[1:]]))
    uv = np.array(uv)
    pattern = {n: ([], []) for n in names}
    for group, c in corner:
        for v, t in c:
            pattern[group][0].append(uv[t])
            pattern[group][1].append(x0[v])
    pattern = {n: tuple(np.array(a) for a in p) for n, p in pattern.items()}
    cut = Vetement(MESH)
    placed, pieces = np.zeros_like(cut.x), list(cut.pieces)
    flat = np.zeros((len(cut.x), 2))
    for i, key in enumerate(pieces):
        name = "_".join(key)
        lo = cut.debut[key]
        p = cut.pieces[key].p
        q, x = pattern[name]
        for k, at in enumerate(p):
            near = np.argsort(((q - at) ** 2).sum(1))[:12]
            weight = 1 / (((q[near] - at) ** 2).sum(1) + 1e-8)
            placed[lo + k] = (x[near] * weight[:, None]).sum(0) / weight.sum()
            flat[lo + k] = at
    x, tri, new = cut.fusionner(placed)
    marks = []
    for name, *key, at in MARKS:
        lo, p = cut.debut[tuple(key)], cut.pieces[tuple(key)].p
        marks.append(new[lo + int(((p - np.array(at)) ** 2).sum(1).argmin())])
    out = []
    for g in (0, 1):
        own = cut.vetement == g
        used, faces = np.unique(tri[own], return_inverse=True)
        back = np.array([pieces[i] == ("haut", "dos") for i in cut.idp[own]])
        find = {int(v): i for i, v in enumerate(used)}
        out.append((x[used], faces.reshape(-1, 3), cut.uvt[own], back, cut.ceinture[own], cut.zone[own] == 1,
                    [find.get(int(m), 0) for m in marks]))
    return out


def main():
    rest, order, weights, faces, frames = body()
    data = bytearray(struct.pack("<4I", len(rest), len(faces), frames.shape[0], frames.shape[1]))
    data += rest.astype("<f4").tobytes() + order.astype("u1").tobytes()
    data += np.round(weights * 65535).astype("<u2").tobytes() + faces.astype("<u2").tobytes()
    data += frames.astype("<f4").tobytes()
    for x, tri, uv, back, belt, double, marks in garments():
        data += struct.pack("<6I", len(x), len(tri), *marks)
        data += x.astype("<f4").tobytes() + tri.astype("<u2").tobytes() + uv.astype("<f4").tobytes()
        data += (back.astype("u1") | belt.astype("u1") << 1 | double.astype("u1") << 2).tobytes()
        print(len(x), "sommets,", len(tri), "triangles")
    OUT.write_bytes(data)
    print(json.dumps({"peau": len(rest), "triangles": len(faces), "octets": len(data)}))


main()
