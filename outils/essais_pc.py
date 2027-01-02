"""Essais de vitesse sur le PC fixe : bancs compilés par GitHub, mesurés l'un après l'autre.

Mode d'emploi : LISEZMOI.md. Bibliothèque standard seulement.
"""

import ctypes
import hashlib
import io
import json
import os
import re
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request
import zipfile
from pathlib import Path

ICI = Path(__file__).resolve().parent.parent
ESSAIS = ICI / "essais"
DEPOT = os.environ.get("GITHUB_REPOSITORY", "ThomasGJack/SimpleEngine")
RACINE = Path(os.environ.get("SE_BANCS", "E:/se-bancs"))
# Chemin des sources dans les bancs compilés ; sur le PC, une jonction vers RACINE.
LIEN = Path("C:/se-bancs")
LAC = "demos/lac-de-montagne"
BRANCHE_RESULTATS = "chore/resultats-pc"
COMPILATEURS = {"cargo.exe", "rustc.exe", "link.exe", "rust-lld.exe", "lld-link.exe", "cl.exe", "cargo-nextest.exe"}
MEMOIRE_MIN = 5000  # MHz : 14001 en charge, 810 quand la carte se met au repos
plus_haute = [0]  # mémoire la plus rapide vue par cette file
REPRISES = 1
# Sous 40 % de ralentissement (préparation des shaders, début du passage), le chiffre ne bouge pas : 0,3 % en médiane et
# 3,3 % au pire sur 48 passages de la nuit du 1er janvier 2027. Au-delà, jusqu'à 115 %.
LENTEUR = 0.4
PRIORITE = [0x20]  # normale ; plus basse sur un PC dont quelqu'un se sert
TOUCHE = "clavier ou souris utilisés"
CALME = 15  # secondes sans geste avant une mesure de vitesse : ne pas démarrer sous les doigts de quelqu'un
LIMITE_ENVOI = 80_000_000


class Arret(Exception):
    """La file s'arrête : PAUSE demandée, ou quelqu'un utilise le PC."""


# --- Demandes ---------------------------------------------------------------------------------


def lire(piste):
    d = json.loads((ESSAIS / f"{piste}.json").read_text(encoding="utf-8"))
    fautes = []
    if not re.fullmatch(r"[a-z0-9-]{2,60}", piste):
        fautes.append("nom du fichier : minuscules, chiffres et tirets")
    versions = d.get("versions") or {}
    if not versions:
        fautes.append("« versions » vide")
    for nom, sha in versions.items():
        if not re.fullmatch(r"[a-z0-9-]+", nom) or not re.fullmatch(r"[0-9a-f]{40}", str(sha)):
            fautes.append(f"version « {nom} » : commit complet de 40 caractères attendu")
    cibles = d.get("cibles") or []
    for c in cibles:
        if not re.fullmatch(r"[\w-]+[/:][\w-]+", c):
            fautes.append(f"cible « {c} » : paquet/exemple ou paquet:programme attendu")
    if not cibles:
        fautes.append("« cibles » vide")
    if d.setdefault("profil", "release") not in ("release", "dist"):
        fautes.append("profil : release ou dist")
    if not re.fullmatch(r"[\w,/-]*", d.setdefault("features", "")):
        fautes.append("features : noms séparés par des virgules")
    connus = {re.split("[/:]", c)[1] for c in cibles}
    noms = set()
    for m in (d.get("mesures") or []) + (d.get("images") or []):
        n = m.get("nom", "")
        if not re.fullmatch(r"[a-z0-9-]+", n) or n in noms:
            fautes.append(f"mesure « {n} » : nom absent, mal écrit ou en double")
        noms.add(n)
        if m.get("version") not in versions:
            fautes.append(f"mesure « {n} » : version inconnue, versions : {', '.join(versions)}")
        if m.get("banc") not in connus:
            fautes.append(f"mesure « {n} » : banc inconnu, bancs : {', '.join(sorted(connus))}")
        if not all(isinstance(a, str) for a in m.get("args", [])):
            fautes.append(f"mesure « {n} » : args = liste de textes")
    for n in d.get("eclair") or []:
        if n not in noms:
            fautes.append(f"eclair : mesure « {n} » inconnue")
    if not d.get("mesures"):
        fautes.append("« mesures » vide")
    if "pgo" in d:
        guidees, jouer = d["pgo"].get("versions") or [], d["pgo"].get("jouer") or []
        if not guidees or not set(guidees) <= set(versions):
            fautes.append("pgo.versions : noms pris dans « versions »")
        if not jouer or not all(j and all(isinstance(a, str) for a in j) and j[0] in connus for j in jouer):
            fautes.append("pgo.jouer : listes de textes, un banc de « cibles » puis ses arguments")
    for m in d.get("mesures") or []:
        if "contre" in m and m["contre"] not in noms:
            fautes.append(f"mesure « {m.get('nom')} » : « contre » inconnu")
        for motif in {**d.get("chiffres", {}), **m.get("chiffres", {})}.values():
            try:
                if re.compile(motif).groups != 1:
                    fautes.append(f"chiffre « {motif} » : un seul groupe entre parenthèses attendu")
            except re.error as e:
                fautes.append(f"chiffre « {motif} » : {e}")
    if fautes:
        raise ValueError(f"essais/{piste}.json : " + " ; ".join(fautes))
    return d


def pgo(d, version):
    """Parties à jouer pour guider la compilation de cette version, ou rien."""
    return d["pgo"]["jouer"] if version in d.get("pgo", {}).get("versions", []) else None


def cle(d, version):
    quoi = [sorted(d["cibles"]), d["features"], d["profil"]]
    if pgo(d, version):  # sans quoi les bancs déjà compilés changeraient de nom
        quoi.append(pgo(d, version))
    quoi = json.dumps(quoi)
    return f"{d['versions'][version][:12]}-{hashlib.sha256(quoi.encode()).hexdigest()[:8]}"


