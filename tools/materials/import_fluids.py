"""Construit `materials/liquid.toml`, `materials/gas.toml` et `fluid_spectra.toml` (phase 153).

    python3 -I tools/materials/import_fluids.py <dossier des sources>

Corps purs : équations d'état et corrélations ajustées sur des mesures (CoolProp), puis
tables du paquet `chemicals` en seconde source. Les formules prédictives de `thermo` (sans
mesure derrière) sont refusées. Mélanges et métaux fondus : `raw/fluid_literature.csv`.
"""

import json
import math
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
from common import HEADER, ROOM, UNITS, Facts, num, quantity, raw, rii_file, spectrum, write  # noqa: E402

import chemicals  # noqa: E402
import numpy  # noqa: E402
import CoolProp.CoolProp as cool  # noqa: E402
from thermo import Chemical  # noqa: E402

ATM = 101325.0
# Seules tables de `thermo` tirées de mesures, par ordre de préférence.
TABLES = {
    "ViscosityLiquid": ["DUTT_PRASAD", "DIPPR_PERRY_8E", "VDI_PPDS", "VDI_TABULAR", "VISWANATH_NATARAJAN_3"],
    "SurfaceTension": ["JASPER", "SOMAYAJULU2", "VDI_PPDS", "VDI_TABULAR"],
    "VolumeLiquid": ["DIPPR_PERRY_8E", "VDI_PPDS", "CRC_INORG_L", "CRC_INORG_L_CONST", "VDI_TABULAR"],
    "HeatCapacityLiquid": ["CRCSTD", "VDI_TABULAR", "ZABRANSKY_SPLINE_C"],
    "ThermalConductivityLiquid": ["DIPPR_PERRY_8E", "VDI_PPDS", "VDI_TABULAR"],
    "ViscosityGas": ["DIPPR_PERRY_8E", "VDI_PPDS", "VDI_TABULAR"],
    "ThermalConductivityGas": ["DIPPR_PERRY_8E", "VDI_PPDS", "VDI_TABULAR"],
}

# Diffusion moléculaire de l'eau pure : Morel (1974), 0,00222 m-1 à 500 nm, loi en -4,32.
MOREL = 0.00222
WAVES = [380 + 10 * i for i in range(41)]


def org(folder, name=None):
    return f"organic/{folder}/nk" + (f"/{name}.yml" if name else "")


def main(folder, name):
    return f"main/{folder}/nk/{name}.yml"


