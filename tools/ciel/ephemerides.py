"""Phase 211 : tables du ciel de `se_astro`, ajustées sur l'éphéméride DE423 du JPL.

Écrit `crates/astro/src/tables.rs` (coefficients) et `crates/astro/tests/reference.json` (positions
de contrôle, calculées par Skyfield sans passer par nos tables).

    python3 -m venv v && v/bin/pip install numpy scipy de423 jplephem skyfield
    v/bin/python tools/ciel/ephemerides.py [tables | reference]
"""

import itertools
import json
import sys
from pathlib import Path

import de423
import numpy as np
from jplephem.ephem import Ephemeris
from scipy.optimize import least_squares
from skyfield.api import load, wgs84
from skyfield.nutationlib import mean_obliquity
from skyfield.vectorlib import VectorFunction

ROOT = Path(__file__).resolve().parents[2]
EPH = Ephemeris(de423)
AU = EPH.AU
TS = load.timescale(builtin=True)
J2000 = 2451545.0


def pos(name, jd, speed=False):
    jd = np.asarray(jd, float)
    whole = np.floor(jd)
    both = EPH.position_and_velocity(name, whole, jd - whole)
    return both if speed else both[0]


def bary(name, jd):
    """Position (km) et vitesse (km/j) depuis le barycentre du système solaire."""
    if name in ("earth", "moon"):
        p, v = pos("earthmoon", jd, True)
        q, w = pos("moon", jd, True)
        k = -1 / (1 + EPH.EMRAT) if name == "earth" else 1 - 1 / (1 + EPH.EMRAT)
        return p + k * q, v + k * w
    return pos(name, jd, True)


# --- Lune et soleil : séries autour des arguments usuels -----------------------------------


def moon_and_sun():
    jd = np.sort(np.random.default_rng(1).uniform(2415100, 2506000, 16000))
    t = (jd - J2000) / 36525
    precession = TS.tdb_jd(jd).P
    tilt = np.radians(mean_obliquity(jd) / 3600)

    def ecliptic(v):
        m = np.einsum("ijk,jk->ik", precession, v)
        c, s = np.cos(tilt), np.sin(tilt)
        return np.array([m[0], c * m[1] + s * m[2], -s * m[1] + c * m[2]])

    rad = np.radians
    d = rad(297.8501921 + 445267.1114034 * t - 0.0018819 * t**2)
    m = rad(357.5291092 + 35999.0502909 * t - 0.0001536 * t**2)
    q = rad(134.9633964 + 477198.8675055 * t + 0.0087414 * t**2)
    f = rad(93.2720950 + 483202.0175233 * t - 0.0036539 * t**2)
    v = ecliptic(pos("moon", jd))
    r = np.linalg.norm(v, axis=0)
    mean = 218.3164477 + 481267.88123421 * t - 0.0015786 * t**2
    lon = (np.degrees(np.arctan2(v[1], v[0])) - mean + 180) % 360 - 180
    lat = np.degrees(np.arcsin(v[2] / r))
    grid = itertools.product(range(-4, 5), range(-2, 3), range(-4, 5), range(-3, 4))
    combos = [c for c in grid if sum(map(abs, c)) <= 7 and c > (0, 0, 0, 0)]

    def fit(y, odd, wave, count, constant):
        kept = [c for c in combos if c[3] % 2 == odd]
        cols = [np.ones_like(t)] if constant else []
        k = len(cols)
        a = np.array(cols + [wave(c[0] * d + c[1] * m + c[2] * q + c[3] * f) for c in kept]).T
        x = np.linalg.lstsq(a, y, rcond=None)[0]
        best = np.argsort(-abs(x[k:]))[:count]
        a = a[:, list(range(k)) + [k + i for i in best]]
        x = np.linalg.lstsq(a, y, rcond=None)[0]
        return x[:k], [(kept[i], x[k + j]) for j, i in enumerate(best)], abs(y - a @ x).max()

    _, lon_t, e1 = fit(lon, 0, np.sin, 44, False)
    _, lat_t, e2 = fit(lat, 1, np.sin, 34, False)
    far, far_t, e3 = fit(r, 0, np.cos, 24, True)
    print(f"lune : {e1:.4f}° {e2:.4f}° {e3:.0f} km")

    s = ecliptic(bary("sun", jd)[0] - bary("earth", jd)[0])
    dist = np.linalg.norm(s, axis=0) / AU
    y = np.degrees(np.arctan2(s[1], s[0])) - (280.46646 + 36000.76983 * t + 0.0003032 * t**2)
    y = (y + 180) % 360 - 180
    ve = rad(50.416 + 58517.8039 * t) - rad(100.466 + 35999.373 * t)
    ej = rad(100.466 + 35999.373 * t) - rad(34.351 + 3034.9057 * t)
    a = [np.ones_like(t), np.sin(m), t * np.sin(m), np.sin(2 * m), np.sin(3 * m), np.sin(d)]
    a = np.array(a + [np.cos(ve), np.sin(ve), np.cos(2 * ve), np.sin(ej), np.sin(2 * ej)]).T
    x = np.linalg.lstsq(a, y, rcond=None)[0]
    b = np.array([np.ones_like(t), np.cos(m), t * np.cos(m), np.cos(2 * m)]).T
    z = np.linalg.lstsq(b, dist, rcond=None)[0]
    print(f"soleil : {abs(y - a @ x).max():.4f}°")
    return lon_t, lat_t, far[0], far_t, x, z


