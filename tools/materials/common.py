"""Outils communs aux scripts qui construisent `crates/matter/data/`."""

import csv
import glob
import json
import math
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
SRC = sys.argv[1]
OUT = os.path.join(HERE, "..", "..", "crates", "matter", "data")
RAW = os.path.join(HERE, "raw")

UNITS = {
    "atomic_mass": "u", "density": "kg/m3", "young_modulus": "GPa", "poisson_ratio": "1",
    "yield_strength": "MPa", "tensile_strength": "MPa", "tensile_strength_perpendicular": "MPa",
    "compressive_strength": "MPa", "compressive_strength_perpendicular": "MPa",
    "bending_strength": "MPa", "shear_strength": "MPa", "fracture_toughness": "MPa.m^0.5",
    "hardness_mohs": "Mohs", "hardness_vickers": "MPa", "hardness_brinell": "MPa",
    "hardness_janka": "N", "specific_heat": "J/(kg.K)", "thermal_conductivity": "W/(m.K)",
    "thermal_expansion": "1e-6/K", "melting_point": "K", "boiling_point": "K",
    "electrical_resistivity": "ohm.m", "emissivity": "1", "ior": "1",
    "viscosity": "Pa.s", "surface_tension": "N/m", "yield_stress": "Pa",
    "viscosity_activation": "kJ/mol",
    "ignition_temperature": "K", "flash_point": "K", "heat_of_combustion": "MJ/kg",
    "heat_of_gasification": "MJ/kg", "heat_of_fusion": "kJ/kg", "heat_of_vaporization": "kJ/kg",
    "char_yield": "1", "soot_yield": "1", "radiant_fraction": "1",
}
# Écart toléré entre deux sources avant de parler de désaccord.
TOLERANCE = {"density": 0.10, "atomic_mass": 0.001, "melting_point": 0.03, "boiling_point": 0.05,
             "poisson_ratio": 0.15, "ior": 0.02, "young_modulus": 0.20, "specific_heat": 0.20,
             "thermal_conductivity": 0.25, "thermal_expansion": 0.25, "viscosity": 0.15, "surface_tension": 0.10,
             "ignition_temperature": 0.05, "heat_of_combustion": 0.15, "yield_stress": 0.5}
ROOM = 293.15


def raw(name, delimiter=";", header=None):
    with open(os.path.join(RAW, name), encoding="utf-8") as handle:
        lines = [line for line in handle if line.strip() and not line.startswith("#")]
    if header:
        return [dict(zip(header, row)) for row in csv.reader(lines, delimiter=delimiter)]
    return list(csv.DictReader(lines, delimiter=delimiter))


def num(value, digits=4):
    if value == 0:
        return "0.0"
    text = f"{value:.{digits}g}"
    value = float(text)
    if 1e-3 <= abs(value) < 1e7:
        text = repr(value)
    else:
        mantissa, exponent = f"{value:.{digits - 1}e}".split("e")
        mantissa = mantissa.rstrip("0").rstrip(".")
        text = f"{mantissa}{'' if '.' in mantissa else '.0'}e{int(exponent)}"
    return text


class Facts(dict):
    """Observations d'un matériau : propriété -> liste de (valeur, min, max, source, note, T)."""

    def add(self, prop, value, source, low=None, high=None, note=None, temperature=None):
        if value is None:
            return
        value = float(value)
        low = float(low) if low not in (None, "") else None
        high = float(high) if high not in (None, "") else None
        if low is not None and high is not None and low == high:
            low = high = None
        self.setdefault(prop, []).append((value, low, high, source, note, temperature))

    def span(self, prop, low, high, source, factor=1.0, note=None):
        if low in (None, "") or high in (None, ""):
            return
        low, high = float(low) * factor, float(high) * factor
        mid = (low + high) / 2 if low <= 0 or high / low < 10 else math.sqrt(low * high)
        self.add(prop, mid, source, low, high, note)


def merge(prop, seen):
    """Première source = valeur ; une source indépendante qui concorde la confirme."""
    value, low, high, source, note, temperature = seen[0]
    tolerance = TOLERANCE.get(prop, 0.30)
    check = None
    disagree = []
    for other, o_low, o_high, o_source, _, _ in seen[1:]:
        if o_source == source:
            continue
        inside = o_low is not None and o_low <= value <= o_high
        inside |= low is not None and low <= other <= high
        if inside or abs(other - value) <= tolerance * max(abs(value), abs(other)):
            if check is None or abs(other - value) < abs(check[0] - value):
                check = (other, o_source)
        else:
            disagree.append((other, o_low, o_high, o_source))
    if disagree:
        lows = [value, low if low is not None else value]
        highs = [value, high if high is not None else value]
        for other, o_low, o_high, _ in disagree:
            lows += [other, o_low if o_low is not None else other]
            highs += [other, o_high if o_high is not None else other]
        if check:
            lows.append(check[0])
            highs.append(check[0])
        low, high = min(lows), max(highs)
        names = ", ".join(sorted({d[3] for d in disagree}))
        note = (note + " ; " if note else "") + f"sources en désaccord, marge élargie ({names})"
    elif check and low is None and check[0] != value:
        low, high = sorted((value, check[0]))
    return value, low, high, source, note, temperature, check