# --- Liquides ----------------------------------------------------------------------------------
# identifiant, français, anglais, alias, étiquettes, CoolProp, nom `chemicals`, spectre, température
LIQUIDS = [
    ("water", "Eau douce", "Fresh water", ["eau", "eau pure"], ["aqueous"], "Water", "water", "water", None),
    ("heavy_water", "Eau lourde", "Heavy water", ["D2O"], ["aqueous"], "HeavyWater", None, main("D2O", "Kedenburg"), None),
    ("seawater", "Eau de mer", "Seawater", ["mer", "eau salée"], ["aqueous"], None, None, "seawater", None),
    ("ethanol", "Éthanol", "Ethanol", ["alcool"], ["alcohol"], "Ethanol", "ethanol", org("C2H6O - ethanol", "Rheims"), None),
    ("methanol", "Méthanol", "Methanol", [], ["alcohol"], "Methanol", "methanol", org("CH4O - methanol", "Moutzouris"), None),
    ("propanol", "Propan-1-ol", "1-Propanol", [], ["alcohol"], None, "1-propanol", org("C3H8O - propanol", "Moutzouris"), None),
    ("isopropanol", "Isopropanol", "Isopropanol", ["alcool isopropylique"], ["alcohol"], None, "isopropanol", None, None),
    ("butanol", "Butan-1-ol", "1-Butanol", [], ["alcohol"], None, "1-butanol", org("C4H10O - butanol", "Moutzouris-n"), None),
    ("octanol", "Octan-1-ol", "1-Octanol", [], ["alcohol"], None, "1-octanol", org("C8H18O - octanol", "Chang"), None),
    ("ethylene_glycol", "Éthylène glycol", "Ethylene glycol", ["antigel"], ["alcohol"], None, "ethylene glycol", org("C2H6O2 - ethylene glycol", "Kozma"), None),
    ("propylene_glycol", "Propylène glycol", "Propylene glycol", [], ["alcohol"], "PropyleneGlycol", "propylene glycol", None, None),
    ("glycerol", "Glycérine", "Glycerol", ["glycérol", "glycerin"], ["alcohol"], None, "glycerol", org("C3H8O3 - glycerol", "Rheims"), None),
    ("acetone", "Acétone", "Acetone", [], ["solvent"], "Acetone", "acetone", org("C3H6O - acetone", "Rheims"), None),
    ("ethyl_acetate", "Acétate d'éthyle", "Ethyl acetate", [], ["solvent"], None, "ethyl acetate", org("C4H8O2 - ethyl acetate", "Kozma"), None),
    ("acetonitrile", "Acétonitrile", "Acetonitrile", [], ["solvent"], None, "acetonitrile", org("C2H3N - acetonitrile", "Moutzouris"), None),
    ("tetrahydrofuran", "Tétrahydrofurane", "Tetrahydrofuran", ["THF"], ["solvent"], "Tetrahydrofuran", "tetrahydrofuran", org("C4H8O - tetrahydrofuran", "Li"), None),
    ("diethyl_ether", "Éther diéthylique", "Diethyl ether", ["éther"], ["solvent"], "DiethylEther", "diethyl ether", None, None),
    ("dioxane", "1,4-Dioxane", "1,4-Dioxane", [], ["solvent"], None, "1,4-dioxane", org("C4H8O2 - dioxane", "Moutzouris"), None),
    ("acetic_acid", "Acide acétique", "Acetic acid", [], ["acid"], None, "acetic acid", org("C2H4O2 - acetic acid", "El-Kashef"), None),
    ("formic_acid", "Acide formique", "Formic acid", [], ["acid"], None, "formic acid", None, None),
    ("sulfuric_acid", "Acide sulfurique", "Sulfuric acid", [], ["acid"], None, "sulfuric acid", None, None),
    ("dichloromethane", "Dichlorométhane", "Dichloromethane", [], ["solvent"], None, "dichloromethane", org("CH2Cl2 - dichloromethane", "Li"), None),
    ("chloroform", "Chloroforme", "Chloroform", [], ["solvent"], None, "chloroform", org("CHCl3 - chloroform", "Kedenburg"), None),
    ("carbon_tetrachloride", "Tétrachlorure de carbone", "Carbon tetrachloride", [], ["solvent"], None, "carbon tetrachloride", org("CCl4 - carbon tetrachloride", "Moutzouris"), None),
    ("carbon_disulfide", "Disulfure de carbone", "Carbon disulfide", [], ["solvent"], None, "carbon disulfide", main("CS2", "Kedenburg"), None),
    ("benzene", "Benzène", "Benzene", [], ["hydrocarbon"], "Benzene", "benzene", org("C6H6 - benzene", "Moutzouris"), None),
    ("toluene", "Toluène", "Toluene", [], ["hydrocarbon"], "Toluene", "toluene", org("C7H8 - toluene", "Moutzouris"), None),
    ("ethylbenzene", "Éthylbenzène", "Ethylbenzene", [], ["hydrocarbon"], "EthylBenzene", "ethylbenzene", None, None),
    ("xylene", "o-Xylène", "o-Xylene", ["xylène"], ["hydrocarbon"], "o-Xylene", "o-xylene", org("C8H10 - xylene", "Li"), None),
    ("styrene", "Styrène", "Styrene", [], ["hydrocarbon"], None, "styrene", org("C8H8 - styrene", "Myers"), None),
    ("nitrobenzene", "Nitrobenzène", "Nitrobenzene", [], ["solvent"], None, "nitrobenzene", org("C6H5NO2 - nitrobenzene", "Kedenburg"), None),
    ("aniline", "Aniline", "Aniline", [], ["solvent"], None, "aniline", None, None),
    ("cyclohexane", "Cyclohexane", "Cyclohexane", [], ["hydrocarbon"], "CycloHexane", "cyclohexane", org("C6H12 - cyclohexane", "Rheims"), None),
    ("cyclopentane", "Cyclopentane", "Cyclopentane", [], ["hydrocarbon"], "Cyclopentane", "cyclopentane", None, None),
    ("pentane", "n-Pentane", "n-Pentane", [], ["hydrocarbon"], "n-Pentane", "pentane", org("C5H12 - pentane", "Kerl-293K"), None),
    ("hexane", "n-Hexane", "n-Hexane", [], ["hydrocarbon"], "n-Hexane", "hexane", org("C6H14 - hexane", "Kozma"), None),
    ("heptane", "n-Heptane", "n-Heptane", [], ["hydrocarbon"], "n-Heptane", "heptane", org("C7H16 - heptane", "Kerl-293K"), None),
    ("octane", "n-Octane", "n-Octane", [], ["hydrocarbon"], "n-Octane", "octane", org("C8H18 - octane", "Kerl-293K"), None),
    ("decane", "n-Décane", "n-Decane", [], ["hydrocarbon"], "n-Decane", "decane", None, None),
    ("dodecane", "n-Dodécane", "n-Dodecane", [], ["hydrocarbon"], "n-Dodecane", "dodecane", None, None),
    ("bromine", "Brome liquide", "Liquid bromine", [], ["halogen"], None, "bromine", None, None),
    ("mercury", "Mercure", "Mercury", ["vif-argent"], ["liquid_metal", "metal"], None, "mercury", "mercury", None),
    ("liquid_nitrogen", "Azote liquide", "Liquid nitrogen", [], ["cryogenic"], "Nitrogen", None, None, "boil"),
    ("liquid_oxygen", "Oxygène liquide", "Liquid oxygen", [], ["cryogenic"], "Oxygen", None, None, "boil"),
    ("liquid_argon", "Argon liquide", "Liquid argon", [], ["cryogenic"], "Argon", None, main("Ar", "Sinnock-liquid-88K"), "boil"),
    ("liquid_helium", "Hélium liquide", "Liquid helium", [], ["cryogenic"], "Helium", None, None, "boil"),
    ("liquid_hydrogen", "Hydrogène liquide", "Liquid hydrogen", [], ["cryogenic"], "Hydrogen", None, None, "boil"),
    ("liquid_methane", "Méthane liquide", "Liquid methane", ["GNL"], ["cryogenic", "hydrocarbon"], "Methane", None, org("CH4 - methane", "Martonchik-liquid-111K"), "boil"),
    ("liquid_propane", "Propane liquide", "Liquid propane", ["GPL"], ["cryogenic", "hydrocarbon"], "n-Propane", None, None, "boil"),
    ("liquid_ammonia", "Ammoniac liquide", "Liquid ammonia", [], ["cryogenic"], "Ammonia", None, None, "boil"),
    ("milk_whole", "Lait entier", "Whole milk", ["lait", "milk"], ["aqueous", "food"], None, None, None, None),
    ("milk_skim", "Lait écrémé", "Skim milk", [], ["aqueous", "food"], None, None, None, None),
    ("cream", "Crème entière", "Heavy cream", ["crème"], ["aqueous", "food"], None, None, None, None),
    ("blood", "Sang", "Blood", ["sang humain"], ["aqueous"], None, None, None, 310.15),
    ("honey", "Miel", "Honey", [], ["aqueous", "food"], None, None, None, None),
    ("beer", "Bière blonde", "Lager beer", ["bière"], ["aqueous", "food"], None, None, None, 279.15),
    ("champagne", "Champagne", "Champagne", [], ["aqueous", "food"], None, None, None, None),
    ("wine_red", "Vin rouge", "Red wine", ["vin"], ["aqueous", "food"], None, None, None, None),
    ("wine_white", "Vin blanc", "White wine", [], ["aqueous", "food"], None, None, None, None),
    ("apple_juice", "Jus de pomme", "Apple juice", [], ["aqueous", "food"], None, None, None, None),
    ("olive_oil", "Huile d'olive", "Olive oil", [], ["oil", "food"], None, None, None, None),
    ("sunflower_oil", "Huile de tournesol", "Sunflower oil", ["huile", "oil"], ["oil", "food"], None, None, None, None),
    ("soybean_oil", "Huile de soja", "Soybean oil", [], ["oil", "food"], None, None, None, None),
    ("rapeseed_oil", "Huile de colza", "Rapeseed oil", ["canola"], ["oil", "food"], None, None, None, None),
    ("corn_oil", "Huile de maïs", "Corn oil", [], ["oil", "food"], None, None, None, None),
    ("engine_oil_15w40", "Huile moteur 15W-40", "Engine oil 15W-40", ["huile moteur", "engine oil"], ["oil", "lubricant"], None, None, None, None),
    ("engine_oil_5w40", "Huile moteur 5W-40", "Engine oil 5W-40", [], ["oil", "lubricant"], None, None, None, None),
    ("engine_oil_sae30", "Huile moteur SAE 30", "Engine oil SAE 30", [], ["oil", "lubricant"], None, None, None, None),
    ("gasoline", "Essence", "Gasoline", ["petrol", "sans plomb"], ["fuel", "hydrocarbon"], None, None, None, None),
    ("diesel", "Gazole", "Diesel fuel", ["diesel"], ["fuel", "hydrocarbon"], None, None, None, None),
    ("kerosene", "Kérosène", "Kerosene (Jet A)", ["jet a"], ["fuel", "hydrocarbon"], None, None, None, None),
    ("crude_oil_light", "Pétrole brut Arabian Light", "Arabian Light crude oil", ["pétrole", "pétrole brut", "crude oil"], ["oil", "hydrocarbon"], None, None, None, None),
    ("crude_oil_wti", "Pétrole brut WTI", "West Texas Intermediate crude oil", [], ["oil", "hydrocarbon"], None, None, None, None),
    ("lava_basalt", "Lave basaltique", "Basaltic lava", ["lave", "lava", "magma"], ["melt"], None, None, None, 1473.15),
    ("lava_rhyolite", "Lave rhyolitique", "Rhyolitic lava", [], ["melt"], None, None, None, 1173.15),
    ("mud", "Boue liquide", "Mud", ["boue", "coulée de boue", "mudflow"], ["earth"], None, None, None, None),
    ("molten_iron", "Fer fondu", "Molten iron", [], ["liquid_metal", "melt"], None, None, None, 1811),
    ("molten_aluminium", "Aluminium fondu", "Molten aluminium", [], ["liquid_metal", "melt"], None, None, None, 933.5),
    ("molten_copper", "Cuivre fondu", "Molten copper", [], ["liquid_metal", "melt"], None, None, None, 1356),
    ("molten_tin", "Étain fondu", "Molten tin", [], ["liquid_metal", "melt"], None, None, None, 505),
    ("molten_lead", "Plomb fondu", "Molten lead", [], ["liquid_metal", "melt"], None, None, None, 660.6),
    ("molten_zinc", "Zinc fondu", "Molten zinc", [], ["liquid_metal", "melt"], None, None, None, 692),
    ("molten_gold", "Or fondu", "Molten gold", [], ["liquid_metal", "melt"], None, None, None, 1336),
    ("molten_silver", "Argent fondu", "Molten silver", [], ["liquid_metal", "melt"], None, None, None, 1233.7),
]
# Température de solidification du métal ou de la roche, déjà donnée par la température de la fiche.
MELTS = {"molten_iron": 1811, "molten_aluminium": 933.5, "molten_copper": 1356, "molten_tin": 505, "molten_lead": 660.6,
         "molten_zinc": 692, "molten_gold": 1336, "molten_silver": 1233.7}

