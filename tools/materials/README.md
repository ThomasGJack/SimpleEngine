# Données des matériaux réels

`import_sources.py` construit `crates/matter/data/` (éléments, matériaux, spectres, frottements) à partir de sources libres. Il n'invente rien : une propriété absente des sources reste absente du fichier, et le moteur la rapporte « inconnue ».

`sources.toml` (titre, adresse, licence de chaque source) et `finishes.toml` (finitions) sont écrits à la main ; tout le reste est régénéré. `materials/safety_glass.toml` (verres trempé et feuilleté) est aussi écrit à la main, avec ses sources.

## Régénérer

```
pip install pyyaml rdata
python3 tools/materials/import_sources.py <dossier des sources>
cargo test -p se_matter
```

Le dossier des sources contient :

| Dossier | Contenu | Version utilisée |
|---|---|---|
| `mx` | paquet PyPI [`mendeleev`](https://pypi.org/project/mendeleev/) dézippé | 1.4.0 |
| `x` | paquets PyPI dézippés : `colour-science` (`colour/`), `ht`, `materials_compendium`, `pymatgen-core` (`pymatgen_core/`), `pyroomacoustics`, `xraydb` | 0.4.7, 1.2.0, 0.1.2, puis les dernières au 21 décembre 2026 |
| `rii` | [`polyanskiy/refractiveindex.info-database`](https://github.com/polyanskiy/refractiveindex.info-database) | `e6d15e3` |
| `fc` | [`FreeCAD/FreeCAD`](https://github.com/FreeCAD/FreeCAD) (fiches `Materials/Standard`) | `f8df2d8` |
| `pba` | [`AntonPalmqvist/physically-based-api`](https://github.com/AntonPalmqvist/physically-based-api) | `bed520a` |
| `nico` | [`nicoguaro/material_database`](https://github.com/nicoguaro/material_database) | `3ad37be` |
| `cr_BIOMASS` | [`cran/BIOMASS`](https://github.com/cran/BIOMASS) (Global Wood Density Database) | `cc39092` |

`raw/` contient les tables recopiées depuis des publications (Wood Handbook de l'USDA, couleurs mesurées de bois, frottements, rebonds) ; chaque fichier cite la sienne en tête.

## Liquides et gaz (phase 153)

`import_fluids.py` construit `materials/liquid.toml`, `materials/gas.toml` et `fluid_spectra.toml`, avec les mêmes règles.

```
pip install CoolProp chemicals thermo numpy
python3 -I tools/materials/import_fluids.py <dossier des sources>
```

- Corps purs : [CoolProp](https://github.com/CoolProp/CoolProp) (MIT), confirmé par les tables de [chemicals](https://github.com/CalebBell/chemicals) et [thermo](https://github.com/CalebBell/thermo) (MIT) qui viennent de mesures.
- Mélanges et métaux fondus : `raw/fluid_literature.csv`, chaque ligne avec sa publication.
- Absorption de l'eau : `raw/water_visible.csv`. Absorption et diffusion du lait, des jus, du vin et de la bière : table de [pbrt-v3](https://github.com/mmp/pbrt-v3) (BSD), mesurée par Jensen et al. (2001) et Narasimhan et al. (2006).

Une couleur choisie faute de mesure est marquée `estimated`.

## Gaz sous pression (phase 156)

`import_gas_state.py` construit `crates/matter/data/gas_state.toml` : point critique, chaleur molaire, combustion et limites d'explosivité de chaque gaz (paquets `CoolProp` et `chemicals`).

## Chaleur et feu (phase 154)

`import_heat.py` construit `crates/matter/data/heat.toml` : des tables `[[heat]]`, chacune avec sa cible (`for`, un matériau ou un liquide) et ses grandeurs. Elles complètent les matériaux déjà connus sans remplacer une valeur existante.

```
python3 -I tools/materials/import_heat.py <dossier des sources>
```

- Température d'allumage, pouvoir calorifique, chaleur de gazéification, résidu et suie : `raw/fire_literature.csv`, chaque ligne avec sa publication (Wood Handbook, FAA, NIST, FSRI, UCF, BRANZ).
- Fusion et ébullition : `chemicals` (MIT) ; points d'éclair des liquides : table citée dans `sources.toml`.

Un matériau du projet (`.semat`) accepte les mêmes grandeurs.

## Électricité (phase 155)

`crates/matter/data/electric.toml` est écrit à la main : résistivité à 20 °C et coefficient de température des métaux et de l'eau, chacun avec sa source dans `sources.toml`. Un matériau sans valeur est isolant et rapporté comme tel.

## Règles

- MatWeb n'est pas utilisable (redistribution interdite) : ses valeurs sont refusées par le script, même recopiées ailleurs.
- La première source donne la valeur, une seconde source **indépendante** la confirme (`check`). Une table qui recopie la première n'est pas une confirmation.
- Quand deux sources se contredisent, la marge (`range`) couvre les deux et la note le dit.
- Une valeur théorique (densité de l'oganesson, par exemple) n'est pas une mesure : elle est écartée.
