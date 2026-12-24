"""Assemble la carte libre et les zones en une seule scène : python outils/assembler.py

Lit assets/scenes/rassemblement.sescene et zones/<zone>/<zone>.sescene, écrit
assets/scenes/demo.sescene et assets/demo.seserver. Sans moteur ni dépendance.
Les centres et les hauteurs de sol viennent de CONVENTIONS.md. Une zone absente est sautée.
"""
import json, math, re, sys, tomllib
from pathlib import Path

sys.stdout.reconfigure(encoding="utf8")
GAME = Path(__file__).resolve().parent.parent
ASSETS, ZONES = GAME / "assets", GAME / "zones"
MAP, CONFIG = ASSETS / "scenes/rassemblement.sescene", ASSETS / "rassemblement.seserver"
# Ressources sans place sur la carte : leur scène ne sert qu'à les essayer seules.
EVERYWHERE = {"personnages"}
OUT_SCENE, OUT_CONFIG = ASSETS / "scenes/demo.sescene", ASSETS / "demo.seserver"
RADIUS = 40.0  # rayon d'une zone (m)

# Dossier de chaque zone. Les noms des zones pas encore livrées sont provisoires.
SLOTS = {"casse": "E1", "feu": "E2", "gaz": "E2", "electricite": "E3",
         "foule": "O1", "vetements": "O2", "sons": "O3", "saisons": "N1", "eau": "N2", "avions": "S1", "port": "P1"}

# Écart au centre (m) : l'atelier gaz partage E2 avec le feu, entre E1 et lui ; la dalle du
# barrage se pose 10 cm au-dessus du sol.
OFFSETS = {"gaz": (-45.0, 0.0, 0.0), "eau": (0.0, 0.1, 0.0)}

# Composants communs à toute la carte : ceux d'une zone feraient doublon.
SHARED = {"Climate", "Environment", "LivingSky", "DirectionalLight", "Terrain", "Camera3d"}

# Champs en coordonnées du monde, en plus de Transform3d (« * » : chaque élément d'une liste).
WORLD_XYZ = {"Cable": ["path.*"], "VehicleState": ["position"], "Zone": ["center"],
             "NavAgent": ["destination"], "NavWander": ["targets.*"], "NavQueue": ["exit"],
             "NavDoor": ["rest"]}
WORLD_XZ = {"Herd": ["home", "winter_home"], "Stroll": ["center"]}
# Dans le monde seulement si le champ voisin « target » est absent.
WORLD_UNLESS_TARGET = {"LookAt": [""], "Reach": ["right", "left"]}

# Champs qui citent une autre entité par son « id » (crates/*, appels à link_entities).
LINKS = {"Parent": ["id"], "Cable": ["from.id", "to.id"], "Seats": ["occupants.*"], "Seated": ["vehicle"],
         "LiquidTank": ["outlet.into"], "Joints3d": ["links.*.to"], "JointLine": ["joint"],
         "LookAt": ["target"], "Reach": ["right.target", "left.target"], "CameraFollow": ["target"],
         "Interaction": ["partner"], "HerdMember": ["herd"], "NavAgent": ["crossing.link"],
         "NavGroup": ["leader"], "NavQueueTicket": ["queue"], "NavCover": ["threats.*"],
         "LifeActivity": ["object"], "LifeObject": ["users.*"], "GasLink": ["from", "to"], "Estate": ["owner", "keys.*"],
         "Resident": ["home", "work", "lost_home", "errand", "friends.*", "family.*.who"]}

# Composants relus dans le code du moteur : aucune autre position du monde ni citation.
CHECKED = SHARED | set(LINKS) | set(WORLD_XYZ) | set(WORLD_XZ) | {
    "Name", "Transform3d", "Model3d", "Material3d", "RealMaterial", "Collider3d", "RigidBody3d",
    "PointLight", "AudioOccluder", "Breakable", "DestructionSettings", "Data", "Electric",
    "GasVolume", "Grabbable", "Vehicle", "Script", "SmokeFire", "WorldPanel", "Animator", "CrowdGait",
    "CrowdLook", "CrowdOutfit", "LifeMemory", "Npc", "Relationships", "Senses", "TalkNpc", "Director",
    "Water", "DayCycle", "LifePlace", "Town", "ParticleEmitter",
    "AudioEmitter", "BoneSocket", "ContactSound", "Planting", "ReverbZone", "WindCloth", "WindSource"}