# Diffusion réduite et absorption en RVB (1/mm), mesurées. Jensen et al. (2001), Narasimhan et
# al. (2006), table recopiée depuis pbrt-v3 (licence BSD).
MEASURED_RGB = {
    "milk_whole": ("jensen-2001", (2.55, 3.21, 3.77), (0.0011, 0.0024, 0.014)),
    "milk_skim": ("jensen-2001", (0.70, 1.22, 1.90), (0.0014, 0.0025, 0.0142)),
    "cream": ("jensen-2001", (7.38, 5.47, 3.15), (0.0002, 0.0028, 0.0163)),
    "beer": ("narasimhan-2006", (2.4356e-05, 2.4079e-05, 1.0564e-05), (0.011492, 0.024911, 0.057786)),
    "champagne": ("narasimhan-2006", (1.7982e-05, 1.3758e-05, 1.2023e-05), (0.010782, 0.011855, 0.023997)),
    "wine_white": ("narasimhan-2006", (1.7982e-05, 1.3758e-05, 1.2023e-05), (0.010782, 0.011855, 0.023997)),
    "wine_red": ("narasimhan-2006", (2.1129e-05, 0, 0), (0.11632, 0.25191, 0.29434)),
    "apple_juice": ("narasimhan-2006", (0.00013612, 0.00015836, 0.000227), (0.012957, 0.023741, 0.052184)),
}
RGB_NOTES = {("mud", "density"): "calculée depuis le poids volumique, 15 700 N/m³",
         ("mud", "viscosity"): "viscosité plastique (loi de Bingham), rupture de la digue d'Anhui",
         "champagne": "mesuré sur un chardonnay", "wine_white": "mesuré sur un chardonnay", "wine_red": "mesuré sur un merlot"}
