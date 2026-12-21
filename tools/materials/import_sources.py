"""Construit `crates/matter/data/` à partir des sources libres téléchargées.

    python3 -I tools/materials/import_sources.py <dossier des sources>

Ce script n'invente rien : une propriété absente des sources reste absente du fichier,
et le moteur la rapporte « inconnue ». Les sources attendues sont décrites dans README.md.
"""

import ast
import csv
import gzip
import glob
import json
import math
import os
import re
import sqlite3
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
from catalog import CATALOG  # noqa: E402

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
}
# Écart toléré entre deux sources avant de parler de désaccord.
TOLERANCE = {"density": 0.10, "atomic_mass": 0.001, "melting_point": 0.03, "boiling_point": 0.05,
             "poisson_ratio": 0.15, "ior": 0.02, "young_modulus": 0.20, "specific_heat": 0.20,
             "thermal_conductivity": 0.25, "thermal_expansion": 0.25}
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
    parts = [f"value = {num(value, 6 if prop in ('atomic_mass', 'melting_point', 'boiling_point', 'density') else 4)}",
             f'unit = "{UNITS[prop]}"', f'source = "{source}"']
    if low is not None:
        parts.append(f"range = [{num(min(low, value), 6)}, {num(max(high, value), 6)}]")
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

# --- Lecture des sources ---------------------------------------------------------------------


def one(pattern):
    found = sorted(glob.glob(os.path.join(SRC, pattern), recursive=True))
    if not found:
        raise SystemExit(f"source introuvable : {pattern} (voir tools/materials/README.md)")
    return found[0]


with open(one("x/materials_compendium/**/MaterialsCompendium.json"), encoding="utf-8") as handle:
    PNNL = {e["Name"]: float(e["Density"]) * 1000 for e in json.load(handle)["data"]}

XRAYDB = {}
with open(one("x/xraydb/xraydb/materials.dat"), encoding="utf-8") as handle:
    for line in handle:
        cells = [c.strip() for c in line.split("|")]
        if len(cells) == 4 and not line.startswith("#"):
            XRAYDB[cells[0]] = float(cells[1]) * 1000


def literal_tables(path):
    """Lit les dictionnaires constants d'un module Python sans l'exécuter."""
    with open(path, encoding="utf-8") as handle:
        tree = ast.parse(handle.read())
    tables = {}
    for node in tree.body:
        if isinstance(node, ast.Assign) and isinstance(node.value, ast.Dict):
            try:
                tables[node.targets[0].id] = ast.literal_eval(node.value)
            except ValueError:
                pass
    return tables


INSULATION = literal_tables(one("x/ht/ht/insulation.py"))
EN12524 = INSULATION["building_materials"]
ASHRAE = {k: v for name, table in INSULATION.items() if name.startswith("ASHRAE_") for k, v in table.items()}


def tsv(name):
    with open(one(f"nico/materials/{name}"), encoding="utf-8") as handle:
        rows = list(csv.reader(handle, delimiter="\t"))
    head = rows[0]
    return {r[0].strip(): dict(zip(head, r)) for r in rows[1:] if r and r[0].strip()}


NICO = tsv("common_materials.tsv")
NICO_BIO = tsv("biological_materials.tsv")

with open(one("pba/deploy/materials.json"), encoding="utf-8") as handle:
    PBA = {e["name"]: e for e in json.load(handle)}

ABSORPTION = {}
with open(one("x/pyroomacoustics/**/materials.json"), encoding="utf-8") as handle:
    for group in json.load(handle)["absorption"].values():
        ABSORPTION.update(group)

FC_ROOT = os.path.join(SRC, "fc/src/Mod/Material/Resources/Materials/Standard")


def fc_card(name):
    with open(os.path.join(FC_ROOT, name + ".FCMat"), encoding="utf-8-sig") as handle:
        text = handle.read()
    if "matweb" in text.lower():
        raise SystemExit(f"{name} : fiche tirée de MatWeb, redistribution interdite")
    return {k: v for k, v in re.findall(r'^\s+(\w+): "([^"\n]*)"', text, re.M)}


FC_SCALE = {"kg/m^3": 1, "GPa": 1, "MPa": 1, "kPa": 1e-3, "J/kg/K": 1, "W/m/K": 1, "µm/m/K": 1,
            "um/m/K": 1, "m/m/K": 1e6, "": 1}


def fc_facts(facts, card, source="freecad"):
    if "copper.org" in card.get("SourceURL", ""):
        source = "cda-144-8"

    def read(key):
        match = re.match(r"^\s*([-+0-9.eE]+)\s*(.*)$", card.get(key, ""))
        if not match or float(match[1]) == 0:
            return None
        unit = match[2].strip().replace("μ", "µ")
        if unit not in FC_SCALE:
            raise SystemExit(f"unité FreeCAD inconnue : {key} = {card[key]}")
        return float(match[1]) * FC_SCALE[unit], unit

    for key, prop in (("Density", "density"), ("PoissonRatio", "poisson_ratio"), ("YieldStrength", "yield_strength"),
                      ("UltimateTensileStrength", "tensile_strength"), ("CompressiveStrength", "compressive_strength"),
                      ("SpecificHeat", "specific_heat"), ("ThermalConductivity", "thermal_conductivity"),
                      ("ThermalExpansionCoefficient", "thermal_expansion")):
        got = read(key)
        if got:
            facts.add(prop, got[0], source)
    got = read("YoungsModulus")
    if got:
        facts.add("young_modulus", got[0] / (1 if got[1] == "GPa" else 1000), source)
    match = re.match(r"^([0-9.]+) MS/m$", card.get("ElectricalConductivity", ""))
    if match:
        facts.add("electrical_resistivity", 1 / (float(match[1]) * 1e6), source)


