"""Écrit les écrans du jeu (assets/ui/*.seui) : python interface/outils/ecrans.py

Les options reprennent les modèles du moteur (crates/ui/templates) avec un onglet « Jeu ».
Un écran corrigé à la main est réécrit au prochain passage : changer ce fichier plutôt.
"""
import json
from pathlib import Path

GAME = Path(__file__).resolve().parents[2]
UI, TEMPLATES = GAME / "assets/ui", GAME.parents[1] / "crates/ui/templates"

INK, SOFT = "#ffffff", "#dfe3ea"
GLASS = "#0c0d10@0.9"      # lisible devant la neige comme la nuit
ACCENT = "#ff9a4d"
RED = "#ff5a4d"
ME = "Joueur local.PlayerHud."
RACE = "Course.RaceHud."
WIDE = 392


def text(content="", size=15, color=None, **more):
    node = {"type": "text", "text": content, "size": size}
    if color:
        node["color"] = color
    return node | more


def panel(*children, **more):
    return {"type": "panel"} | more | {"children": list(children)}


def row(*children, **more):
    return panel(*children, **{"direction": "row", "align": "center", "gap": 10} | more)


def button(id, label, action, **more):
    return {"type": "button", "id": id, "text": label, "action": action, "width": WIDE} | more


def choice(id, label, options, value, width=250):
    # Le contrôle prend toute la place laissée par le libellé.
    return row(panel(text(label, 16), width=WIDE - width), {"type": "choice", "id": id, "options": options,
                                                            "value": value}, gap=0, width=WIDE)


def field(id, hint, letters):
    return {"type": "input", "id": id, "text": hint, "max": letters, "width": WIDE, "height": 38}


def space(height):
    return {"type": "panel", "height": height}


def write(name, root, **more):
    doc = {"version": 1, "name": name} | more | {"root": root}
    (UI / f"{name}.seui").write_text(json.dumps(doc, ensure_ascii=False, indent=2) + "\n",
                                     encoding="utf8", newline="\n")


def side_menu(name, *children, **more):
    """Colonne à gauche ; la voiture tourne à droite."""
    column = panel(*children, width=488, height="100%", justify="center", padding=[0, 0, 0, 48],
                   gap=11, background="#0c0d10@0.95")
    write(name, row(column, width="100%", height="100%", align="stretch", gap=0), **more)


def window(name, *children, width=460, **more):
    """Fenêtre au milieu, partie assombrie derrière."""
    box = panel(*children, background="panel", radius=16, border="border", padding=30, gap=10, width=width)
    write(name, panel(box, width="100%", height="100%", align="center", justify="center",
                      background="#0c0d10@0.6"), **more)


# --- Accueil ------------------------------------------------------------------------------------
side_menu(
    "course_menu",
    text("Dernier Virage", 42, id="course.title", bind=RACE + "title", wrap=True, width=WIDE),
    text("", 16, SOFT, id="course.subtitle", bind=RACE + "subtitle"),
    button("race.play", "Course solo", "race.start", variant="primary"),
    choice("race.laps", "Longueur", ["1 tour", "2 tours", "3 tours", "5 tours", "10 tours"], "2 tours"),
    choice("race.difficulty", "Adversaires", ["Tranquilles", "Normaux", "Redoutables"], "Normaux"),
    button("menu.garage", "Ma voiture", "open:garage"),
    button("menu.online", "Jouer à plusieurs", "open:en_ligne"),
    row(button("menu.options", "Options", "open:options.game", width=191),
        button("race.quit", "Quitter", "quit", width=191)),
    focus="race.play", back="none")

CARS = [("Orvane", "Six cylindres à plat, précise en virage"),
        ("Molosse", "V8 de 6,2 litres, tout dans les lignes droites"),
        ("Lisière", "Quatre portes, stable et facile")]
PAINTS = [("Rouge", "#c8161d"), ("Orange", "#e8641b"), ("Jaune", "#e8b81b"), ("Vert", "#1f7a45"),
          ("Bleu", "#1f5fd0"), ("Violet", "#6a35b0"), ("Blanc", "#e9ebee"), ("Noir", "#16181c")]


def swatch(label, color):
    return panel({"type": "panel", "height": 10, "width": 92, "radius": 4, "background": color, "border": "#ffffff@0.5"},
                 button("garage." + label.lower(), label, "race.color:" + color, width=92, justify="center"), gap=4)