# Couleur jamais trouvée mesurée : part transmise en RVB à travers une épaisseur (m), choisie
# pour l'affichage et signalée comme telle ; puis, si besoin, diffusion réduite (1/m).
CHOSEN_RGB = {
    "blood": ((0.55, 0.02, 0.015), 0.0003, (2000, 1500, 1500)),
    "honey": ((0.90, 0.55, 0.10), 0.02, None),
    "olive_oil": ((0.85, 0.80, 0.20), 0.03, None),
    "sunflower_oil": ((0.97, 0.93, 0.55), 0.05, None),
    "soybean_oil": ((0.97, 0.92, 0.50), 0.05, None),
    "rapeseed_oil": ((0.96, 0.90, 0.40), 0.05, None),
    "corn_oil": ((0.96, 0.88, 0.40), 0.05, None),
    "engine_oil_15w40": ((0.85, 0.55, 0.12), 0.03, None),
    "engine_oil_5w40": ((0.88, 0.62, 0.18), 0.03, None),
    "engine_oil_sae30": ((0.85, 0.52, 0.10), 0.03, None),
    "gasoline": ((0.97, 0.94, 0.75), 0.05, None),
    "diesel": ((0.95, 0.88, 0.45), 0.05, None),
    "kerosene": ((0.99, 0.985, 0.94), 0.05, None),
    "crude_oil_light": ((0.20, 0.06, 0.01), 0.001, None),
    "crude_oil_wti": ((0.30, 0.12, 0.02), 0.001, None),
    "bromine": ((0.25, 0.02, 0.005), 0.001, None),
}
EMISSIVE = "rayonne à cette température : l'émission de corps noir viendra avec la phase 154"
NOTES = {("blood", "viscosity"): "le sang n'est pas newtonien : sa viscosité baisse quand il s'écoule vite",
         ("lava_basalt", "viscosity"): "à 1 200 °C ; elle dépend beaucoup de la température et des cristaux",
         ("lava_rhyolite", "viscosity"): "rhyolite sèche à 900 °C",
         ("crude_oil_light", "density"): "calculée depuis 34,2 °API",
         ("crude_oil_wti", "density"): "calculée depuis 39 °API",
         ("crude_oil_light", "viscosity"): "viscosité cinématique mesurée fois la densité",
         ("crude_oil_wti", "viscosity"): "viscosité cinématique mesurée fois la densité",
         ("diesel", "viscosity"): "à 40 °C : viscosité cinématique mesurée fois la densité à cette température",
         ("kerosene", "viscosity"): "à 40 °C : viscosité cinématique mesurée fois la densité à cette température",
         ("apple_juice", "viscosity"): "12 % de matières dissoutes : viscosité cinématique mesurée fois la densité",
         ("gasoline", "boiling_point"): "mélange : intervalle de distillation", ("diesel", "boiling_point"): "mélange : intervalle de distillation"}

