"""Épée des personnages : lame, garde, poignée et pommeau, en .glb.

Repère d'un objet tenu (voir `BoneSocket`) : origine au milieu de la poignée, lame vers +Y,
garde le long de Z (le tranchant suit les doigts).

Usage : python3 tools/objets/epee.py assets/models/epee.glb
"""

import json
import math
import struct
import sys

STEEL, GUARD, LEATHER = (0.72, 0.74, 0.77), (0.62, 0.46, 0.18), (0.16, 0.08, 0.04)


def mesh():
    return [], [], []


def quad(out, a, b, c, d):
    """Quadrilatère plat, sens direct vu de l'extérieur."""
    points, normals, indices = out
    u = [b[i] - a[i] for i in range(3)]
    v = [d[i] - a[i] for i in range(3)]
    n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]]
    length = math.sqrt(sum(x * x for x in n)) or 1.0
    start = len(points)
    points += [a, b, c, d]
    normals += [[x / length for x in n]] * 4
    indices += [start, start + 1, start + 2, start, start + 2, start + 3]


def loft(out, rings):
    """Peau entre des sections de même nombre de points, fermée aux deux bouts."""
    count = len(rings[0])
    for low, high in zip(rings, rings[1:]):
        for i in range(count):
            j = (i + 1) % count
            quad(out, low[i], high[i], high[j], low[j])
    for ring, flip in ((rings[0], False), (rings[-1], True)):
        center = [sum(p[k] for p in ring) / count for k in range(3)]
        for i in range(count):
            a, b = ring[i], ring[(i + 1) % count]
            quad(out, *((center, b, a, center) if flip else (center, a, b, center)))


def ellipse(y, rx, rz, count=20):
    return [
        [rx * math.cos(2 * math.pi * i / count), y, rz * math.sin(2 * math.pi * i / count)]
        for i in range(count)
    ]


def blade(y, half_width, half_thickness):
    """Section en losange : deux tranchants (±Z) et une arête au milieu des plats."""
    return [[half_thickness, y, 0.0], [0.0, y, half_width], [-half_thickness, y, 0.0], [0.0, y, -half_width]]


def main(path):
    steel, brass, leather = mesh(), mesh(), mesh()
    loft(steel, [blade(0.085, 0.024, 0.0045), blade(0.72, 0.019, 0.0032), blade(0.82, 0.0006, 0.0006)])
    # Garde : barre le long de Z, un peu plus épaisse au centre.
    bar = [(-0.095, 0.007), (-0.04, 0.009), (0.0, 0.012), (0.04, 0.009), (0.095, 0.007)]
    rings = [
        [[r * math.cos(a), 0.078 + r * math.sin(a), z] for a in [2 * math.pi * i / 12 for i in range(12)]]
        for z, r in bar
    ]
    loft(brass, [ring[::-1] for ring in rings])
    loft(leather, [ellipse(y, r, r * 1.2) for y, r in ((-0.085, 0.012), (-0.04, 0.0145), (0.02, 0.0145), (0.07, 0.012))])
    pommel = [
        ellipse(-0.105 + 0.022 * math.sin(a), 0.022 * max(math.cos(a), 0.05), 0.022 * max(math.cos(a), 0.05))
        for a in [math.radians(d) for d in range(-90, 91, 20)]
    ]
    loft(brass, pommel)

    data, views, accessors, primitives, materials = b"", [], [], [], []

    def add(raw, accessor, target):
        nonlocal data
        views.append({"buffer": 0, "byteOffset": len(data), "byteLength": len(raw), "target": target})
        accessors.append({"bufferView": len(views) - 1, **accessor})
        data += raw + b"\0" * (-len(raw) % 4)
        return len(accessors) - 1

    for (points, normals, indices), name, color, metal, rough in (
        (steel, "acier", STEEL, 1.0, 0.28),
        (brass, "laiton", GUARD, 1.0, 0.4),
        (leather, "cuir", LEATHER, 0.0, 0.75),
    ):
        flat = [c for p in points for c in p]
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
        flat = [c for n in normals for c in n]
        normal = add(
            struct.pack(f"<{len(flat)}f", *flat),
            {"componentType": 5126, "count": len(normals), "type": "VEC3"},
            34962,
        )
        index = add(
            struct.pack(f"<{len(indices)}H", *indices),
            {"componentType": 5123, "count": len(indices), "type": "SCALAR"},
            34963,
        )
        primitives.append(
            {"attributes": {"POSITION": position, "NORMAL": normal}, "indices": index, "material": len(materials)}
        )
        materials.append(
            {
                "name": name,
                "pbrMetallicRoughness": {
                    "baseColorFactor": [*color, 1.0],
                    "metallicFactor": metal,
                    "roughnessFactor": rough,
                },
            }
        )
    gltf = {
        "asset": {"version": "2.0", "generator": "SimpleEngine tools/objets/epee.py"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"name": "epee", "mesh": 0}],
        "meshes": [{"name": "epee", "primitives": primitives}],
        "materials": materials,
        "accessors": accessors,
        "bufferViews": views,
        "buffers": [{"byteLength": len(data)}],
    }
    text = json.dumps(gltf, ensure_ascii=False, separators=(",", ":")).encode()
    text += b" " * (-len(text) % 4)
    total = 12 + 8 + len(text) + 8 + len(data)
    with open(path, "wb") as f:
        f.write(struct.pack("<III", 0x46546C67, 2, total))
        f.write(struct.pack("<II", len(text), 0x4E4F534A) + text)
        f.write(struct.pack("<II", len(data), 0x004E4942) + data)
    print(f"exporté : {path} ({total} octets)")


if __name__ == "__main__":
    main(sys.argv[1] if len(sys.argv) > 1 else "assets/models/epee.glb")
