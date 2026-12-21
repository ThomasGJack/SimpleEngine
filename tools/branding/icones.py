"""Assemble favicon.ico, l'icône Windows (.ico), macOS (.icns) et le set Linux
à partir des PNG de la tuile arrondie rendus par rendre_png.js.
Usage : python3 tools/branding/icones.py assets/branding
"""
import json
import os
import shutil
import sys

from PIL import Image

OUT = sys.argv[1]
T = os.path.join(OUT, 'png/icone_tuile/icone_tuile_%d.png')
for d in ('favicon', 'windows', 'macos', 'linux'):
    os.makedirs(os.path.join(OUT, d), exist_ok=True)


def L(s):
    return Image.open(T % s).convert('RGBA')


def p(*a):
    return os.path.join(OUT, *a)


# Chaque taille vient de son propre rendu (pas de réduction floue).
L(48).save(p('favicon/favicon.ico'), sizes=[(16, 16), (32, 32), (48, 48)], append_images=[L(16), L(32)])
ws = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256]
L(256).save(p('windows/simpleengine.ico'), sizes=[(s, s) for s in ws], append_images=[L(s) for s in ws if s != 256])
L(1024).save(p('macos/simpleengine.icns'))
for s in (16, 32, 48, 64, 128, 256, 512, 1024):
    L(s).save(p(f'linux/simpleengine_{s}x{s}.png'))
for src, dst in ((180, 'apple-touch-icon.png'), (192, 'android-chrome-192x192.png'),
                 (512, 'android-chrome-512x512.png'), (16, 'favicon-16x16.png'), (32, 'favicon-32x32.png')):
    shutil.copy(T % src, p('favicon', dst))
shutil.copy(p('svg/icone_tuile_arrondie.svg'), p('favicon/favicon.svg'))
json.dump({"name": "SimpleEngine", "short_name": "SimpleEngine",
           "icons": [{"src": "/android-chrome-192x192.png", "sizes": "192x192", "type": "image/png"},
                     {"src": "/android-chrome-512x512.png", "sizes": "512x512", "type": "image/png"}],
           "theme_color": "#18191c", "background_color": "#18191c", "display": "standalone"},
          open(p('favicon/site.webmanifest'), 'w'), indent=2)
open(p('favicon/a_coller_dans_le_head.html'), 'w').write(
    '<link rel="icon" href="/favicon.ico" sizes="48x48">\n'
    '<link rel="icon" href="/favicon.svg" type="image/svg+xml">\n'
    '<link rel="apple-touch-icon" href="/apple-touch-icon.png">\n'
    '<link rel="manifest" href="/site.webmanifest">\n'
    '<meta name="theme-color" content="#18191c">\n')
print('icônes OK')
