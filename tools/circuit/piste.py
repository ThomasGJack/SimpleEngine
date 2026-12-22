"""Piste de l'exemple « Circuit 3D » : une ellipse plate avec une bordure claire.

Usage : python3 tools/circuit/piste.py examples/circuit/assets/models/piste.glb
"""

import json
import math
import struct
import sys

RADIUS_X, RADIUS_Z = 34.0, 20.0  # mêmes valeurs que `voiture.luau`
HALF_WIDTH = 4.5
BORDER = 0.35
STEPS = 192


def strip(inner, outer, height):
    """Bande plate entre deux distances signées à l'axe de la piste."""
    points = []
    for i in range(STEPS):
        a = 2 * math.pi * i / STEPS
        nx, nz = math.cos(a) * RADIUS_Z, math.sin(a) * RADIUS_X
        length = math.hypot(nx, nz)
        for d in (inner, outer):
            points.append(
                (
                    RADIUS_X * math.cos(a) + nx / length * d,
                    height,
                    RADIUS_Z * math.sin(a) + nz / length * d,
                )
            )
    indices = []
    for i in range(STEPS):
        a, b = 2 * i, 2 * i + 1
        c, d = 2 * ((i + 1) % STEPS), 2 * ((i + 1) % STEPS) + 1
        indices += [a, c, b, b, c, d]
    return points, indices


def main(path):
    parts = [
        (strip(-HALF_WIDTH, HALF_WIDTH, 0.0), [0.07, 0.07, 0.08, 1]),
        (strip(-HALF_WIDTH, -HALF_WIDTH + BORDER, 0.01), [0.75, 0.75, 0.72, 1]),
        (strip(HALF_WIDTH - BORDER, HALF_WIDTH, 0.01), [0.75, 0.75, 0.72, 1]),
    ]
    data, views, accessors, primitives, materials = b"", [], [], [], []

    def add(raw, accessor, target):
        nonlocal data
        views.append(
            {"buffer": 0, "byteOffset": len(data), "byteLength": len(raw), "target": target}
        )
        accessors.append({"bufferView": len(views) - 1, **accessor})
        data += raw
        return len(accessors) - 1

    for (points, indices), color in parts:
        flat = [v for p in points for v in p]
        position = add(
            struct.pack(f"<{len(flat)}f", *flat),
            {
                "componentType": 5126,
                "count": len(points),
                "type": "VEC3",
                "min": [min(p[k] for p in points) for k in range(3)],
                "max": [max(p[k] for p in points) for k in range(3)],
            },
            34962,
        )
        normal = add(
            struct.pack("<3f", 0, 1, 0) * len(points),
            {"componentType": 5126, "count": len(points), "type": "VEC3"},
            34962,
        )
        index = add(
            struct.pack(f"<{len(indices)}I", *indices),
            {"componentType": 5125, "count": len(indices), "type": "SCALAR"},
            34963,
        )
        materials.append(
            {
                "doubleSided": True,
                "pbrMetallicRoughness": {
                    "baseColorFactor": color,
                    "metallicFactor": 0,
                    "roughnessFactor": 0.9,
                },
            }
        )
        primitives.append(
            {
                "attributes": {"POSITION": position, "NORMAL": normal},
                "indices": index,
                "material": len(materials) - 1,
            }
        )
    document = {
        "asset": {"version": "2.0", "generator": "SimpleEngine tools/circuit"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"mesh": 0, "name": "piste"}],
        "meshes": [{"primitives": primitives}],
        "materials": materials,
        "accessors": accessors,
        "bufferViews": views,
        "buffers": [{"byteLength": len(data)}],
    }
    text = json.dumps(document, separators=(",", ":")).encode()
    text += b" " * (-len(text) % 4)
    with open(path, "wb") as out:
        out.write(struct.pack("<4sII", b"glTF", 2, 28 + len(text) + len(data)))
        out.write(struct.pack("<I4s", len(text), b"JSON") + text)
        out.write(struct.pack("<I4s", len(data), b"BIN\0") + data)


if __name__ == "__main__":
    main(sys.argv[1])
