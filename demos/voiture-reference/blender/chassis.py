"""Ce que montre la caisse transparente : châssis, moteur en long, boîte, arbre, pont et ressorts.

Des volumes fixes et des ressorts qui suivent leur roue, pour voir la suspension travailler. Pistons,
pignons et satellites sont l'affaire de la phase 183.
"""

import math

from maille import boite, balayer, deplacer, lisse, repere, rond, tour, tube
from mathutils import Vector
from matieres import matiere

ROUGE, NOIR, ALU, FONTE = "culasse_rouge", "chassis_noir", "alu_moteur", "fonte_moteur"


def matieres(m):
    m[ROUGE] = matiere("culasse_rouge", (.55, .018, .012), .35, .1, coat=1)
    m[NOIR] = matiere("chassis_noir", (.018, .018, .020), .45, .1)
    m[ALU] = matiere("alu_moteur", (.46, .46, .47), .42, .9)
    m[FONTE] = matiere("fonte_moteur", (.20, .20, .205), .55, .8)


def cylindre(p, q, r, r1=None, sides=24):
    p, q = Vector(p), Vector(q)
    long, r1 = (q - p).length, r if r1 is None else r1
    x = (1, 0, 0) if abs((q - p).normalized().x) < .9 else (0, 1, 0)
    return deplacer(tour([(0, 0), (r, 0), (r1, long), (0, long)], sides), repere(p, q - p, x))


def ressort(top, low, r, fil, tours):
    top, low = Vector(top), Vector(low)
    m = repere(top, low - top, (1, 0, 0))
    long, n = (low - top).length, int(tours * 14)
    path = [m @ Vector((r * math.cos(2 * math.pi * tours * k / n), r * math.sin(2 * math.pi * tours * k / n), long * k / n)) for k in range(n + 1)]
    return tube(path, fil, 8, up=(low - top).normalized())