side_menu(
    "garage",
    text("Ma voiture", 38),
    space(4),
    choice("race.car", "Modèle", [c[0] for c in CARS], "Orvane"),
    *[text(f"{name} : {what}", 13, SOFT) for name, what in CARS],
    space(8),
    text("Peinture", 16),
    row(*[swatch(*p) for p in PAINTS[:4]], gap=8),
    row(*[swatch(*p) for p in PAINTS[4:]], gap=8),
    button("garage.origine", "Couleur d'origine", "race.color:origine", variant="ghost"),
    text("", 13, "warn", id="race.garage.status", wrap=True, width=WIDE),
    button("garage.done", "C'est choisi", "back", variant="primary"),
    focus="race.car")

side_menu(
    "en_ligne",
    text("Jouer à plusieurs", 38),
    text("Votre pseudo", 15, SOFT),
    field("player.name", "Joueur", 24),
    space(6),
    button("online.host", "Héberger une partie", "host", variant="primary"),
    text("Le serveur tourne sur ce PC et s'arrête quand vous partez.", 13, SOFT, wrap=True, width=WIDE),
    text("Adresse à donner : {}", 15, ACCENT, bind="online.lan", wrap=True, width=WIDE),
    space(6),
    text("Adresse d'un ami", 15, SOFT),
    field("online.address", "192.168.1.20", 60),
    button("online.join", "Rejoindre", "online"),
    text("", 14, "warn", id="online.status", wrap=True, width=WIDE),
    button("online.back", "Retour", "back", variant="ghost"),
    focus="online.host")

# --- En jeu -------------------------------------------------------------------------------------


def counter(source, **more):
    """Compte-tours rond, vitesse et rapport au milieu."""
    middle = {"absolute": True, "left": 0, "width": 232, "align": "center"}
    return panel(
        {"type": "gauge", "id": "compteur.regime", "alt": "Régime du moteur", "width": 216, "thickness": 9,
         "bind": source + "rpm", "bind_max": source + "rpm_max", "bind_red": source + "rpm_red",
         "step": 1000, "unit": 1000, "needle": True, "color": ACCENT},
        panel(text("0", 50, INK, id="compteur.vitesse", bind=source + "speed"), top=118, **middle),
        panel(text("km/h", 13, SOFT), top=172, **middle),
        panel(text("N", 24, ACCENT, id="compteur.rapport", bind=source + "gear"), top=192, **middle),
        absolute=True, right=26, bottom=22, width=232, height=232, padding=8, radius=116,
        background=GLASS, **more)


def small_map(**more):
    # En bas à gauche, le chat la cacherait.
    return panel({"type": "minimap", "id": "carte", "alt": "Carte autour de vous", "width": 176, "height": 176,
                  "value": 140, "shape": "round"}, absolute=True, right=45, top=112, **more)


def card(*children, **more):
    return panel(*children, **{"background": GLASS, "radius": 12, "padding": [9, 18, 11, 18]} | more)


def key(action, what):
    return row(panel(text("", 14, ACCENT, bind="Touches." + action), width=130), text(what, 14), gap=8)


def two_columns(*keys, **more):
    half = (len(keys) + 1) // 2
    return row(panel(*keys[:half], gap=8, width=330), panel(*keys[half:], gap=8, width=330), align="start", **more)


def fixed_key(keyboard, pad, what):
    on_pad = "Touches.device == gamepad"
    return row(panel(text(keyboard, 14, ACCENT, visible_if="Touches.device != gamepad"),
                     text(pad, 14, ACCENT, visible_if=on_pad), width=130), text(what, 14), gap=8)


write("course_hud", panel(
    panel(
        card(row(text("", 52, INK, id="course.position", bind=RACE + "position"),
                 text("", 22, SOFT, id="course.of", bind=RACE + "of"), align="end", gap=8),
             text("", 19, INK, id="course.lap", bind=RACE + "lap"), width=230),
        card(*[text("", 15, INK, id=f"course.line.{i}", bind=f"{RACE}standings.{i}",
                    visible_if=f"{RACE}standings.{i}") for i in range(8)], gap=5, width=230),
        absolute=True, left=26, top=22, gap=8),
    card(text("", 32, INK, id="course.time", bind=RACE + "time"),
         text("", 15, SOFT, id="course.best", bind=RACE + "best"),
         absolute=True, right=26, top=22, gap=2, align="end", width=214),
    panel(card(text("", 70, INK, id="course.message", bind=RACE + "message"), padding=[4, 34, 8, 34],
               visible_if=RACE + "message"),
          absolute=True, left=0, top=150, width="100%", align="center"),
    small_map(),
    counter(RACE),
    width="100%", height="100%"), back="open:course_pause")

