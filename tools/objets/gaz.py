"""Modèles des gaz (phase 156) : bouteille, ballon et tige de vérin, chacun dans une boîte de 1 m.

L'échelle de l'objet lui donne sa taille. Couleur blanche : la matière vient de `Material3d`.

Usage : python3 tools/objets/gaz.py assets/models/gas
"""

import json
import math
import pathlib
import struct
import sys

SIDES = 48


def arc(center, radius, start, end, steps):
    """Quart de profil : points (rayon, hauteur) et normales."""
    (r, y), (rr, ry) = center, radius
    for i in range(steps + 1):
        a = math.radians(start + (end - start) * i / steps)
        n = (math.cos(a) / rr, math.sin(a) / ry)
        length = math.hypot(*n)
        yield (r + rr * math.cos(a), y + ry * math.sin(a)), (n[0] / length, n[1] / length)


def flat(points):
    """Trait droit entre deux points du profil, avec ses propres normales."""
    (r0, y0), (r1, y1) = points
    length = math.hypot(r1 - r0, y1 - y0)
    normal = ((y1 - y0) / length, (r0 - r1) / length)
    return [((r0, y0), normal), ((r1, y1), normal)]


def tank():
    dome = 0.13
    yield [((0.0, -0.5), (0.0, -1.0)), ((0.36, -0.5), (0.0, -1.0))]
    yield list(arc((0.36, -0.45), (0.14, 0.05), -90, 0, 8))
    yield flat([(0.5, -0.45), (0.5, 0.44 - dome)])
    yield list(arc((0.12, 0.44 - dome), (0.38, dome), 0, 90, 14))
    yield flat([(0.12, 0.44), (0.12, 0.49)])
    yield list(arc((0.11, 0.49), (0.01, 0.01), 0, 90, 4))
    yield [((0.11, 0.5), (0.0, 1.0)), ((0.0, 0.5), (0.0, 1.0))]


def ball():
    yield list(arc((0.0, 0.0), (0.5, 0.5), -90, 90, 32))


def rod():
    bevel = 0.02
    yield [((0.0, -0.5), (0.0, -1.0)), ((0.5 - bevel, -0.5), (0.0, -1.0))]
    yield flat([(0.5 - bevel, -0.5), (0.5, -0.5 + bevel)])
    yield flat([(0.5, -0.5 + bevel), (0.5, 0.5 - bevel)])
    yield flat([(0.5, 0.5 - bevel), (0.5 - bevel, 0.5)])
    yield [((0.5 - bevel, 0.5), (0.0, 1.0)), ((0.0, 0.5), (0.0, 1.0))]


def glb(name, strips):
    pos, nor, uv, idx = [], [], [], []
    for strip in strips:
        base = len(pos)
        for (r, y), (nr, ny) in strip:
            for s in range(SIDES + 1):
                a = 2 * math.pi * s / SIDES
                pos.append((r * math.sin(a), y, r * math.cos(a)))
                nor.append((nr * math.sin(a), ny, nr * math.cos(a)))
                uv.append((s / SIDES, 0.5 - y))
        for row in range(len(strip) - 1):
            for s in range(SIDES):
                a = base + row * (SIDES + 1) + s
                b = a + SIDES + 1
                # Un rayon nul réduit un des deux triangles à un trait.
                if strip[row][0][0] > 1e-9:
                    idx += [a, a + 1, b + 1]
                if strip[row + 1][0][0] > 1e-9:
                    idx += [a, b + 1, b]
    blobs = [
        b"".join(struct.pack("<3f", *p) for p in pos),
        b"".join(struct.pack("<3f", *n) for n in nor),
        b"".join(struct.pack("<2f", *t) for t in uv),
        b"".join(struct.pack("<H", i) for i in idx),
    ]
    views, data = [], b""
    for i, blob in enumerate(blobs):
        views.append(
            {"buffer": 0, "byteOffset": len(data), "byteLength": len(blob), "target": 34963 if i == 3 else 34962}
        )
        data += blob + b"\0" * (-len(blob) % 4)
    bounds = [[f(p[k] for p in pos) for k in range(3)] for f in (min, max)]
    count = len(pos)
    doc = {
        "asset": {"version": "2.0", "generator": "SimpleEngine tools/objets/gaz.py"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"mesh": 0, "name": name}],
        "meshes": [
            {
                "name": name,
                "primitives": [
                    {
                        "attributes": {"POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2},
                        "indices": 3,
                        "material": 0,
                    }
                ],
            }
        ],
        "materials": [
            {
                "name": "blanc",
                "pbrMetallicRoughness": {
                    "baseColorFactor": [1.0, 1.0, 1.0, 1.0],
                    "metallicFactor": 0.0,
                    "roughnessFactor": 0.6,
                },
            }
        ],
        "buffers": [{"byteLength": len(data)}],
        "bufferViews": views,
        "accessors": [
            {
                "bufferView": 0,
                "componentType": 5126,
                "count": count,
                "type": "VEC3",
                "min": bounds[0],
                "max": bounds[1],
            },
            {"bufferView": 1, "componentType": 5126, "count": count, "type": "VEC3"},
            {"bufferView": 2, "componentType": 5126, "count": count, "type": "VEC2"},
            {"bufferView": 3, "componentType": 5123, "count": len(idx), "type": "SCALAR"},
        ],
    }
    text = json.dumps(doc, separators=(",", ":")).encode()
    text += b" " * (-len(text) % 4)
    size = 12 + 8 + len(text) + 8 + len(data)
    return (
        struct.pack("<4sII", b"glTF", 2, size)
        + struct.pack("<I4s", len(text), b"JSON")
        + text
        + struct.pack("<I4s", len(data), b"BIN\0")
        + data
    )


if __name__ == "__main__":
    folder = pathlib.Path(sys.argv[1])
    folder.mkdir(parents=True, exist_ok=True)
    for name, shape in [("tank", tank), ("ball", ball), ("rod", rod)]:
        (folder / f"{name}.glb").write_bytes(glb(name, shape()))
        print(name, "écrit")