def pistes():
    return sorted(f.stem for f in ESSAIS.glob("*.json") if f.stem != "file")


def api(chemin, brut=False):
    r = urllib.request.Request(
        chemin if chemin.startswith("http") else f"https://api.github.com/repos/{DEPOT}/{chemin}",
        headers={"Accept": "application/vnd.github+json", "User-Agent": "essais-pc"},
    )
    # Jamais renvoyé au stockage vers lequel GitHub redirige.
    r.add_unredirected_header("Authorization", f"Bearer {os.environ['GH_TOKEN']}")
    with urllib.request.urlopen(r, timeout=120) as f:
        return f.read() if brut else json.load(f)


def artefact(c, genre="banc"):
    for a in api(f"actions/artifacts?name={genre}-{c}&per_page=10")["artifacts"]:
        r = a["workflow_run"]
        # Dépôt public : un fork peut avoir une branche du même nom.
        if not a["expired"] and r["head_branch"] == "chore/essais-pc" and r["head_repository_id"] == r["repository_id"]:
            return a
    return None


def chez_nous(shas, ou):
    """Commits présents dans une de nos branches. GitHub sert aussi, par leur numéro, ceux des forks."""
    if not Path(ou).exists():
        git("init", "-q", "--bare", ou)
        git("fetch", "-q", "--filter=tree:0", f"https://github.com/{DEPOT}", "+refs/heads/*:refs/heads/*", ou=ou)
    bons = set()
    for sha in shas:
        try:
            if git("for-each-ref", "--count=1", "--contains", sha, "refs/heads", ou=ou).strip():
                bons.add(sha)
        except RuntimeError:
            pass  # commit inconnu
    return bons


def demandes():
    vus = {}
    for p in pistes():
        try:
            d = lire(p)
        except (ValueError, OSError):
            continue  # dit par « verifier »
        for v, sha in d["versions"].items():
            c = cle(d, v)
            if c not in vus and not artefact(c):
                vus[c] = {"piste": p, "version": v, "cle": c, "sha": sha, "dossier": sha[:12],
                          "cibles": d["cibles"], "features": d["features"], "profil": d["profil"],
                          "pgo": pgo(d, v)}
    bons = chez_nous({b["sha"] for b in vus.values()}, "/tmp/branches.git")
    for b in vus.values():
        if b["sha"] not in bons:
            print(f"::error::{b['piste']} : commit {b['sha']} absent de nos branches, pas compilé", file=sys.stderr)
    print("bancs=" + json.dumps([b for b in vus.values() if b["sha"] in bons]))


def verifier():
    rate = False
    for p in pistes():
        try:
            lire(p)
        except (ValueError, OSError) as e:
            rate = True
            print(f"::error::{e}")
    sys.exit(rate)


def compiler(sortie):
    b = json.loads(os.environ["BANC"])
    if b.get("pgo"):
        guider(b, sortie)
    else:
        construire(b, sortie, os.environ["CARGO_TARGET_DIR"])


def guider(b, sortie):
    """Compile un programme qui s'observe, joue les parties demandées, puis recompile avec ce profil.

    Dans des dossiers à part : ces options changent toutes les dépendances, le cache n'en veut pas."""
    source = os.environ["SOURCE"]
    avec = lambda quoi: dict(os.environ, RUSTFLAGS=quoi)
    libs = subprocess.run(["rustc", "--print", "target-libdir"], cwd=source, check=True, capture_output=True,
                          encoding="utf-8").stdout.strip()
    subprocess.run(["rustup", "component", "add", "llvm-tools"], cwd=source, check=True)
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as t:
        t = Path(t)
        brut, profil = t / "brut", t / "moteur.profdata"
        construire(b, t / "bancs", t / "observe", avec(f"-Cprofile-generate={brut}"))
        shutil.rmtree(t / "observe", ignore_errors=True)
        for banc, *args in b["pgo"]:
            print("joue :", banc, *args, flush=True)
            subprocess.run([t / "bancs" / f"{banc}.exe", *args], cwd=source, check=True, timeout=1200)
        subprocess.run([Path(libs).parent / "bin/llvm-profdata.exe", "merge", "-sparse", "-o", profil, brut], check=True)
        shutil.rmtree(brut, ignore_errors=True)
        construire(b, sortie, t / "guide", avec(f"-Cprofile-use={profil}"))


def construire(b, sortie, dossier, env=None):
    source, cible = os.environ["SOURCE"], Path(dossier) / b["profil"]
    paquets = {}
    infos = subprocess.run(["cargo", "metadata", "--no-deps", "--format-version", "1", "--locked"], cwd=source,
                           check=True, capture_output=True, encoding="utf-8").stdout
    connues = {(p["name"], t["name"]) for p in json.loads(infos)["packages"] for t in p["targets"]}
    for c in b["cibles"]:
        if tuple(re.split("[/:]", c)) not in connues:
            # Un banc neuf manque à la version d'avant : ses mesures n'y sont pas demandées.
            print(f"::warning::{c} n'existe pas dans cette version, sauté")
            continue
        paquet, sorte, nom = re.fullmatch(r"([\w-]+)([/:])([\w-]+)", c).groups()
        paquets.setdefault(paquet, []).extend(["--example" if sorte == "/" else "--bin", nom])
    Path(sortie).mkdir(parents=True, exist_ok=True)
    for paquet, quoi in paquets.items():
        ligne = ["cargo", "build", "--locked", "--profile", b["profil"], "-p", paquet, *quoi, "--target-dir", str(dossier)]
        if b["features"]:
            ligne += ["--features", b["features"]]
        print(" ".join(ligne), flush=True)
        subprocess.run(ligne, cwd=source, check=True, env=env)
        for sorte, nom in zip(quoi[::2], quoi[1::2]):
            ou = cible / "examples" if sorte == "--example" else cible
            shutil.copy2(ou / f"{nom}.exe", sortie)
    for dll in [*cible.glob("*.dll"), *(cible / "examples").glob("*.dll")]:
        shutil.copy2(dll, sortie)


