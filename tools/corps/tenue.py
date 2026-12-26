"""Phase 193 : ajuste chapeaux et coques de cheveux aux têtes de `tetes.py`, et donne la matière
« peau » aux corps, pour que le cou et les mains aient la même lumière que le visage.

    python3 -B tools/corps/tenue.py

Relie aussi les manches du t-shirt et du pull au torse.

Chaque pièce est ramenée à une boîte cible : relancer le script ne change plus rien.
"""

import json
import struct
from pathlib import Path

import numpy as np

ROOT = Path(__file__).resolve().parents[2] / "assets/characters"
# Tour de tête au niveau du front : centre vers l'avant, demi-largeur, demi-profondeur (m).
CENTER_Z, HALF_X, HALF_Z = 0.020, 0.094, 0.113

# Sommets de la coque de la casquette ; les suivants sont la visière.
CAP_SHELL = 216
# Épaule d'un haut (côté gauche) : milieu et demi-tailles (m).
SHOULDER, SHOULDER_SIZE = np.array([0.178, 1.432, 0.0]), np.array([0.078, 0.066, 0.076])


def read(path):
    data = path.read_bytes()
    size = struct.unpack("<I", data[12:16])[0]
    return json.loads(data[20:20 + size]), bytearray(data[28 + size:])


def write(path, doc, blob):
    text = json.dumps(doc, ensure_ascii=False, separators=(",", ":")).encode()
    text += b" " * (-len(text) % 4)
    blob = bytes(blob) + b"\0" * (-len(blob) % 4)
    total = 28 + len(text) + len(blob)
    path.write_bytes(b"glTF" + struct.pack("<II", 2, total) + struct.pack("<I", len(text)) + b"JSON" + text
                     + struct.pack("<I", len(blob)) + b"BIN\0" + blob)


def fit(name, place):
    """`place` : positions de toutes les primitives (liste) -> nouvelles positions."""
    path = ROOT / name
    doc, blob = read(path)
    spots, arrays = [], []
    for part in doc["meshes"][0]["primitives"]:
        accessor = doc["accessors"][part["attributes"]["POSITION"]]
        view = doc["bufferViews"][accessor["bufferView"]]
        at = view.get("byteOffset", 0) + accessor.get("byteOffset", 0)
        spots.append((accessor, at))
        arrays.append(np.frombuffer(blob, "<f4", accessor["count"] * 3, at).reshape(-1, 3).astype(float))
    for (accessor, at), new in zip(spots, place(arrays)):
        new = new.astype("<f4")
        blob[at:at + new.nbytes] = new.tobytes()
        accessor["min"], accessor["max"] = new.min(0).tolist(), new.max(0).tolist()
    write(path, doc, blob)
    print(name, np.concatenate(place(arrays)).min(0).round(3), np.concatenate(place(arrays)).max(0).round(3))


def box(points, low, high):
    """Ramène la boîte de `points` à celle de `low`-`high`, axe par axe."""
    a, b = points.min(0), points.max(0)
    return np.asarray(low) + (points - a) / np.maximum(b - a, 1e-9) * (np.asarray(high) - low)


def beanie(arrays):
    body, ball = arrays
    # Le bord descend vers la nuque : redressé avant la mise à la boîte, incliné après.
    flat = lambda p: p - np.outer(tilt(p), [0, 1, 0]) if done else p  # noqa: E731
    tilt = lambda p: 0.22 * (p[:, 2] - CENTER_Z)  # noqa: E731
    done = body[:, 1].max() < 1.83 and body[:, 1].min() > 1.64
    body = box(flat(body), [-HALF_X - 0.006, 1.703, CENTER_Z - HALF_Z - 0.004],
               [HALF_X + 0.006, 1.822, CENTER_Z + HALF_Z + 0.004])
    body = body + np.outer(tilt(body), [0, 1, 0])
    return [body, box(ball, [-0.026, 1.812, CENTER_Z - 0.028], [0.026, 1.866, CENTER_Z + 0.028])]


def cap(arrays):
    body = arrays[0]
    # Les derniers sommets sont la visière : une plaque fine, posée au bord avant de la coque.
    visor = np.arange(len(body)) >= CAP_SHELL
    shell_, plate = body[~visor], body[visor]
    out = body.copy()
    out[~visor] = box(shell_, [-HALF_X, 1.706, CENTER_Z - HALF_Z], [HALF_X, 1.812, CENTER_Z + HALF_Z])
    front = CENTER_Z + HALF_Z
    out[visor] = box(plate, [-0.076, 1.712, front - 0.045], [0.076, 1.722, front + 0.062])
    return [out]


def top_hat(arrays):
    whole, ribbon = arrays
    return [box(whole, [-0.158, 1.735, CENTER_Z - 0.172], [0.158, 1.955, CENTER_Z + 0.172]),
            box(ribbon, [-HALF_X + 0.004, 1.748, CENTER_Z - HALF_Z + 0.008],
                [HALF_X - 0.004, 1.783, CENTER_Z + HALF_Z - 0.008])]


def shell(arrays):
    """Coque de cheveux, vue de loin ou avant que les mèches n'aient poussé."""
    points = arrays[0].copy()
    if np.abs(points[:, 0]).max() < 0.115:
        return [points]
    y = points[:, 1]
    points[:, 1] = np.interp(y, [1.34, 1.598, 1.7904, 1.84], [1.38, 1.640, 1.797, 1.84])
    points[:, 0] *= 0.82
    points[:, 2] = 0.012 + points[:, 2] * 0.82
    return [points]