def chassis(a, s):
    part, base, half, wheel = "chassis.frame", s["wheelbase"] / 2, s["track"] / 2, s["wheel"]
    # Longerons et traverses.
    rail = [(.40, 1.80, .36), (.40, 1.45, .32), (.46, .75, .22), (.46, -.75, .22), (.42, -1.10, .36), (.42, -1.72, .40)]
    a.ajouter(part, balayer(lisse([Vector(p) for p in rail], 6), rond(.030, .034, 12, 4)), NOIR, miroir=True)
    for y, z, x in ((1.76, .36, .42), (1.02, .215, .44), (.10, .22, .46), (-.78, .22, .46), (-1.66, .40, .42)):
        a.ajouter(part, boite((0, y, z), (2 * x, .055, .055), .012), NOIR)
    # Moteur en long, incliné comme sur une propulsion : bloc, culasse, collecteurs, accessoires.
    part = "chassis.engine"
    a.ajouter(part, boite((0, 1.17, .50), (.30, .50, .27), .02), FONTE)
    a.ajouter(part, boite((0, 1.17, .315), (.24, .46, .11), .03), ALU)
    a.ajouter(part, boite((0, 1.17, .685), (.27, .50, .10), .012), ALU)
    a.ajouter(part, boite((0, 1.17, .755), (.24, .49, .055), .02), ROUGE)
    for k in range(4):
        y = 1.355 - .123 * k
        a.ajouter(part, cylindre((0, y, .78), (0, y, .80), .024, .020), NOIR)
        path = [Vector(p) for p in ((.13, y, .665), (.22, y, .66), (.25, y - .02, .56), (.23, .94, .40))]
        a.ajouter(part, tube(lisse(path, 6), .019, 12), FONTE)
        path = [Vector(p) for p in ((-.13, y, .69), (-.21, y, .71), (-.27, y, .66))]
        a.ajouter(part, tube(lisse(path, 5), .021, 12), ALU)
    a.ajouter(part, cylindre((-.28, 1.42, .64), (-.28, .93, .64), .045), ALU)
    for x, z, r in ((0, .40, .075), (-.17, .60, .050), (.17, .50, .055)):
        a.ajouter(part, cylindre((x, 1.425, z), (x, 1.455, z), r), NOIR)
    # Boîte, arbre et pont.
    part = "chassis.gearbox"
    a.ajouter(part, cylindre((0, .92, .43), (0, .80, .43), .165, .125), ALU)
    a.ajouter(part, boite((0, .58, .42), (.20, .44, .21), .035), ALU)
    for k in range(5):
        a.ajouter(part, boite((0, .74 - .08 * k, .42), (.215, .014, .225), .006), ALU)
    a.ajouter(part, cylindre((0, .36, .41), (0, .24, .40), .070, .045), ALU)
    a.ajouter("chassis.propshaft", cylindre((0, .25, .40), (0, -1.14, .345), .032), FONTE)
    for y, z in ((.20, .398), (-1.10, .347)):
        a.ajouter("chassis.propshaft", cylindre((0, y, z), (0, y - .05, z), .045), NOIR)
    a.ajouter(part := "chassis.axle", cylindre((0, -1.13, .345), (0, -1.21, .34), .055, .105), FONTE)
    a.ajouter(part, deplacer(tour([(.125 * math.sin(k * math.pi / 12), -.105 * math.cos(k * math.pi / 12)) for k in range(13)], 28), repere((0, -base, .335), (1, 0, 0), (0, 1, 0))), FONTE)
    a.ajouter(part, cylindre((.09, -base, .335), (half - .10, -base, wheel), .020), FONTE, miroir=True)
    # Échappement, du collecteur au silencieux.
    part = "chassis.exhaust"
    path = [Vector(p) for p in ((.23, .94, .40), (.22, .60, .24), (.20, .10, .20), (.20, -.80, .20), (.24, -1.10, .28), (.30, -1.36, .30), (.38, -1.90, .29))]
    a.ajouter(part, tube(lisse(path, 7), .024, 14), ALU)
    for y0, y1, x, z, r in ((.46, .20, .21, .21, .055), (-.25, -.62, .20, .20, .060)):
        a.ajouter(part, cylindre((x, y0, z), (x, y1, z), r), ALU)
    a.ajouter(part, boite((.34, -1.70, .30), (.28, .30, .13), .05), ALU)
    # Trains : bras, combinés et ressorts, un objet par pièce qui suit sa roue.
    for key, sign in (("r", 1), ("l", -1)):
        for axle, y in (("f", base), ("r", -base)):
            name = axle + key
            top, low = Vector((sign * .47, y - .02, .70)), Vector((sign * .58, y, .34))
            e = (low - top).normalized()
            for part in (f"chassis.strut_{name}", f"chassis.damper_{name}", f"chassis.spring_{name}"):
                a.poser(part, matrix=repere(top, e, (1, 0, 0)))
            a.ajouter(f"chassis.strut_{name}", cylindre(top, top + e * .25, .010), ALU)
            a.ajouter(f"chassis.strut_{name}", cylindre(top - e * .01, top + e * .008, .062), NOIR)
            a.ajouter(f"chassis.damper_{name}", cylindre(top + e * .17, low, .024), NOIR)
            a.ajouter(f"chassis.damper_{name}", cylindre(top + e * .235, top + e * .245, .062), NOIR)
            a.ajouter(f"chassis.spring_{name}", ressort(top + e * .010, top + e * .235, .054, .0070, 5), ROUGE)
            inner, outer = Vector((sign * .30, y, .25)), Vector((sign * .63, y, .23))
            part = f"chassis.arm_{name}"
            a.poser(part, matrix=repere(inner, outer - inner, (0, 1, 0)))
            for dy in (-.12, .12):
                a.ajouter(part, tube([inner + Vector((0, dy, 0)), outer], .016, 10), NOIR)