# --- Planètes : ellipses qui dérivent, plus les perturbations de Jupiter et de Saturne ------

GUESS = {
    "mercury": [0.3871, 0, 0.2056, 0, 7.005, 0, 252.25, 149472.674, 77.458, 0.16, 48.33, -0.125],
    "venus": [0.7233, 0, 0.0068, 0, 3.395, 0, 181.98, 58517.815, 131.6, 0.003, 76.68, -0.278],
    "mars": [1.5237, 0, 0.0934, 0, 1.85, -0.008, -4.553, 19140.303, -23.944, 0.444, 49.56, -0.293],
    "jupiter": [5.2029, 0, 0.0484, 0, 1.304, -0.002, 34.396, 3034.746, 14.728, 0.213, 100.474, 0.205],
    "saturn": [9.5367, 0, 0.0539, 0, 2.486, 0.002, 49.954, 1222.494, 92.599, -0.419, 113.662, -0.289],
}
PULLS = [(2, -5), (1, -1), (2, -2), (1, -2), (2, -3), (2, -4), (3, -3), (3, -5), (0, 1), (1, 0), (0, 2), (1, -3)]


def ellipse(p, t, extra):
    a, e, i, lon, peri, node = [p[2 * k] + p[2 * k + 1] * t for k in range(6)]
    mean = np.radians(lon + extra - peri)
    x = mean + e * np.sin(mean)
    for _ in range(8):
        x = x - (x - e * np.sin(x) - mean) / (1 - e * np.cos(x))
    u, v = a * (np.cos(x) - e), a * np.sqrt(1 - e * e) * np.sin(x)
    w, node, i = np.radians(peri - node), np.radians(node), np.radians(i)
    x, y = u * np.cos(w) - v * np.sin(w), u * np.sin(w) + v * np.cos(w)
    return np.array(
        [
            x * np.cos(node) - y * np.cos(i) * np.sin(node),
            x * np.sin(node) + y * np.cos(i) * np.cos(node),
            y * np.sin(i),
        ]
    )


def planets():
    jd = np.linspace(2432000, 2489000, 3000)
    t = (jd - J2000) / 36525
    c, s = np.cos(np.radians(23.43927944)), np.sin(np.radians(23.43927944))
    ju, sa = np.radians(34.35 + 3034.906 * t), np.radians(50.08 + 1222.114 * t)
    out = {}
    for name, guess in GUESS.items():
        v = (bary(name, jd)[0] - bary("sun", jd)[0]) / AU
        h = np.array([v[0], c * v[1] + s * v[2], -s * v[1] + c * v[2]])
        r = np.linalg.norm(h, axis=0)
        big = name in ("jupiter", "saturn")
        waves = [w(j * ju + k * sa) for j, k in PULLS for w in (np.sin, np.cos)] if big else []
        waves = np.array(waves).reshape(-1, len(t))
        m = len(waves)

        def gap(q):
            near = 1 + q[12 + m :] @ waves
            return ((ellipse(q[:12], t, q[12 : 12 + m] @ waves) * near - h) / r).ravel()

        scale = np.r_[[1, 1, 0.1, 0.1, 1, 1, 10, 10, 10, 10, 10, 10], np.ones(2 * m) * 0.01]
        q = least_squares(gap, np.r_[guess, np.zeros(2 * m)], x_scale=scale, max_nfev=400).x
        worst = np.degrees(np.linalg.norm(gap(q).reshape(3, -1), axis=0)).max()
        print(f"{name} : {worst:.4f}°")
        out[name] = (q[:12], q[12 : 12 + m], q[12 + m :])
    return out


