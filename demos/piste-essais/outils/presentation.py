"""Film de présentation du break : images calculées une à une, donc fluides sur toute machine.

Usage : python presentation.py CLIENT DOSSIER
Écrit DOSSIER/images.zip (plan_numéro.png, 30 images par seconde). Réglages : voir plateau.py.
"""
import math, sys

from plateau import Plateau, glisse, tourne

with Plateau(sys.argv[1], sys.argv[2]) as p:
    p.outil("press_action", actions=["feux"], ticks=2)
    arret = {"place": p.depart["position"], "lacet": math.radians(p.depart["heading_deg"])}
    cercle = {"place": [92, .5, 40]}  # en mouvement, sur le goudron du cercle de dérapage
    p.plan("a_avant", 4.0, tourne(4.3, .55, 62, 12, [0, .0, -.2]), **arret)
    p.plan("b_phare", 2.5, glisse([1.5, .40, -3.0], [.8, .34, -3.1], [.62, .18, -2.0], [.2, .15, -2.1]), **arret)
    p.plan("c_flanc", 3.5, glisse([2.6, .75, -2.2], [2.6, .60, 2.0], [.9, .10, -1.0], [.9, .10, 1.1]), **arret)
    p.plan("d_roue", 2.5, glisse([1.8, .02, -1.9], [1.6, .05, -1.3], [.8, -.12, -1.35], [.8, -.12, -1.35]), 45, **cercle)
    p.plan("e_volant", 3.0, glisse([-.38, .70, .42], [-.10, .66, .30], [-.36, .16, -.7], [.10, .10, -.7]), plus=1.1, **arret)
    p.plan("f_siege", 2.5, glisse([.42, .66, -.20], [.16, .60, -.12], [-.42, .16, .50], [-.44, .06, .42]), plus=1.1, **arret)
    p.plan("g_arriere", 3.5, tourne(4.3, .70, 215, 160, [0, .05, .3]), **arret)
    p.plan("h_route", 2.8, tourne(4.9, .50, 40, 75, [0, .05, -.2]), 60, **cercle)
