"""Écrit assets/models/eau/sac.glb : un sac de sable de 1 m de côté, à mettre à l'échelle."""
import json
import math
import pathlib
import struct

OUT = pathlib.Path(__file__).resolve().parents[3] / "assets" / "models" / "eau" / "sac.glb"
RINGS, SIDES = 14, 24


def power(value, exponent):
    return math.copysign(abs(value) ** exponent, value)


def point(v, u):
    """Coussin : un ellipsoïde aux coins gonflés, pincé au bout où il est cousu."""
    c, s = math.cos(v), math.sin(v)
    x = power(s, 0.42)
    y = power(c, 0.75) * power(math.cos(u), 0.6)
    z = power(c, 0.45) * power(math.sin(u), 0.5)
    y += 0.05 * math.sin(3.0 * x + 1.0) * (1 - y * y)
    return (0.5 * x, 0.5 * y, 0.5 * z)


def normal(v, u):
    e = 1e-3
    a, b = point(v - e, u), point(v + e, u)
    c, d = point(v, u - e), point(v, u + e)
    p = [b[i] - a[i] for i in range(3)]
    q = [d[i] - c[i] for i in range(3)]
    n = [q[1] * p[2] - q[2] * p[1], q[2] * p[0] - q[0] * p[2], q[0] * p[1] - q[1] * p[0]]
    size = math.sqrt(sum(k * k for k in n))
    here = point(v, u)
    if size < 1e-12:
        return (math.copysign(1.0, here[0]), 0.0, 0.0)
    sign = 1 if sum(n[i] * here[i] for i in range(3)) > 0 else -1
    return tuple(sign * k / size for k in n)


positions, normals, indices = [], [], []
for r in range(RINGS + 1):
    v = -math.pi / 2 + math.pi * min(max(r / RINGS, 0.004), 0.996)
    for s in range(SIDES):
        u = 2 * math.pi * (s + 0.5) / SIDES
        positions.append(point(v, u))
        normals.append(normal(v, u))
for r in range(RINGS):
    for s in range(SIDES):
        a, b = r * SIDES + s, r * SIDES + (s + 1) % SIDES
        c, d = a + SIDES, b + SIDES
        indices += [a, b, c, c, b, d]


def outward(i, j, k):
    p = [positions[n] for n in (i, j, k)]
    e = [p[1][n] - p[0][n] for n in range(3)]
    f = [p[2][n] - p[0][n] for n in range(3)]
    n = (e[1] * f[2] - e[2] * f[1], e[2] * f[0] - e[0] * f[2], e[0] * f[1] - e[1] * f[0])
    return sum(n[m] * sum(q[m] for q in p) for m in range(3))


if sum(outward(*indices[i:i + 3]) for i in range(0, len(indices), 3)) < 0:
    indices = [indices[i + k] for i in range(0, len(indices), 3) for k in (0, 2, 1)]

flat = lambda rows: struct.pack(f"<{len(rows) * 3}f", *(k for row in rows for k in row))
parts = [flat(positions), flat(normals), struct.pack(f"<{len(indices)}H", *indices)]
views, start = [], 0
for part, target in zip(parts, (34962, 34962, 34963)):
    views.append({"buffer": 0, "byteOffset": start, "byteLength": len(part), "target": target})
    start += len(part)
low = [min(p[i] for p in positions) for i in range(3)]
high = [max(p[i] for p in positions) for i in range(3)]
doc = {
    "asset": {"version": "2.0", "generator": "outils/sac.py"},
    "scene": 0,
    "scenes": [{"nodes": [0]}],
    "nodes": [{"mesh": 0, "name": "sac"}],
    "materials": [{"name": "toile", "pbrMetallicRoughness": {
        "baseColorFactor": [0.62, 0.50, 0.31, 1], "metallicFactor": 0, "roughnessFactor": 0.95}}],
    "meshes": [{"primitives": [{"attributes": {"POSITION": 0, "NORMAL": 1}, "indices": 2, "material": 0}]}],
    "accessors": [
        {"bufferView": 0, "componentType": 5126, "count": len(positions), "type": "VEC3", "min": low, "max": high},
        {"bufferView": 1, "componentType": 5126, "count": len(normals), "type": "VEC3"},
        {"bufferView": 2, "componentType": 5123, "count": len(indices), "type": "SCALAR"},
    ],
    "bufferViews": views,
    "buffers": [{"byteLength": start}],
}
text = json.dumps(doc, separators=(",", ":")).encode()
text += b" " * (-len(text) % 4)
body = b"".join(parts)
body += b"\0" * (-len(body) % 4)
OUT.parent.mkdir(parents=True, exist_ok=True)
OUT.write_bytes(
    struct.pack("<4sII", b"glTF", 2, 28 + len(text) + len(body))
    + struct.pack("<I4s", len(text), b"JSON") + text
    + struct.pack("<I4s", len(body), b"BIN\0") + body
)
print(OUT.name, len(positions), "sommets", low, high)
