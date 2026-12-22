# Connecter une IA

À la fin de cette page, ton assistant (Claude Code, Claude Desktop ou un autre) pilote l'éditeur : il crée des objets, écrit des scripts, lance le jeu et regarde le résultat.

Le lien se fait par **MCP** (Model Context Protocol), un protocole ouvert qui permet à une IA d'utiliser les outils d'un programme. SimpleEngine contient déjà le serveur MCP ; il démarre avec l'éditeur.

## L'essentiel

| | Valeur |
|---|---|
| Adresse | `http://127.0.0.1:7878/mcp` |
| Transport | HTTP « Streamable » |
| Authentification | en-tête `Authorization: Bearer JETON` |
| Réglages | éditeur, menu **Paramètres > IA (MCP)…** |

`127.0.0.1` désigne ton propre ordinateur : le serveur n'est joignable ni depuis ton réseau, ni depuis Internet.

## 1. Vérifier que le serveur tourne

Lance l'éditeur. En haut à droite, l'étiquette indique **MCP actif · port 7878**. Clique dessus pour ouvrir les réglages.

Si elle dit **MCP arrêté**, coche **Serveur MCP activé**, puis clique sur **Enregistrer et appliquer**.

## 2. Récupérer le jeton

Le jeton est un mot de passe de 64 caractères, créé au hasard au premier lancement. Dans la fenêtre des réglages, section **Clients autorisés**, clique sur **Copier** à côté de **Jeton**.

Il est rangé dans un fichier `mcp.toml`, dont le chemin est écrit en bas de la même fenêtre. Cet emplacement dépend de la façon dont l'éditeur a été lancé :

| Lancement | Fichier |
|---|---|
| Par l'écran d'accueil, sous Windows | `%LOCALAPPDATA%\SimpleEngine\editeur\mcp.toml` |
| Par l'écran d'accueil, sous Linux | `~/.local/share/simpleengine/editeur/mcp.toml` |
| Par l'écran d'accueil, sous macOS | `~/Library/Application Support/SimpleEngine/editeur/mcp.toml` |
| Avec un projet (`--project`, double-clic sur un `.seproj`) | `<projet>/.simpleengine/mcp.toml` |

Le jeton ne change pas quand tu ouvres un autre projet sans quitter l'éditeur. En revanche, un éditeur lancé directement sur un projet utilise le jeton de ce projet.

> [!WARNING]
> Ne publie jamais `mcp.toml`. Les projets créés par l'éditeur ont un `.gitignore` qui écarte le dossier `.simpleengine/`. En cas de fuite, clique sur **Régénérer**, puis sur **Enregistrer et appliquer**.

## 3. Configurer ton assistant

### Claude Code

Dans les réglages de l'éditeur, section **Copier la config**, clique sur **Claude Code**, puis colle la commande dans un terminal :

```bash
claude mcp add --transport http simpleengine http://127.0.0.1:7878/mcp --header "Authorization: Bearer JETON"
```

Cette commande n'enregistre SimpleEngine que pour le dossier où tu la lances. Pour l'avoir dans tous tes dossiers, ajoute `--scope user` :

```bash
claude mcp add --transport http --scope user simpleengine http://127.0.0.1:7878/mcp --header "Authorization: Bearer JETON"
```

Pour partager la configuration avec une équipe, écris un fichier `.mcp.json` à la racine du projet. Le jeton vient d'une variable d'environnement, dont tu choisis le nom, pour ne pas finir dans Git :

```json
{
  "mcpServers": {
    "simpleengine": {
      "type": "http",
      "url": "http://127.0.0.1:7878/mcp",
      "headers": { "Authorization": "Bearer ${SIMPLEENGINE_TOKEN}" }
    }
  }
}
```

### Claude Desktop

Son fichier de configuration lance des programmes locaux et leur parle par **stdio**, c'est-à-dire par leur entrée et leur sortie texte. Le programme libre [mcp-remote](https://github.com/geelen/mcp-remote) fait le pont avec l'adresse HTTP de l'éditeur. Il demande [Node.js](https://nodejs.org/) 18 ou plus récent.

1. Dans Claude Desktop, ouvre **Settings > Developer > Edit Config**. Le fichier s'appelle `claude_desktop_config.json`.
2. Ajoute `simpleengine` en remplaçant `JETON` :

```json
{
  "mcpServers": {
    "simpleengine": {
      "command": "npx",
      "args": [
        "-y",
        "mcp-remote",
        "http://127.0.0.1:7878/mcp",
        "--transport",
        "http-only",
        "--header",
        "Authorization:${SE_AUTH}"
      ],
      "env": { "SE_AUTH": "Bearer JETON" }
    }
  }
}
```

3. Lance l'éditeur, puis quitte complètement Claude Desktop et rouvre-le.

N'ajoute pas d'espace après `Authorization:` : sous Windows, Claude Desktop coupe les arguments qui contiennent des espaces. C'est pour cela que la valeur est dans `env`.