def nico_facts(facts, row):
    source = "ashby-ranges"
    brittle = "ceramics" in row["Category"]
    for low, prop, factor in (("Young Modulus", "young_modulus", 1), ("Density", "density", 1),
                              ("Yield Strength", "compressive_strength" if brittle else "yield_strength", 1),
                              ("Tensile Strength", "tensile_strength", 1),
                              ("Fracture Toughness", "fracture_toughness", 1),
                              ("Thermal Conductivity", "thermal_conductivity", 1),
                              ("Thermal Expansion", "thermal_expansion", 1),
                              ("Resistivity", "electrical_resistivity", 1e-8)):
        a, b = row[f"{low} low"], row[f"{low} high"]
        if a and b and float(a) > float(b):
            a, b = b, a
        facts.span(prop, a, b, source, factor)


def nicobio_facts(facts, row):
    source = "biological-materials"
    if row["Material"] == "Silk (cocoon)":
        # 0,007 GPa pour une soie qui tient 600 MPa : erreur d'unité probable de la table, valeur écartée.
        row = {**row, "Young Low (GPa)": "", "Young High (Gpa)": ""}
    for a, b, prop in (("Young Low (GPa)", "Young High (Gpa)", "young_modulus"),
                       ("Fracture toughness Low (MPa m^1/2)", "Fracture toughness High (MPa m^1/2)", "fracture_toughness"),
                       ("Tensile strength low (Mpa)", "Tensile strength high (Mpa)", "tensile_strength"),
                       ("Compressive strength low (Mpa)", "Compressive strength high (Mpa)", "compressive_strength"),
                       ("Density low", "Density high", "density")):
        facts.span(prop, row[a], row[b], source)


# --- Éléments --------------------------------------------------------------------------------

ELEMENTS_FR = """Hydrogène Hélium Lithium Béryllium Bore Carbone Azote Oxygène Fluor Néon Sodium Magnésium
Aluminium Silicium Phosphore Soufre Chlore Argon Potassium Calcium Scandium Titane Vanadium Chrome Manganèse Fer
Cobalt Nickel Cuivre Zinc Gallium Germanium Arsenic Sélénium Brome Krypton Rubidium Strontium Yttrium Zirconium
Niobium Molybdène Technétium Ruthénium Rhodium Palladium Argent Cadmium Indium Étain Antimoine Tellure Iode Xénon
Césium Baryum Lanthane Cérium Praséodyme Néodyme Prométhium Samarium Europium Gadolinium Terbium Dysprosium Holmium
Erbium Thulium Ytterbium Lutécium Hafnium Tantale Tungstène Rhénium Osmium Iridium Platine Or Mercure Thallium Plomb
Bismuth Polonium Astate Radon Francium Radium Actinium Thorium Protactinium Uranium Neptunium Plutonium Américium
Curium Berkélium Californium Einsteinium Fermium Mendélévium Nobélium Lawrencium Rutherfordium Dubnium Seaborgium
Bohrium Hassium Meitnerium Darmstadtium Roentgenium Copernicium Nihonium Flérovium Moscovium Livermorium Tennesse
Oganesson""".split()
assert len(ELEMENTS_FR) == 118

with gzip.open(one("x/pymatgen_core/pymatgen/core/periodic_table.json.gz"), "rt", encoding="utf-8") as handle:
    PYMATGEN = json.load(handle)
    PYMATGEN = PYMATGEN.get("data", PYMATGEN) if "Fe" not in PYMATGEN else PYMATGEN

# Spectres mesurés n(λ), k(λ) : identifiant -> (fichier n, fichier k éventuel).
NK = "main/{}/nk/{}.yml"
SPECTRA = {"aluminium": ("Al", "Rakic"), "silver": ("Ag", "Johnson"), "gold": ("Au", "Johnson"), "copper": ("Cu", "Johnson"),
           "iron": ("Fe", "Johnson"), "titanium": ("Ti", "Johnson"), "nickel": ("Ni", "Johnson"), "chromium": ("Cr", "Johnson"),
           "cobalt": ("Co", "Johnson"), "manganese": ("Mn", "Johnson"), "vanadium": ("V", "Johnson"), "palladium": ("Pd", "Johnson"),
           "platinum": ("Pt", "Werner"), "tantalum": ("Ta", "Werner"), "molybdenum": ("Mo", "Werner"), "bismuth": ("Bi", "Werner"),
           "tungsten": ("W", "Weaver"), "zinc": ("Zn", "Werner"), "lead": ("Pb", "Mathewson-298K"), "lithium": ("Li", "Mathewson-298K"),
           "indium": ("In", "Mathewson-298K"), "calcium": ("Ca", "Mathewson"), "magnesium": ("Mg", "Palm"), "sodium": ("Na", "Inagaki"),
           "potassium": ("K", "Smith"), "rubidium": ("Rb", "Smith"), "caesium": ("Cs", "Smith"), "zirconium": ("Zr", "Querry"),
           "niobium": ("Nb", "Weaver"), "rhodium": ("Rh", "Weaver"), "osmium": ("Os", None), "iridium": ("Ir", None),
           "beryllium": ("Be", "Rakic-LD"), "mercury": ("Hg", "Inagaki"), "silicon": ("Si", "Aspnes"), "germanium": ("Ge", "Aspnes"),
           "graphite": ("C", "Djurisic-o"), "diamond": ("C", "Phillip"), "selenium": ("Se", "Ciesielski"), "tellurium": ("Te", "Ciesielski"),
           "boron": ("B", "Morita"), "fused_silica": ("SiO2", "Malitson"), "quartz": ("SiO2", "Ghosh-o"), "sapphire": ("Al2O3", "Malitson-o"),
           "ice": ("H2O", "Warren-2008"), "halite": ("NaCl", "Li"), "fluorite": ("CaF2", "Malitson"), "calcite": ("CaCO3", "Ghosh-o"),
           "rutile": ("TiO2", "Devore-o"), "zirconia": ("ZrO2", None), "silicon_carbide": ("SiC", None)}
