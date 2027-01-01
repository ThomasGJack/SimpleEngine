#!/usr/bin/env python3
"""Tableau de la feuille de route, tiré de ROADMAP.md et de tools/roadmap/en-cours.toml.

    python3 tools/roadmap/tableau.py              récrit les résumés de ROADMAP.md et des README
    python3 tools/roadmap/tableau.py --verifier   échoue si un résumé n'est pas à jour
    python3 tools/roadmap/tableau.py --json       affiche les cartes
    python3 tools/roadmap/tableau.py --publier    crée ou met à jour le tableau GitHub Projects

`--publier` demande `gh` avec le droit « project » (`gh auth refresh -s project`). Un nouveau
tableau est privé ; le rendre public se fait sur GitHub, après relecture. Les cartes déjà là sont
mises à jour, les cartes ajoutées à la main ne sont pas touchées.
"""

import json
import re
import subprocess
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
OWNER, REPO = "ThomasGJack", "SimpleEngine"
TITLE = "Feuille de route"
BLOB = f"https://github.com/{OWNER}/{REPO}/blob/main/ROADMAP.md"
STATUSES = ["À venir", "En cours", "Dernières mesures", "Terminé", "Ouvert à tous"]
COLORS = ["GRAY", "ORANGE", "YELLOW", "GREEN", "BLUE"]
WAVES = [
    ("A. Mesurer et partager le temps", "A. Measure and share the time budget", [192, 218, 184, 179]),
    ("B. Bases du réalisme", "B. Foundations of realism", [186, 181, 185, 182, 190, 204, 211]),
    ("C. Matières, météo et voitures", "C. Materials, weather and cars", [183, 187, 188, 189, 191, 193, 194, 195, 205, 210]),
    ("D. Nature, gestes et machines", "D. Nature, gestures and machines", [178, 196, 197, 198, 199, 200, 201, 202, 203, 206, 207, 208, 209, 212, 219]),
    ("E. Petite IA qui allège le calcul", "E. A small AI that lightens the work", [213]),
    ("Aides pour les débutants", "Help for beginners", [180, 214, 215, 216, 217, 220, 226, 227, 228]),
    ("Créer en équipe", "Creating as a team", [221, 222, 223, 224, 225]),
]


def cards(on_board=()):
    """Une carte par phase de la feuille de route 3, et par phase plus ancienne encore ouverte.

    Une phase ancienne qui a déjà sa carte (`on_board`) la garde une fois terminée.
    """
    text = (ROOT / "ROADMAP.md").read_text(encoding="utf-8")
    current = tomllib.loads((ROOT / "tools/roadmap/en-cours.toml").read_text(encoding="utf-8"))
    wave_of = {n: fr for fr, _, numbers in WAVES for n in numbers}
    found = []
    parts = re.split(r"^### \[([x ])\] Phase (\d+) — (.+)$", text, flags=re.M)
    for done, number, title, body in zip(*[iter(parts[1:])] * 4):
        number, done = int(number), done == "x"
        if number >= 178 and number not in wave_of:
            sys.exit(f"Phase {number} sans étape : ajoute-la à WAVES dans tools/roadmap/tableau.py")
        if done and number not in wave_of and number not in on_board:
            continue
        now = current.get(str(number))
        if done and now:
            sys.exit(f"Phase {number} cochée dans ROADMAP.md : retire-la de tools/roadmap/en-cours.toml")
        status = "Terminé" if done else "À venir"
        if now:
            status = {"cours": "En cours", "mesure": "Dernières mesures"}[now["etat"]]
        why = re.search(r"^- \*\*Pourquoi :\*\* (.+)$", body, flags=re.M)
        # Une phase validée sans tous ses essais le dit sur sa carte.
        untested = re.search(r"^- \*\*Validée par décision du mainteneur[^*]*:\*\* (.+)$", body, flags=re.M)
        left = now["reste"] if now else f"Validée sans tous les essais. {untested[1][0].upper()}{untested[1][1:]}" if done and untested else ""
        heading = f"[x] Phase {number} — {title}" if done else f"[ ] Phase {number} — {title}"
        anchor = re.sub(r"[^\w\- ]", "", heading.lower()).replace(" ", "-")
        found.append({
            "number": number, "title": title, "status": status,
            "wave": wave_of.get(number, "Suites et nouvelle génération"),
            "left": left, "why": why[1] if why else "",
            "url": f"{BLOB}#{anchor}",
        })
    known = {str(c["number"]) for c in found}
    if unknown := set(current) - known:
        sys.exit(f"Phases inconnues dans en-cours.toml : {', '.join(sorted(unknown))}")
    return sorted(found, key=lambda c: c["number"])


def progress(all_cards, english):
    head = ("| Stage | Done | In progress | Next |" if english else "| Étape | Terminé | En cours | À venir |")
    rows = [head, "|---|:-:|:-:|:-:|"]
    status = {c["number"]: c["status"] for c in all_cards}
    for fr, en, numbers in WAVES:
        states = [status[n] for n in numbers]
        done, later = states.count("Terminé"), states.count("À venir")
        rows.append(f"| {en if english else fr} | {done} | {len(states) - done - later} | {later} |")
    return "\n".join(rows)


