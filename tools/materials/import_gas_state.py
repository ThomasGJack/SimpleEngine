"""Construit `gas_state.toml` (phase 156) : ce qu'il faut pour calculer la pression d'un gaz réel
et sa combustion.

    pip install CoolProp chemicals
    python3 -I tools/materials/import_gas_state.py

Rien n'est inventé : points critiques et facteurs acentriques de CoolProp, chaleurs molaires du
TRC, limites d'explosivité et enthalpies de formation de `chemicals`.
"""

from pathlib import Path

import CoolProp.CoolProp as cool
from chemicals import heat_capacity, safety
from chemicals.elements import simple_formula_parser
from chemicals.identifiers import search_chemical
from chemicals.reaction import Hfg

OUT = Path(__file__).resolve().parents[2] / "crates/matter/data/gas_state.toml"
R = 8.314462618
TEMPERATURES = [100.0, 200.0, 300.0, 400.0, 600.0, 800.0, 1000.0, 1500.0, 2000.0, 2500.0, 3000.0]

# Identifiant dans la bibliothèque, nom CoolProp, nom `chemicals`.
GASES = [
    ("air", "Air", None),
    ("nitrogen_gas", "Nitrogen", "nitrogen"),
    ("oxygen_gas", "Oxygen", "oxygen"),
    ("hydrogen_gas", "Hydrogen", "hydrogen"),
    ("helium_gas", "Helium", "helium"),
    ("neon_gas", "Neon", "neon"),
    ("argon_gas", "Argon", "argon"),
    ("krypton_gas", "Krypton", "krypton"),
    ("xenon_gas", "Xenon", "xenon"),
    ("carbon_dioxide", "CarbonDioxide", "carbon dioxide"),
    ("carbon_monoxide", "CarbonMonoxide", "carbon monoxide"),
    ("methane", "Methane", "methane"),
    ("ethane", "Ethane", "ethane"),
    ("propane", "n-Propane", "propane"),
    ("butane", "n-Butane", "butane"),
    ("ethylene", "Ethylene", "ethylene"),
    ("propylene", "Propylene", "propylene"),
    ("ammonia", "Ammonia", "ammonia"),
    ("chlorine_gas", "Chlorine", "chlorine"),
    ("sulfur_dioxide", "SulfurDioxide", "sulfur dioxide"),
    ("hydrogen_sulfide", "HydrogenSulfide", "hydrogen sulfide"),
    ("nitrous_oxide", "NitrousOxide", "nitrous oxide"),
    ("sulfur_hexafluoride", "SulfurHexafluoride", "sulfur hexafluoride"),
    ("refrigerant_r134a", "R134a", "1,1,1,2-tetrafluoroethane"),
    ("steam", "Water", "water"),
]
NOBLE = {"helium_gas", "neon_gas", "argon_gas", "krypton_gas", "xenon_gas"}
# Vitesse de combustion laminaire maximale dans l'air (m/s) : NFPA 68, annexe D ; ammoniac : Hayakawa
# et al., Fuel 159 (2015).
FUELS = {
    "hydrogen_gas": 3.12,
    "carbon_monoxide": 0.46,
    "methane": 0.40,
    "ethane": 0.47,
    "propane": 0.46,
    "butane": 0.45,
    "ethylene": 0.80,
    "propylene": 0.52,
    "ammonia": 0.07,
    "hydrogen_sulfide": 0.41,
}


def trc(cas, temperature):
    row = heat_capacity.TRC_gas_data.loc[cas]
    kelvin = min(max(temperature, row["Tmin"]), row["Tmax"])
    return heat_capacity.TRCCp(kelvin, *(row[f"a{i}"] for i in range(8)))


def heat(ident, name, cas, temperature):
    """Chaleur molaire à volume constant du gaz parfait (J/(mol.K)) et sa source."""
    if ident in NOBLE:
        return 1.5 * R, "simpleengine"
    if ident == "air":
        parts = ((0.7812, "7727-37-9"), (0.2095, "7782-44-7"))
        return sum(x * trc(c, temperature) for x, c in parts) + 0.0093 * 2.5 * R - R, "chemicals"
    if cas in heat_capacity.TRC_gas_data.index:
        return trc(cas, temperature) - R, "chemicals"
    low, high = cool.PropsSI("Tmin", name), cool.PropsSI("Tmax", name)
    kelvin = min(max(temperature, low + 1), high - 1)
    return cool.PropsSI("CP0MOLAR", "T", kelvin, "P", 1000.0, name) - R, "coolprop"


lines = [
    "# Fichier produit par tools/materials/import_gas_state.py : ne pas l'éditer à la main.",
    "# Unités : kg/mol, K, Pa, J/(mol.K), J/mol. Limites d'explosivité : part du volume dans l'air.",
    "version = 1",
    f"temperatures = {TEMPERATURES}",
    'state_source = "coolprop"',
    'fuel_source = "chemicals"',
    'burning_velocity_source = "nfpa-68"',
]
for ident, name, chemical in GASES:
    known = search_chemical(chemical) if chemical else None
    cas = known.CASs if known else None
    values = [heat(ident, name, cas, t) for t in TEMPERATURES]
    lines += [
        "",
        "[[gas]]",
        f'id = "{ident}"',
        f"molar_mass = {cool.PropsSI('molarmass', name):.8g}",
        f"critical_temperature = {cool.PropsSI('Tcrit', name):.7g}",
        f"critical_pressure = {cool.PropsSI('Pcrit', name):.7g}",
        f"acentric = {cool.PropsSI('acentric', name):.5g}",
        f"heat = [{', '.join(f'{v:.4g}' for v, _ in values)}]",
        f'heat_source = "{values[0][1]}"',
    ]
    if ident in FUELS:
        atoms = simple_formula_parser(known.formula)
        c, h, o, n, s = (atoms.get(x, 0) for x in "CHONS")
        water, oxygen = h / 2, c + h / 4 + s - o / 2
        # Pouvoir calorifique inférieur : l'eau reste en vapeur.
        burnt = c * Hfg("124-38-9") + water * Hfg("7732-18-5") + s * Hfg("7446-09-5")
        release = Hfg(cas) - burnt
        lines.append(
            f"fuel = {{ lower = {safety.LFL(CASRN=cas):g}, upper = {safety.UFL(CASRN=cas):g}, heat = {release:.6g}, burning_velocity = {FUELS[ident]:g}, oxygen = {oxygen:g}, "
            f"carbon_dioxide = {c:g}, water = {water:g}, nitrogen = {n / 2:g}, sulfur_dioxide = {s:g} }}"
        )
OUT.write_text("\n".join(lines) + "\n", encoding="utf-8")
print(f"{len(GASES)} gaz")