ASSET = re.compile(r"[^@\s]+\.(glb|gltf|png|jpg|wav|ogg|mp3|se[a-z0-9]+)")

warnings = []


def warn(text):
    warnings.append(text)
    print("  ATTENTION :", text)


def refs(value, path):
    """Couples (conteneur, clé) désignés par « a.*.b » ; les champs absents ou nuls sont sautés."""
    head, _, rest = path.partition(".")
    if head == "*":
        keys = range(len(value)) if isinstance(value, list) else []
    else:
        keys = [head] if isinstance(value, dict) and value.get(head) is not None else []
    for key in keys:
        if rest:
            yield from refs(value[key], rest)
        elif value[key] is not None:
            yield value, key


def assets_in(value):
    """Couples (conteneur, clé) de tous les chemins de fichiers d'un composant."""
    items = value.items() if isinstance(value, dict) else enumerate(value) if isinstance(value, list) else ()
    for key, item in items:
        if isinstance(item, str):
            if ASSET.fullmatch(item):
                yield value, key
        else:
            yield from assets_in(item)


def load(path):
    scene = json.loads(path.read_text(encoding="utf8"))
    if scene.get("version") != 2:
        raise ValueError(f"version {scene.get('version')} au lieu de 2")
    return scene["entities"]


def slots_from_conventions():
    """Emplacements : nom -> (x, y, z)."""
    text = (GAME / "CONVENTIONS.md").read_text(encoding="utf8").replace("−", "-")
    heights = {n: float(y) for n, y in re.findall(r"\*\*([A-Z]\d) à y = (-?\d+)\*\*", text)}
    centers = re.findall(r"^\| ([A-Z]\d) \| \((-?\d+), (-?\d+)\)", text, re.M)
    if missing := set(SLOTS.values()) - {n for n, _, _ in centers}:
        sys.exit(f"CONVENTIONS.md : centre introuvable pour {sorted(missing)}")
    if missing := {"N1", "N2"} - set(heights):
        sys.exit(f"CONVENTIONS.md : hauteur du sol introuvable pour {sorted(missing)}")
    return {n: (float(x), heights.get(n, 0.0), float(z)) for n, x, z in centers}


def is_ground(components):
    """Sol d'essai : dalle plus large que la zone, dont le dessus est à y = 0."""
    t = components.get("Transform3d")
    if not t or not {"Model3d", "Collider3d"} & set(components):
        return False
    sx, sy, sz = t["scale"]
    return min(sx, sz) >= 2 * RADIUS and abs(t["translation"][1] + sy / 2) < 0.1


def filter_entities(entities, has_settings):
    """Écarte ce que la carte fournit déjà. Rend les entités gardées et la liste des écartées."""
    kept, dropped = [], []
    for entity in entities:
        components = entity["components"]
        name = components.get("Name", "(sans nom)")
        shared = SHARED & set(components)
        # Décor d'essai d'une zone (sol, arbres de fond) : la carte a le sien.
        if name.startswith("essai/") and not shared:
            dropped.append((name, "décor d'essai", entity.get("id")))
            continue
        if has_settings and "DestructionSettings" in components:
            shared.add("DestructionSettings")
        if name.split("/")[-1].startswith("essai_") or name.startswith("essai/") and "Environment" not in components:
            dropped.append((name, "essai", entity.get("id")))
            continue
        if is_ground(components):
            dropped.append((name, "sol", entity.get("id")))
            continue
        if shared:
            sky = components.get("Environment")
            note = f" (heure voulue : {sky['time_of_day']} h, temps {sky['weather']})" if sky else ""
            if set(components) - shared <= {"Name", "Transform3d"}:
                dropped.append((name, ", ".join(sorted(shared)) + note, entity.get("id")))
                continue
            dropped.append((name, "seulement " + ", ".join(sorted(shared)) + note, None))
            for key in shared:
                del components[key]
        kept.append(entity)
    return kept, dropped


