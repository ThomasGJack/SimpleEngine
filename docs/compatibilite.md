# Compatibilité dans le temps

Un jeu commencé aujourd'hui s'ouvre avec les versions suivantes de SimpleEngine, sans rien corriger à la main. Voici ce qui peut changer entre deux versions, et comment.

## La règle

| Ce que ton jeu utilise | Correctif (0.3.1 → 0.3.2) | Version mineure (0.3 → 0.4) | Version majeure (à partir de la 1.0) |
|---|---|---|---|
| Fichiers du projet (`.seproj`, scènes, prefabs, scripts…) | s'ouvrent | s'ouvrent | s'ouvrent |
| Fonctions Luau, outils MCP, composants | aucun retrait | ajouts ; retrait seulement après la période d'annonce | retrait après la période d'annonce |
| Rendu, physique, équilibrage | corrections | peuvent s'améliorer, donc changer un peu | peuvent changer |
| Protocole réseau | peut changer : client et serveur se mettent à jour ensemble | idem | idem |

- **Un format de fichier publié reste lisible pour toujours.** Un ancien fichier est converti à l'ouverture, et écrit au nouveau format quand on l'enregistre.
- **Période d'annonce.** Une fonction Luau, un outil MCP ou un composant remplacé marche encore pendant **au moins deux versions mineures** (dépassé en 0.3, retiré au plus tôt en 0.5). À partir de la 1.0, il marche jusqu'à la version majeure suivante.
- **L'avertissement donne la nouvelle écriture**, avec le fichier et la ligne : `la fonction « a.b » est remplacée depuis la 0.3.0 et s'arrêtera en 0.5.0 ; écrire : c.d`. Une fois l'ancienne écriture retirée, l'erreur dit encore quoi écrire.
- **L'autre sens n'est pas promis** : un projet enregistré par une version récente peut ne pas s'ouvrir dans une ancienne. Le moteur dit alors quelle version installer.
- Les préversions (`-beta`) ne comptent pas comme publiées.

## Ton projet et sa version

Le `.seproj` porte la version du moteur qui l'a enregistré :

```toml
version = 1
engine = "0.2.0"
```

L'éditeur l'écrit à chaque enregistrement. Un projet sans cette ligne date d'avant la 0.2.

Plusieurs versions du moteur s'installent côte à côte (voir [`installeur.md`](installeur.md)). Un double-clic sur un `.seproj` ouvre la version du projet si elle est installée, sinon une version plus récente.

## Mettre un projet à jour

Ce n'est jamais obligatoire. La mise à jour convertit les scènes et les prefabs, réécrit les appels dépassés dans les scripts et change la version du projet.

| Où | Aperçu | Mettre à jour | Revenir en arrière |
|---|---|---|---|
| Éditeur | **Fichier > Mettre à jour le projet…** | bouton **Mettre à jour** | bouton **Annuler la mise à jour** |
| IA (MCP) | `project_compat`, `upgrade_project` avec `dry_run: true` | `upgrade_project` | `rollback_project` |
| Ligne de commande | `sebuild jeu.seproj --upgrade --dry-run` | `sebuild jeu.seproj --upgrade` | `sebuild jeu.seproj --rollback` |

Les fichiers d'origine sont copiés dans `.simpleengine/backups/`. Un fichier retouché après la mise à jour n'est écrasé par le retour arrière qu'après confirmation. Un appel dont les arguments ont changé est signalé avec sa ligne, et reste à réécrire à la main ; il marche en attendant.

## Pour ceux qui développent le moteur

**Remplacer une fonction Luau, un outil MCP ou un composant**

1. Écrire la nouvelle version et retirer l'ancienne du code.
2. Ajouter une entrée dans `crates/compat/data/remplacements.toml` : `old`, `new`, `since`, `removed_in`. Si les arguments ont changé : `adapter` (Luau) ou `params` (MCP), et `write` pour montrer la nouvelle écriture.
3. C'est tout : le moteur sert l'ancienne écriture, avertit, et la mise à jour de projet la réécrit. L'entrée reste dans le fichier après le retrait.

**Changer un format** : augmenter sa version et ajouter une étape de conversion dans `crates/core/src/migrate.rs`.

**Ce que la CI vérifie**

- `crates/server/tests/public_api.rs` relève l'API publique (fonctions Luau, outils MCP et leurs arguments, composants et leurs champs, versions des formats) et la compare à celle de chaque version publiée, `crates/compat/api/<version>.json`. Un retrait sans entrée, une période trop courte, un argument devenu obligatoire ou un format qui n'est plus lu font échouer le test.
- `crates/server/tests/temoins.rs` ouvre, joue et compile les projets d'exemple de chaque version publiée, gardés tels quels dans `tests/temoins/<version>/`. On n'y touche jamais : un témoin qui échoue se répare dans le moteur.

**Avant de publier une version** : `./scripts/figer-version.sh` fige l'API et les exemples de la version du workspace. La publication (`release.yml`) refuse un tag qui n'est pas figé.
