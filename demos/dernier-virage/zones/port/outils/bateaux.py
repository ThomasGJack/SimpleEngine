"""Bateaux du port : hors-bord « Mistral », voilier « Alizé », sous-marin « Nautile ».

    python bateaux.py [mistral|alize|nautile …]      (avec le module bpy)

Les dimensions suivent les pièces des fichiers vehicles/*.sevehicle : l'image et la physique
coïncident."""
import math
import pathlib
import sys

sys.path.insert(0, str(pathlib.Path(__file__).parent))
import formes as f  # noqa: E402
from formes import boite, interp, matiere, objet, tour, tranches, tube  # noqa: E402

SORTIE = pathlib.Path(__file__).resolve().parents[3] / "assets/models/port"


def commun():
    return {
        "blanc": matiere("coque_blanche", (0.86, 0.87, 0.86), 0.18),
        "inox": matiere("inox", (0.75, 0.76, 0.78), 0.18, 1.0),
        "noir": matiere("noir", (0.02, 0.02, 0.025), 0.45),
        "teck": matiere("teck", (0.36, 0.19, 0.085), 0.6),
        "verre": matiere("verre", (0.35, 0.5, 0.55), 0.04, 0.0, 0.28),
        "feu_r": matiere("feu_rouge", (1.0, 0.03, 0.02), 0.3, 0, 1, 3.0),
        "feu_v": matiere("feu_vert", (0.02, 1.0, 0.15), 0.3, 0, 1, 3.0),
        "feu_b": matiere("feu_blanc", (1.0, 0.9, 0.7), 0.3, 0, 1, 4.0),
        "cuir": matiere("cuir_creme", (0.72, 0.62, 0.48), 0.55),
    }


def coque(table, n=34):
    """Sections d'une coque : table (y, quille z, bouchain x, bouchain z, livet x, livet z)."""
    y0, y1 = table[0][0], table[-1][0]
    stations = [y0 + (y1 - y0) * (1 - (1 - i / n) ** 1.35) for i in range(n + 1)]
    return [(y, *interp(table, y)) for y in stations]


def bande(sections, mat, nom, de, a, decale=0.0, lisse=30, bouts=(False, False)):
    """Bordé entre deux hauteurs 0..1 du flanc, des deux bords."""
    for s in (-1, 1):
        lignes = []
        for y, _, xb, zb, xl, zl in sections:
            ligne = []
            for k in range(5):
                u = de + (a - de) * k / 4
                bombe = 0.03 * math.sin(math.pi * u)
                ligne.append((s * (xb + (xl - xb) * u + bombe * min(xl, 1) + decale), y, zb + (zl - zb) * u))
            lignes.append(ligne)
        tranches(nom, lignes, mat, lisse=lisse, bouts=bouts, dehors=(0, 0.3))


def demi_largeur(section, z):
    _, zq, xb, zb, xl, zl = section
    if z < zb:
        return xb * max(0.0, (z - zq) / (zb - zq))
    return xb + (xl - xb) * min(1.0, (z - zb) / (zl - zb))


def couple(nom, table, y, z0, z1, mat, jeu=0.03, ep=0.04):
    """Cloison en travers, qui suit l'intérieur de la coque."""
    sec = (y, *interp(table, y))
    hauteurs = [z0 + (z1 - z0) * k / 5 for k in range(6)]
    bord = [(max(demi_largeur(sec, z) - jeu, 0.02), z) for z in hauteurs]
    contour = [(x, y, z) for x, z in bord] + [(-x, y, z) for x, z in reversed(bord)]
    objet(nom, contour, [tuple(range(len(contour)))], mat, epaisseur=ep, double=True)