def neck(arrays):
    """Cou du corps, un tube de 12 côtés : rentré dans celui de la tête, qu'il perçait par endroits."""
    out = [a.copy() for a in arrays]
    for points in out:
        top = points[:, 1] > 1.51
        if not top.any() or np.hypot(points[top, 0], points[top, 2]).max() < 0.04:
            continue
        tube = np.isclose(points[:, 1], 1.44, atol=2e-3) & (np.hypot(points[:, 0], points[:, 2]) < 0.09)
        points[top | tube, 0] *= 0.72
        points[top | tube, 2] *= 0.72
    return out


def shoulders(name, grow):
    """Épaules d'un haut : torse et manches sont deux coques séparées, qui laissaient un trou entre
    elles. Une troisième coque les relie, portée pour moitié par le torse et pour moitié par le bras."""
    path = ROOT / name
    doc, blob = read(path)
    part = doc["meshes"][0]["primitives"][0]
    if part.get("extras", {}).get("epaules"):
        return
    kinds = {5126: "<f4", 5125: "<u4", 5123: "<u2", 5121: "u1"}
    wide = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4}

    def get(i):
        a = doc["accessors"][i]
        view = doc["bufferViews"][a["bufferView"]]
        at = view.get("byteOffset", 0) + a.get("byteOffset", 0)
        n = wide[a["type"]]
        return np.frombuffer(bytes(blob), kinds[a["componentType"]], a["count"] * n, at).reshape(-1, n)

    def put(i, values):
        a = doc["accessors"][i]
        blob.extend(b"\0" * (-len(blob) % 4))
        raw = values.astype(kinds[a["componentType"]]).tobytes()
        old = doc["bufferViews"][a["bufferView"]]
        doc["bufferViews"].append({"buffer": 0, "byteOffset": len(blob), "byteLength": len(raw)}
                                  | {k: old[k] for k in ("target",) if k in old})
        blob.extend(raw)
        a.update(bufferView=len(doc["bufferViews"]) - 1, byteOffset=0, count=len(values))
        if "min" in a:
            a["min"], a["max"] = values.min(0).tolist(), values.max(0).tolist()

    at, target = part["attributes"], part["targets"][0]
    points, joints, weights = get(at["POSITION"]), get(at["JOINTS_0"]), get(at["WEIGHTS_0"])
    names = [doc["nodes"][n]["name"] for n in doc["skins"][0]["joints"]]
    rows, columns = 10, 16
    a, b = np.meshgrid(np.linspace(0, np.pi, rows + 1), np.arange(columns) * 2 * np.pi / columns, indexing="ij")
    ball = np.stack([np.sin(a) * np.cos(b), np.cos(a), np.sin(a) * np.sin(b)], 2).reshape(-1, 3)
    i, k = np.meshgrid(np.arange(rows), np.arange(columns), indexing="ij")
    c = lambda r, q: ((i + r) * columns + (k + q) % columns).ravel()  # noqa: E731
    faces = np.concatenate([np.stack([c(0, 0), c(0, 1), c(1, 0)], 1), np.stack([c(0, 1), c(1, 1), c(1, 0)], 1)])
    size = SHOULDER_SIZE + grow
    new = {key: [get(index)] for key, index in (at | {"dp": target["POSITION"], "dn": target["NORMAL"]}).items()}
    triangles = [get(part["indices"]).reshape(-1, 3)]
    count = len(points)
    for side in (-1.0, 1.0):
        middle = SHOULDER * [side, 1, 1]
        place = middle + ball * size
        near = np.argmin(np.linalg.norm(points[None] - place[:, None], axis=2), axis=1)
        # L'os du bras de ce côté est celui que portent les sommets de la manche.
        sleeve = (points[:, 0] * side > 0.26) & (points[:, 1] > 1.35)
        arm = np.bincount(joints[sleeve][:, 0], weights=weights[sleeve][:, 0]).argmax()
        normals = ball / size
        new["POSITION"].append(place)
        new["NORMAL"].append(normals / np.linalg.norm(normals, axis=1, keepdims=True))
        new["JOINTS_0"].append(np.tile([names.index("torse"), arm, 0, 0], (len(ball), 1)))
        new["WEIGHTS_0"].append(np.tile([0.5, 0.5, 0, 0], (len(ball), 1)))
        new["dp"].append(get(target["POSITION"])[near])
        new["dn"].append(np.zeros((len(ball), 3)))
        triangles.append(faces + count)
        count += len(ball)
    places = at | {"dp": target["POSITION"], "dn": target["NORMAL"]}
    for key, index in places.items():
        put(index, np.concatenate(new[key]))
    put(part["indices"], np.concatenate(triangles).reshape(-1, 1))
    part["extras"] = {"epaules": True}
    doc["buffers"][0]["byteLength"] = len(blob) + (-len(blob) % 4)
    write(path, doc, blob)
    print(name, count, "sommets")


def skin(name):
    path = ROOT / name
    doc, blob = read(path)
    for material in doc["materials"]:
        if material["name"] == "peau":
            material["extras"] = {"se_nature": "peau"}
            material["pbrMetallicRoughness"]["baseColorFactor"] = [1, 1, 1, 1]
            material["pbrMetallicRoughness"]["roughnessFactor"] = 0.5
    write(path, doc, blob)


def main():
    fit("chapeau/chapeau_bonnet.glb", beanie)
    fit("chapeau/chapeau_casquette.glb", cap)
    fit("chapeau/chapeau_haut_de_forme.glb", top_hat)
    for name in ("courts", "longs", "herisses", "chignon"):
        fit(f"cheveux/cheveux_{name}.glb", shell)
    for name in ("mince", "moyen", "costaud"):
        skin(f"corps/corps_{name}.glb")
        fit(f"corps/corps_{name}.glb", neck)
    shoulders("haut/haut_tshirt.glb", 0.006)
    shoulders("haut/haut_pull.glb", 0.010)


if __name__ == "__main__":
    main()