# --- Gaz -----------------------------------------------------------------------------------------
GASES = [
    ("air", "Air", "Air", [], ["air"], "Air", None, "other/mixed gases/air/nk/Ciddor.yml", None),
    ("nitrogen_gas", "Azote", "Nitrogen", ["diazote"], [], "Nitrogen", "nitrogen", main("N2", "Borzsonyi"), None),
    ("oxygen_gas", "Oxygène", "Oxygen", ["dioxygène"], ["oxidizer"], "Oxygen", "oxygen", main("O2", "Smith"), None),
    ("hydrogen_gas", "Hydrogène", "Hydrogen", ["dihydrogène"], ["fuel"], "Hydrogen", "hydrogen", main("H2", "Peck"), None),
    ("helium_gas", "Hélium", "Helium", [], ["noble"], "Helium", "helium", main("He", "Mansfield"), None),
    ("neon_gas", "Néon", "Neon", [], ["noble"], "Neon", "neon", main("Ne", "Bideau-Mehu"), None),
    ("argon_gas", "Argon", "Argon", [], ["noble"], "Argon", "argon", main("Ar", "Bideau-Mehu"), None),
    ("krypton_gas", "Krypton", "Krypton", [], ["noble"], "Krypton", "krypton", main("Kr", "Bideau-Mehu"), None),
    ("xenon_gas", "Xénon", "Xenon", [], ["noble"], "Xenon", "xenon", main("Xe", "Bideau-Mehu"), None),
    ("carbon_dioxide", "Dioxyde de carbone", "Carbon dioxide", ["CO2", "gaz carbonique"], [], "CarbonDioxide", "carbon dioxide", main("CO2", "Bideau-Mehu"), None),
    ("carbon_monoxide", "Monoxyde de carbone", "Carbon monoxide", ["CO"], ["fuel"], "CarbonMonoxide", "carbon monoxide", main("CO1", "Smith"), None),
    ("methane", "Méthane", "Methane", ["gaz naturel", "natural gas"], ["fuel"], "Methane", "methane", org("CH4 - methane", "Loria"), None),
    ("ethane", "Éthane", "Ethane", [], ["fuel"], "Ethane", "ethane", org("C2H6 - ethane", "Loria"), None),
    ("propane", "Propane", "Propane", [], ["fuel"], "n-Propane", "propane", None, None),
    ("butane", "Butane", "Butane", [], ["fuel"], "n-Butane", "butane", None, None),
    ("ethylene", "Éthylène", "Ethylene", [], ["fuel"], "Ethylene", "ethylene", org("C2H4 - ethylene", "Loria"), None),
    ("propylene", "Propylène", "Propylene", [], ["fuel"], "Propylene", "propylene", None, None),
    ("ammonia", "Ammoniac", "Ammonia", [], [], "Ammonia", "ammonia", main("NH3", "Cuthbertson"), None),
    ("chlorine_gas", "Dichlore", "Chlorine", ["chlore gazeux"], ["oxidizer"], "Chlorine", "chlorine", None, None),
    ("sulfur_dioxide", "Dioxyde de soufre", "Sulfur dioxide", [], [], "SulfurDioxide", "sulfur dioxide", None, None),
    ("hydrogen_sulfide", "Sulfure d'hydrogène", "Hydrogen sulfide", [], ["fuel"], "HydrogenSulfide", "hydrogen sulfide", None, None),
    ("nitrous_oxide", "Protoxyde d'azote", "Nitrous oxide", ["gaz hilarant"], ["oxidizer"], "NitrousOxide", "nitrous oxide", None, None),
    ("sulfur_hexafluoride", "Hexafluorure de soufre", "Sulfur hexafluoride", ["SF6"], [], "SulfurHexafluoride", "sulfur hexafluoride", main("SF6", "Vukovic"), None),
    ("refrigerant_r134a", "Réfrigérant R134a", "Refrigerant R134a", ["R134a"], [], "R134a", "1,1,1,2-tetrafluoroethane", None, None),
    ("steam", "Vapeur d'eau", "Steam", ["vapeur"], ["aqueous"], "Water", None, None, 373.15),
]
GAS_LITERATURE = {"helium": "helium_gas", "nitrogen": "nitrogen_gas", "oxygen": "oxygen_gas", "hydrogen": "hydrogen_gas", "chlorine": "chlorine_gas"}