# --- Sur le PC --------------------------------------------------------------------------------


def git(*args, ou=None, jeton=False):
    env = dict(os.environ, GIT_TERMINAL_PROMPT="0")
    if jeton:
        import base64

        b = base64.b64encode(f"x-access-token:{os.environ['GH_TOKEN']}".encode()).decode()
        env |= {"GIT_CONFIG_COUNT": "2", "GIT_CONFIG_KEY_0": "http.https://github.com/.extraheader",
                "GIT_CONFIG_VALUE_0": f"AUTHORIZATION: basic {b}",
                "GIT_CONFIG_KEY_1": "credential.helper", "GIT_CONFIG_VALUE_1": ""}
    for essai in range(4):
        r = subprocess.run(["git", *map(str, args)], cwd=ou, env=env, capture_output=True, text=True, encoding="utf-8")
        if not r.returncode or args[0] != "fetch" or essai == 3:
            break
        time.sleep(5 * 2**essai)  # une coupure du réseau ne doit pas perdre une piste
    if r.returncode:
        raise RuntimeError(f"git {args[0]} : {r.stderr.strip()[-400:]}")
    return r.stdout


def source(sha):
    """Sources et assets d'une version, au chemin gardé par les bancs."""
    depot, ou = RACINE / "depot", RACINE / sha[:12]
    if not depot.exists():
        git("init", "-q", depot)
        git("remote", "add", "origin", f"https://github.com/{DEPOT}", ou=depot)
    if not (ou / "Cargo.toml").exists():
        git("fetch", "-q", "--depth", "1", "origin", sha, ou=depot)
        git("worktree", "prune", ou=depot)
        git("worktree", "add", "-f", "--detach", ou, sha, ou=depot)
    return LIEN / sha[:12] if os.name == "nt" else ou


def donner_le_chemin(sha):
    """Les bancs sont compilés dans C:/se-bancs/version : ce nom mène à la version mesurée."""
    if os.name != "nt":
        return
    lien = RACINE / "version"
    if os.path.lexists(lien):
        os.rmdir(lien)  # retire le lien, jamais ce qu'il montre ; échoue sur un vrai dossier rempli
    subprocess.run(["cmd", "/c", "mklink", "/J", str(lien).replace("/", "\\"), str(RACINE / sha[:12]).replace("/", "\\")],
                   check=True, stdout=subprocess.DEVNULL)


def programmes(c):
    ou = RACINE / "programmes" / c
    if not ou.exists():
        a = artefact(c)
        if a is None:
            return None
        provisoire = ou.with_name(c + ".part")
        shutil.rmtree(provisoire, ignore_errors=True)
        zipfile.ZipFile(io.BytesIO(api(a["archive_download_url"], brut=True))).extractall(provisoire)
        provisoire.rename(ou)
    return ou


def modeles_du_lac(sha, ou):
    """Le dépôt ne contient pas ces modèles : sans eux le banc filme un lac vide, sans le dire."""
    lac = Path(ou) / LAC / "assets"
    if not (lac / "models").exists():
        c = git("rev-parse", f"{sha}:{LAC}", ou=RACINE / "depot").strip()[:12]
        a = artefact(c, "modeles-lac")
        if a is None:
            return f"modèles du lac {c} jamais fabriqués (modeles-lac.yml)"
        provisoire = lac / "models.part"
        shutil.rmtree(provisoire, ignore_errors=True)
        zipfile.ZipFile(io.BytesIO(api(a["archive_download_url"], brut=True))).extractall(provisoire)
        provisoire.rename(lac / "models")
    voulus = set(re.findall(r'"(models/[^"]+\.glb)"', (lac / "scenes/lac.sescene").read_text(encoding="utf-8")))
    absents = sorted(x for x in voulus if not (lac / x).exists())
    return f"modèles du lac absents : {', '.join(absents)}" if absents else None


def actifs():
    """Compilateurs en marche, et secondes depuis le dernier geste au clavier ou à la souris."""
    if os.name != "nt":
        return set(), 1e9
    sortie = subprocess.run(["tasklist", "/fo", "csv", "/nh"], capture_output=True, text=True, errors="replace").stdout
    noms = {ligne.split('","')[0].strip('"').lower() for ligne in sortie.splitlines()}

    class Geste(ctypes.Structure):
        _fields_ = [("taille", ctypes.c_uint), ("quand", ctypes.c_uint)]

    g = Geste(ctypes.sizeof(Geste), 0)
    ctypes.windll.user32.GetLastInputInfo(ctypes.byref(g))
    ctypes.windll.kernel32.GetTickCount.restype = ctypes.c_uint
    return noms & COMPILATEURS, ((ctypes.windll.kernel32.GetTickCount() - g.quand) % 2**32) / 1000


def pause_demandee():
    # Un fichier essais/PAUSE poussé sur la branche arrête la file avant le passage suivant.
    try:
        git("fetch", "-q", "--depth", "1", "origin", "chore/essais-pc", ou=RACINE / "depot")
    except RuntimeError as e:
        print(f"  réseau : {e}")
        return False
    return bool(git("ls-tree", "FETCH_HEAD", "essais/PAUSE", ou=RACINE / "depot").strip())


def charge_des_autres():
    """Ce qui occupe déjà le PC (jeu, calcul), lu quand aucun banc ne tourne, ou rien."""
    if os.name != "nt" or not shutil.which("nvidia-smi"):
        return ""

    def horloges():
        t = [ctypes.c_uint64() for _ in range(3)]
        ctypes.windll.kernel32.GetSystemTimes(*map(ctypes.byref, t))
        return [x.value for x in t]

    avant, carte = horloges(), []
    for _ in range(3):
        sortie = subprocess.run(["nvidia-smi", "--query-gpu=clocks.mem,utilization.gpu", "--format=csv,noheader,nounits"],
                                capture_output=True, text=True).stdout
        carte.append([float(x) for x in re.findall(r"[\d.]+", sortie)][:2])
        time.sleep(1)
    libre, noyau, programmes_ = (b - a for a, b in zip(avant, horloges()))
    # Au bureau la carte baisse sa fréquence : son occupation paraît forte alors qu'elle ne fait presque rien.
    if all(len(x) == 2 and x[0] >= MEMOIRE_MIN and x[1] >= 20 for x in carte):
        return "un jeu ou un calcul occupe la carte graphique"
    if noyau + programmes_ and 1 - libre / (noyau + programmes_) > 0.5:
        return "un calcul occupe le processeur"
    return ""