SPECTRA = {k: (NK.format(d, f) if f else f"main/{d}/nk") for k, (d, f) in SPECTRA.items()}
SPECTRA |= {
    "stainless_austenitic": "other/alloys/stainless steel/nk/Karlsson-austenitic.yml",
    "stainless_ferritic": "other/alloys/stainless steel/nk/Karlsson-ferritic.yml",
    "brass_70_30": "other/alloys/Cu-Zn/nk/Querry-Cu70Zn30.yml",
    "brass_85_15": "other/alloys/Cu-Zn/nk/Querry-Cu85Zn15.yml",
    "brass_90_10": "other/alloys/Cu-Zn/nk/Querry-Cu90Zn10.yml",
    "soda_lime": "glass/misc/soda-lime/nk/Rubin-clear.yml",
    "soda_lime_bronze": "glass/misc/soda-lime/nk/Rubin-bronze.yml",
    "soda_lime_green": "glass/misc/soda-lime/nk/Rubin-green.yml",
    "soda_lime_grey": "glass/misc/soda-lime/nk/Rubin-grey.yml",
    "bk7": "specs/schott/optical/N-BK7.yml",
    "pmma": "organic/(C5H8O2)n - poly(methyl methacrylate)/nk/Sultanova.yml",
    "polycarbonate": "organic/(C16H14O3)n - polycarbonate/nk/Sultanova.yml",
    "polystyrene": "organic/(C8H8)n - polystyrene/nk/Sultanova.yml",
    "pet": "organic/(C10H8O4)n - polyethylene terephthalate/nk/Zhang.yml",
}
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


def spectrum(path):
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
        raise SystemExit(f"formule {kind} non prise en charge : {path}")

    if n_of is None:
        return None
    ns = [interpolate(n_of, w) if isinstance(n_of[0], list) else formula(w) for w in WAVELENGTHS]
    ks = [interpolate(k_of, w) if k_of else 0.0 for w in WAVELENGTHS]
    if None in ns or None in ks:
        return None
    reference = re.sub(r"<[^>]+>", "", page.get("REFERENCES", "")).strip()
    reference = " ".join(reference.split())[:220]
    return ns, ks, reference, bool(k_of)


IOR = {}
spectra_text = HEADER + """# Indices optiques complexes mesurés, de 380 à 780 nm tous les 10 nm.
# n : indice, k : extinction. Données de refractiveindex.info (CC0), auteur cité pour chaque spectre.
version = 1
wavelength_nm = { start = 380.0, step = 10.0, count = 41 }
"""
for ident, path in SPECTRA.items():
    path = rii_file(path)
    if path is None:
        print("pas de spectre visible complet :", ident)
        continue
    data = spectrum(path)
    if data is None:
        print("spectre incomplet :", ident, path)
        continue
    ns, ks, reference, has_k = data
    IOR[ident] = (ns[21], max(ks))
    spectra_text += f"""
[spectrum.{ident}]
source = "refractiveindex"
page = {json.dumps(path, ensure_ascii=False)}
reference = {json.dumps(reference, ensure_ascii=False)}
extinction_measured = {str(has_k).lower()}
n = [{', '.join(num(x) for x in ns)}]
k = [{', '.join(num(x, 3) for x in ks)}]
"""
write("spectra.toml", spectra_text)

ELEMENT_SPECTRUM = {13: "aluminium", 6: "graphite", 55: "caesium"}
elements_text = HEADER + "# Les 118 éléments. Une propriété absente n'a jamais été mesurée (ou n'est pas dans nos sources) : « inconnue ».\nversion = 1\ntemperature = 298.15\n"
element_facts = {}
database = sqlite3.connect(one("mx/mendeleev/elements.db"))
rows = database.execute("select atomic_number, symbol, name, atomic_weight, density, specific_heat_capacity, thermal_conductivity, is_radioactive, lattice_structure, period, group_id from elements order by atomic_number").fetchall()
phases = {}
for z, tb, tm, allotrope, sublimates in database.execute("select atomic_number, boiling_point, melting_point, allotrope, is_sublimation_point from phasetransitions"):
    if z in phases and allotrope not in ("white", "graphite", "gray" if z == 34 else "white"):
        continue
    phases[z] = (tm, tb, sublimates)