BEST = "@joueur.Data.course.best"
write("hud", panel(
    card(text("", 15, SOFT, id="libre.voiture", bind=ME + "vehicle"),
         absolute=True, right=26, bottom=264, visible_if=ME + "driving"),
    card(text("Meilleur tour", 13, SOFT), text("", 24, INK, id="libre.tour", bind=BEST),
         absolute=True, right=26, top=22, align="end", visible_if=BEST),
    small_map(),
    counter(ME, visible_if=ME + "driving"),
    width="100%", height="100%"), hud=True, overlay=True)

window(
    "joueurs",
    row(text("Joueurs", 26), text("", 15, "text_muted", bind=ME + "player_count"), justify="between"),
    row(*[panel(*[text("", 16, id=f"joueurs.{i}", bind=f"{ME}player_lines.{i}", visible_if=f"{ME}player_lines.{i}")
                  for i in half], gap=8, width=270) for half in (range(8), range(8, 16))], align="start", gap=20),
    width=620, overlay=True)

window(
    "aide_touches",
    text("Les touches", 24),
    two_columns(key("race_throttle", "Accélérer"), key("race_brake", "Freiner, reculer"),
          key("race_left", "Tourner à gauche"), key("race_right", "Tourner à droite"),
          key("race_handbrake", "Frein à main"), key("race_respawn", "Revenir sur la route"),
          key("race_camera", "Changer de vue"), key("pause", "Pause"),
          visible_if=RACE + "title"),
    two_columns(key("move", "Marcher, conduire"), fixed_key("Maj", "Stick enfoncé", "Courir"),
          key("jump", "Sauter, frein à main"), key("vehicle", "Monter, descendre"),
          key("interact", "Agir"), fixed_key("V", "RB", "Changer de vue"),
          fixed_key("R tenue", "", "Redresser la voiture"),
          key("chat", "Écrire aux autres"), key("players", "Liste des joueurs"), key("pause", "Pause"),
          visible_if="!" + RACE + "title"),
    text("Un clic n'importe où, Entrée ou Échap ferme cette aide.", 14, "text_muted"),
    button("aide.ok", "J'ai compris", "back", variant="primary", width=670),
    width=730, overlay=True, pause=True, focus="aide.ok")

window(
    "pause",
    text("Pause", 30),
    text("La partie continue pour les autres.", 14, "text_muted"),
    text("Adresse à donner : {}", 14, "text_muted", bind="online.lan", wrap=True, width=WIDE),
    button("pause.resume", "Reprendre", "back", variant="primary"),
    button("pause.help", "Les touches", "open:aide_touches"),
    button("pause.options", "Options", "open:options.game"),
    button("pause.leave", "Quitter la partie", "menu"),
    overlay=True, focus="pause.resume")

window(
    "course_pause",
    text("Pause", 30),
    button("course.resume", "Reprendre", "back", variant="primary"),
    button("course.restart", "Recommencer", "race.start"),
    button("course.help", "Les touches", "open:aide_touches"),
    button("course.options", "Options", "open:options.game"),
    button("course.privacy", "Vie privée", "privacy"),
    button("course.quit", "Retour au menu", "race.menu"),
    overlay=True, focus="course.resume")

window(
    "course_resultats",
    text("", 40, id="course.result", bind=RACE + "result"),
    text("", 16, "text_muted", id="course.result.detail", bind=RACE + "result_detail", wrap=True, width=416),
    panel(*[text("", 17, id=f"course.result.{i}", bind=f"{RACE}standings.{i}",
                 visible_if=f"{RACE}standings.{i}") for i in range(8)], gap=7, padding=[8, 0, 12, 0]),
    button("course.again", "Rejouer", "race.start", variant="primary", width=416),
    button("course.garage", "Changer de voiture", "open:garage", width=416),
    button("course.menu", "Menu", "race.menu", width=416),
    width=480, focus="course.again", back="race.menu")

# --- Options ------------------------------------------------------------------------------------
TABS = ["graphics", "audio", "controls", "accessibility"]


