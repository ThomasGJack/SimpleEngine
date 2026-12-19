"""Génère les assets et scènes de démonstration de la phase 25 (2D et 2.5D avancées).

Usage : python3 tools/assets2d/gen.py   (depuis la racine du dépôt ; nécessite Pillow)

Produit :
  assets/2d/*.png                       tileset du donjon, héros, caisse, torche, décors
  assets/2d/*_normal.png                normal maps
  assets/scenes/donjon_2d.sescene       lumières, ombres, normal maps, auto-tiling
  assets/scenes/exterieur_2d.sescene    parallax, pluie, options pixel art
  assets/scenes/tuiles_iso_hex.sescene  tilemaps isométrique et hexagonale
  assets/scenes/village_25d.sescene     sprites 2.5D éclairés par le soleil 3D
"""

import json
import math
import os
import random

from PIL import Image

ROOT = os.path.join(os.path.dirname(__file__), "..", "..")
OUT = os.path.join(ROOT, "assets", "2d")
SCENES = os.path.join(ROOT, "assets", "scenes")
T = 16  # pixels par tuile

rng = random.Random(25)


def save(img, name):
    img.save(os.path.join(OUT, name))


def shade(c, f):
    return tuple(max(0, min(255, int(v * f))) for v in c[:3]) + (c[3] if len(c) > 3 else 255,)


# --- Tileset du donjon : 8 colonnes ---------------------------------------------------
# 0..3 : sols ; 4..7 : herbe/terre (extérieur) ; 8..23 : murs simple16 (masque N=1 E=2 S=4 W=8)
STONE = (92, 88, 104, 255)
WALL = (70, 58, 66, 255)
WALL_TOP = (128, 110, 104, 255)
tiles = Image.new("RGBA", (8 * T, 3 * T), (0, 0, 0, 0))