for z, symbol, name, mass, density, heat, conductivity, radioactive, lattice, period, group in rows:
    facts = Facts()
    other = PYMATGEN[symbol]

    def pmg(key, factor=1.0):
        value = other.get(key)
        return value * factor if isinstance(value, (int, float)) and not isinstance(value, bool) else None

    tm, tb, sublimates = phases.get(z, (None, None, None))
    predicted = z >= 100
    facts.add("atomic_mass", mass, "mendeleev", note="isotope le plus stable" if radioactive and z not in (83, 90, 91, 92) else None)
    if not radioactive or z in (83, 90, 91, 92):
        facts.add("atomic_mass", pmg("Atomic mass"), "pymatgen")
    never_weighed = z in (85, 87) or z >= 99
    gas = (tb or 1e9) < 298.15
    if not never_weighed:
        # mendeleev donne les gaz en g/L sous l'unité g/cm3 : la colonne est déjà en g/cm3.
        facts.add("density", density * 1000 if density else None, "mendeleev")
        if not gas:
            facts.add("density", pmg("Density of solid"), "pymatgen")
    if not predicted:
        facts.add("melting_point", tm, "mendeleev")
        facts.add("melting_point", pmg("Melting point"), "pymatgen")
        if sublimates:
            facts.add("boiling_point", tb, "mendeleev", note="point de sublimation à pression normale")
        else:
            facts.add("boiling_point", tb, "mendeleev")
            facts.add("boiling_point", pmg("Boiling point"), "pymatgen")
    facts.add("specific_heat", heat * 1000 if heat else None, "mendeleev")
    if z == 6:
        facts.add("thermal_conductivity", pmg("Thermal conductivity"), "pymatgen", note="graphite")
    else:
        facts.add("thermal_conductivity", conductivity, "mendeleev")
        facts.add("thermal_conductivity", pmg("Thermal conductivity"), "pymatgen")
    if z < 99:
        for key, prop, factor in (("Youngs modulus", "young_modulus", 1), ("Poissons ratio", "poisson_ratio", 1),
                                  ("Vickers hardness", "hardness_vickers", 1), ("Brinell hardness", "hardness_brinell", 1),
                                  ("Mineral hardness", "hardness_mohs", 1), ("Electrical resistivity", "electrical_resistivity", 1),
                                  ("Coefficient of linear thermal expansion", "thermal_expansion", 1e6)):
            value = pmg(key, factor)
            if value and value > 0:
                facts.add(prop, value, "pymatgen")
    # Brinell et Vickers en MPa sont proches ; un facteur 5 ou plus trahit une erreur d'unité (Pd, Ag, Au).
    if "hardness_vickers" in facts and "hardness_brinell" in facts:
        ratio = facts["hardness_brinell"][0][0] / facts["hardness_vickers"][0][0]
        if not 0.2 < ratio < 5:
            del facts["hardness_brinell"]
    # Valeurs de mendeleev qui décrivent une autre phase (vapeur, soufre alpha) : l'autre source d'abord.
    for number, prop in ((35, "thermal_conductivity"), (52, "thermal_conductivity"), (16, "melting_point")):
        if z == number:
            facts[prop].sort(key=lambda seen: seen[3] != "pymatgen")
    slug = {"Aluminum": "aluminium", "Cesium": "caesium", "Sulfur": "sulfur"}.get(name, name.lower())
    spectrum_id = ELEMENT_SPECTRUM.get(z, slug)
    spectrum_id = spectrum_id if spectrum_id in IOR else None
    if tm and tb:
        state = "gas" if tb < 298.15 else "liquid" if tm < 298.15 else "solid"
    elif predicted or z in (85, 87):
        state = "unknown"
    else:
        state = "gas" if gas else "solid"
    state = {2: "gas", 6: "solid", 33: "solid"}.get(z, state)
    element_facts[z] = (slug, name, facts, spectrum_id, state, group)
    elements_text += f'\n[[element]]\nnumber = {z}\nsymbol = "{symbol}"\nid = "{slug}"\nname_fr = "{ELEMENTS_FR[z - 1]}"\nname_en = "{ {"Aluminum": "Aluminium", "Cesium": "Caesium"}.get(name, name)}"\nperiod = {period}\n'
    if group:
        elements_text += f"group = {group}\n"
    elements_text += f'state = "{state}"\nradioactive = {str(bool(radioactive)).lower()}\n'
    if spectrum_id:
        elements_text += f'spectrum = "{spectrum_id}"\n'
    for prop in UNITS:
        if prop in facts:
            elements_text += quantity(prop, facts[prop], 298.15) + "\n"
write("elements.toml", elements_text)

# --- Matériaux -------------------------------------------------------------------------------

MATERIALS = {}
IMPLIED_POISSON = {}


def srgb_to_linear(text):
    out = []
    for i in (1, 3, 5):
        c = int(text[i:i + 2], 16) / 255
        out.append(c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4)
    return out


def lab_to_linear(L, a, b):
    """CIELAB (D65) vers sRVB linéaire, borné à la gamme affichable."""
    fy = (L + 16) / 116
    fx, fz = fy + a / 500, fy - b / 200

    def f(t):
        return t ** 3 if t > 6 / 29 else 3 * (6 / 29) ** 2 * (t - 4 / 29)
    x, y, z = 0.95047 * f(fx), f(fy), 1.08883 * f(fz)
    rgb = (3.2406 * x - 1.5372 * y - 0.4986 * z, -0.9689 * x + 1.8758 * y + 0.0415 * z, 0.0557 * x - 0.2040 * y + 1.0570 * z)
    return [min(1, max(0, c)) for c in rgb]


def emit(ident, fr, en, family, tags, facts, *, aliases=(), latin=None, spectrum_id=None, spectrum_note=None,
         color=None, color_source=None, color_note=None, shading="standard", pattern="none", finish="raw",
         sound=None, element=None, temperature=ROOM):
    lines = ["[[material]]", f'id = "{ident}"', f"name_fr = {json.dumps(fr, ensure_ascii=False)}",
             f"name_en = {json.dumps(en, ensure_ascii=False)}"]
    if aliases:
        lines.append(f"aliases = {json.dumps(list(aliases), ensure_ascii=False)}")
    if latin:
        lines.append(f'latin = "{latin}"')
    if element:
        lines.append(f"element = {element}")
    lines.append(f"tags = {json.dumps(tags)}")
    if abs(temperature - ROOM) > 0.5:
        lines.append(f"temperature = {num(temperature, 5)}")
    lines.append(f'finish = "{finish}"')
    if shading != "standard":
        lines.append(f'shading = "{shading}"')
    if pattern != "none":
        lines.append(f'pattern = "{pattern}"')
    if spectrum_id:
        lines.append(f'spectrum = "{spectrum_id}"')
        if spectrum_note:
            lines.append(f"spectrum_note = {json.dumps(spectrum_note, ensure_ascii=False)}")
    if color:
        text = f'color = {{ value = [{", ".join(num(c, 3) for c in color)}], unit = "sRGB linear", source = "{color_source}"'
        if color_source == "simpleengine":
            text += ", estimated = true"
        if color_note:
            text += f", note = {json.dumps(color_note, ensure_ascii=False)}"
        lines.append(text + " }")
    if sound:
        entry = ABSORPTION[sound]
        lines.append(f'sound_absorption = {{ value = [{", ".join(num(c, 3) for c in entry["coeffs"])}], unit = "1 (125 Hz à {[4, 4, 4, 4, 4, 4, 8][len(entry["coeffs"]) - 1]} kHz)", source = "vorlander", note = {json.dumps(entry["description"], ensure_ascii=False)} }}')
    for prop in UNITS:
        if prop in facts:
            lines.append(quantity(prop, facts[prop], temperature))
    if any(e[0] == ident for es in MATERIALS.values() for e in es):
        raise SystemExit(f"identifiant en double : {ident}")
    MATERIALS.setdefault(family, []).append((ident, "\n".join(lines)))