SPECTRA = {}
LITERATURE = {}
for fluid, prop, value, low, high, source, temperature in (
        row.values() for row in raw("fluid_literature.csv", header=["f", "p", "v", "l", "h", "s", "t"])):
    LITERATURE.setdefault(GAS_LITERATURE.get(fluid, fluid), []).append((prop, float(value), low, high, source, float(temperature) if temperature else None))


def attempt(function, *args):
    """Valeur, ou `None` si CoolProp n'a pas ce modèle pour ce fluide."""
    try:
        value = function(*args)
    except ValueError:
        return None
    return value if math.isfinite(value) and value > 0 else None


def table(chemical, kind, temperature):
    """Première table tirée de mesures qui couvre `temperature`."""
    data = getattr(chemical, kind)
    for method in TABLES[kind]:
        # Une densité constante est donnée à 25 °C : bonne à 1 % près à la température ambiante.
        constant = method.endswith("CONST") and abs(temperature - 298.15) < 10
        if method in data.all_methods and (constant or data.test_method_validity(temperature, method)):
            value = data.calculate(temperature, method)
            if value and value > 0:
                return value, method
    return None, None


def facts_of(ident, cool_name, chemical_name, temperature, gas):
    facts = Facts()
    sublimes = False
    if cool_name:
        for prop, key in (("density", "D"), ("viscosity", "V"), ("specific_heat", "C"), ("thermal_conductivity", "L")):
            if temperature == "boil":
                value = attempt(cool.PropsSI, key, "P", ATM, "Q", 0, cool_name)
            elif gas:
                value = attempt(cool.PropsSI, key, "T|gas", temperature, "P", ATM, cool_name)
            else:
                value = attempt(cool.PropsSI, key, "T", temperature, "P", ATM, cool_name)
            facts.add(prop, value, "coolprop")
        if not gas:
            at = ("P", ATM) if temperature == "boil" else ("T", temperature)
            facts.add("surface_tension", attempt(cool.PropsSI, "I", *at, "Q", 0, cool_name), "coolprop")
        if ident != "air":
            boil = attempt(cool.PropsSI, "T", "P", ATM, "Q", 0, cool_name)
            # Sous le point triple, le liquide n'existe pas à pression normale (CO2, SF6).
            sublimes = boil and boil < cool.PropsSI("Ttriple", cool_name)
            if not sublimes:
                facts.add("boiling_point", boil, "coolprop")
    if chemical_name:
        chemical = Chemical(chemical_name, T=temperature, P=ATM)
        molar = chemical.MW / 1000
        if gas:
            kinds = (("viscosity", "ViscosityGas", None), ("thermal_conductivity", "ThermalConductivityGas", None))
        else:
            kinds = (("density", "VolumeLiquid", lambda v: molar / v), ("viscosity", "ViscosityLiquid", None),
                     ("surface_tension", "SurfaceTension", None), ("specific_heat", "HeatCapacityLiquid", lambda c: c / molar),
                     ("thermal_conductivity", "ThermalConductivityLiquid", None))
        for prop, kind, convert in kinds:
            value, _ = table(chemical, kind, temperature)
            facts.add(prop, convert(value) if value and convert else value, "chemicals")
        for prop, value in (("melting_point", chemicals.Tm), ("boiling_point", chemicals.Tb)):
            known = (chemicals.Tm_methods if prop == "melting_point" else chemicals.Tb_methods)(chemical.CAS)
            for method in ("CRC_ORG", "CRC_INORG", "WEBBOOK"):
                if method in known:
                    facts.add(prop, value(chemical.CAS, method=method), "chemicals")
                    break
    elif cool_name and ident not in ("air", "water", "steam"):
        # Point triple : à quelques centièmes de degré du point de gel à pression normale.
        if cool_name not in ("Helium",):
            facts.add("melting_point", attempt(cool.PropsSI, "Ttriple", cool_name), "coolprop", note="point triple")
    if sublimes and "boiling_point" in facts:
        facts["boiling_point"][0] = facts["boiling_point"][0][:4] + ("point de sublimation à pression normale", None)
    if ident in ("water", "steam"):
        facts["melting_point"] = []
        facts.add("melting_point", 273.15, "coolprop", note="glace à pression normale")
    for prop, value, low, high, source, at in LITERATURE.pop(ident, []):
        facts.add(prop, value, source, low or None, high or None, None, at)
    if ident in MELTS:
        facts.add("melting_point", MELTS[ident], "asm-casting")
    for (owner, prop), note in NOTES.items():
        if owner == ident and prop in facts:
            facts[prop][0] = facts[prop][0][:4] + (note, facts[prop][0][5])
    return facts