def overview(all_cards):
    lines = [progress(all_cards, False), ""]
    for status, intro in [("En cours", "**En cours**"), ("Dernières mesures", "**Codé, reste une mesure ou un essai**")]:
        lines += [intro, "", "| Phase | Ce qui reste |", "|---|---|"]
        lines += [f"| [{c['number']}. {c['title']}]({c['url'].removeprefix(BLOB)}) | {c['left']} |"
                  for c in all_cards if c["status"] == status]
        lines.append("")
    return "\n".join(lines).rstrip()


def summaries(check):
    all_cards = cards()
    stale = []
    for name, content in [("ROADMAP.md", overview(all_cards)), ("README.md", progress(all_cards, False)),
                          ("README.en.md", progress(all_cards, True))]:
        path = ROOT / name
        text = path.read_text(encoding="utf-8")
        new, count = re.subn(r"(<!-- avancement -->\n).*?(\n<!-- /avancement -->)",
                             lambda m: m[1] + content + m[2], text, flags=re.S)
        if count != 1:
            sys.exit(f"{name} : repères <!-- avancement --> … <!-- /avancement --> introuvables ou en double")
        if new != text:
            stale.append(name)
            if not check:
                path.write_text(new, encoding="utf-8", newline="\n")
    if check and stale:
        sys.exit(f"Résumés à récrire ({', '.join(stale)}) : python3 tools/roadmap/tableau.py")
    print("À jour." if not stale else f"Récrit : {', '.join(stale)}")


def gh(*args, body=None):
    run = subprocess.run(["gh", "api", *args], input=json.dumps(body) if body else None,
                         capture_output=True, encoding="utf-8")
    if run.returncode:
        sys.exit(f"gh a refusé : {run.stderr.strip() or run.stdout.strip()}\n"
                 "S'il manque un droit : gh auth refresh -s project")
    return json.loads(run.stdout)


def graphql(query, **variables):
    return gh("graphql", "--input", "-", body={"query": query, "variables": variables})["data"]


def ensure_field(project, name, options):
    nodes = graphql("""query($p:ID!){node(id:$p){... on ProjectV2{fields(first:50){nodes{
      ... on ProjectV2FieldCommon{id name databaseId}
      ... on ProjectV2SingleSelectField{options{id name}}}}}}}""", p=project)["node"]["fields"]["nodes"]
    field = next((f for f in nodes if f.get("name") == name), None)
    if field and {o["name"] for o in field.get("options", [])} >= {o["name"] for o in options}:
        return field
    if field:
        # Seul un tableau neuf passe ici : ses colonnes d'origine sont Todo, In Progress et Done.
        graphql("""mutation($f:ID!,$o:[ProjectV2SingleSelectFieldOptionInput!]){
          updateProjectV2Field(input:{fieldId:$f,singleSelectOptions:$o}){clientMutationId}}""",
                f=field["id"], o=options)
    else:
        graphql("""mutation($p:ID!,$n:String!,$o:[ProjectV2SingleSelectFieldOptionInput!]){
          createProjectV2Field(input:{projectId:$p,dataType:SINGLE_SELECT,name:$n,singleSelectOptions:$o}){
          clientMutationId}}""", p=project, n=name, o=options)
    return ensure_field(project, name, options)


def ensure_text(project, name):
    query = """query($p:ID!){node(id:$p){... on ProjectV2{fields(first:50){nodes{
      ... on ProjectV2FieldCommon{id name databaseId}}}}}}"""
    nodes = graphql(query, p=project)["node"]["fields"]["nodes"]
    if field := next((f for f in nodes if f.get("name") == name), None):
        return field
    graphql("""mutation($p:ID!,$n:String!){createProjectV2Field(input:{projectId:$p,dataType:TEXT,name:$n}){
      clientMutationId}}""", p=project, n=name)
    return ensure_text(project, name)


def ensure_views(project, status, wave, left):
    """Crée les vues qui manquent, même si un premier passage s'est arrêté avant."""
    nodes = graphql("""query($p:ID!){node(id:$p){... on ProjectV2{views(first:50){nodes{name}}}}}""",
                    p=project["id"])["node"]["views"]["nodes"]
    present = {v["name"] for v in nodes}
    # Cette adresse REST attend le nom du compte : son numéro répond 404.
    path = f"users/{OWNER}/projectsV2/{project['number']}/views"
    for view in [
        {"name": "En ce moment", "layout": "board", "vertical_group_by": [status["databaseId"]],
         "visible_fields": [left["databaseId"], wave["databaseId"]]},
        {"name": "Par étape", "layout": "table", "group_by": [wave["databaseId"]],
         "visible_fields": [status["databaseId"], left["databaseId"]]},
    ]:
        if view["name"] not in present:
            gh(path, "-H", "X-GitHub-Api-Version: 2026-03-10", "--input", "-", body=view)