LITERATURE = {}
for row in raw("literature.csv", header=["id", "prop", "value", "low", "high", "source"]):
    LITERATURE.setdefault(row["id"], []).append(row)

for entry in CATALOG:
    refs, facts = entry["refs"], Facts()
    if refs.get("pnnl"):
        facts.add("density", PNNL[refs["pnnl"]], "pnnl-15870")
    if refs.get("en12524"):
        rho, k, cp = EN12524[refs["en12524"]]
        facts.add("density", rho, "en-12524")
        facts.add("thermal_conductivity", k, "en-12524")
        facts.add("specific_heat", cp, "en-12524", note="valeur de calcul arrondie de la norme")
    if refs.get("ashrae"):
        rho, cp, k, resistance, thickness = ASHRAE[refs["ashrae"]]
        facts.add("density", rho, "ashrae")
        facts.add("specific_heat", cp, "ashrae")
        if k is None and resistance and thickness:
            k = thickness / 1000 / resistance
        facts.add("thermal_conductivity", k, "ashrae")
    if refs.get("xraydb"):
        facts.add("density", XRAYDB[refs["xraydb"]], "xraydb")
    if refs.get("fc"):
        fc_facts(facts, fc_card(refs["fc"]))
    for row in LITERATURE.pop(entry["id"], []):
        facts.add(row["prop"], row["value"], row["source"], row["low"], row["high"])
    if refs.get("nicobio"):
        nicobio_facts(facts, NICO_BIO[refs["nicobio"]])
    if refs.get("nico"):
        nico_facts(facts, NICO[refs["nico"]])
    nk = refs.get("nk")
    color = source = None
    if refs.get("pba"):
        card = PBA[refs["pba"]]
        color, source = card["color"], "physicallybased"
        if card.get("density") and not refs.get("nicobio") and entry["id"] not in ("snow_soft", "snow_settled", "snow_compacted", "snow_fresh", "sand"):
            low_high = card["density"]
            if isinstance(low_high, list):
                facts.span("density", low_high[0], low_high[1], "physicallybased")
            else:
                facts.add("density", low_high, "physicallybased")
        if isinstance(card.get("ior"), (int, float)) and not nk:
            facts.add("ior", card["ior"], "physicallybased")
    elif entry["rgb"]:
        color, source = srgb_to_linear(entry["rgb"]), "simpleengine"
    if nk and nk not in IOR:
        raise SystemExit(f"{entry['id']} : spectre {nk} absent")
    if nk and entry["shading"] == "glass":
        facts.add("ior", IOR[nk][0], "refractiveindex", note="à 590 nm")
    emit(entry["id"], entry["fr"], entry["en"], entry["family"], entry["tags"], facts, aliases=entry["aliases"],
         spectrum_id=nk, spectrum_note=refs.get("nk_note"), color=color, color_source=source,
         color_note="couleur d'affichage choisie, non mesurée" if source == "simpleengine" else None,
         shading=entry["shading"], pattern=entry["pattern"], finish=entry["finish"], sound=refs.get("sound"),
         temperature=refs.get("t", ROOM))
if LITERATURE:
    raise SystemExit(f"valeurs de literature.csv sans matériau : {sorted(LITERATURE)}")

# Aciers et fontes des normes européennes, alliages de cuivre de la CDA.
done = {e["refs"].get("fc") for e in CATALOG}
CAST = {"GJL": "Fonte à graphite lamellaire", "GJS": "Fonte à graphite sphéroïdal", "GJMB": "Fonte malléable à cœur noir", "GJMW": "Fonte malléable à cœur blanc"}
for path in sorted(glob.glob(os.path.join(FC_ROOT, "Metal/Steel/Steel-*.FCMat"))):
    name = os.path.basename(path)[6:-6]
    card_name = f"Metal/Steel/Steel-{name}"
    if card_name in done or name in ("Generic", "S335JO", "S335JR", "S335N"):  # S335 : coquille pour S355
        continue
    facts = Facts()
    fc_facts(facts, fc_card(card_name))
    cast = next((label for code, label in CAST.items() if f"-{code}-" in name), None)
    stainless = name.startswith("X")
    ident = "steel_" + re.sub(r"[^a-z0-9]+", "_", name.lower()).strip("_")
    if cast:
        ident = "cast_iron_" + name.lower().replace("en-", "").replace("-", "_")
        emit(ident, f"{cast} {name}", f"Cast iron {name}", "metal", ["cast_iron", "iron", "metal"], facts, spectrum_id="iron",
             spectrum_note="spectre du fer pur, élément principal", finish="cast")
    else:
        emit(ident, f"Acier {'inoxydable ' if stainless else ''}{name}", f"{'Stainless steel' if stainless else 'Steel'} {name}", "metal",
             (["stainless_steel"] if stainless else []) + ["steel", "metal"], facts, aliases=[name],
             spectrum_id="stainless_austenitic" if stainless else "stainless_ferritic",
             spectrum_note="spectre de l'acier inoxydable le plus proche mesuré", finish="brushed")
COPPERS = {"102": "Cuivre sans oxygène C10200", "122a": "Cuivre désoxydé C12200 recuit", "122b": "Cuivre désoxydé C12200 écroui", "150": "Cuivre au zirconium C15000",
           "220": "Bronze commercial C22000", "230": "Laiton rouge C23000", "443": "Laiton amirauté C44300", "464": "Laiton naval C46400", "510": "Bronze phosphoreux C51000",
           "614": "Bronze d'aluminium C61400", "647": "Bronze au silicium et nickel C64700", "655": "Bronze au silicium C65500", "706": "Cupronickel 90/10 C70600",
           "715": "Cupronickel 70/30 C71500", "955": "Bronze d'aluminium moulé C95500"}