def write_tables():
    lon, lat, far, dist, sun, radius = moon_and_sun()
    n = lambda v: f"{v:.8g}" if "." in f"{v:.8g}" or "e" in f"{v:.8g}" else f"{v:.8g}.0"
    lines = [
        "//! Écrit par `tools/ciel/ephemerides.py`, ne pas modifier à la main : séries ajustées sur",
        "//! l'éphéméride DE423 du JPL (1900 à 2149 pour la lune et le soleil, 1946 à 2103 pour les planètes).",
        "",
        "/// Terme d'une série de la lune : multiples de D, M, M′ et F, puis amplitude.",
        "pub(crate) type Term = ([i8; 4], f64);",
        "",
    ]

    def series(name, doc, terms):
        lines.append(f"/// {doc}")
        lines.append(f"pub(crate) const {name}: [Term; {len(terms)}] = [")
        lines.extend(f"    ({list(map(int, c))}, {n(v)})," for c, v in terms)
        lines.append("];")

    def row(name, doc, values):
        lines.append(f"/// {doc}")
        lines.append(f"pub(crate) const {name}: [f64; {len(values)}] = [")
        lines.extend(f"    {n(v)}," for v in values)
        lines.append("];")

    series("MOON_LONGITUDE", "Longitude de la lune (degrés, sinus).", lon)
    series("MOON_LATITUDE", "Latitude de la lune (degrés, sinus).", lat)
    lines.append("/// Distance moyenne de la lune (km).")
    lines.append(f"pub(crate) const MOON_FAR: f64 = {n(far)};")
    series("MOON_DISTANCE", "Distance de la lune (km, cosinus).", dist)
    row("SUN_LONGITUDE", "Longitude du soleil (degrés) : termes dans l'ordre de `sun_longitude`.", sun)
    row("SUN_DISTANCE", "Distance du soleil (ua).", radius)
    lines.append("/// Perturbations de Jupiter et de Saturne : multiples de leurs longitudes.")
    lines.append(f"pub(crate) const PULLS: [[i8; 2]; {len(PULLS)}] = {[list(p) for p in PULLS]};")
    for name, (orbit, turn, near) in planets().items():
        up = name.upper()
        row(up, "Demi-grand axe (ua), excentricité, inclinaison, longitude, périhélie et nœud (degrés), chacun suivi de sa dérive par siècle.", orbit)
        if len(turn):
            row(f"{up}_TURN", "Longitude (degrés) : sinus puis cosinus de chaque perturbation.", turn)
            row(f"{up}_NEAR", "Distance (part) : sinus puis cosinus de chaque perturbation.", near)
    (ROOT / "crates/astro/src/tables.rs").write_text("\n".join(lines) + "\n")


# --- Positions de contrôle ------------------------------------------------------------------


class Body(VectorFunction):
    """Corps de DE423 pour Skyfield."""

    def __init__(self, name, target):
        self.name, self.center, self.target = name, 0, target

    def _at(self, t):
        p, v = bary(self.name, t.tdb)
        shape = np.shape(t.tdb)
        p, v = p.reshape(3, *shape), v.reshape(3, *shape)
        return p / AU, v / AU, None, None


NAMES = ["sun", "moon", "mercury", "venus", "mars", "jupiter", "saturn"]
BODIES = {k: Body(k, i) for i, k in zip([10, 301, 199, 299, 499, 599, 699], NAMES)}
EARTH = Body("earth", 399)
RADIUS = {"sun": 696000.0, "moon": 1737.4}


def altaz(place, name, t):
    alt, az, dist = (EARTH + place).at(t).observe(BODIES[name]).apparent(deflectors=()).altaz()
    return alt.degrees, az.degrees, dist.km


def crossings(place, name, start):
    """Lever et coucher du bord supérieur (réfraction de 34′) dans les 24 h après `start` (JJ UT1)."""

    def height(ut):
        alt, _, km = altaz(place, name, TS.ut1_jd(ut))
        return alt + 34 / 60 + np.degrees(np.arcsin(RADIUS[name] / km))

    grid = start + np.linspace(0, 1, 145)
    h = height(grid)
    found = {"rise": None, "set": None}
    for i in np.nonzero(np.sign(h[1:]) != np.sign(h[:-1]))[0]:
        kind = "rise" if h[i + 1] > h[i] else "set"
        a, b = grid[i], grid[i + 1]
        for _ in range(16):
            m = (a + b) / 2
            a, b = (m, b) if (height(np.array([m]))[0] > 0) == (h[i] > 0) else (a, m)
        if found[kind] is None:
            found[kind] = a
    return found


def write_reference():
    rng = np.random.default_rng(211)
    cases = []
    for k in range(100):
        lat = float(rng.uniform(-59, 59) if k < 60 else rng.uniform(-88, 88))
        lon = float(rng.uniform(-180, 180))
        ut = float(rng.uniform(2433282.5, 2488069.5))
        place, t = wgs84.latlon(lat, lon), TS.ut1_jd(ut)
        seen = {b: [round(float(v), 5) for v in altaz(place, b, t)[:2]] for b in NAMES}
        moon = (EARTH + place).at(t).observe(BODIES["moon"]).apparent(deflectors=())
        phase = moon.fraction_illuminated(BODIES["sun"])
        case = dict(latitude=lat, longitude=lon, ut=ut, bodies=seen, moon_lit=round(float(phase), 5))
        if k < 60:
            case["sun_events"] = crossings(place, "sun", ut)
            case["moon_events"] = crossings(place, "moon", ut)
        cases.append(case)
    text = json.dumps(cases, separators=(",", ":")).replace("},{\"lat", "},\n{\"lat")
    (ROOT / "crates/astro/tests/reference.json").write_text(text + "\n")
    print("delta T", [(y, round(float(TS.ut1(y).delta_t), 1)) for y in range(1900, 2160, 10)])


if __name__ == "__main__":
    if "reference" not in sys.argv:
        write_tables()
    if "tables" not in sys.argv:
        write_reference()