def attendre_le_calme(repos_voulu=CALME):
    debut, dit = time.time(), ""
    while True:
        if pause_demandee():
            raise Arret("PAUSE demandée (essais/PAUSE)")
        compilateurs, repos = actifs()
        raison = ", ".join(sorted(compilateurs)) or ("" if repos >= repos_voulu else TOUCHE) or charge_des_autres()
        if not raison:
            return
        if raison != dit:
            print(f"  attente : {raison}")
            dit = raison
        if time.time() - debut > 6 * 3600:
            raise Arret(f"PC occupé depuis six heures ({raison})")
        time.sleep(5 if raison == TOUCHE and repos_voulu <= CALME else 30)


def lancer(m, d, dossier, nom):
    """Un passage. Rend (raison s'il est faussé, notes, chiffres lus, secondes)."""
    sha = d["versions"][m["version"]]
    ou = source(sha)
    if LAC in json.dumps(m) and (manque := modeles_du_lac(sha, ou)):
        return f"échec : {manque}", [], {}, 0
    # Un banc qui ouvre l'éditeur peut refaire ou retirer des assets : la mesure suivante repart du commit.
    if (ou / ".git").exists():
        git("checkout", "-q", "HEAD", "--", ".", ou=ou)
    donner_le_chemin(sha)
    images = dossier / "images" / m["nom"]
    valeurs = {"{images}": str(images), "{sortie}": str(dossier), "{source}": str(ou)}

    def remplir(t):
        for k, v in valeurs.items():
            t = t.replace(k, v)
        return t

    if shutil.disk_usage(RACINE).free < 25e9:
        return "échec : moins de 25 Go libres sur le disque", [], {}, 0
    exe = programmes(cle(d, m["version"])) / (m["banc"] + (".exe" if os.name == "nt" else ""))
    if not exe.exists():
        return "échec : programme absent (antivirus ?)", [], {}, 0
    env = dict(os.environ, **{k: remplir(str(v)) for k, v in {**d.get("env", {}), **m.get("env", {})}.items()})
    for secret in [k for k in env if k.startswith(("GH_", "GITHUB_", "ACTIONS_", "RUNNER_"))]:
        del env[secret]
    horloge = dossier / f"{nom}.carte.csv"
    journal = dossier / f"{nom}.txt"
    options = {"creationflags": PRIORITE[0]} if os.name == "nt" else {}
    with open(horloge, "w") as h, open(journal, "w", encoding="utf-8") as j:
        sonde = None
        if shutil.which("nvidia-smi"):
            sonde = subprocess.Popen(
                ["nvidia-smi", "--query-gpu=clocks.mem,clocks.gr,utilization.gpu,memory.used,temperature.gpu,power.draw",
                 "--format=csv,noheader,nounits", "-lms", "500"], stdout=h, stderr=subprocess.DEVNULL)
        debut = time.time()
        try:
            code = subprocess.run([str(exe), *map(remplir, m.get("args", []))], cwd=ou, env=env, stdout=j,
                                  stderr=subprocess.STDOUT, timeout=m.get("delai", 900), **options).returncode
        except subprocess.TimeoutExpired:
            code = "délai dépassé"
        except OSError as e:
            code = f"refusé par Windows : {e}"
        finally:
            if sonde:
                sonde.kill()
                sonde.wait()
    duree = time.time() - debut
    notes, raison = [], None
    lignes = [[float(x) for x in re.findall(r"[\d.]+", ligne)] for ligne in horloge.read_text().splitlines()]
    lignes = [x for x in lignes if len(x) == 6]
    charge = [x for x in lignes[len(lignes) * 2 // 5:] if x[2] >= 30]
    if charge:
        memoire = statistics.median(x[0] for x in charge)
        plus_haute[0] = max(plus_haute[0], memoire)
        seuil = max(MEMOIRE_MIN, 0.9 * plus_haute[0])
        lents = sum(x[0] < seuil for x in charge) / len(charge)
        notes.append(f"mémoire {memoire:.0f} MHz, cœur {statistics.median(x[1] for x in charge):.0f} MHz, "
                     f"{max(x[4] for x in charge):.0f} °C")
        if m.get("carte", True) and lents > LENTEUR:
            raison = f"mémoire de la carte ralentie pendant {lents:.0%} du passage"
    else:
        notes.append("carte peu utilisée")
    compilateurs, repos = actifs()
    if compilateurs:
        raison = "compilation pendant le passage"
    elif repos < duree and not d.get("qualite"):
        raison = TOUCHE  # gardé si un autre lancement donne le même chiffre (confirmer)
    texte = journal.read_text(encoding="utf-8", errors="replace")
    if code != 0:
        raison = f"échec : {PERDUE}" if "Device is lost" in texte or "GPU a été perdu" in texte else f"échec : code {code}"
    chiffres = {}
    for quoi, motif in {**d.get("chiffres", {}), **m.get("chiffres", {})}.items():
        lus = [float(x.replace(",", ".").replace(" ", "")) for x in re.findall(motif, texte, re.M)]
        if lus:
            chiffres[quoi] = statistics.median(lus)
    if code == 0 and not chiffres and (d.get("chiffres") or m.get("chiffres")):
        notes.append("aucun chiffre trouvé : motif à revoir")
    return raison, notes, chiffres, duree


PERDUE = "carte graphique perdue"
LENT = 5  # % de plus que la référence : l'essai complet n'apprendrait rien de mieux


# --- Essai éclair, et passages inutiles ---------------------------------------------------------


def principal(d, m):
    """Le chiffre qui décide : le premier de la demande."""
    return next(iter({**d.get("chiffres", {}), **m.get("chiffres", {})}), "")


def lancements(d):
    return len(d["mesures"]) * (int(d.get("passages", 3)) + 1) + len(d.get("images") or [])


def eclair(d):
    """La même demande en quelques minutes : un passage compté, une scène par version, une paire d'images. Rien si
    l'essai entier est déjà court, ou si la demande n'en veut pas."""
    if d.get("complet"):
        return None
    mesures = {m["nom"]: m for m in d["mesures"]}
    choisies, vues = [], set()
    for m in d["mesures"]:
        if m["nom"] in d["eclair"] if d.get("eclair") else "contre" in m and m["version"] not in vues:
            vues.add(m["version"])
            choisies += [n for n in (m.get("contre"), m["nom"]) if n and n not in choisies]
    images = (d.get("images") or [])[:2]
    if not choisies or lancements(d) < 2.5 * (2 * len(choisies) + len(images)):
        return None
    return {**d, "passages": 2, "mesures": [mesures[n] for n in choisies], "images": images}


def verdict(d, passages, rates):
    """(retenue, raison) : « oui » retient l'essai complet, « tard » le fait passer après les autres."""
    if rates:
        return "oui", rates[0]
    lu = {p["mesure"]: p["chiffres"] for p in passages if p["passage"] and not p["fausse"]}
    ecarts = []
    for m in d["mesures"]:
        quoi, contre = principal(d, m), m.get("contre")
        if not contre:
            continue
        if not all(assez(d, x, passages) for x in d["mesures"] if x["nom"] in (contre, m["nom"])):
            return "non", ""  # lancements en désaccord : rien à en conclure
        avant, apres = lu.get(contre, {}).get(quoi), lu.get(m["nom"], {}).get(quoi)
        if "(ms" not in quoi or not avant or apres is None:
            return "non", ""  # pas de quoi juger : l'essai complet le dira
        ecarts.append((100 * (apres / avant - 1), m["nom"], quoi))
    if ecarts and min(ecarts)[0] > LENT:
        # Une scène prise au hasard peut ralentir quand les autres gagnent : seul un choix du demandeur élimine.
        return "oui" if d.get("eclair") else "tard", "plus lent : " + ", ".join(
            f"{n} {e:+.1f} % ({q})" for e, n, q in ecarts)
    return "non", ""


def assez(d, m, passages):
    """Deux lancements à moins de 1 % l'un de l'autre, celui des shaders compris : un de plus ne change rien. Sur les
    1 043 passages de la nuit du 1er janvier 2027 : 30 % de temps en moins, écarts déplacés de 0,1 point (1,9 au pire)."""
    quoi = principal(d, m)
    lus = [(p["passage"], p["chiffres"][quoi]) for p in passages
           if p["mesure"] == m["nom"] and not p["fausse"] and quoi in p["chiffres"]]
    return len(lus) > 1 and lus[-1][0] > 0 and any(abs(lus[-1][1] - x) <= 0.01 * abs(x) for _, x in lus[:-1])


def confirmer(d, m, passages):
    """Quelqu'un s'est servi du PC pendant le passage : il compte si un autre lancement donne le même chiffre à 1 % près."""
    quoi = principal(d, m)
    siens = [p for p in passages if p["mesure"] == m["nom"] and quoi in p["chiffres"]]
    for p in siens:
        if p["fausse"] == TOUCHE and any(
                q is not p and q["fausse"] in (None, TOUCHE) and abs(q["chiffres"][quoi] - p["chiffres"][quoi])
                <= 0.01 * abs(p["chiffres"][quoi]) for q in siens):
            p["fausse"] = None
            p["notes"].append("PC utilisé pendant ce passage, chiffre confirmé par un autre")


def a_part(d, passages):
    """Un lancement à plus de 10 % de deux autres qui concordent : un autre programme tournait sur la carte."""
    for m in d["mesures"]:
        quoi = principal(d, m)
        bons = [p for p in passages if p["mesure"] == m["nom"] and not p["fausse"] and quoi in p["chiffres"]]
        for p in bons:
            x = p["chiffres"][quoi]
            surs = [q["chiffres"][quoi] for q in bons if any(
                r is not q and abs(r["chiffres"][quoi] - q["chiffres"][quoi]) <= 0.01 * abs(q["chiffres"][quoi]) for r in bons)]
            if surs and abs(x - statistics.median(surs)) > 0.1 * abs(statistics.median(surs)):
                p["fausse"] = f"chiffre à part ({x:g}), sans doute un autre programme sur la carte"


def bilan(piste, d, passages, dossier, fini):
    par_mesure = {}
    for p in passages:
        if p["passage"] > 0 and not p["fausse"]:
            for quoi, x in p["chiffres"].items():
                par_mesure.setdefault(p["mesure"], {}).setdefault(quoi, []).append(x)
    resume = {"piste": piste, "titre": d.get("titre", ""), "versions": d["versions"], "etat": fini,
              "mesures": {n: {q: {"mediane": statistics.median(v), "min": min(v), "max": max(v), "passages": len(v)}
                              for q, v in qs.items()} for n, qs in par_mesure.items()},
              "passages": passages}
    (dossier / "chiffres.json").write_text(json.dumps(resume, indent=1, ensure_ascii=False), encoding="utf-8")
    t = [f"# {d.get('titre', piste)}", "", f"État : {fini}. Médiane des passages valides, passage 0 (shaders) exclu.", "",
         "| Mesure | Chiffre | Médiane | Min à max | Passages | Écart |", "|---|---|---|---|---|---|"]
    for m in d["mesures"]:
        qs = resume["mesures"].get(m["nom"])
        if not qs:
            t.append(f"| {m['nom']} | aucun passage valide lu | | | 0 | |")
            continue
        for q, v in qs.items():
            ref = resume["mesures"].get(m.get("contre"), {}).get(q)
            ecart = f"{(v['mediane'] / ref['mediane'] - 1) * 100:+.1f} % contre {m['contre']}" if ref and ref["mediane"] else ""
            t.append(f"| {m['nom']} | {q} | {v['mediane']:g} | {v['min']:g} à {v['max']:g} | {v['passages']} | {ecart} |")
    rates = [p for p in passages if p["fausse"]]
    if rates:
        t += ["", "Passages écartés :", *(f"- {p['mesure']} n° {p['passage']} : {p['fausse']}" for p in rates)]
    (dossier / "resultats.md").write_text("\n".join(t) + "\n", encoding="utf-8")
    return "\n".join(t)


def mesurer(piste, dossier, d=None, acquis=(), suivre=lambda: None):
    """Rend le verdict de ces passages. « acquis » : passages déjà faits par l'essai éclair."""
    d = d or lire(piste)
    dossier.mkdir(parents=True, exist_ok=True)
    passages, fini, perdues, mortelles, stop = list(acquis), "interrompu", set(), set(), False
    rates, ralenties = [], set()
    # « prudent » : essai qui peut bloquer la carte. Personne au clavier depuis un quart d'heure, et arrêt au premier échec.
    prudent = bool(d.get("prudent"))
    repos_voulu = 900 if prudent else 0 if d.get("qualite") else CALME
    try:
        nombre = int(d.get("passages", 3))
        for passage in range(nombre + 1):
            # Ordre renversé un passage sur deux : une machine qui chauffe ne favorise personne.
            for m in d["mesures"][:: -1 if passage % 2 else 1]:
                if stop or m["nom"] in perdues or m["version"] in mortelles:
                    continue
                if any(p["mesure"] == m["nom"] and p["passage"] == passage for p in passages):
                    continue  # déjà fait par l'essai éclair
                if not d.get("complet") and assez(d, m, passages):
                    continue
                for essai in range(1 + (REPRISES if passage and m["nom"] not in ralenties else 0)):
                    attendre_le_calme(repos_voulu)
                    nom = f"{m['nom']}-{passage}" + (f"-reprise{essai}" if essai else "")
                    raison, notes, chiffres, duree = lancer(m, d, dossier, nom)
                    passages.append({"mesure": m["nom"], "passage": passage, "essai": essai, "fausse": raison,
                                     "notes": notes, "chiffres": chiffres, "secondes": round(duree, 1)})
                    confirmer(d, m, passages)
                    raison = passages[-1]["fausse"]
                    # Écrit à chaque passage : une file coupée net ne perd rien, et on voit l'essai avancer.
                    bilan(piste, d, passages, dossier, "interrompu (essai en cours)")
                    suivre()
                    print(f"  {nom} : {raison or 'bon'} ; {' ; '.join(notes)} ; {chiffres} ; {duree:.0f} s")
                    if raison and raison.startswith("échec"):
                        perdues.add(m["nom"])  # la rejouer donnerait la même erreur
                        rates.append(f"{m['nom']} : {raison}")
                        stop = prudent
                        if PERDUE in raison:
                            mortelles.add(m["version"])  # un tel blocage gêne tous les programmes du PC
                    if not raison or m["nom"] in perdues:
                        break
                    if essai and "mémoire" in raison:
                        ralenties.add(m["nom"])  # scène trop légère pour la carte : la refaire ne sert à rien
        for m in d.get("images") or []:
            if stop or m["version"] in mortelles:
                print(f"  images {m['nom']} : non faites, après un échec")
                continue
            deja = dossier.with_name(f"{dossier.name}-eclair") / "images" / m["nom"]
            if acquis and deja.exists():
                shutil.copytree(deja, dossier / "images" / m["nom"], dirs_exist_ok=True)
                continue
            finie = dossier / "images" / f"{m['nom']}.finie"
            if finie.exists():
                continue  # faite avant que la file soit coupée
            # Une image ne mesure rien : elle se fait pendant que quelqu'un travaille, en priorité basse.
            attendre_le_calme(repos_voulu if prudent else 0)
            PRIORITE[0] = 0x4000
            (dossier / "images" / m["nom"]).mkdir(parents=True, exist_ok=True)
            raison, *_ = lancer({**m, "carte": False}, d, dossier, f"images-{m['nom']}")
            PRIORITE[0] = 0x20
            print(f"  images {m['nom']} : {raison or 'bon'}")
            if raison and raison.startswith("échec"):
                rates.append(f"images {m['nom']} : {raison}")
            else:
                finie.touch()
        if not d.get("complet"):
            a_part(d, passages)
        fini = "arrêté au premier échec" if stop else "terminé"
    finally:
        print(bilan(piste, d, passages, dossier, fini))
    return verdict(d, passages, rates)


def envoyer(piste, dossier, lot):
    """Chiffres et quelques images sur la branche des résultats ; tout le reste demeure sur le PC."""
    ou = RACINE / "resultats"
    if not ou.exists():
        git("init", "-q", "-b", BRANCHE_RESULTATS, ou)
        git("remote", "add", "origin", f"https://github.com/{DEPOT}", ou=ou)
    if git("ls-remote", "--heads", "origin", BRANCHE_RESULTATS, ou=ou).strip():
        git("fetch", "-q", "--depth", "1", "origin", BRANCHE_RESULTATS, ou=ou)
        git("reset", "-q", "--hard", "FETCH_HEAD", ou=ou)
    vers = ou / lot / piste
    shutil.rmtree(vers, ignore_errors=True)
    fichiers = sorted((f for f in dossier.iterdir() if f.is_file()), key=lambda f: f.suffix in (".png", ".jpg"))
    try:
        garder = lire(piste.removesuffix("-eclair")).get("garder")  # films entiers : ils restent sur le PC
    except (ValueError, OSError):
        garder = False  # essai lancé par un script
    for groupe in [] if garder else sorted((dossier / "images").glob("*")):
        toutes = sorted(f for f in groupe.rglob("*") if f.suffix in (".png", ".jpg", ".mp4"))
        # Un banc de lumière fait quelques images par scène : toutes servent. Un travelling en fait des dizaines.
        fichiers += toutes if len(toutes) <= 18 else [toutes[0], toutes[len(toutes) // 2], toutes[-1]]
    total = 0
    for f in fichiers:
        total += f.stat().st_size
        if total > LIMITE_ENVOI:
            break
        (vers / f.relative_to(dossier)).parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(f, vers / f.relative_to(dossier))
    git("add", "-A", ou=ou)
    git("-c", "user.name=ThomasGJack", "-c", "user.email=229807672+ThomasGJack@users.noreply.github.com",
        "commit", "-q", "-m", f"Résultats : {piste}", ou=ou)
    git("push", "-q", "origin", f"HEAD:{BRANCHE_RESULTATS}", ou=ou, jeton=True)


def relire():
    """Demandes et ordre du moment : la file suit la branche pendant qu'elle tourne."""
    git("fetch", "-q", "--depth", "1", "origin", "chore/essais-pc", ou=ICI)
    git("checkout", "-q", "FETCH_HEAD", "--", "essais", ou=ICI)
    return json.loads((ESSAIS / "file.json").read_text(encoding="utf-8"))


def empreinte(piste):
    return hashlib.sha256((ESSAIS / f"{piste}.json").read_bytes()).hexdigest()


def acquis(sorties, piste):
    """Passages bons de l'essai éclair de cette même demande : l'essai complet ne les refait pas."""
    marque, chiffres = sorties / f"{piste}-eclair.fait", sorties / f"{piste}-eclair" / "chiffres.json"
    if not marque.exists() or not chiffres.exists() or marque.read_text(encoding="utf-8").split("\n")[0] != empreinte(piste):
        return []
    return [p for p in json.loads(chiffres.read_text(encoding="utf-8"))["passages"] if not p["fausse"]]


def preparer():
    (RACINE / "programmes").mkdir(parents=True, exist_ok=True)
    source_git = RACINE / "depot"
    if not source_git.exists():
        git("init", "-q", source_git)
        git("remote", "add", "origin", f"https://github.com/{DEPOT}", ou=source_git)
    # Une file annulée pendant un git laisse son verrou, et tout échoue ensuite. Ces deux dépôts ne servent qu'à cet
    # outil, et une seule file tourne à la fois : un verrou trouvé au départ est toujours périmé.
    for depot in (source_git, RACINE / "resultats"):
        for verrou in (depot / ".git").rglob("*.lock"):
            print(f"verrou périmé retiré : {verrou}")
            verrou.unlink()


def controle(piste):
    """Sur un autre PC que celui des mesures : le programme tient-il, l'image est-elle bonne ? Aucune vitesse à en tirer.

    Un seul lancement par série d'images, en priorité basse, sans attendre que le PC soit libre."""
    d = lire(piste)
    if d.get("prudent"):
        sys.exit(f"{piste} peut bloquer la carte graphique : pas sur un PC dont quelqu'un se sert")
    if shutil.disk_usage(RACINE.anchor).free < 15e9:
        sys.exit(f"moins de 15 Go libres sur {RACINE.anchor}")
    preparer()
    PRIORITE[0] = 0x4000
    dossier = RACINE / "sorties" / "portable" / piste
    shutil.rmtree(dossier, ignore_errors=True)
    dossier.mkdir(parents=True)
    suite = d.get("images") or (eclair(d) or d)["mesures"]
    for v in {m["version"] for m in suite}:
        if not programmes(cle(d, v)):
            sys.exit(f"version « {v} » pas encore compilée par GitHub")
    lignes, rate = [f"# Contrôle de {piste}", "", "Plantage et image seulement, pas de vitesse.", ""], False
    for m in suite:
        (dossier / "images" / m["nom"]).mkdir(parents=True, exist_ok=True)
        raison, _, _, duree = lancer({**m, "carte": False}, d, dossier, m["nom"])
        echec = bool(raison and raison.startswith("échec"))
        rate |= echec
        lignes.append(f"- {m['nom']} ({m['version']}) : {raison if echec else 'tient'}, {duree:.0f} s")
        print(lignes[-1], flush=True)
        if echec and PERDUE in raison:
            break
    (dossier / "resultats.md").write_text("\n".join(lignes) + "\n", encoding="utf-8")
    print(f"images et journaux : {dossier}")  # rien n'est publié : ce PC est personnel
    sys.exit(rate)


def file():
    preparer()
    if os.name == "nt":
        if not LIEN.exists():
            subprocess.run(["cmd", "/c", "mklink", "/J", str(LIEN), str(RACINE)], check=True)
        # Ni veille ni écran éteint tant que ce programme tourne ; rien n'est changé dans Windows.
        ctypes.windll.kernel32.SetThreadExecutionState(0x80000003)
    rate, debut, ecartees, renvoyees = False, time.time(), set(), set()
    while True:
        if pause_demandee():
            print("::warning::file arrêtée : PAUSE demandée (essais/PAUSE)")
            break
        demande = relire()
        if git("diff", "--name-only", "HEAD", "FETCH_HEAD", "--", "outils", ou=ICI).strip():
            print("nouvel outil : cette file s'arrête entre deux pistes, la suivante reprend")
            break
        lot = demande["lot"]
        if not re.fullmatch(r"[a-z0-9-]+", lot):
            sys.exit("file.json : « lot » en minuscules, chiffres et tirets")
        sorties = RACINE / "sorties" / lot
        for p in demande.get("renvoyer", []):  # images restées sur le PC, sans rien mesurer
            if p not in renvoyees and re.fullmatch(r"[a-z0-9-]+", p) and (sorties / p / "chiffres.json").exists():
                renvoyees.add(p)
                envoyer(p, sorties / p, lot)
        for p in demande.get("scripts", []):  # essais qui ne sont pas un banc : outils/<nom>.py, une fois, avant le reste
            script = ICI / "outils" / f"{p}.py"
            marque = sorties / f"{p}.fait"
            if p in ecartees or not re.fullmatch(r"[a-z0-9_]+", p) or not script.exists():
                continue
            vue = hashlib.sha256(script.read_bytes()).hexdigest()
            if marque.exists() and marque.read_text(encoding="utf-8") == vue:
                continue
            ecartees.add(p)  # une seule fois par file, réussi ou non
            print(f"== script {p} ({time.strftime('%H:%M')})", flush=True)
            dossier = sorties / p.replace("_", "-")
            shutil.rmtree(dossier, ignore_errors=True)
            dossier.mkdir(parents=True)
            try:
                attendre_le_calme()
                options = {"creationflags": 0x4000} if os.name == "nt" else {}
                subprocess.run([sys.executable, str(script), str(dossier)], timeout=5400, check=True, **options)
                marque.write_text(vue, encoding="utf-8")
            except Arret as e:
                print(f"::warning::file arrêtée : {e}")
                sys.exit(1)
            except Exception as e:
                print(f"::error::script {p} : {type(e).__name__} {e}")
                rate = True
            try:
                envoyer(dossier.name, dossier, lot)
            except Exception as e:
                print(f"::error::résultats du script {p} gardés dans {dossier}, envoi raté : {e}")
        # Tous les essais éclair d'abord : ils disent quelles pistes méritent un essai complet.
        prete, tardive, court, attendues = None, None, None, []
        for p in demande["ordre"]:
            try:
                marque = sorties / f"{p}.fait"
                if p in ecartees or (marque.exists() and marque.read_text() == empreinte(p)):
                    continue
                d = lire(p)
                if all(programmes(cle(d, v)) for v in d["versions"]):
                    for sha in d["versions"].values():
                        source(sha)
                    marque = sorties / f"{p}-eclair.fait"
                    vu = marque.read_text(encoding="utf-8").split("\n") if marque.exists() else [""]
                    if vu[0] != empreinte(p) and (court := eclair(d)):
                        prete = p
                        break
                    if not eclair(d) and not d.get("complet") and not d.get("prudent") and lancements(d) <= 7:
                        prete = p  # aussi court qu'un essai éclair : à sa place parmi eux
                        break
                    avis = vu[1] if vu[0] == empreinte(p) else "non"
                    # Un essai prudent attend un quart d'heure de calme : il ne bloque pas les autres.
                    if avis == "tard" or d.get("prudent") and actifs()[1] < 900:
                        tardive = tardive or p
                    elif avis != "oui":
                        prete = prete or p
                    continue
                attendues.append(p)
            except (ValueError, OSError, RuntimeError, urllib.error.URLError) as e:
                print(f"::error::{p} écarté : {e}")
                ecartees.add(p)
                rate = True
        prete = prete or tardive
        if prete is None:
            if not attendues:
                print("file finie")
                break
            if time.time() - debut > 7200:
                print(f"::error::bancs jamais compilés : {', '.join(attendues)}")
                rate = True
                break
            print(f"bancs pas encore prêts : {', '.join(attendues)}")
            time.sleep(45)
            continue
        sous = f"{prete}-eclair" if court else prete
        print(f"== {sous} ({time.strftime('%H:%M')})", flush=True)
        vue, dossier = empreinte(prete), sorties / sous
        # Une piste arrêtée en route (PAUSE, PC occupé) garde ses passages : la reprise ne les refait pas.
        deja, encours = [] if court else acquis(sorties, prete), sorties / f"{sous}.encours"
        if encours.exists() and encours.read_text(encoding="utf-8") == vue and (dossier / "chiffres.json").exists():
            deja = [p for p in json.loads((dossier / "chiffres.json").read_text(encoding="utf-8"))["passages"] if not p["fausse"]]
            print(f"  reprise : {len(deja)} passages déjà bons")
        else:
            shutil.rmtree(dossier, ignore_errors=True)
            sorties.mkdir(parents=True, exist_ok=True)
            encours.write_text(vue, encoding="utf-8")
        arret, envoi = False, [time.time()]

        def suivre():
            if time.time() - envoi[0] > 300:
                envoi[0] = time.time()
                try:
                    envoyer(sous, dossier, lot)
                except Exception as e:
                    print(f"  suivi non envoyé : {e}")

        try:
            avis, pourquoi = mesurer(sous, dossier, court, deja, suivre)
            if court:
                suite = {"oui": f"Essai complet annulé, {pourquoi}. Pour le faire quand même : \"complet\": true.",
                         "tard": f"Essai complet après les autres, {pourquoi}.",
                         "non": "Essai complet : à faire."}[avis]
                print(suite)
                vue += f"\n{avis}"
                with open(dossier / "resultats.md", "a", encoding="utf-8") as f:
                    f.write(f"\n{suite}\n")
        except Arret as e:
            print(f"::warning::file arrêtée : {e} ; à reprendre : {prete}")
            arret = rate = True
        except Exception as e:  # une piste ratée n'arrête pas les autres
            print(f"::error::{prete} : {type(e).__name__} {e}")
            ecartees.add(prete)  # pas de marque : la prochaine file la reprendra
            rate = True
        if dossier.exists():
            try:
                envoyer(sous, dossier, lot)
            except Exception as e:
                print(f"::error::résultats de {sous} gardés dans {dossier}, envoi raté : {e}")
                rate = True
        if arret:
            break
        encours.unlink(missing_ok=True)
        if prete not in ecartees:
            (sorties / f"{sous}.fait").write_text(vue, encoding="utf-8")
        debut = time.time()
    sys.exit(rate)


if __name__ == "__main__":
    commande, *reste = sys.argv[1:]
    if commande == "present":
        print("present=" + ("oui" if artefact(reste[0]) else "non"))
    else:
        {"demandes": demandes, "verifier": verifier, "compiler": compiler, "file": file, "controle": controle}[commande](*reste)