COPPER_SPECTRA = {"102": "copper", "122a": "copper", "122b": "copper", "150": "copper", "220": "brass_90_10", "230": "brass_85_15"}
COPPER_RGB = {"443": "#c9a65a", "464": "#c7a34f", "510": "#b9855b", "614": "#c3a052", "647": "#b98a62", "655": "#b88b5d", "706": "#b9a192", "715": "#b8b0a6", "955": "#bd9a4e"}
for code, label in COPPERS.items():
    facts = Facts()
    fc_facts(facts, fc_card(f"Metal/Copper/Copper-{code}"))
    spec = COPPER_SPECTRA.get(code)
    emit(f"copper_c{code}00" if code[-1].isdigit() else f"copper_c{code[:-1]}00_{ {'a': 'annealed', 'b': 'hard'}[code[-1]]}", label, f"Copper alloy C{code[:3]}00" + {"a": " annealed", "b": " cold drawn"}.get(code[-1], ""),
         "metal", (["copper"] if spec == "copper" else ["brass"] if code in ("230", "443", "464") else ["bronze"]) + ["copper_alloy", "metal"], facts,
         spectrum_id=spec, color=None if spec else srgb_to_linear(COPPER_RGB[code]), color_source=None if spec else "simpleengine",
         color_note=None if spec else "couleur d'affichage choisie, non mesurée", finish="brushed")

# Éléments solides utilisables comme matière d'un objet.
EXTRA_TAGS = {13: ["aluminium"], 79: ["gold"], 78: ["platinum"], 47: ["silver"], 29: ["copper"], 26: ["iron", "steel"], 30: ["zinc"], 82: ["lead"], 28: ["nickel"], 12: ["magnesium"], 22: ["titanium"], 74: ["tungsten"], 40: ["zirconium"]}
SOLID_ELEMENTS = [z for z in element_facts if element_facts[z][4] == "solid" and z <= 92 and z not in (1, 6, 43, 61, 84, 85, 87, 88, 89, 91) and "density" in element_facts[z][2]]
ELEMENT_COLOR = {15: "#e8e2c4", 16: "#e2cf3f", 53: "#3a3344", 33: "#5d5e62", 50: "#c9c8c4"}
for z in SOLID_ELEMENTS:
    slug, name, facts, spec, _, _ = element_facts[z]
    kept = Facts({k: v for k, v in facts.items() if k != "atomic_mass"})
    if XRAYDB.get({13: "aluminum"}.get(z, name.lower())):
        kept["density"] = kept["density"] + [(XRAYDB[{13: "aluminum"}.get(z, name.lower())], None, None, "xraydb", None, None)]
    for row in ({79: [], 29: [("wikipedia-young", "young_modulus", 110)], 13: [("wikipedia-young", "young_modulus", 68), ("wikipedia-conductivity", "thermal_conductivity", 237)],
                 22: [("wikipedia-young", "young_modulus", 116)], 30: [("wikipedia-young", "young_modulus", 108)], 82: [("openstax-young", "young_modulus", 16)]}.get(z, [])):
        kept.add(row[1], row[2], row[0])
    nonmetal = z in (5, 14, 15, 16, 32, 33, 34, 52, 53)
    label = ELEMENTS_FR[z - 1]
    emit(slug, label, name, "metal" if not nonmetal else "stone", EXTRA_TAGS.get(z, []) + (["mineral"] if nonmetal else ["metal"]), kept, element=z,
         spectrum_id=spec, color=None if spec else srgb_to_linear(ELEMENT_COLOR.get(z, "#b9b9b6")), color_source=None if spec else "simpleengine",
         color_note=None if spec else "couleur d'affichage choisie, non mesurée", finish="polished", temperature=298.15)

# --- Bois ------------------------------------------------------------------------------------

COV = {"bending_strength": 16, "young_modulus": 22, "compressive_strength": 18, "compressive_strength_perpendicular": 28,
       "shear_strength": 14, "tensile_strength_perpendicular": 25, "hardness_janka": 20, "density": 10}
wood_colors, mean = {}, []
for row in raw("wood_color.csv"):
    lab = [float(row[c]) for c in "Lab"]
    wood_colors[row["latin"]] = (lab, row["source"])
    mean.append(lab)
mean = [sum(v[i] for v in mean) / len(mean) for i in range(3)]
poisson = {r["species"]: float(r["mu_lr"]) for r in raw("wood_poisson.csv", ",")}


def global_wood_density():
    import warnings
    import rdata
    warnings.filterwarnings("ignore")
    table = next(iter(rdata.read_rda(one("cr_BIOMASS/data/wdData.rda")).values()))
    values = {}
    for genus, species, wd, region, reference in zip(table["genus"], table["species"], table["wd"], table["region"], table["referenceNumber"]):
        # Les relevés d'Amérique du Nord (Alden) et la référence 59 recopient les tables de
        # l'USDA : même origine que le Wood Handbook, donc pas une seconde source.
        if region != "NorthAmerica" and int(reference) != 59:
            values.setdefault(f"{genus} {species}", []).append(float(wd))
    return values


GWDD = global_wood_density()
SYNONYMS = {"Carya illinoinensis": "Carya illinoensis", "Quercus pagoda": "Quercus falcata", "Quercus prinus": "Quercus michauxii"}