def quantity(prop, seen, default_temperature=ROOM):
    value, low, high, source, note, temperature, check = merge(prop, seen)
    digits = 6 if prop in ("atomic_mass", "melting_point", "boiling_point", "density") else 4
    if prop == "ior" and value < 1.01:
        digits = 8  # un gaz : tout est dans les décimales
    parts = [f"value = {num(value, digits)}",
             f'unit = "{UNITS[prop]}"', f'source = "{source}"']
    if low is not None:
        written = float(num(value, digits))
        parts.append(f"range = [{num(min(low, written), 6)}, {num(max(high, written), 6)}]")
    if temperature and abs(temperature - default_temperature) > 0.5:
        parts.append(f"temperature = {num(temperature, 5)}")
    if check:
        parts.append(f'check = {{ value = {num(check[0], 6)}, source = "{check[1]}" }}')
    if note:
        parts.append(f"note = {json.dumps(note, ensure_ascii=False)}")
    return f"{prop} = {{ {', '.join(parts)} }}"


def write(path, text):
    path = os.path.join(OUT, path)
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8") as handle:
        handle.write(text)


HEADER = "# Fichier produit par tools/materials/import_sources.py : ne pas l'éditer à la main.\n"


def one(pattern):
    found = sorted(glob.glob(os.path.join(SRC, pattern), recursive=True))
    if not found:
        raise SystemExit(f"source introuvable : {pattern} (voir tools/materials/README.md)")
    return found[0]


WAVELENGTHS = [0.38 + 0.01 * i for i in range(41)]


def rii_file(path):
    root = os.path.join(SRC, "rii/database/data")
    full = os.path.join(root, path)
    if os.path.isdir(full):
        # Pas de choix imposé : premier jeu tabulé qui couvre tout le visible.
        for name in sorted(os.listdir(full)):
            if spectrum(os.path.join(path, name)):
                return os.path.join(path, name)
        return None
    if not os.path.exists(full):
        folder = os.path.dirname(full)
        raise SystemExit(f"spectre absent : {path} ; disponibles : {os.listdir(folder) if os.path.isdir(folder) else 'dossier absent'}")
    return path


def spectrum(path, partial=False):
    """n et k de 380 à 780 nm ; `partial` : `None` là où la mesure manque, au lieu de tout refuser."""
    import yaml
    with open(os.path.join(SRC, "rii/database/data", path), encoding="utf-8") as handle:
        page = yaml.safe_load(handle)
    n_of = k_of = None
    for block in page["DATA"]:
        kind = block["type"]
        if kind.startswith("tabulated"):
            rows = [[float(x) for x in line.split()] for line in block["data"].strip().splitlines()]
            rows.sort()
            cols = {"tabulated nk": (1, 2), "tabulated n": (1, None), "tabulated k": (None, 1)}[kind]
            if cols[0]:
                n_of = (rows, cols[0])
            if cols[1]:
                k_of = (rows, cols[1])
        else:
            limits = [float(x) for x in str(block["wavelength_range"]).split()]
            n_of = (int(kind.split()[1]), [float(x) for x in str(block["coefficients"]).split()], limits)

    def interpolate(table, w):
        rows, col = table
        if w < rows[0][0] - 0.021 or w > rows[-1][0] + 0.021:
            return None
        for a, b in zip(rows, rows[1:]):
            if a[0] <= w <= b[0]:
                t = (w - a[0]) / (b[0] - a[0]) if b[0] > a[0] else 0
                return a[col] + t * (b[col] - a[col])
        return rows[0][col] if w < rows[0][0] else rows[-1][col]

    def formula(w):
        kind, c, limits = n_of
        if w < limits[0] - 0.061 or w > limits[1] + 0.021:
            return None
        c = c + [0.0] * 20
        if kind == 1:
            return math.sqrt(1 + c[0] + sum(c[i] * w * w / (w * w - c[i + 1] ** 2) for i in range(1, 17, 2)))
        if kind == 2:
            return math.sqrt(1 + c[0] + sum(c[i] * w * w / (w * w - c[i + 1]) for i in range(1, 17, 2)))
        if kind == 3:
            return math.sqrt(c[0] + sum(c[i] * w ** c[i + 1] for i in range(1, 17, 2)))
        if kind == 4:
            n2 = c[0] + sum(c[i] * w ** c[i + 1] / (w * w - c[i + 2] ** c[i + 3]) for i in (1, 5))
            return math.sqrt(n2 + sum(c[i] * w ** c[i + 1] for i in range(9, 17, 2)))
        if kind == 5:
            return c[0] + sum(c[i] * w ** c[i + 1] for i in range(1, 11, 2))
        if kind == 6:
            return 1 + c[0] + sum(c[i] / (c[i + 1] - w ** -2) for i in range(1, 11, 2) if c[i + 1])
        raise SystemExit(f"formule {kind} non prise en charge : {path}")

    if n_of is None:
        return None
    ns = [interpolate(n_of, w) if isinstance(n_of[0], list) else formula(w) for w in WAVELENGTHS]
    ks = [interpolate(k_of, w) if k_of else 0.0 for w in WAVELENGTHS]
    if not partial and (None in ns or None in ks):
        return None
    reference = re.sub(r"<[^>]+>", "", page.get("REFERENCES", "")).strip()
    reference = " ".join(reference.split())[:220]
    return ns, ks, reference, bool(k_of)