def move(components, center):
    def shift(holder, key, axes):
        point = holder[key]
        # Le moteur lit des flottants simples : 6 décimales suffisent. NavDoor.rest garde son lacet.
        for i, axis in enumerate(axes):
            point[i] = round(point[i] + center[axis], 6)
    if "Transform3d" in components:
        shift(components["Transform3d"], "translation", (0, 1, 2))
    for table, axes in ((WORLD_XYZ, (0, 1, 2)), (WORLD_XZ, (0, 2))):
        for name in table.keys() & components.keys():
            for path in table[name]:
                for holder, key in list(refs(components[name], path)):
                    shift(holder, key, axes)
    for name in WORLD_UNLESS_TARGET.keys() & components.keys():
        for side in WORLD_UNLESS_TARGET[name]:
            part = components[name].get(side) if side else components[name]
            if part and part.get("target") is None and part.get("point"):
                shift(part, "point", (0, 1, 2))


def renumber(entities, next_id, where):
    """Nouveaux « id », uniques dans la scène assemblée, et citations corrigées."""
    ids = {}
    for entity in entities:
        if entity.get("id") is not None:
            if entity["id"] in ids:
                raise ValueError(f"id {entity['id']} en double")
            ids[entity["id"]] = next_id
            entity["id"] = next_id
            next_id += 1
    for entity in entities:
        components = entity["components"]
        for name in LINKS.keys() & components.keys():
            for path in LINKS[name]:
                for holder, key in list(refs(components[name], path)):
                    if holder[key] in ids:
                        holder[key] = ids[holder[key]]
                    elif name == "Parent":
                        warn(f"{where} : {components.get('Name')} perd son parent, écarté ou absent")
                        del components["Parent"]
                    elif name == "GasLink":
                        # Le moteur ne refait pas ces numéros au chargement : le script rebranche par le nom.
                        holder[key] = 0
                    else:
                        warn(f"{where} : {components.get('Name')} cite par {name}.{path} une entité écartée ou absente")
                        # 0 n'est l'identifiant de personne ; une place assise devient libre.
                        holder[key] = None if name == "Seats" else 0
    return next_id


def fix_assets(entities, where):
    """Rend chaque chemin valable depuis assets/. Un fichier fourni par zones/ est pris sur place."""
    outside, missing = {}, set()
    for entity in entities:
        for holder, key in assets_in(list(entity["components"].values())):
            path = holder[key]
            if (ASSETS / path).is_file():
                continue
            if (ZONES / path).is_file():
                holder[key] = "../zones/" + path
                outside[path] = outside.get(path, 0) + 1
            else:
                missing.add(path)
    for path, count in outside.items():
        print(f"  {path} absent de assets/ : {count} fois remplacé par ../zones/{path}")
    for path in sorted(missing):
        warn(f"{where} : fichier introuvable {path}")


def check_scripts(entities, where):
    """Un script d'entité doit être dans une ressource : <ressource>/server/x.luau."""
    paths = {e["components"]["Script"]["path"] for e in entities if "Script" in e["components"]}
    for path in sorted(paths):
        if not re.match(r"[^/]+/(server|shared)/", path) or not (ZONES / path).is_file():
            warn(f"{where} : le serveur refusera le script {path} (hors d'une ressource de zones/)")


def give_climate(source, scene):
    """Plantes et animaux vivent d'après le climat : la carte prend celui de la zone si elle n'en a pas."""
    climate = next((e["components"]["Climate"] for e in source if "Climate" in e["components"]), None)
    sky = next((e["components"] for e in scene if "Environment" in e["components"]), None)
    if climate and sky is not None and "Climate" not in sky:
        sky["Climate"] = climate
        year = next((e["components"]["Environment"].get("year") for e in source if "Climate" in e["components"]), None)
        if year:
            sky["Environment"].setdefault("year", year)
        print("  climat posé sur l'environnement de la carte")