def wood_facts(facts, gravity12, latin):
    note = "à 12 % d'humidité"

    def cov(prop, value, source="fpl-gtr-190", note=note):
        if value:
            spread = COV[prop] / 100
            facts.add(prop, value, source, value * (1 - spread), value * (1 + spread), note)

    if gravity12:
        cov("density", 1000 * gravity12 * 1.12)
    samples = GWDD.get(SYNONYMS.get(latin, latin))
    if samples:
        basic = sum(samples) / len(samples)
        facts.add("density", 1000 * basic / (1 - 0.265 * 0.6 * basic) * 1.12, "gwdd-2009")
    if gravity12 and gravity12 > 0.3:
        # Équations du manuel, chapitre 4, à 12 % d'humidité et 24 °C.
        conductivity = gravity12 * (0.1941 + 0.004064 * 12) + 0.01864
        facts.add("thermal_conductivity", conductivity, "fpl-gtr-190", conductivity * 0.8, conductivity * 1.2, "calculée : équation 4-7 du manuel, à travers les fibres", 297.15)
    kelvin = 297.15
    dry = 0.1031 + 0.003867 * kelvin
    heat = (dry + 4.18 * 0.12) / 1.12 + 12 * (-0.06191 + 2.36e-4 * kelvin - 1.33e-4 * 12)
    facts.add("specific_heat", heat * 1000, "fpl-gtr-190", note="calculée : équation 4-16 du manuel, à 12 % d'humidité", temperature=kelvin)
    return cov


def emit_wood(ident, fr, en, latin, tags, facts, aliases=()):
    genus = latin.split()[0]
    measured = wood_colors.get(latin) or wood_colors.get(genus + " sp.")
    kin = [lab for name, (lab, _) in wood_colors.items() if name.split()[0] == genus]
    estimate = [sum(v[i] for v in kin) / len(kin) for i in range(3)] if kin else mean
    lab, source = measured if measured else (estimate, "simpleengine")
    emit(ident, fr, en, "wood", tags, facts, latin=latin, aliases=aliases, color=lab_to_linear(*lab), color_source=source,
         color_note=f"moyenne {'du genre ' + genus if kin else 'des bois mesurés'} ; essence absente de nos mesures" if not measured else "couleur du bois raboté, mesurée en CIELAB",
         pattern="wood", finish="planed", sound="wood_1.6cm")


names = {r["species"]: r for r in raw("wood_us_names.csv")}
WOOD_ALIASES = {"Oak white white": ["chêne", "oak", "bois", "wood"], "Beech American": ["hêtre", "beech"], "Pine eastern white": ["pin", "pine"], "Spruce Sitka": ["épicéa", "spruce"], "Pine red": [], "Cherry black": ["merisier"], "Hickory shagbark": ["hickory"], "Maple sugar": ["érable", "maple"], "Walnut black": ["noyer", "walnut"], "Ash white": ["frêne", "ash"], "Birch yellow": ["bouleau", "birch"], "Basswood American": ["tilleul"], "Redwood old-growth": ["séquoia", "redwood"], "Douglas-fir coast": ["douglas"], "Locust black": ["acacia", "robinier"], "Cedar western redcedar": ["cèdre", "cedar"], "Fir balsam": ["sapin", "fir"], "Cottonwood eastern": ["peuplier", "poplar"], "Chestnut American": ["châtaignier"], "Elm American": ["orme"], "Larch western": ["mélèze"]}
for table, kind in (("wood_hard_metric.csv", "hardwood"), ("wood_soft_metric.csv", "softwood")):
    for row in raw(table, ","):
        species = row["species"]
        info = names.pop(species)
        facts = Facts()
        cov = wood_facts(facts, float(row["sg"]) if row["sg"] else None, info["latin"])
        for column, prop, factor in (("mor", "bending_strength", 1e-3), ("moe", "young_modulus", 1e-3), ("cpar", "compressive_strength", 1e-3),
                                     ("cperp", "compressive_strength_perpendicular", 1e-3), ("shear", "shear_strength", 1e-3),
                                     ("tperp", "tensile_strength_perpendicular", 1e-3), ("hard", "hardness_janka", 1)):
            if row[column]:
                cov(prop, float(row[column]) * factor, note="flexion, dans le sens des fibres, à 12 % d'humidité" if prop == "young_modulus" else "à 12 % d'humidité")
        if species in poisson:
            facts.add("poisson_ratio", poisson[species], "fpl-gtr-190", note="coefficient longitudinal-radial, vers 12 % d'humidité")
        ident = "wood_" + re.sub(r"[^a-z0-9]+", "_", species.lower()).strip("_")
        words = species.split(" ", 1)
        en = f"{words[1]} {words[0].lower()}".capitalize() if len(words) == 2 else species
        if species.startswith("Oak "):
            parts = species.split(" ", 2)
            en = f"{parts[2]} oak ({parts[1]} oak group)".capitalize()
        genus = {"Oak": "oak", "Pine": "pine", "Maple": "maple", "Spruce": "spruce", "Fir": "fir", "Ash": "ash", "Birch": "birch"}.get(words[0])
        emit_wood(ident, info["fr"], en, info["latin"], ([genus] if genus else []) + [kind, "wood"], facts, WOOD_ALIASES.get(species, []))
if names:
    raise SystemExit(f"bois nommés sans ligne : {sorted(names)}")

IMPORTED_ALIASES = {"Tectona grandis": ["teak"], "Swietenia macrophylla": ["acajou", "mahogany"]}
for row in raw("wood_imported_metric.csv"):
    if not row.get("sg"):
        continue
    facts = Facts()
    basic = float(row["sg"])
    cov = wood_facts(facts, basic / (1 - 0.265 * 0.6 * basic), row["latin"])
    for column, prop, factor in (("mor", "bending_strength", 1e-3), ("moe", "young_modulus", 1e-3), ("cpar", "compressive_strength", 1e-3),
                                 ("shear", "shear_strength", 1e-3), ("hard", "hardness_janka", 1)):
        if row.get(column):
            cov(prop, float(row[column]) * factor, note="flexion, dans le sens des fibres, à 12 % d'humidité" if prop == "young_modulus" else "à 12 % d'humidité")
    species = row["species"]
    ident = "wood_" + re.sub(r"[^a-z0-9]+", "_", species.lower()).strip("_")
    genus = next((g for g in ("oak", "pine", "mahogany") if g in species.lower()), None)
    emit_wood(ident, row["fr"], species, row["latin"], ([genus] if genus else []) + (["softwood"] if "pine" in species.lower() else ["hardwood"]) + ["wood"], facts,
              IMPORTED_ALIASES.get(row["latin"], []))

