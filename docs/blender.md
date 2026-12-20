# Modéliser avec Blender

Blender (gratuit, libre) sert à créer les modèles 3D du jeu. Deux façons de l'utiliser avec l'IA :

## 1. Sans fenêtre, depuis le moteur (outil MCP `blender_model`)

L'IA écrit un script Python Blender (`bpy`). Le moteur lance Blender en arrière-plan, exporte
un `.glb`, puis le fait passer dans la même chaîne que `generate_model` : retopologie, UV,
LOD (`_lod1`, `_lod2`), fiche dans `generated/generated.json`, note de style.

1. `blender_status` : Blender est-il installé ? (sinon, le message dit comment l'installer)
2. `blender_model { "name": "puits", "prompt": "un vieux puits", "script": "…" }`
3. `create_entity { "Model3d": { "model": "generated/puits.glb" }, "Transform3d": … }`
4. `screenshot` pour vérifier.

Dans le script, la scène est vide et ceci est fourni :

| Nom | Rôle |
|---|---|
| `se_material(rôle)` | Matériau Principled BSDF aux couleurs du guide de style (`bois`, `pierre`, `toit`, `metal`, `feuillage`, `tissu`, `peau`, `eau`, `terre`, `lumiere`) |
| `se_assign(obj, rôle)` | Donne ce matériau à l'objet |
| `se_smooth(obj, angle=30)` | Ombrage lisse, arêtes vives gardées |
| `SE_NAME`, `SE_SEED`, `SE_PALETTE` | Nom, graine (`random` est déjà initialisé), palette |

Unités en mètres. Dans Blender, Z est vers le haut ; l'export convertit en Y vers le haut (moteur).
Les `print()` du script reviennent à l'IA ; une erreur donne la ligne du script.

`generate_model` accepte aussi `"provider": "blender"` : le modèle du générateur intégré passe
dans Blender pour une finition (biseau léger, ombrage lissé).

**Où le moteur cherche Blender :** `SE_BLENDER` (chemin de `blender.exe`), le `PATH`,
`C:\Program Files\Blender Foundation\Blender X.Y\`, puis un Python avec `bpy`
(`SE_BLENDER_PYTHON`, `pip install bpy`, Python 3.11).

**Sécurité :** le script est du Python complet, sans bac à sable. L'outil demande la permission
MCP `scripts` et le serveur MCP n'écoute que sur `127.0.0.1` avec un jeton.

## 2. Dans l'interface de Blender (MCP officiel de Blender)

Pour modéliser à la main avec l'aide de l'IA, Blender Lab publie un serveur MCP officiel
(Blender 5.1 ou plus) : un module complémentaire à installer dans Blender, plus le connecteur
« Blender » côté Claude. Installation : https://lab.blender.org/mcp-server/

Exporter ensuite en `.glb` (Fichier › Exporter › glTF 2.0, « +Y Up ») dans `assets/models/` :
le moteur recharge le fichier à chaud.