def publish():
    base = graphql("""query($o:String!,$r:String!){user(login:$o){id projectsV2(first:50){nodes{
      id number title url closed}}} repository(owner:$o,name:$r){id issues(first:100,states:OPEN,
      labels:["good first issue"]){nodes{id number title}}}}""", o=OWNER, r=REPO)
    user, repository = base["user"], base["repository"]
    project = next((p for p in user["projectsV2"]["nodes"] if p["title"] == TITLE and not p["closed"]), None)
    if project is None:
        project = graphql("""mutation($o:ID!,$t:String!,$r:ID!){createProjectV2(input:{ownerId:$o,title:$t,
          repositoryId:$r}){projectV2{id number title url}}}""",
                          o=user["id"], t=TITLE, r=repository["id"])["createProjectV2"]["projectV2"]
        graphql("""mutation($p:ID!,$d:String!){updateProjectV2(input:{projectId:$p,public:false,
          shortDescription:$d}){clientMutationId}}""", p=project["id"],
                d="Ce qui se fait sur SimpleEngine, ce qui arrive, et ce que tu peux prendre.")
    pid = project["id"]
    status = ensure_field(pid, "Status", [
        {"name": n, "color": c, "description": ""} for n, c in zip(STATUSES, COLORS)])
    names = [w[0] for w in WAVES] + ["Suites et nouvelle génération"]
    wave = ensure_field(pid, "Étape", [{"name": n, "color": "GRAY", "description": ""} for n in names])

    left = ensure_text(pid, "Ce qui reste")

    present, cursor = {}, None
    while True:
        page = graphql("""query($p:ID!,$c:String){node(id:$p){... on ProjectV2{items(first:100,after:$c){
          pageInfo{hasNextPage endCursor} nodes{id content{... on DraftIssue{id title}
          ... on Issue{id number}}}}}}}""", p=pid, c=cursor)["node"]["items"]
        for item in page["nodes"]:
            content = item["content"] or {}
            match = re.match(r"(\d+)\. ", content.get("title", ""))
            key = content.get("id") if "number" in content else match and int(match[1])
            present[key] = (item["id"], content.get("id"))
        if not page["pageInfo"]["hasNextPage"]:
            break
        cursor = page["pageInfo"]["endCursor"]

    def choose(item, field, option):
        chosen = next(o["id"] for o in field["options"] if o["name"] == option)
        graphql("""mutation($p:ID!,$i:ID!,$f:ID!,$o:String!){updateProjectV2ItemFieldValue(input:{projectId:$p,
          itemId:$i,fieldId:$f,value:{singleSelectOptionId:$o}}){clientMutationId}}""",
                p=pid, i=item, f=field["id"], o=chosen)

    for card in cards(present):
        title = f"{card['number']}. {card['title']}"
        body = "\n\n".join(filter(None, [
            card["left"] and f"**Ce qui reste :** {card['left']}",
            card["why"] and f"**Pourquoi :** {card['why']}",
            f"[Livrables et critère de validation]({card['url']})"]))
        if card["number"] in present:
            item, draft = present[card["number"]]
            graphql("""mutation($d:ID!,$t:String!,$b:String!){updateProjectV2DraftIssue(input:{draftIssueId:$d,
              title:$t,body:$b}){clientMutationId}}""", d=draft, t=title, b=body)
        else:
            item = graphql("""mutation($p:ID!,$t:String!,$b:String!){addProjectV2DraftIssue(input:{projectId:$p,
              title:$t,body:$b}){projectItem{id}}}""", p=pid, t=title, b=body)["addProjectV2DraftIssue"]["projectItem"]["id"]
        choose(item, status, card["status"])
        choose(item, wave, card["wave"])
        graphql("""mutation($p:ID!,$i:ID!,$f:ID!,$t:String!){updateProjectV2ItemFieldValue(input:{projectId:$p,
          itemId:$i,fieldId:$f,value:{text:$t}}){clientMutationId}}""",
                p=pid, i=item, f=left["id"], t=card["left"])
    for issue in repository["issues"]["nodes"]:
        if issue["id"] not in present:
            item = graphql("""mutation($p:ID!,$c:ID!){addProjectV2ItemById(input:{projectId:$p,contentId:$c}){
              item{id}}}""", p=pid, c=issue["id"])["addProjectV2ItemById"]["item"]["id"]
            choose(item, status, "Ouvert à tous")
    print(f"Tableau rempli : {project['url']}")
    ensure_views(project, status, wave, left)


if __name__ == "__main__":
    option = sys.argv[1] if len(sys.argv) > 1 else ""
    if option == "--publier":
        publish()
    elif option == "--json":
        print(json.dumps(cards(), ensure_ascii=False, indent=1))
    elif option in ("", "--verifier"):
        summaries(option == "--verifier")
    else:
        sys.exit(__doc__)