def visible(page):
    """Spectre d'un fluide transparent. Beaucoup de mesures s'arrêtent à 400 ou 450 nm : `n`, très
    régulier, est prolongé par la loi de Cauchy ajustée sur la partie mesurée (150 nm au moins)."""
    ns, ks, reference, has_k = spectrum(page, partial=True)
    known = [i for i, n in enumerate(ns) if n is not None]
    if len(known) < 15:
        return None
    if len(known) < len(ns):
        waves = numpy.array([WAVES[i] / 1000 for i in known])
        fit = numpy.polyfit(waves**-2, [ns[i] for i in known], 2)
        ns = [n if n is not None else float(numpy.polyval(fit, (w / 1000) ** -2)) for n, w in zip(ns, WAVES)]
        reference += f" ; mesuré de {WAVES[known[0]]} à {WAVES[known[-1]]} nm, prolongé par la loi de Cauchy"
    ks = [k if k is not None else 0.0 for k in ks]
    return ns, ks, reference, has_k


def water_spectrum(ident, scattering_source):
    """Eau : indice de Daimon et Masumura (20 °C), absorption de Pope et Fry, diffusion moléculaire."""
    ns, _, reference, _ = spectrum(main("H2O", "Daimon-20.0C"))
    absorption = {int(r["nm"]): float(r["a"]) for r in raw("water_visible.csv", header=["nm", "a"])}
    # k = absorption × longueur d'onde / 4 pi.
    ks = [absorption[w] * w * 1e-9 / (4 * math.pi) for w in WAVES]
    scattering = [MOREL * (1.3 if ident == "seawater" else 1.0) * (w / 500) ** -4.32 for w in WAVES]
    return ns, ks, f"{reference} ; absorption : Pope et Fry (1997), puis Smith et Baker (1981) après 720 nm", scattering, scattering_source


FLUID_SPECTRA = ""


def add_spectrum(ident, wanted):
    """Écrit le spectre d'un fluide et rend son identifiant, ou `None` s'il ne couvre pas le visible."""
    global FLUID_SPECTRA
    if wanted == "mercury":
        return "mercury"
    scattering = scattering_note = None
    page = "main/H2O/nk/Daimon-20.0C.yml"
    if wanted in ("water", "seawater"):
        note = "Morel (1974) : 0,00222 1/m à 500 nm, puissance -4,32" + (" ; 30 % de plus en mer" if wanted == "seawater" else "")
        ns, ks, reference, scattering, scattering_note = water_spectrum(wanted, note)
        has_k = True
    else:
        page = rii_file(wanted)
        data = page and visible(page)
        if not data:
            print("spectre visible incomplet :", ident, wanted)
            return None
        ns, ks, reference, has_k = data
    SPECTRA[ident] = (ns[21], page)
    FLUID_SPECTRA += f"""
[spectrum.{ident}]
source = "refractiveindex"
page = {json.dumps(page, ensure_ascii=False)}
reference = {json.dumps(reference, ensure_ascii=False)}
extinction_measured = {str(has_k).lower()}
n = [{', '.join(num(x, 8) for x in ns)}]
k = [{', '.join(num(x, 4) for x in ks)}]
"""
    if scattering:
        FLUID_SPECTRA += f"scattering = [{', '.join(num(x, 4) for x in scattering)}]\nscattering_note = {json.dumps(scattering_note, ensure_ascii=False)}\n"
    return ident