def take_zone(zone, slot, center, next_id, has_settings):
    path = ZONES / zone / f"{zone}.sescene"
    source = load(path)
    entities, dropped = filter_entities(source, has_settings)
    scripts = "".join(p.read_text(encoding="utf8") for p in sorted((ZONES / zone).rglob("*.luau")))
    far, unknown = [], set()
    for entity in entities:
        components = entity["components"]
        unknown |= set(components) - CHECKED
        name = components.get("Name", "sans_nom")
        # Les scripts cherchent « <zone>/… » : un nom déjà préfixé ne change pas.
        if not name.startswith(zone + "/"):
            components["Name"] = f"{zone}/{name}"
            print(f"  renommé : {name} -> {zone}/{name}")
            if f'"{name}"' in scripts:
                warn(f"{zone} : un script cite l'ancien nom {name}")
        if "Transform3d" in components:
            x, _, z = components["Transform3d"]["translation"]
            if slot not in ("S1", "P1") and math.hypot(x, z) > RADIUS:
                far.append(f"{components['Name']} à {math.hypot(x, z):.1f} m")
        move(components, center)
    next_id = renumber(entities, next_id, zone)
    fix_assets(entities, zone)
    check_scripts(entities, zone)
    print(f"  {len(entities)} entités prises sur {len(source)}")
    for name, why, _ in dropped:
        print(f"  écarté : {name} : {why}")
    if far:
        warn(f"{zone} : hors du disque de {RADIUS:.0f} m : " + ", ".join(far))
    if unknown:
        warn(f"{zone} : composants non relus, positions et citations à vérifier : {', '.join(sorted(unknown))}")
    if not (ZONES / zone / f"{zone}.seres").is_file():
        warn(f"{zone} : pas de {zone}.seres, ses scripts ne démarreront pas")
    return entities, next_id


def to_text(value, depth=0):
    """Même mise en page que le moteur : listes de valeurs simples sur une ligne."""
    pad = "  " * (depth + 1)
    if isinstance(value, dict) and value:
        rows = [f"{pad}{json.dumps(k, ensure_ascii=False)}: {to_text(v, depth + 1)}" for k, v in value.items()]
        return "{\n" + ",\n".join(rows) + "\n" + "  " * depth + "}"
    if isinstance(value, list) and any(isinstance(v, (dict, list)) for v in value):
        return "[\n" + ",\n".join(pad + to_text(v, depth + 1) for v in value) + "\n" + "  " * depth + "]"
    return json.dumps(value, ensure_ascii=False, allow_nan=False)


def model_radius(model, cache={}):
    """Rayon (m) d'un .glb autour de son origine, lu dans les bornes de ses sommets ; 0 sinon."""
    path = ASSETS / model
    if model not in cache:
        cache[model] = 0.0
        if path.suffix == ".glb" and path.is_file():
            data = path.read_bytes()
            gltf = json.loads(data[20:20 + int.from_bytes(data[12:16], "little")])
            for mesh in gltf.get("meshes", []):
                for part in mesh["primitives"]:
                    box = gltf["accessors"][part["attributes"]["POSITION"]]
                    far = [max(abs(a), abs(b)) for a, b in zip(box["min"], box["max"])]
                    cache[model] = max(cache[model], sum(v * v for v in far) ** 0.5)
    return cache[model]


def share_far(scene):
    """Le serveur ignore la taille des .glb : sans NetReach, il n'envoie pas à un joueur éloigné
    du centre le terrain, les routes et les montagnes."""
    count = 0
    for components in (e["components"] for e in scene):
        if "NetReach" in components:
            continue
        if "Vehicle" in components:
            # Voitures, bateaux et avions des autres joueurs. Au-delà de 256 m, le réseau du moteur
            # place mal ce qui bouge.
            components["NetReach"] = 240.0
            continue
        if "Model3d" not in components:
            continue
        scale = max(map(abs, components.get("Transform3d", {}).get("scale", [1.0])))
        radius = model_radius(components["Model3d"]["model"]) * scale
        if radius > 25.0 or components.get("Name", "").startswith("route/"):
            components["NetReach"] = 4000.0
            count += 1
        elif radius > 6.0:
            components["NetReach"] = 200.0
    print(f"visibles de partout : {count} grands décors")


def server_config():
    """Reprend les réglages de la carte libre ; seuls le nom et la scène changent."""
    text = CONFIG.read_text(encoding="utf8")
    text = text[text.index("version ="):]
    for key, value in (("name", "Dernier Virage : démo"), ("scene", "scenes/demo.sescene")):
        text, count = re.subn(rf'^{key} = .*$', f'{key} = "{value}"', text, count=1, flags=re.M)
        if not count:
            sys.exit(f"{CONFIG.name} : clé {key} introuvable")
    head = ("# Carte libre et zones. Écrit par outils/assembler.py : ne pas modifier à la main.\n"
            "# Depuis le dossier du jeu : server --config assets/demo.seserver --resources zones\n")
    # Les petits décors s'arrêtent à 60 ou 120 m : le client suit moins d'objets à chaque image.
    text = re.sub(r"^aoi_cell_size = .*$", "aoi_cell_size = 60.0", text, count=1, flags=re.M)
    # Réseau local : avec le débit d'origine (8 Ko/s), la carte met des minutes à arriver.
    text = text.replace("slots =", "client_budget_bytes_per_sec = 1000000\nslots =", 1)
    tomllib.loads(head + text)
    return head + text