def template(name):
    return json.loads((TEMPLATES / f"options.{name}.seui").read_text(encoding="utf8"))


def columns(doc):
    """Onglets, réglages et colonne de droite d'un écran d'options."""
    return doc["root"]["children"][0]["children"]


def add_tab(doc, name, active=False):
    tabs = columns(doc)[0]["children"]
    tab = {"type": "button", "id": f"options.{name}.tab.game", "text": "Jeu", "variant": "tab",
           "active": active, "width": 250}
    if not active:
        tab["action"] = "replace:options.game"
    tabs.insert(1, tab)


def setting(label, control):
    return {"type": "setting", "text": label, "control": control}


def slider(id, value, low, high, step, suffix):
    return {"type": "slider", "id": id, "value": value, "min": low, "max": high, "step": step, "suffix": suffix}


def toggle(id, value):
    return {"type": "toggle", "id": id, "value": value}


def heading(label):
    return text(label, 12, "text_muted", padding=[10, 0, 2, 0])


for name in TABS:
    doc = template(name)
    add_tab(doc, name)
    middle = columns(doc)[1]["children"]
    if name == "graphics":
        # Réglage des jeux 2D.
        middle[:] = [n for n in middle if n.get("control", {}).get("id") != "options.graphics.filter"]
    if name == "controls":
        first = "options.controls.key.race_throttle"
        keys = [("race_throttle", "Accélérer"), ("race_brake", "Freiner, reculer"), ("race_left", "Tourner à gauche"),
                ("race_right", "Tourner à droite"), ("race_handbrake", "Frein à main"),
                ("race_respawn", "Revenir sur la route"), ("race_camera", "Changer de vue")]
        middle[1:] = [heading("EN COURSE, CLAVIER")] + [
            setting(label, {"type": "button", "id": f"options.controls.key.{action}", "text": "", "action": "rebind",
                            "width": 190, "justify": "center"}) for action, label in keys] + [
            heading("SUR LA CARTE LIBRE"),
            text("À pied et en voiture, les touches sont fixes. Elles s'affichent depuis le menu Pause.",
                 14, "text_muted", wrap=True, width=560)]
        doc["focus"] = first
        right = columns(doc)[2]["children"]
        right[1]["text"] = "Changer une touche"
        right[2]["text"] = "Choisir une ligne, puis appuyer sur la nouvelle touche."
    write(doc["name"], doc["root"], **{k: v for k, v in doc.items() if k not in ("version", "name", "root")})

doc = template("audio")
tabs, middle, right = columns(doc)
for tab in tabs["children"][1:]:
    name = tab["id"].rsplit(".", 1)[1]
    tab |= {"id": f"options.game.tab.{name}", "action": f"replace:options.{name}", "active": False}
add_tab(doc, "game", active=True)
middle["children"] = [
    text("Jeu", 22),
    heading("CAMÉRA"),
    setting("Champ de vision", slider("options.camera.fov", 90, 60, 100, 5, "°")),
    setting("Tremblement avec la vitesse", slider("options.camera.shake", 50, 0, 100, 10, " %")),
    setting("Flou de mouvement", slider("options.camera.motion_blur", 30, 0, 100, 10, " %")),
    setting("Accidents au ralenti", toggle("options.camera.crash", True)),
    heading("REGARD"),
    setting("Sensibilité", slider("options.camera.sensitivity", 50, 5, 100, 5, " %")),
    setting("Inverser haut et bas", toggle("options.camera.invert_y", False)),
    heading("À PLUSIEURS"),
    setting("Noms au-dessus des joueurs", toggle("options.game.names", True)),
]
right["children"] = [
    text("À PROPOS", 12, "text_muted"),
    text("Confort", 18),
    text("En cas de nausée : tremblement et flou à 0, champ de vision plus large. « Moins de mouvement », "
         "dans Accessibilité, coupe tout d'un coup.", 14, "text_muted", wrap=True, width=250),
    {"type": "panel", "grow": 1},
    button("options.game.back", "Retour", "back", variant="primary", width=270, justify="center"),
]
write("options.game", doc["root"], focus="options.camera.fov")
# Écran ouvert depuis l'onglet Accessibilité.
assist = template("assist")
write(assist["name"], assist["root"], **{k: v for k, v in assist.items() if k not in ("version", "name", "root")})
print(len(list(UI.glob("*.seui"))), "écrans dans", UI.relative_to(GAME))