def mistral():
    f.vider()
    m = commun()
    rouge = matiere("rouge_mistral", (0.55, 0.012, 0.02), 0.12)
    antifouling = matiere("dessous", (0.03, 0.035, 0.05), 0.4)
    table = [
        (-3.0, -0.45, 0.90, -0.16, 1.04, 0.36),
        (-1.5, -0.45, 0.95, -0.15, 1.09, 0.38),
        (0.0, -0.44, 0.94, -0.10, 1.10, 0.41),
        (1.2, -0.38, 0.78, 0.00, 1.02, 0.46),
        (2.2, -0.20, 0.44, 0.14, 0.72, 0.52),
        (2.75, 0.10, 0.16, 0.30, 0.36, 0.56),
        (3.0, 0.40, 0.02, 0.45, 0.05, 0.58),
    ]
    s = coque(table)
    # Fond en V, avec ses redans.
    for c in (-1, 1):
        tranches("fond", [[(0, y, zq), (c * xb * 0.33, y, zq + (zb - zq) * 0.33 - 0.012),
                           (c * xb * 0.36, y, zq + (zb - zq) * 0.33 + 0.012),
                           (c * xb * 0.68, y, zq + (zb - zq) * 0.67 - 0.012),
                           (c * xb * 0.71, y, zq + (zb - zq) * 0.67 + 0.012),
                           (c * xb, y, zb)] for y, zq, xb, zb, _, _ in s], antifouling, bouts=(False, False), dehors=(0, 0.6))
    bande(s, m["blanc"], "flanc_bas", 0.0, 0.42)
    bande(s, rouge, "flanc_haut", 0.42, 1.0)
    bande(s, m["inox"], "filet", 0.40, 0.44, 0.006)
    # Tableau arrière.
    y, zq, xb, zb, xl, zl = s[0]
    objet("tableau", [(0, y, zq), (xb, y, zb), (xl, y, zl), (-xl, y, zl), (-xb, y, zb)], [(0, 1, 2, 3, 4)], m["blanc"])
    # Bourrelet de protection tout le long du livet.
    for c in (-1, 1):
        tube("listel", [(c * (xl + 0.012), y, zl - 0.03) for y, _, _, _, xl, zl in s], 0.032, m["noir"], 8)
    # Pont avant bombé, plats-bords, cockpit creusé.
    avant = [q for q in s if q[0] >= 0.75]
    tranches("pont_avant", [[(xl * u, y, zl + 0.07 * (1 - u * u) * min(1, xl)) for u in (-1, -0.75, -0.5, -0.25, 0, 0.25, 0.5, 0.75, 1)]
                            for y, _, _, _, xl, zl in avant], m["blanc"], bouts=(False, False), lisse=40, dehors=(0, -9))
    tranches("bande_pont", [[(xl * u * 0.5, y, zl + 0.074 * (1 - u * u * 0.25) * min(1, xl)) for u in (-0.42, 0, 0.42)]
                            for y, _, _, _, xl, zl in avant[1:-3]], rouge, bouts=(False, False), lisse=40, dehors=(0, -9))
    arriere = [q for q in s if q[0] <= 0.95]
    bas = lambda q: min(q[4] - 0.24, demi_largeur(q, -0.13) - 0.04)
    for c in (-1, 1):
        tranches("plat_bord", [[(c * xl, y, zl), (c * (xl - 0.10), y, zl + 0.025), (c * (xl - 0.2), y, zl + 0.01),
                                (c * (xl - 0.22), y, zl - 0.05), (c * bas(q), y, -0.13)] for q in arriere for y, _, _, _, xl, zl in (q,)],
                 m["blanc"], bouts=(False, False), lisse=35, dehors=(c * 9, -9))
    tranches("plancher", [[(-bas(q), q[0], -0.13), (bas(q), q[0], -0.13)] for q in arriere], m["teck"], bouts=(False, False), dehors=(0, -9))
    for i in range(-7, 8):
        boite("joint", (i * 0.115, -1.0, -0.1285), (0.008, 3.7, 0.004), m["noir"])
    couple("cloison", table, 0.86, -0.13, 0.42, m["blanc"])
    boite("planche", (0, 0.80, 0.45), (1.72, 0.55, 0.04), m["noir"], 0.01)
    tube("etrave", [(0, 2.96, 0.34), (0, 3.0, 0.42), (0, 3.02, 0.58)], 0.045, m["inox"], 10)
    boite("caisson_moteur", (0, -2.72, 0.12), (1.62, 0.5, 0.5), m["blanc"], 0.05)
    # Tableau de bord, volant, manette, cadrans.
    boite("console", (0, 0.66, 0.36), (1.6, 0.4, 0.22), m["noir"], 0.05, (-22, 0, 0))
    for x in (-0.68, -0.5, -0.32, 0.3):
        tour("cadran", [(0.0, 0.012), (0.055, 0.012), (0.062, 0.0)], m["inox"], "Y", (x, 0.445, 0.40), 20)
        tour("aiguille", [(0.0, 0.0), (0.048, 0.0)], m["feu_b"], "Y", (x, 0.438, 0.40), 20)
    centre = (-0.5, 0.36, 0.33)
    cercle = [(centre[0] + 0.17 * math.cos(a), centre[1] - 0.05 * math.sin(a), centre[2] + 0.165 * math.sin(a))
              for a in [2 * math.pi * k / 24 for k in range(24)]]
    tube("volant", cercle, 0.014, m["noir"], 8, ferme=True)
    for k in (0, 8, 16):
        tube("branche", [centre, cercle[k]], 0.009, m["inox"], 6)
    tube("colonne", [centre, (-0.5, 0.6, 0.27)], 0.025, m["noir"], 8)
    tube("manette", [(-0.12, 0.40, 0.36), (-0.12, 0.36, 0.52)], [0.012, 0.022], m["inox"], 8)
    # Pare-brise galbé, en trois faces.
    base = [(-0.84, 0.42, 0.44), (-0.72, 0.86, 0.50), (-0.3, 1.08, 0.53), (0.3, 1.08, 0.53), (0.72, 0.86, 0.50), (0.84, 0.42, 0.44)]
    haut = [(-0.76, 0.30, 0.80), (-0.64, 0.60, 0.88), (-0.27, 0.78, 0.92), (0.27, 0.78, 0.92), (0.64, 0.60, 0.88), (0.76, 0.30, 0.80)]
    objet("pare_brise", base + haut, [(i, i + 1, i + 7, i + 6) for i in range(5)], m["verre"], double=True)
    tube("cadre_haut", haut, 0.014, m["inox"], 8)
    tube("cadre_bas", base, 0.016, m["inox"], 8)
    for i in range(6):
        tube("montant", [base[i], haut[i]], 0.011, m["inox"], 6)
    # Sièges et banquette.
    for x in (-0.5, 0.5):
        boite("pied", (x, -0.12, -0.03), (0.22, 0.22, 0.2), m["inox"], 0.02)
        boite("assise", (x, -0.1, 0.13), (0.5, 0.5, 0.14), m["cuir"], 0.05, pas=4)
        boite("dossier", (x, -0.36, 0.42), (0.5, 0.13, 0.56), m["cuir"], 0.05, (10, 0, 0), 4)
        boite("liseré", (x, -0.292, 0.43), (0.09, 0.02, 0.5), rouge, 0.005, (10, 0, 0))
    boite("banquette", (0, -2.0, 0.08), (1.56, 0.52, 0.16), m["cuir"], 0.05, pas=4)
    boite("banquette_dos", (0, -2.33, 0.37), (1.56, 0.14, 0.46), m["cuir"], 0.05, (10, 0, 0), 4)
    boite("coffre", (0, -2.0, -0.07), (1.5, 0.48, 0.14), m["blanc"], 0.01)
    # Balcon, taquets, feux.
    rail = [(-0.93, 1.35, 0.50), (-0.86, 1.55, 0.72), (-0.6, 2.25, 0.79), (-0.26, 2.75, 0.83), (0, 2.88, 0.84),
            (0.26, 2.75, 0.83), (0.6, 2.25, 0.79), (0.86, 1.55, 0.72), (0.93, 1.35, 0.50)]
    tube("balcon", rail, 0.014, m["inox"], 8)
    for x, y, z in ((-0.6, 2.25, 0.79), (0.6, 2.25, 0.79), (-0.26, 2.75, 0.83), (0.26, 2.75, 0.83)):
        tube("chandelier", [(x, y, z), (x * 0.98, y, z - 0.29)], 0.011, m["inox"], 6)
    for x, y, z in ((0, 2.45, 0.60), (-0.98, -2.5, 0.40), (0.98, -2.5, 0.40)):
        tube("taquet", [(x, y - 0.09, z + 0.045), (x, y + 0.09, z + 0.045)], 0.014, m["inox"], 8)
        boite("taquet_pied", (x, y, z + 0.02), (0.03, 0.07, 0.05), m["inox"])
    boite("feu_babord", (-0.05, 2.80, 0.60), (0.06, 0.06, 0.05), m["feu_r"], 0.01)
    boite("feu_tribord", (0.05, 2.80, 0.60), (0.06, 0.06, 0.05), m["feu_v"], 0.01)
    tube("mat_feu", [(0.7, -2.75, 0.36), (0.7, -2.75, 1.05)], 0.012, m["inox"], 8)
    tour("feu_poupe", [(0, 0.06), (0.03, 0.05), (0.03, 0), (0, 0)], m["feu_b"], "Z", (0.7, -2.75, 1.05), 12)
    # Moteur hors-bord : capot, embase, hélice.
    capot = [(-3.28, 0.10, 0.10, 0.52), (-3.24, 0.19, 0.24, 0.50), (-3.05, 0.235, 0.33, 0.49), (-2.85, 0.22, 0.33, 0.48), (-2.72, 0.15, 0.22, 0.47)]
    tranches("capot", [[(w * math.copysign(abs(math.cos(t)) ** 0.6, math.cos(t)), y, z + h * math.copysign(abs(math.sin(t)) ** 0.6, math.sin(t)))
                        for t in [2 * math.pi * k / 24 for k in range(24)]] for y, w, h, z in capot], m["noir"], boucle=True, lisse=50)
    for c in (-1, 1):
        boite("filet_moteur", (c * 0.232, -3.02, 0.56), (0.012, 0.36, 0.05), rouge, 0.004)
    boite("jambe", (0, -3.06, -0.10), (0.13, 0.34, 0.62), m["noir"], 0.05)
    boite("fut", (0, -3.08, -0.38), (0.09, 0.26, 0.3), m["noir"], 0.04)
    boite("plaque", (0, -3.14, -0.36), (0.26, 0.46, 0.02), m["noir"], 0.008)
    tour("torpille", [(0, 0.22), (0.04, 0.17), (0.07, 0.05), (0.07, -0.12), (0.045, -0.2), (0, -0.2)], m["noir"], "Y", (0, -3.02, -0.6), 16)
    boite("aileron", (0, -3.04, -0.74), (0.02, 0.2, 0.18), m["noir"], 0.006)
    boite("support", (0, -2.95, 0.22), (0.36, 0.14, 0.32), m["inox"], 0.02)
    f.helice((0, -3.24, -0.6), 0.19, m["inox"], 3, 0.045)
    f.exporter(SORTIE / "mistral.glb")


