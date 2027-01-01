# Kit logo SimpleEngine

Logo officiel de SimpleEngine : le monogramme **SE** (S gris, E orange, angles taillés à 45°) et le logo texte **Simple**(blanc)**Engine**(orange).
Le nom et le logo sont protégés par la [politique de marque](../../TRADEMARK.md) : un jeu peut afficher « Fait avec SimpleEngine » avec ce logo, sans le déformer.

## Couleurs (palette Forge Doux)

| Rôle | Couleur |
|---|---|
| Fond sombre | `#18191c` |
| Orange (E, « Engine ») | `#f08a3c` |
| Gris clair (S, « Simple ») | `#e6e6e8` |
| Texte secondaire (slogan) | `#9a9aa0` |

Police : **Chakra Petch** (Bold pour le nom, Medium pour le slogan), licence libre SIL OFL, fournie dans `police/`. Dans les SVG, le texte est déjà converti en tracés : aucune police à installer pour les afficher.

## Quel fichier pour quel usage

| Usage | Fichier |
|---|---|
| Logo principal (fond sombre) | `svg/logo_horizontal.svg` |
| Logo sur fond clair | `svg/logo_horizontal_fond_clair.svg` |
| Logo empilé (carré, affiche) | `svg/logo_vertical.svg` |
| Logo texte seul | `svg/logo_texte.svg` (+ `_fond_clair`, `_mono_blanc`, `_mono_noir`) |
| Icône seule, fond transparent | `svg/icone.svg` (+ `icone_fond_clair`, `icone_mono_blanc`, `icone_mono_noir`) |
| Icône d'application (tuile arrondie) | `svg/icone_tuile_arrondie.svg`, PNG de 16 à 1024 px dans `png/icone_tuile/` |
| Icône carrée / ronde (Discord, avatar GitHub…) | `png/icone_carree/`, `png/icone_ronde/` |
| Icône Windows de l'exécutable | `windows/simpleengine.ico` (16 à 256 px), intégrée aux programmes par `windows/simpleengine.rc` |
| Tuiles Microsoft Store / MSIX | `windows/tuiles/` |
| Icône macOS | `macos/simpleengine.icns` |
| Icônes Linux (hicolor) | `linux/simpleengine_NxN.png` |
| Site web | `favicon/` (favicon.ico, favicon.svg, apple-touch-icon, manifest, balises à coller) |
| Aperçu GitHub (Settings → Social preview) | `png/reseaux/github_apercu_social_1280x640.png` |
| Bannière README | `png/reseaux/readme_banniere_1600x400.png` |
| Réseaux sociaux | `png/reseaux/` (X, YouTube, Discord, LinkedIn, Facebook) |
| Page Steam | `png/steam/` (capsules, bibliothèque, hero, logo transparent) |
| Fonds d'écran, écran de démarrage, installeur | `png/fonds/` |

## Règles simples

- Garder un espace libre autour du logo d'au moins la largeur du trait du S.
- Ne pas changer les couleurs, ne pas étirer, ne pas ajouter d'ombre ni de contour.
- Sur fond clair : utiliser les versions `_fond_clair` (S sombre, E orange).
- Sur une photo chargée ou une seule couleur imposée : utiliser `_mono_blanc` ou `_mono_noir`.
- En dessous de 32 px, utiliser l'icône seule (tuile arrondie), jamais le logo avec le texte.

## Régénérer le kit

Tout est produit par `tools/branding/` à partir d'un seul dessin vectoriel (`icon_glyph.py`) :

```
pip install fonttools pillow
python3 tools/branding/generer_kit.py assets/branding
node tools/branding/rendre_png.js assets/branding/jobs.json
python3 tools/branding/icones.py assets/branding
```

Le rendu PNG utilise Playwright + Chromium. Les très grands PNG (logo à 6500 px, fond 4K) ne sont pas versionnés : ils se régénèrent avec ces commandes.