def put_tile(index, painter):
    tile = Image.new("RGBA", (T, T))
    px = tile.load()
    painter(px)
    tiles.paste(tile, ((index % 8) * T, (index // 8) * T))


def floor(seed, base):
    def p(px):
        r = random.Random(seed)
        for y in range(T):
            for x in range(T):
                f = 0.9 + 0.2 * r.random()
                if x % 8 == 0 or y % 8 == 0:
                    f *= 0.7
                px[x, y] = shade(base, f)
    return p


for i in range(4):
    put_tile(i, floor(i, STONE))
GRASS = (70, 130, 60, 255)
DIRT = (120, 90, 60, 255)
for i in range(4):
    def grass(px, i=i):
        r = random.Random(100 + i)
        for y in range(T):
            for x in range(T):
                base = GRASS if i < 3 else DIRT
                px[x, y] = shade(base, 0.85 + 0.3 * r.random())
    put_tile(4 + i, grass)

for mask in range(16):
    def wall(px, mask=mask):
        n, e, s, w = mask & 1, mask & 2, mask & 4, mask & 8
        for y in range(T):
            for x in range(T):
                c = WALL
                # Briques.
                row = y // 4
                if y % 4 == 0 or (x + (row % 2) * 4) % 8 == 0:
                    c = shade(WALL, 0.75)
                # Bords sans voisin : liseré clair (dessus) ou sombre (côtés).
                if not n and y < 3:
                    c = WALL_TOP
                if not s and y > 12:
                    c = shade(WALL, 0.5)
                if not w and x < 2:
                    c = shade(WALL, 0.6)
                if not e and x > 13:
                    c = shade(WALL, 0.6)
                px[x, y] = c
    put_tile(8 + mask, wall)
save(tiles, "donjon_tiles.png")


# --- Sprites + normal maps -----------------------------------------------------------
def sprite_with_normal(name, w, h, color_fn, height_fn):
    img = Image.new("RGBA", (w, h), (0, 0, 0, 0))
    nrm = Image.new("RGBA", (w, h), (128, 128, 255, 0))
    px, pn = img.load(), nrm.load()
    hmap = [[0.0] * w for _ in range(h)]
    for y in range(h):
        for x in range(w):
            c = color_fn(x, y)
            if c is not None:
                px[x, y] = c
                hmap[y][x] = height_fn(x, y)
    for y in range(h):
        for x in range(w):
            if px[x, y][3] == 0:
                continue
            def hh(xx, yy):
                xx = min(max(xx, 0), w - 1)
                yy = min(max(yy, 0), h - 1)
                return hmap[yy][xx]
            dx = hh(x + 1, y) - hh(x - 1, y)
            dy = hh(x, y - 1) - hh(x, y + 1)  # vert = haut
            nx, ny, nz = -dx * 2.0, -dy * 2.0, 1.0
            l = math.sqrt(nx * nx + ny * ny + nz * nz)
            enc = lambda v: int((v / l * 0.5 + 0.5) * 255)
            pn[x, y] = (enc(nx), enc(ny), enc(nz), 255)
    save(img, name + ".png")
    save(nrm, name + "_normal.png")


# Héros : silhouette arrondie (tête + corps + cape), relief en dôme.
def hero_color(x, y):
    cx = 7.5
    if 2 <= y <= 6 and (x - cx) ** 2 + (y - 4) ** 2 <= 7:
        return (240, 200, 160, 255) if y > 3 else (90, 60, 40, 255)  # visage / cheveux
    if 7 <= y <= 13 and abs(x - cx) <= 4 - (13 - y) * 0.2:
        if abs(x - cx) <= 1:
            return (230, 200, 60, 255)  # ceinture / boucle
        return (200, 40, 50, 255)  # tunique rouge (palette swap)
    if y in (14, 15) and abs(x - cx) in (1.5, 2.5):
        return (60, 50, 50, 255)  # bottes
    return None


sprite_with_normal("heros", 16, 16, hero_color,
                   lambda x, y: max(0.0, 1.0 - ((x - 7.5) / 5) ** 2) * 2)


def crate_color(x, y):
    edge = x in (0, 15) or y in (0, 15)
    diag = abs(x - y) <= 1 or abs(x - (15 - y)) <= 1
    if edge:
        return (110, 70, 35, 255)
    if diag:
        return (150, 100, 50, 255)
    return (175, 125, 65, 255) if (y // 4) % 2 else (165, 115, 60, 255)


sprite_with_normal("caisse", 16, 16, crate_color,
                   lambda x, y: 0.0 if x in (0, 15) or y in (0, 15) else (1.5 if abs(x - y) <= 1 or abs(x - (15 - y)) <= 1 else 1.0))


def torch_color(x, y):
    if 7 <= x <= 8 and y >= 7:
        return (100, 70, 40, 255)
    if (x - 7.5) ** 2 + (y - 4) ** 2 <= 9:
        return (255, 220, 90, 255) if (x - 7.5) ** 2 + (y - 4.5) ** 2 <= 3 else (255, 130, 30, 255)
    return None


img = Image.new("RGBA", (16, 16), (0, 0, 0, 0))
for y in range(16):
    for x in range(16):
        c = torch_color(x, y)
        if c:
            img.putpixel((x, y), c)
save(img, "torche.png")

# Décors de parallax (64×32, répétables horizontalement).
sky = Image.new("RGBA", (64, 32))
for y in range(32):
    for x in range(64):
        t = y / 31
        sky.putpixel((x, y), (int(40 + 60 * t), int(50 + 70 * t), int(90 + 80 * t), 255))
for _ in range(25):
    sky.putpixel((rng.randrange(64), rng.randrange(14)), (230, 230, 255, 255))
save(sky, "ciel.png")


def ridge(name, color, base, amp, freq, seed):
    r = random.Random(seed)
    phases = [r.random() * 6.28 for _ in range(3)]
    img = Image.new("RGBA", (64, 32), (0, 0, 0, 0))
    for x in range(64):
        a = 2 * math.pi * x / 64
        top = base - amp * (math.sin(a * freq + phases[0]) * 0.6 + math.sin(a * freq * 2 + phases[1]) * 0.3
                            + math.sin(a * freq * 4 + phases[2]) * 0.1)
        for y in range(int(top), 32):
            img.putpixel((x, y), shade(color, 0.9 + 0.1 * ((x + y) % 2)))
    save(img, name)


ridge("montagnes.png", (60, 70, 110, 255), 14, 8, 1, 1)
ridge("collines.png", (40, 80, 60, 255), 20, 5, 2, 2)

# Tuiles isométriques (losange 32×16) et hexagonales (pointe en haut, 16×16).
iso = Image.new("RGBA", (64, 16), (0, 0, 0, 0))
for k, base in enumerate([(90, 150, 70, 255), (80, 120, 170, 255)]):
    for y in range(16):
        half = (8 - abs(y - 7.5)) * 2
        for x in range(32):
            if abs(x - 15.5) <= half:
                iso.putpixel((k * 32 + x, y), shade(base, 0.85 + 0.15 * ((x // 4 + y // 2) % 2)))
save(iso, "iso_tiles.png")
hexes = Image.new("RGBA", (48, 16), (0, 0, 0, 0))
for k, base in enumerate([(180, 160, 90, 255), (70, 140, 80, 255), (90, 110, 170, 255)]):
    for y in range(16):
        for x in range(16):
            dx, dy = abs(x - 7.5), abs(y - 7.5)
            if dx <= 7 and dy <= 7.5 and dx * 0.5 + dy <= 7.8:
                edge = dx > 6 or dx * 0.5 + dy > 6.8
                hexes.putpixel((k * 16 + x, y), shade(base, 0.6 if edge else 1.0))
save(hexes, "hex_tiles.png")

# Arbre et personnage 2.5D (posés sur le bas de l'image).
tree = Image.new("RGBA", (32, 48), (0, 0, 0, 0))
for y in range(48):
    for x in range(32):
        if y >= 34 and 13 <= x <= 18:
            tree.putpixel((x, y), (100, 65, 35, 255))
        elif (x - 15.5) ** 2 / 200 + (y - 18) ** 2 / 300 <= 1:
            tree.putpixel((x, y), shade((50, 130, 55, 255), 0.75 + 0.35 * ((x * 7 + y * 3) % 5) / 4))
save(tree, "arbre.png")


# --- Scènes ----------------------------------------------------------------------------
def entity(**components):
    return {"components": components}


def write_scene(name, entities):
    with open(os.path.join(SCENES, name), "w", encoding="utf-8") as f:
        json.dump({"version": 1, "entities": entities}, f, indent=2, ensure_ascii=False)
        f.write("\n")


def simple16(terrain, w, h, x, y):
    def same(xx, yy):
        if xx < 0 or yy < 0 or xx >= w or yy >= h:
            return True
        return terrain[yy * w + xx] != 0
    m = 0
    if same(x, y + 1):
        m |= 1
    if same(x + 1, y):
        m |= 2
    if same(x, y - 1):
        m |= 4
    if same(x - 1, y):
        m |= 8
    return m


W, H = 24, 14
floor_tiles = [1 + rng.randrange(4) for _ in range(W * H)]
terrain = [0] * (W * H)
for y in range(H):
    for x in range(W):
        if x in (0, W - 1) or y in (0, H - 1):
            terrain[y * W + x] = 1
        if x == 9 and 3 <= y <= 10:
            terrain[y * W + x] = 1  # mur intérieur
        if y == 7 and 14 <= x <= 19:
            terrain[y * W + x] = 1
terrain[5 * W + 9] = 0  # porte
wall_tiles = [8 + simple16(terrain, W, H, i % W, i // W) + 1 if terrain[i] else 0 for i in range(W * H)]

donjon = [
    entity(Name="éclairage", Lighting2d={"ambient": [0.06, 0.06, 0.1], "shadows": True}),
    entity(Name="sol", Transform={"translation": [0, 0]},
           Tilemap={"width": W, "height": H, "tileset": "2d/donjon_tiles.png", "columns": 8,
                    "tiles": floor_tiles}),
    entity(Name="murs", Transform={"translation": [0, 0]},
           Tilemap={"width": W, "height": H, "tileset": "2d/donjon_tiles.png", "columns": 8,
                    "tiles": wall_tiles, "terrain": terrain,
                    "autotile": [{"terrain": 1, "layout": "simple16", "first_tile": 8}],
                    "occludes_light": True}),
]
for i, (x, y) in enumerate([(4.5, 9.5), (15.5, 3.5), (20.5, 10.5)]):
    donjon.append(entity(Name=f"torche_{i}", Transform={"translation": [x, y]},
                         Sprite={"image": "2d/torche.png", "size": [0.8, 0.8]},
                         Light2d={"color": [1.0, 0.62, 0.3], "radius": 7.5, "intensity": 1.6,
                                  "height": 1.2}))
donjon.append(entity(Name="projecteur", Transform={"translation": [22.5, 1.5]},
                     Light2d={"kind": "spot", "color": [0.4, 0.6, 1.0], "radius": 12, "intensity": 1.4,
                              "direction": 150, "angle": 40, "height": 1.5}))
donjon.append(entity(Name="héros", Transform={"translation": [6.0, 6.0]},
                     Sprite={"image": "2d/heros.png", "size": [1.0, 1.0]},
                     SpriteNormal={"image": "2d/heros_normal.png"}))
for i, (x, y) in enumerate([(12.5, 4.5), (13.5, 4.5), (12.5, 5.5), (17.0, 10.0)]):
    donjon.append(entity(Name=f"caisse_{i}", Transform={"translation": [x, y]},
                         Sprite={"image": "2d/caisse.png", "size": [1.0, 1.0]},
                         SpriteNormal={"image": "2d/caisse_normal.png"},
                         Occluder2d={"size": [0.9, 0.9]}))
write_scene("donjon_2d.sescene", donjon)

GW, GH = 40, 4
ground = [5 if y == GH - 1 else 8 for y in range(GH) for _ in range(GW)]
exterieur = [
    entity(Name="éclairage", Lighting2d={"ambient": [0.55, 0.55, 0.7], "shadows": True}),
    entity(Name="ciel", Transform={"translation": [0, 7]},
           Sprite={"image": "2d/ciel.png", "size": [32, 16], "filter": "nearest"},
           ParallaxLayer={"factor": [0.0, 0.0], "repeat_x": True}),
    entity(Name="montagnes", Transform={"translation": [0, 5]},
           Sprite={"image": "2d/montagnes.png", "size": [24, 12]},
           ParallaxLayer={"factor": [0.2, 0.1], "repeat_x": True}),
    entity(Name="collines", Transform={"translation": [0, 4]},
           Sprite={"image": "2d/collines.png", "size": [16, 8]},
           ParallaxLayer={"factor": [0.5, 0.3], "repeat_x": True}),
    entity(Name="sol", Transform={"translation": [-20, -2]},
           Tilemap={"width": GW, "height": GH, "tileset": "2d/donjon_tiles.png", "columns": 8,
                    "tiles": ground}),
    entity(Name="héros rouge", Transform={"translation": [-3, 2.5]},
           Sprite={"image": "2d/heros.png", "size": [1.5, 1.5]},
           PixelStyle={"outline": "#101018"}),
    entity(Name="héros bleu (palette swap)", Transform={"translation": [-1, 2.5]},
           Sprite={"image": "2d/heros.png", "size": [1.5, 1.5]},
           PixelStyle={"palette_swap": {"#c82832": "#2850c8"}, "outline": "#101018"}),
    entity(Name="caisse RotSprite", Transform={"translation": [2, 2.6], "rotation": 0.5236},
           Sprite={"image": "2d/caisse.png", "size": [1.5, 1.5]},
           PixelStyle={"rotsprite": True}),
    entity(Name="caisse tournée sans RotSprite", Transform={"translation": [4.5, 2.6], "rotation": 0.5236},
           Sprite={"image": "2d/caisse.png", "size": [1.5, 1.5]}),
    entity(Name="lampe", Transform={"translation": [0.5, 5]},
           Light2d={"color": [1.0, 0.85, 0.5], "radius": 6, "intensity": 0.8, "shadows": False}),
    entity(Name="pluie", Weather2d={"kind": "rain", "intensity": 0.6, "wind": 3.0, "seed": 4}),
]
write_scene("exterieur_2d.sescene", exterieur)

IW, IH = 8, 8
iso_tiles = [1 if (x + y) % 5 else 2 for y in range(IH) for x in range(IW)]
HW, HH = 9, 7
hex_tiles = [1 + ((x * 3 + y * 5) % 7 == 0) + ((x + y) % 4 == 0) for y in range(HH) for x in range(HW)]
tuiles = [
    entity(Name="isométrique", Transform={"translation": [-9, -3]},
           Tilemap={"shape": "isometric", "width": IW, "height": IH, "cell_size": [2, 1],
                    "tileset": "2d/iso_tiles.png", "tile_px": [32, 16], "columns": 2,
                    "tiles": iso_tiles}),
    entity(Name="hexagonale", Transform={"translation": [2, -3]},
           Tilemap={"shape": "hex_pointy", "width": HW, "height": HH, "cell_size": [1, 1],
                    "tileset": "2d/hex_tiles.png", "tile_px": [16, 16], "columns": 3,
                    "tiles": hex_tiles}),
]
write_scene("tuiles_iso_hex.sescene", tuiles)

village = [
    entity(Name="soleil", DirectionalLight={"direction": [-0.5, -0.8, -0.35], "intensity": 3.2,
                                            "ambient": [0.22, 0.24, 0.3], "shadows": True}),
    entity(Name="caméra", Transform3d={"translation": [0, 6, 14]},
           Camera3d={"fov": 50, "target": [0, 1, 0]}),
    entity(Name="sol", Transform3d={"translation": [0, 0, 0]}, Model3d={"model": "models/sol.glb"}),
]
for i in range(14):
    a = i * 2.399
    r = 2.5 + (i % 5) * 1.3
    village.append(entity(Name=f"arbre_{i}", Transform3d={"translation": [round(math.cos(a) * r, 2), 0, round(math.sin(a) * r - 1, 2)]},
                          Billboard={"image": "2d/arbre.png", "size": [2.0, 3.0]}))
village.append(entity(Name="héros", Transform3d={"translation": [0, 0, 2]},
                      Billboard={"image": "2d/heros.png", "size": [1.2, 1.2]}))
write_scene("village_25d.sescene", village)
print("assets et scènes de la phase 25 générés")