LAMP_RANGE = 25.0


def main():
    slots = slots_from_conventions()
    scene = load(MAP)
    print(f"carte : {len(scene)} entités de {MAP.relative_to(GAME).as_posix()}")
    next_id = renumber(scene, 1, "carte")
    fix_assets(scene, "carte")
    check_scripts(scene, "carte")
    high = [e["components"]["VehicleState"]["position"] for e in scene if "VehicleState" in e["components"]]
    high = [p for p in high if abs(p[0]) <= 45 and abs(p[2]) <= 30 and abs(p[1]) > 2]
    if high:
        warn(f"carte : {len(high)} voitures du parking (sol à y = 0) sont à y = {min(p[1] for p in high):.1f} "
             f"à {max(p[1] for p in high):.1f} ; à corriger dans outils/monde.py")
    taken, absent = [], []
    for zone, slot in SLOTS.items():
        if not (ZONES / zone / f"{zone}.sescene").is_file():
            absent.append(f"{zone} ({slot})")
            continue
        center = tuple(a + b for a, b in zip(slots[slot], OFFSETS.get(zone, (0.0, 0.0, 0.0))))
        print(f"zone {zone} -> {slot}, centre {center}")
        has_settings = any("DestructionSettings" in e["components"] for e in scene)
        try:
            entities, next_id = take_zone(zone, slot, center, next_id, has_settings)
        except (ValueError, KeyError, TypeError) as error:
            warn(f"{zone} : zone laissée de côté, scène illisible : {error!r}")
            continue
        give_climate(load(ZONES / zone / f"{zone}.sescene"), scene)
        scene += entities
        taken.append(zone)
    share_far(scene)
    # Vue à l'épaule à pied, derrière la voiture au volant ; nos voitures ont un habitacle complet.
    scene[:] = [e for e in scene if "PlayerCamera" not in e["components"]]
    scene.append({"id": next_id, "components": {"Name": "camera_joueur", "PlayerCamera": {"cabin": True}}})
    # Avec une ombre par lampe, la carte tombe de 70 à 22 images par seconde (RTX 5070 Ti).
    lamps = [e["components"]["PointLight"] for e in scene if e["components"].get("PointLight", {}).get("shadows")]
    for lamp in lamps:
        lamp["shadows"] = False
    # Des lampadaires de 53 m de portée qui se recouvrent coûtent 4 ms par image au parking.
    for e in scene:
        if (lamp := e["components"].get("PointLight")) and lamp.get("range", 0) > LAMP_RANGE:
            lamp["range"] = LAMP_RANGE
    print(f"ombres coupées pour {len(lamps)} lampes")
    # Ombres du soleil par rayons : 6 ms par image au parking (RTX 5070 Ti), pour une différence
    # à peine visible. Les cartes d'ombre les remplacent ; reflets et rebonds restent par rayons.
    for e in scene:
        if (look := e["components"].get("RenderSettings")) is not None:
            look.setdefault("ray_tracing", {})["shadows"] = False
    for path in sorted(ZONES.glob("*/*.sescene")):
        if path.parent.name not in SLOTS.keys() | EVERYWHERE:
            warn(f"zones/{path.parent.name} n'a pas d'emplacement : l'ajouter à SLOTS")
    names = [e["components"].get("Name") for e in scene]
    if doubles := sorted({n for n in names if n and names.count(n) > 1}):
        warn(f"noms en double : {', '.join(doubles[:10])}")
    config = server_config()
    OUT_SCENE.write_text(to_text({"version": 2, "entities": scene}) + "\n", encoding="utf8", newline="\n")
    OUT_CONFIG.write_text(config, encoding="utf8", newline="\n")
    print(f"zones prises : {', '.join(taken) or 'aucune'}")
    print(f"zones absentes : {', '.join(absent) or 'aucune'}")
    print(f"écrit : {OUT_SCENE.relative_to(GAME).as_posix()} ({len(scene)} entités), "
          f"{OUT_CONFIG.relative_to(GAME).as_posix()} ; {len(warnings)} avertissement(s)")


if __name__ == "__main__":
    main()