Un connecteur ajouté sur le site claude.ai ne convient pas : il part des serveurs d'Anthropic, qui ne peuvent pas joindre ton ordinateur.

### Codex et LM Studio

Les boutons **Codex** et **LM Studio** de la section **Copier la config** copient le texte prêt à coller.

Pour Codex, dans `~/.codex/config.toml` :

```toml
[mcp_servers.simpleengine]
url = "http://127.0.0.1:7878/mcp"
http_headers = { Authorization = "Bearer JETON" }
```

Pour LM Studio, dans `mcp.json` :

```json
{
  "mcpServers": {
    "simpleengine": {
      "url": "http://127.0.0.1:7878/mcp",
      "headers": { "Authorization": "Bearer JETON" }
    }
  }
}
```

### Un autre client

Choisis le transport **HTTP** (parfois écrit « Streamable HTTP »), l'adresse `http://127.0.0.1:7878/mcp` et l'en-tête `Authorization` avec la valeur `Bearer JETON`. L'ancien transport SSE seul ne convient pas. Si ton client ne connaît que stdio, reprends la configuration de Claude Desktop.

## 4. Vérifier que ça marche

Avec Claude Code, `claude mcp list` affiche l'état de `simpleengine`, et `/mcp` le montre pendant une conversation.

Demande ensuite à ton assistant :

> Avec SimpleEngine, liste les modèles de projet, puis fais une capture de la scène ouverte.

Chaque appel apparaît dans le panneau **Journal IA** de l'éditeur, avec le nom du client, l'outil et le résultat. Si le journal reste vide, l'assistant n'a pas utilisé le moteur.

## Sans l'éditeur : stdio et serveur de jeu

Le programme `client`, qui affiche le jeu, peut aussi être lancé par l'assistant, en stdio et sans pont. L'IA pilote alors cette fenêtre de jeu, pas l'éditeur : les outils propres à l'éditeur, comme `create_project` ou `open_project`, manquent.

```json
{
  "mcpServers": {
    "simpleengine-jeu": {
      "command": "C:\\SimpleEngine\\target\\release\\client.exe",
      "args": [
        "--mcp-stdio", "claude-code",
        "--mcp-config", "C:\\Jeux\\MonJeu\\.simpleengine\\mcp.toml",
        "--project", "C:\\Jeux\\MonJeu\\MonJeu.seproj"
      ]
    }
  }
}
```

`claude-code` est le nom d'un client inscrit dans `mcp.toml` ; ses permissions s'appliquent, et le jeton n'est pas demandé. Donne des chemins complets et adapte-les à ton ordinateur.

| Programme | HTTP | Port par défaut |
|---|---|---|
| Éditeur | démarre tout seul | 7878 |
| `client --mcp` | sur demande | 7878, à changer avec `--mcp-port` si l'éditeur est ouvert |
| `server --mcp` | sur demande | celui de `mcp.toml` + 1, donc 7879 |

`client` et `server` lisent `.simpleengine/mcp.toml` dans le dossier où tu les lances, sauf avec `--mcp-config`. Pour un serveur de jeu, utilise le mode HTTP. Un jeu exporté ne contient aucun serveur MCP.

## Erreurs courantes

| Ce que tu vois | Cause et solution |
|---|---|
| Connexion refusée | L'éditeur est fermé ou le MCP arrêté. Lance l'éditeur avant l'assistant. |
| « jeton MCP manquant » (401) | L'en-tête `Authorization` n'est pas envoyé. Vérifie l'orthographe et le mot `Bearer`. |
| « jeton MCP inconnu » (401) | Le jeton vient d'un autre `mcp.toml`, ou il a été régénéré. Recopie-le depuis les réglages. |
| « port MCP 127.0.0.1:7878 indisponible » | Un autre éditeur ou un jeu lancé avec `--mcp` occupe le port. Ferme-le, ou change **Port** ici et dans l'assistant. |
| « permission « scripts » requise… » | Coche la permission manquante dans **Clients autorisés**, puis enregistre. |
| « client MCP « … » absent de la configuration » | Le nom donné à `--mcp-stdio` n'est pas dans `mcp.toml`. Le message liste les noms connus. |
| Aucun outil dans Claude Desktop | Vérifie que `node --version` répond, puis lis les journaux : `%APPDATA%\Claude\logs` sous Windows, `~/Library/Logs/Claude` sous macOS. |
| Des outils manquent | Certains assistants limitent le nombre d'outils, et SimpleEngine en a plus de 500. Demande-lui d'appeler `find_tools`. |
| L'appel échoue après 30 secondes | L'action peut encore aboutir : regarde l'éditeur avant de la redemander. Une fenêtre figée ou un jeu arrêté dans le débogueur donnent le même message. |

Si rien n'y fait, vois [Ça ne marche pas](Ca-ne-marche-pas).

**Suite :** [Ton premier jeu avec l'IA](Premier-jeu-avec-l-IA) · [Ce que l'IA peut faire](IA-et-MCP) · [Liste des outils](Outils-MCP)
