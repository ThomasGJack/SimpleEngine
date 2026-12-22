"""Construit `heat.toml` (phase 154) : fusion, ébullition, allumage et combustion.

    python3 -I tools/materials/import_heat.py <dossier des sources>

Corps purs : paquets `mendeleev`, `chemicals` et `thermo`. Matériaux courants :
`raw/fire_literature.csv`. Une grandeur absente des sources reste absente du fichier.
"""

import os
import re
import sqlite3
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
from common import HEADER, OUT, ROOM, SRC, Facts, quantity, raw, write  # noqa: E402

from chemicals import safety  # noqa: E402
from thermo import Chemical  # noqa: E402

ROWS = {}


def facts(target):
    return ROWS.setdefault(target, Facts())


def ids(name):
    with open(os.path.join(OUT, "materials", name + ".toml"), encoding="utf-8") as handle:
        return re.findall(r'^id = "(\w+)"', handle.read(), re.M)


# Métaux et autres corps simples solides : identifiant = nom anglais de l'élément.
base = sqlite3.connect(os.path.join(SRC, "mx/mendeleev/elements.db"))
for name, symbol, fusion, boiling, mass in base.execute(
        "select name, symbol, fusion_heat, evaporation_heat, atomic_weight from elements"):
    if name.lower() not in ids("metal") + ids("stone"):
        continue
    for prop, value in (("heat_of_fusion", fusion), ("heat_of_vaporization", boiling)):
        if value:
            facts(name.lower()).add(prop, value / mass * 1000, "mendeleev")
    pure = Chemical(name.lower())
    if pure.Hfus and pure.formula == symbol:
        facts(name.lower()).add("heat_of_fusion", pure.Hfus / 1000, "chemicals")

# Liquides et gaz purs.
PURE = {
    "water": "water", "steam": "water", "ice": "water", "ethanol": "ethanol", "methanol": "methanol",
    "propanol": "1-propanol", "isopropanol": "2-propanol", "butanol": "1-butanol", "octanol": "1-octanol",
    "ethylene_glycol": "ethylene glycol", "propylene_glycol": "propylene glycol", "glycerol": "glycerol",
    "acetone": "acetone", "ethyl_acetate": "ethyl acetate", "acetonitrile": "acetonitrile",
    "tetrahydrofuran": "tetrahydrofuran", "diethyl_ether": "diethyl ether", "dioxane": "1,4-dioxane",
    "acetic_acid": "acetic acid", "formic_acid": "formic acid", "carbon_disulfide": "carbon disulfide",
    "benzene": "benzene", "toluene": "toluene", "ethylbenzene": "ethylbenzene", "xylene": "o-xylene",
    "styrene": "styrene", "nitrobenzene": "nitrobenzene", "aniline": "aniline", "cyclohexane": "cyclohexane",
    "cyclopentane": "cyclopentane", "pentane": "pentane", "hexane": "hexane", "heptane": "heptane",
    "octane": "octane", "decane": "decane", "dodecane": "dodecane", "mercury": "mercury",
    "dichloromethane": "dichloromethane", "chloroform": "chloroform", "hydrogen_gas": "hydrogen",
    "carbon_monoxide": "carbon monoxide", "methane": "methane", "ethane": "ethane", "propane": "propane",
    "butane": "butane", "ethylene": "ethylene", "propylene": "propylene", "hydrogen_sulfide": "hydrogen sulfide",
    "ammonia": "ammonia", "liquid_methane": "methane", "liquid_propane": "propane", "liquid_hydrogen": "hydrogen",
    "liquid_nitrogen": "nitrogen", "liquid_oxygen": "oxygen", "liquid_argon": "argon",
}
# Éteignent le feu ou ne brûlent pas dans l'air : leur chaleur de réaction n'est pas un combustible.
INERT = {"water", "mercury", "dichloromethane", "chloroform", "nitrogen", "oxygen", "argon"}
for ident, name in PURE.items():
    pure = Chemical(name)
    if ident != "steam" and pure.Hfus:
        facts(ident).add("heat_of_fusion", pure.Hfus / 1000, "chemicals")
    if ident != "ice":
        boiling = Chemical(name, T=pure.Tb)
        if boiling.Hvap:
            facts(ident).add("heat_of_vaporization", boiling.Hvap / 1000, "chemicals", note="au point d'ébullition")
    if name in INERT:
        continue
    if pure.Hc_lower:
        facts(ident).add("heat_of_combustion", -pure.Hc_lower / 1e6, "chemicals", note="combustion complète, eau en vapeur")
    ignition, flash = safety.T_autoignition(pure.CAS), safety.T_flash(pure.CAS)
    if ignition:
        facts(ident).add("ignition_temperature", ignition, "chemicals", note="auto-inflammation dans l'air")
    if flash and not ident.startswith("liquid_") and flash < 700:
        facts(ident).add("flash_point", flash, "chemicals")

for row in raw("fire_literature.csv"):
    for target in row["materiaux"].split(","):
        known = facts(target)
        source = row["source"]
        # Une mesure de feu passe avant la combustion complète calculée.
        before = [seen for seen in known.get(row["property"], []) if seen[3] == "chemicals"]
        if before:
            known[row["property"]] = [seen for seen in known[row["property"]] if seen not in before]
        known.add(row["property"], row["value"], source, row["low"], row["high"], row["note"] or None)
        if before:
            known[row["property"]] += before

ORDER = ["ignition_temperature", "flash_point", "heat_of_combustion", "heat_of_gasification", "heat_of_fusion",
         "heat_of_vaporization", "char_yield", "soot_yield", "radiant_fraction"]
text = HEADER.replace("import_sources", "import_heat") + f"""# Complète les matériaux nommés, ou ceux d'une classe (`wood`), sans remplacer ce qu'ils ont déjà.
version = 1
temperature = {ROOM}
"""
# Un identifiant précis passe avant une classe.
materials = {i for family in os.listdir(os.path.join(OUT, "materials")) for i in ids(family[:-5])}
for target in sorted(ROWS, key=lambda t: (t not in materials or t in ("rubber", "pvc", "polyethylene"), t)):
    lines = [quantity(prop, ROWS[target][prop]) for prop in ORDER if ROWS[target].get(prop)]
    if lines:
        text += f'\n[[heat]]\nfor = "{target}"\n' + "\n".join(lines) + "\n"
write("heat.toml", text)
print("chaleur :", len(ROWS))