def emit(entry, family):
    ident, fr, en, aliases, tags, cool_name, chemical_name, wanted, temperature = entry
    gas = family == "gas"
    working = temperature or ROOM
    facts = facts_of(ident, cool_name, chemical_name, working, gas)
    if working == "boil":
        working = attempt(cool.PropsSI, "T", "P", ATM, "Q", 0, cool_name)
    spectrum_id = add_spectrum(ident, wanted) if wanted else None
    if spectrum_id and spectrum_id != "mercury":
        note = "à 590 nm" + (" ; mesuré à pression normale, entre 0 et 20 °C selon l'auteur" if gas else "")
        facts["ior"] = []
        facts.add("ior", SPECTRA[ident][0], "refractiveindex", note=note)
    if not facts.get("density"):
        raise SystemExit(f"{ident} : densité absente des sources")
    if not facts.get("viscosity"):
        print("viscosité inconnue :", ident)
    lines = ["[[material]]", f'id = "{ident}"', f"name_fr = {json.dumps(fr, ensure_ascii=False)}", f"name_en = {json.dumps(en, ensure_ascii=False)}"]
    if aliases:
        lines.append(f"aliases = {json.dumps(aliases, ensure_ascii=False)}")
    lines.append(f"tags = {json.dumps(tags + [family])}")
    if abs(working - ROOM) > 0.5:
        lines.append(f"temperature = {num(working, 5)}")
    opaque = any(tag in tags for tag in ("liquid_metal", "melt", "earth"))
    lines.append('finish = "polished"')
    if not opaque:
        lines.append('shading = "glass"')
    if spectrum_id:
        lines.append(f'spectrum = "{spectrum_id}"')
    if ident in MEASURED_RGB:
        source, scattering, absorption = MEASURED_RGB[ident]
        note = f", note = {json.dumps(RGB_NOTES[ident], ensure_ascii=False)}" if ident in RGB_NOTES else ""
        for key, values in (("absorption", absorption), ("scattering", scattering)):
            lines.append(f'{key} = {{ value = [{", ".join(num(v * 1000) for v in values)}], unit = "1/m", source = "{source}"{note} }}')
    elif ident in CHOSEN_RGB:
        seen, thickness, scattering = CHOSEN_RGB[ident]
        note = f"choisie pour l'affichage : part transmise {seen} à travers {thickness * 1000:g} mm"
        values = [-math.log(c) / thickness for c in seen]
        lines.append(f'absorption = {{ value = [{", ".join(num(v) for v in values)}], unit = "1/m", source = "simpleengine", estimated = true, note = {json.dumps(note, ensure_ascii=False)} }}')
        if scattering:
            lines.append(f'scattering = {{ value = [{", ".join(num(v) for v in scattering)}], unit = "1/m", source = "simpleengine", estimated = true, note = "choisie pour l\'affichage" }}')
    if "earth" in tags:
        lines.append('color = { value = [0.11, 0.066, 0.036], unit = "sRGB linear", source = "simpleengine", estimated = true, note = "terre mouillée, choisie" }')
    elif opaque and not spectrum_id:
        base = {"melt": [0.02, 0.016, 0.014]}["melt"] if "liquid_metal" not in tags else {"molten_gold": [0.9, 0.6, 0.2], "molten_copper": [0.85, 0.42, 0.25]}.get(ident, [0.75, 0.75, 0.75])
        lines.append(f'color = {{ value = [{", ".join(num(c, 3) for c in base)}], unit = "sRGB linear", source = "simpleengine", estimated = true, note = {json.dumps("couleur sans incandescence, choisie ; " + EMISSIVE, ensure_ascii=False)} }}')
    for prop in UNITS:
        if facts.get(prop):
            lines.append(quantity(prop, facts[prop], working))
    return "\n".join(lines)


for family, entries in (("liquid", LIQUIDS), ("gas", GASES)):
    texts = [emit(entry, family) for entry in entries]
    write(f"materials/{family}.toml", HEADER.replace("import_sources", "import_fluids") + f'version = 1\nfamily = "{family}"\ntemperature = {ROOM}\n\n' + "\n\n".join(texts) + "\n")
    print(f"{family} : {len(texts)}")
if LITERATURE:
    raise SystemExit(f"valeurs de fluid_literature.csv sans fluide : {sorted(LITERATURE)}")
write("fluid_spectra.toml", HEADER.replace("import_sources", "import_fluids") + """# Indices des liquides et des gaz, de 380 à 780 nm tous les 10 nm.
# n : indice, k : extinction, scattering : diffusion réduite (1/m) quand elle est mesurée.
version = 1
wavelength_nm = { start = 380.0, step = 10.0, count = 41 }
""" + FLUID_SPECTRA)