# Essences d'Europe : densité mesurée (base mondiale), couleur quand elle l'a été, résistance inconnue.
for latin, fr, en, kind in (("Quercus robur", "Chêne pédonculé", "English oak", "hardwood"), ("Quercus petraea", "Chêne sessile", "Sessile oak", "hardwood"),
                            ("Fagus sylvatica", "Hêtre d'Europe", "European beech", "hardwood"), ("Fraxinus excelsior", "Frêne élevé", "European ash", "hardwood"),
                            ("Acer pseudoplatanus", "Érable sycomore", "Sycamore maple", "hardwood"), ("Acer platanoides", "Érable plane", "Norway maple", "hardwood"),
                            ("Alnus glutinosa", "Aulne glutineux", "Black alder", "hardwood"), ("Betula pendula", "Bouleau verruqueux", "Silver birch", "hardwood"),
                            ("Carpinus betulus", "Charme", "European hornbeam", "hardwood"), ("Castanea sativa", "Châtaignier d'Europe", "Sweet chestnut", "hardwood"),
                            ("Juglans regia", "Noyer commun", "English walnut", "hardwood"), ("Populus nigra", "Peuplier noir", "European black poplar", "hardwood"),
                            ("Tilia cordata", "Tilleul à petites feuilles", "Small-leaved lime", "hardwood"), ("Ulmus glabra", "Orme de montagne", "Wych elm", "hardwood"),
                            ("Buxus sempervirens", "Buis", "Boxwood", "hardwood"), ("Olea europaea", "Olivier", "Olive wood", "hardwood"),
                            ("Pinus sylvestris", "Pin sylvestre", "Scots pine", "softwood"), ("Pinus pinaster", "Pin maritime", "Maritime pine", "softwood"),
                            ("Picea abies", "Épicéa commun", "Norway spruce", "softwood"), ("Abies alba", "Sapin blanc", "Silver fir", "softwood"),
                            ("Larix decidua", "Mélèze d'Europe", "European larch", "softwood"), ("Taxus baccata", "If commun", "Yew", "softwood")):
    samples = GWDD.get(latin)
    if not samples:
        print("absent de la base mondiale :", latin)
        continue

    def at12(basic):
        return 1000 * basic / (1 - 0.265 * 0.6 * basic) * 1.12

    facts = Facts()
    basic = sum(samples) / len(samples)
    facts.add("density", at12(basic), "gwdd-2009", at12(min(samples)) if len(samples) > 1 else None, at12(max(samples)) if len(samples) > 1 else None,
              f"moyenne de {len(samples)} mesure(s) de densité basale, ramenée à 12 % d'humidité")
    wood_facts(facts, None, "")
    genus = next((g for g in ("oak", "pine", "maple", "spruce", "fir", "ash", "birch") if en.lower().endswith(g)), None)
    emit_wood("wood_" + re.sub(r"[^a-z0-9]+", "_", en.lower()), fr, en, latin, ([genus] if genus else []) + [kind, "wood"], facts)

for family, entries in MATERIALS.items():
    write(f"materials/{family}.toml", HEADER + f'version = 1\nfamily = "{family}"\ntemperature = {ROOM}\n\n' + "\n\n".join(text for _, text in entries) + "\n")
    print(f"{family} : {len(entries)}")
print("matériaux :", sum(len(v) for v in MATERIALS.values()), "; spectres :", len(IOR))

# --- Contacts --------------------------------------------------------------------------------

text = HEADER + "# Frottement mesuré par paire de matières, et rebond mesuré d'une bille sur une cible.\nversion = 1\n"
for row in raw("friction.csv", header=["a", "b", "s0", "s1", "k0", "k1", "state", "source"]):
    text += f'\n[[friction]]\na = "{row["a"]}"\nb = "{row["b"]}"\nstate = "{row["state"]}"\nsource = "{row["source"]}"\n'
    for key, low, high in (("static", row["s0"], row["s1"]), ("kinetic", row["k0"], row["k1"])):
        if low:
            text += f"{key} = [{num(float(low))}, {num(float(high))}]\n"
for row in raw("rebound.csv", header=["ball", "target", "low", "high", "speed", "source"]):
    text += f'\n[[rebound]]\nball = "{row["ball"]}"\ntarget = "{row["target"]}"\nrestitution = [{num(float(row["low"]))}, {num(float(row["high"]))}]\nspeed = {num(float(row["speed"]))}\nsource = "{row["source"]}"\n'
write("contacts.toml", text)

# --- Observateur CIE 1931 et illuminant D65 ----------------------------------------------------


def spectral_table(path, name):
    with open(one(path), encoding="utf-8") as handle:
        source = handle.read()
    start = source.index("{", source.index(f'"{name}": {{'))
    depth = 0
    for end in range(start, len(source)):
        depth += {"{": 1, "}": -1}.get(source[end], 0)
        if depth == 0:
            return ast.literal_eval(source[start:end + 1])
    raise SystemExit(f"table {name} illisible")


cmf = spectral_table("x/colour/colour/colorimetry/datasets/cmfs.py", "CIE 1931 2 Degree Standard Observer")
d65 = spectral_table("x/colour/colour/colorimetry/datasets/illuminants/sds.py", "D65")
waves = range(380, 781, 10)
text = HEADER + '# Observateur standard CIE 1931 (2°) et illuminant D65, tous les 10 nm de 380 à 780 nm.\nversion = 1\nsource = "cie-1931"\n'
for i, axis in enumerate("xyz"):
    text += f"{axis} = [{', '.join(num(cmf[w][i], 6) for w in waves)}]\n"
text += f"d65 = [{', '.join(num(d65[w], 6) for w in waves)}]\n"
write("cie.toml", text)