def alize():
    f.vider()
    m = commun()
    bleu = matiere("bleu_nuit", (0.012, 0.04, 0.13), 0.14)
    toile = matiere("toile", (0.88, 0.86, 0.80), 0.85)
    couture = matiere("couture", (0.62, 0.60, 0.55), 0.9)
    table = [
        (-4.0, 0.05, 0.62, 0.14, 0.92, 0.60),
        (-3.0, -0.28, 0.84, 0.00, 1.14, 0.60),
        (-1.0, -0.62, 0.98, -0.18, 1.33, 0.60),
        (0.6, -0.65, 0.92, -0.20, 1.32, 0.64),
        (2.2, -0.45, 0.56, -0.06, 0.96, 0.72),
        (3.4, -0.06, 0.18, 0.20, 0.42, 0.80),
        (4.0, 0.45, 0.02, 0.60, 0.05, 0.84),
    ]
    s = coque(table)
    for c in (-1, 1):
        tranches("carene", [[(0, y, zq)] + [(c * xb * math.sin(a) ** 0.8, y, zb - (zb - zq) * math.cos(a) ** 0.9) for a in (0.35, 0.7, 1.05, 1.35)] + [(c * xb, y, zb)]
                            for y, zq, xb, zb, _, _ in s], matiere("dessous", (0.2, 0.02, 0.02), 0.5), bouts=(False, False), lisse=60, dehors=(0, 0.8))
    bande(s, m["blanc"], "ligne", 0.0, 0.16)
    bande(s, bleu, "flanc", 0.16, 1.0, lisse=60)
    y, zq, xb, zb, xl, zl = s[0]
    objet("tableau", [(0, y, zq), (xb, y, zb), (xl, y, zl), (-xl, y, zl), (-xb, y, zb)], [(0, 1, 2, 3, 4)], bleu)
    for c in (-1, 1):
        tube("liston", [(c * xl, y, zl) for y, _, _, _, xl, zl in s], 0.035, m["teck"], 8)
    # Pont en teck, roof, cockpit creusé.
    milieu = (-0.88, *interp(table, -0.88))
    avant = [milieu] + [q for q in s if q[0] > -0.88]
    tranches("pont", [[(xl * u, y, zl + 0.05 * (1 - u * u)) for u in (-1, -0.6, -0.2, 0.2, 0.6, 1)] for y, _, _, _, xl, zl in avant], m["teck"], bouts=(False, False), lisse=40, dehors=(0, -9))
    arriere = [q for q in s if q[0] < -0.88] + [milieu]
    for c in (-1, 1):
        tranches("banc", [[(c * xl, y, zl), (c * (xl - 0.12), y, zl + 0.06), (c * (xl - 0.2), y, zl), (c * (xl - 0.22), y, 0.42), (c * 0.42, y, 0.42), (c * 0.40, y, 0.05)]
                          for y, _, _, _, xl, zl in arriere], m["teck"], bouts=(False, False), dehors=(0, -9))
    tranches("fond_cockpit", [[(-0.41, y, 0.05), (0.41, y, 0.05)] for y, *_ in arriere], m["teck"], bouts=(False, False), dehors=(0, -9))
    couple("arriere_cockpit", table, -3.93, 0.16, 0.62, m["blanc"])
    tube("etrave", [(0, 3.97, 0.42), (0, 4.0, 0.6), (0, 4.02, 0.86)], 0.045, m["inox"], 10)
    roof = [(-0.95, 0.80, 0.38), (-0.85, 0.84, 0.46), (0.4, 0.82, 0.44), (1.5, 0.64, 0.33), (2.05, 0.42, 0.14), (2.2, 0.36, 0.02)]
    tranches("roof", [[(-w, y, 0.62), (-w * 0.93, y, 0.62 + h * 0.8), (-w * 0.78, y, 0.62 + h * 0.97), (0, y, 0.64 + h * 1.08),
                       (w * 0.78, y, 0.62 + h * 0.97), (w * 0.93, y, 0.62 + h * 0.8), (w, y, 0.62)] for y, w, h in roof], m["blanc"], lisse=28)
    couple("cloison_roof", table, -0.88, 0.05, 0.62, m["blanc"])
    boite("porte", (0, -0.965, 0.72), (0.56, 0.04, 0.62), m["teck"], 0.01)
    boite("capot_descente", (0, -0.45, 1.115), (0.62, 0.9, 0.05), matiere("fume", (0.02, 0.03, 0.04), 0.08), 0.02)
    for c in (-1, 1):
        for y0, l in ((-0.45, 0.62), (0.4, 0.62), (1.15, 0.45)):
            w = interp([(a, b) for a, b, _ in roof], y0)[0]
            boite("hublot", (c * (w * 0.968), y0, 0.80), (0.02, l, 0.15), matiere("fume", (0.02, 0.03, 0.04), 0.08), 0.008, (0, -c * 12, 0))
        tube("main_courante", [(c * 0.58, -0.7, 1.06), (c * 0.58, -0.6, 1.13), (c * 0.52, 1.0, 1.07), (c * 0.5, 1.1, 0.97)], 0.016, m["teck"], 8)
    # Gréement : mât, bôme, haubans, voiles creusées par le vent.
    mat_y, pied, tete = 0.62, 0.95, 10.05
    tube("mat", [(0, mat_y, pied - 0.3), (0, mat_y, tete)], [0.075, 0.05], matiere("alu", (0.8, 0.81, 0.83), 0.3, 1.0), 14)
    tube("bome", [(0, mat_y - 0.05, 1.62), (0.42, -2.5, 1.62)], 0.05, matiere("alu", (0, 0, 0)), 12)
    tube("barre_fleche", [(-0.75, mat_y, 5.8), (0.75, mat_y, 5.8)], 0.022, matiere("alu", (0, 0, 0)), 8)
    fil = m["inox"]
    for c in (-1, 1):
        tube("hauban", [(c * 1.27, mat_y - 0.15, 0.66), (c * 0.75, mat_y, 5.8), (0, mat_y, tete - 0.1)], 0.007, fil, 5)
    tube("etai", [(0, 3.9, 0.88), (0, mat_y + 0.05, tete - 0.25)], 0.008, fil, 5)
    tube("pataras", [(0, -3.95, 0.62), (0, mat_y - 0.05, tete)], 0.006, fil, 5)

    def voile(nom, bas_avant, bas_arriere, haut_avant, creux, sens, lattes, rayures=()):
        n, k = 22, 14
        A, B, H = (Vector3(p) for p in (bas_avant, bas_arriere, haut_avant))
        verts = []
        for i in range(n + 1):
            u = i / n
            guindant = A + (H - A) * u
            chute = B + (H - B) * u
            rond = 0.28 * math.sin(math.pi * u) * (B - A).length / 3 if lattes else -0.10 * math.sin(math.pi * u)
            largeur = chute - guindant
            for j in range(k + 1):
                v = j / k
                p = guindant + largeur * v * (1 + rond / max(largeur.length, 0.25))
                profil = 4 * v * (1 - v) * (1.25 - 0.5 * v)
                p.x += sens * creux * largeur.length * profil * (0.55 + 0.45 * math.sin(math.pi * min(1, u + 0.25)))
                p.x += sens * 0.10 * u * largeur.length * v * 3
                verts.append(tuple(p))
        faces = [(i * (k + 1) + j, i * (k + 1) + j + 1, (i + 1) * (k + 1) + j + 1, (i + 1) * (k + 1) + j) for i in range(n) for j in range(k)]
        bleues = [q for i, q in enumerate(faces) if i // k in rayures]
        objet(nom, verts, [q for q in faces if q not in bleues], toile, lisse=80, epaisseur=0.012)
        if bleues:
            objet(nom + "_rayures", verts, bleues, bleu, lisse=80, epaisseur=0.012)
        for u in range(3, n - 1, 4):
            tube("couture", [tuple(Vector3(verts[u * (k + 1) + j]) + Vector3((sens * 0.008, 0, 0))) for j in range(k + 1)], 0.009, couture, 4)

    voile("grand_voile", (0, mat_y - 0.09, 1.74), (0.42, -2.42, 1.74), (0, mat_y - 0.07, 9.85), 0.11, 1, True, (14, 15, 17))
    voile("foc", (0, 3.72, 1.15), (0.55, 0.75, 1.30), (0, 0.9, 8.6), 0.13, 1, False)
    # Quille, bulbe, safran, barre franche.
    aile = lambda z, c, e, y: [(e * math.sin(math.pi * u ** 0.7) * sg, y + c * (0.5 - u), z)
                              for sg, us in ((1, [k / 10 for k in range(11)]), (-1, [1 - k / 10 for k in range(1, 10)])) for u in us]
    tranches("quille", [aile(-0.55, 1.25, 0.09, 0.0), aile(-1.65, 0.95, 0.07, 0.0)], matiere("dessous", (0, 0, 0)), boucle=True, lisse=60)
    tour("bulbe", [(0, 0.85), (0.08, 0.72), (0.15, 0.4), (0.165, 0.0), (0.13, -0.4), (0.05, -0.75), (0, -0.85)], matiere("dessous", (0, 0, 0)), "Y", (0, 0, -1.75), 20)
    tranches("safran", [aile(0.2, 0.42, 0.035, -3.72), aile(-1.25, 0.32, 0.025, -3.72)], m["blanc"], boucle=True, lisse=60)
    tube("barre", [(0, -3.72, 0.72), (0.06, -2.6, 0.86)], [0.03, 0.022], m["teck"], 10)
    tube("meche", [(0, -3.72, 0.1), (0, -3.72, 0.76)], 0.03, m["inox"], 10)
    # Filières, balcons, winchs, feux.
    for c in (-1, 1):
        ligne = [(c * (interp(table, y)[3] - 0.04), y, interp(table, y)[4]) for y in (-3.8, -2.6, -1.3, 0.0, 1.3, 2.5, 3.5)]
        for h in (0.32, 0.6):
            tube("filiere", [(x, y, z + h) for x, y, z in ligne], 0.005, fil, 5)
        for x, y, z in ligne:
            tube("chandelier", [(x, y, z), (x, y, z + 0.62)], 0.011, fil, 6)
        tour("winch", [(0.075, 0), (0.055, 0.05), (0.06, 0.12), (0, 0.13)], fil, "Z", (c * 0.95, -1.4, 0.62), 16)
        tube("tangon_balcon", [(c * 0.38, 3.5, 1.42), (0, 3.98, 1.46)], 0.013, fil, 8)
        boite("feu", (c * 0.10, 3.9, 1.36), (0.05, 0.06, 0.06), m["feu_v" if c > 0 else "feu_r"], 0.01)
    boite("feu_poupe", (0.3, -3.98, 0.66), (0.06, 0.05, 0.05), m["feu_b"], 0.01)
    tour("feu_mat", [(0, 0.08), (0.035, 0.06), (0.035, 0), (0, 0)], m["feu_b"], "Z", (0, mat_y, tete), 12)
    f.exporter(SORTIE / "alize.glb")


def Vector3(p):
    from mathutils import Vector
    return Vector(p)


def nautile():
    f.vider()
    m = commun()
    jaune = matiere("jaune_nautile", (0.86, 0.42, 0.012), 0.22)
    sombre = matiere("gris_fonte", (0.09, 0.10, 0.115), 0.5, 0.3)
    interieur = matiere("interieur", (0.30, 0.34, 0.36), 0.7)
    ecran = matiere("ecran", (0.05, 0.85, 0.65), 0.3, 0, 1, 2.5)
    bulle = matiere("bulle", (0.55, 0.75, 0.80), 0.02, 0.0, 0.16)
    R = 1.1
    # Corps : la bulle fait l'avant, de y = 2,2 à 3,3.
    tour("corps", [(0.0, -3.45), (0.22, -3.42), (0.42, -3.1), (0.70, -2.5), (0.95, -1.7), (1.07, -0.8), (R, 0.2), (R, 1.6), (1.07, 2.12), (1.02, 2.2)], jaune, "Y", cotes=48, lisse=25)
    tour("collerette", [(1.0, 2.12), (1.12, 2.12), (1.135, 2.17), (1.135, 2.27), (1.12, 2.32), (0.99, 2.32)], m["inox"], "Y", cotes=48)
    for k in range(20):
        a = 2 * math.pi * k / 20
        tour("boulon", [(0, 0.03), (0.02, 0.03), (0.024, 0)], m["inox"], "Y", (1.065 * math.cos(a), 2.32, 1.065 * math.sin(a)), 6)
    tour("dome", [(0.99, 2.30)] + [(0.99 * math.cos(a), 2.30 + 0.98 * math.sin(a)) for a in [math.pi / 2 * k / 12 for k in range(1, 13)]], bulle, "Y", cotes=48, lisse=80)
    for y in (-1.6, -0.6, 0.6, 1.7):
        r = interp([(-3.1, 0.42), (-1.7, 0.95), (-0.8, 1.07), (0.2, R), (1.6, R), (2.2, 1.02)], y)[0]
        tour("cerclage", [(r - 0.02, y - 0.035), (r + 0.02, y - 0.03), (r + 0.02, y + 0.03), (r - 0.02, y + 0.035)], sombre, "Y", cotes=48)
    # Poste de pilotage vu à travers la bulle.
    tour("cloison", [(0, 1.15), (0.98, 1.15)], interieur, "Y", cotes=32)
    boite("sol", (0, 1.85, -0.62), (1.5, 1.4, 0.05), sombre)
    for x in (-0.36, 0.36):
        boite("assise", (x, 1.75, -0.33), (0.46, 0.46, 0.12), m["cuir"], 0.04, pas=3)
        boite("dossier", (x, 1.48, 0.02), (0.46, 0.12, 0.66), m["cuir"], 0.04, (8, 0, 0), 3)
    boite("pupitre", (0, 2.42, -0.36), (1.3, 0.34, 0.18), sombre, 0.04, (25, 0, 0))
    for x in (-0.42, 0.0, 0.42):
        boite("ecran", (x, 2.36, -0.25), (0.32, 0.2, 0.012), ecran, 0.0, (25, 0, 0))
    for x in (-0.3, 0.3):
        tube("manche", [(x, 2.2, -0.42), (x, 2.12, -0.12)], [0.014, 0.024], m["noir"], 8)
    # Kiosque, panneau, périscope, antenne.
    kiosque = [(0.98, 0.42, 0.90), (1.30, 0.40, 0.82), (1.75, 0.36, 0.72), (1.92, 0.34, 0.66), (1.95, 0.30, 0.6)]
    tranches("kiosque", [[(w * math.copysign(abs(math.cos(t)) ** 0.8, math.cos(t)), 0.6 + l * math.sin(t) * (1.0 if math.sin(t) > 0 else 1.15), z)
                          for t in [2 * math.pi * k / 32 for k in range(32)]] for z, w, l in kiosque], jaune, boucle=True, lisse=30)
    tour("panneau", [(0.27, 0), (0.27, 0.07), (0.22, 0.10), (0, 0.11)], sombre, "Z", (0, 0.45, 1.94), 24)
    volant = [(0.13 * math.cos(a), 0.45 + 0.13 * math.sin(a), 2.10) for a in [2 * math.pi * k / 16 for k in range(16)]]
    tube("volant_panneau", volant, 0.012, m["inox"], 6, ferme=True)
    tube("periscope", [(0.12, 0.98, 1.85), (0.12, 0.98, 2.62), (0.12, 1.10, 2.66)], 0.035, m["inox"], 10)
    tube("antenne", [(-0.14, 0.05, 1.85), (-0.14, 0.05, 2.75)], [0.012, 0.005], m["noir"], 6)
    for c in (-1, 1):
        boite("barre_kiosque", (c * 0.72, 0.6, 1.5), (0.7, 0.42, 0.05), jaune, 0.02)
        # Hublots de côté.
        for y in (-0.9, 0.0, 0.9):
            r = interp([(-1.7, 0.95), (-0.8, 1.07), (0.2, R), (1.6, R)], y)[0]
            tour("hublot", [(0.0, c * 0.03), (0.15, c * 0.03)], matiere("vitre_hublot", (0.9, 0.75, 0.45), 0.1, 0, 1, 1.2), "X", (c * (r * 0.985), y, 0.18), 24)
            tour("bague", [(0.15, -c * 0.04), (0.15, c * 0.05), (0.20, c * 0.05), (0.21, -c * 0.04)], m["inox"], "X", (c * (r * 0.985), y, 0.18), 24)
        # Ballasts en nacelles, patins, projecteurs.
        tour("ballast", [(0, 1.95), (0.14, 1.88), (0.24, 1.6), (0.26, 1.0), (0.26, -1.2), (0.20, -1.7), (0, -1.9)], jaune, "Y", (c * 1.12, 0, -0.62), 24, 30)
        for y in (-1.0, 0.0, 1.0):
            tour("sangle", [(0.262, y - 0.04), (0.275, y - 0.035), (0.275, y + 0.035), (0.262, y + 0.04)], sombre, "Y", (c * 1.12, 0, -0.62), 24)
        tube("patin", [(c * 0.75, 1.95, -1.10), (c * 0.75, 1.6, -1.32), (c * 0.75, -1.5, -1.32), (c * 0.75, -1.8, -1.15)], 0.05, sombre, 10)
        for y in (-1.1, 1.1):
            tube("jambe", [(c * 0.75, y, -1.32), (c * 0.62, y, -0.85)], 0.04, sombre, 8)
        tour("projecteur", [(0.05, -0.16), (0.11, 0.0), (0.12, 0.03)], sombre, "Y", (c * 0.75, 2.45, 0.98), 20)
        tour("lampe", [(0, 0.02), (0.105, 0.02)], m["feu_b"], "Y", (c * 0.75, 2.45, 0.98), 20)
        tube("bras_projecteur", [(c * 0.75, 2.38, 0.98), (c * 0.62, 1.95, 0.80)], 0.03, sombre, 8)
        # Barres de plongée avant.
        boite("barre_avant", (c * 1.5, 2.3 - 0.3, 0.0), (0.8, 0.5, 0.06), sombre, 0.025)
        boite("barre_arriere", (c * 0.85, -3.0, 0.0), (1.1, 0.55, 0.07), jaune, 0.03)
    for z in (0.75, -0.75):
        boite("derive", (0, -3.0, z), (0.07, 0.6, 0.95), jaune, 0.03)
    # Hélice carénée.
    tour("tuyere", [(0.66, -3.98), (0.72, -3.7), (0.74, -3.5), (0.70, -3.46), (0.67, -3.6), (0.64, -3.98)], sombre, "Y", cotes=40)
    f.helice((0, -3.72, 0), 0.62, matiere("bronze", (0.62, 0.36, 0.12), 0.25, 1.0), 5, 0.13)
    # Pince et panier à coffres, sous la bulle.
    for c in (-1, 1):
        tube("doigt", [(c * 0.10, 2.7, -1.12), (c * 0.24, 3.05, -1.05), (c * 0.20, 3.38, -1.18), (c * 0.06, 3.5, -1.30)], [0.04, 0.035, 0.03, 0.015], m["inox"], 8)
    tube("bras", [(0, 1.7, -1.05), (0, 2.3, -1.22), (0, 2.75, -1.12)], 0.06, sombre, 10)
    f.exporter(SORTIE / "nautile.glb")


if __name__ == "__main__":
    SORTIE.mkdir(exist_ok=True)
    noms = sys.argv[1:] or ["mistral", "alize", "nautile"]
    for nom in noms:
        {"mistral": mistral, "alize": alize, "nautile": nautile}[nom]()
