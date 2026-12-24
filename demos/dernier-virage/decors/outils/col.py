"""Le tracé réel de la route du col, lu dans un relevé du terrain (`decors/releve/`).

Le relevé est celui d'avant les retouches de `poser.py` (ravin du pont, butte arasée) : la route et
le pont sont calculés dessus, et se refont donc à l'identique une fois le ravin creusé.

Tout est en repère MOTEUR (x, y vers le haut, z ; le nord est −Z). `vers_blender` convertit.
    route = Route()                 # la boucle ; Route(1), Route(2), Route(3) : les petits accès
    p = route.a(s)                  # à s mètres du départ : .centre, .direction, .droite, .courbure
    sol(x, z)                       # hauteur du terrain
"""

import json
import pathlib
from collections import namedtuple

import numpy as np
from PIL import Image

TERRAIN = pathlib.Path(__file__).resolve().parents[1] / "releve/col.seterrain"
_t = json.loads(TERRAIN.read_text(encoding="utf8"))
_bas, _haut = _t["height_range"]
_h = np.asarray(Image.open(TERRAIN.parent / _t["heights"])).astype(float) / 65535 * (_haut - _bas) + _bas
Point = namedtuple("Point", "centre direction droite courbure s")


def sol(x, z):
    """Hauteur du terrain (bilinéaire) ; accepte des tableaux."""
    i = (np.asarray(x, float) - _t["origin"][0]) / _t["resolution"]
    j = (np.asarray(z, float) - _t["origin"][1]) / _t["resolution"]
    i, j = np.clip(i, 0, _h.shape[1] - 1.001), np.clip(j, 0, _h.shape[0] - 1.001)
    a, b = i.astype(int), j.astype(int)
    u, v = i - a, j - b
    return ((_h[b, a] * (1 - u) + _h[b, a + 1] * u) * (1 - v) + (_h[b + 1, a] * (1 - u) + _h[b + 1, a + 1] * u) * v)


def vers_blender(p):
    return (float(p[0]), -float(p[2]), float(p[1]))


class Route:
    """Même courbe de Catmull-Rom que l'outil `terrain_add_spline`, à pas régulier de 0,5 m."""

    def __init__(self, numero=0):
        f = _t["splines"][numero]
        self.largeur = f["width"]
        pts = np.array(f["points"], float)
        self.boucle = bool(np.allclose(pts[0], pts[-1]))
        n, fin = len(pts), []
        for i in range(n - 1):
            p1, p2 = pts[i], pts[i + 1]
            # Le terrain répète le premier et le dernier point, même sur une boucle.
            p0, p3 = pts[max(i - 1, 0)], pts[min(i + 2, n - 1)]
            t = np.linspace(0, 1, 200, endpoint=i == n - 2)[:, None]
            fin.append(0.5 * (2 * p1 + (p2 - p0) * t + (2 * p0 - 5 * p1 + 4 * p2 - p3) * t**2 + (3 * p1 - p0 - 3 * p2 + p3) * t**3))
        fin = np.concatenate(fin)
        long = np.r_[0, np.cumsum(np.linalg.norm(np.diff(fin, axis=0), axis=1))]
        self.longueur = float(long[-1])
        self.pas = self.longueur / round(self.longueur / 0.5)
        s = np.arange(round(self.longueur / self.pas) + 1) * self.pas
        self.xz = np.stack([np.interp(s, long, fin[:, k]) for k in (0, 1)], 1)

    def _xz(self, s):
        s = s % self.longueur if self.boucle else min(max(s, 0), self.longueur)
        k = min(int(s / self.pas), len(self.xz) - 2)
        f = s / self.pas - k
        return self.xz[k] * (1 - f) + self.xz[k + 1] * f

    def a(self, s, ecart=0.0):
        """Point de la route à `s` m du départ, décalé de `ecart` m vers la droite, posé au sol."""
        a, m, b = self._xz(s - 1), self._xz(s), self._xz(s + 1)
        d = (b - a) / np.linalg.norm(b - a)
        dr = np.array([-d[1], d[0]])
        u, v = m - a, b - m
        c = (u[0] * v[1] - u[1] * v[0]) / max(np.linalg.norm(u) * np.linalg.norm(v), 1e-9)
        x, z = m + dr * ecart
        return Point(np.array([x, sol(x, z), z]), np.array([d[0], 0, d[1]]), np.array([dr[0], 0, dr[1]]), float(c), s)


if __name__ == "__main__":
    for k in range(len(_t["splines"])):
        r = Route(k)
        print(f"route {k} : {r.longueur:.0f} m, large de {r.largeur} m, boucle : {r.boucle}")
    r = Route()
    for s in range(0, int(r.longueur), 40):
        p = r.a(s)
        bords = [float(r.a(s, e).centre[1] - p.centre[1]) for e in (-25, -12, -5, 5, 12, 25)]
        print(f"{s:5d} m  ({p.centre[0]:7.1f}, {p.centre[1]:5.1f}, {p.centre[2]:7.1f})  rayon {1 / max(abs(p.courbure), 1e-4):6.0f} m"
              f" vers la {'droite' if p.courbure > 0 else 'gauche'}  sol à −25/−12/−5/5/12/25 m : " + " ".join(f"{b:+.1f}" for b in bords))
