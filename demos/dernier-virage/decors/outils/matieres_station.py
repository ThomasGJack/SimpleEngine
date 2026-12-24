"""Matières de la station « LE COL » : ardoises, sous-face d'auvent, tôle laquée, affiches, salissures.

`affiches` est une planche de 4 × 4 affiches et autocollants inventés (aucune marque) ; `AFFICHES`
donne la case de chacune (colonne, rang depuis le bas). Lettres : police Inter livrée avec Blender (libre).
"""
import math
import pathlib

import numpy as np
from matieres import bruit, flou, grille, lisse, matiere, melange


@matiere("ardoises_col", 3.2, taille=1024)
def _ardoises_col(n, r):
    """Toit posé à pureau droit : 16 rangs de 20 cm, ardoises de largeurs inégales ; v monte vers le faîte."""
    u, v = grille(n)
    rangs = 16
    rang = np.minimum((v * rangs).astype(int), rangs - 1)
    dv = v * rangs - rang
    numero, du = np.zeros((n, n), int), np.zeros((n, n))
    for k in range(rangs):      # joints décalés d'environ une demi-ardoise d'un rang à l'autre
        l = r.uniform(0.75, 1.25, 16)
        x = np.r_[0, np.cumsum(l / l.sum())]
        q = (u[0] + 0.5 / 16 * (k % 2) + 0.011 * k) % 1
        i = np.clip(np.searchsorted(x, q, side="right") - 1, 0, 15)
        ici = rang[:, 0] == k
        numero[ici] = k * 16 + i
        du[ici] = np.minimum(q - x[i], x[i + 1] - q) * 3.2      # mètres jusqu'au joint
    ton, chaud = r.random(256)[numero], r.random(256)[numero]
    fin, large = bruit(n, r, 30, None, 0.6), bruit(n, r, 1, 10, 1.0)
    c = melange((0.27, 0.285, 0.31), (0.44, 0.45, 0.465), np.clip(0.75 * ton + 0.4 * (fin - 0.3), 0, 1))
    c = melange(c, (0.42, 0.395, 0.37), 0.4 * (chaud > 0.88))
    c = melange(c, (0.42, 0.45, 0.30), 0.28 * lisse(0.60, 0.74, 0.6 * large + 0.45 * fin))
    ombre = lisse(0.0, 0.16, 1 - dv)        # le rang du dessus porte son ombre en haut de l'ardoise
    joint = lisse(0.0015, 0.006, du)
    c = c * ((0.50 + 0.50 * ombre) * (0.62 + 0.38 * joint) * (0.90 + 0.14 * large))[..., None]
    h = (1 - dv) * 0.010 * joint + ton * 0.002 + fin * 0.0012
    return c, h, 0.60 + 0.16 * fin + 0.06 * ton


@matiere("sous_face", 2.5, taille=512)
def _sous_face(n, r):
    """Plafond d'auvent : cassettes laquées de 1,25 × 0,625 m, joint creux de 1,2 cm, rien qui se répète."""
    u, v = grille(n)
    x, y = (u * 2 % 1) * 1.25, (v * 4 % 1) * 0.625
    bord = np.minimum(np.minimum(x, 1.25 - x), np.minimum(y, 0.625 - y))
    plat = lisse(0.006, 0.012, bord)
    ton = r.random((4, 2))[np.minimum((v * 4).astype(int), 3), np.minimum((u * 2).astype(int), 1)]
    c = np.array([0.86, 0.86, 0.86]) * (0.975 + 0.025 * ton)[..., None]
    c = c * (0.94 + 0.06 * lisse(0.0, 0.06, bord))[..., None]
    c = melange((0.17, 0.175, 0.18), c, plat)
    return c, plat * 0.004, 0.42 + 0.02 * ton


@matiere("laque", 2.0, taille=256)
def _laque(n, r):
    """Tôle laquée propre, à teinter : coulures verticales et poussière à peine visibles."""
    large, coul = bruit(n, r, 1, 6, 1.0), bruit(n, r, 3, 60, 0.9, (0.6, 9.0))
    c = np.array([1.0, 1.0, 1.0]) * (0.90 + 0.05 * large + 0.05 * coul)[..., None]
    return c, 0 * large, 0.36 + 0.08 * coul


@matiere("salissures", 1.0, taille=512)
def _salissures(n, r):
    """Transparence fondue. Moitié gauche : coulures qui tombent du haut ; moitié droite : pied de mur éclaboussé."""
    u, v = grille(n)
    a = np.zeros((n, n))
    y = 1 - v
    for _ in range(26):
        x, l, e = r.uniform(0.04, 0.44), r.uniform(0.25, 0.95), r.uniform(0.004, 0.016)
        d = np.abs(u - x - 0.004 * np.sin(y * 9 + x * 40))
        a = np.maximum(a, r.uniform(0.25, 0.75) * np.exp(-(d / e) ** 2) * lisse(l, l * 0.15, y))
    voile, fin = bruit(n, r, 2, 24, 1.0), bruit(n, r, 20, None, 0.5)
    gauche = lisse(0.0, 0.05, u) * lisse(0.49, 0.44, u) * lisse(1.0, 0.92, y) * lisse(0.0, 0.10, y)
    a = (a + 0.35 * voile * lisse(0.35, 0.0, y)) * gauche
    x = u - 0.5
    pied = lisse(0.8, 0.0, v + 0.5 * (voile - 0.5)) * (0.40 + 0.3 * voile + 0.15 * fin) * lisse(0.0, 0.06, x) * lisse(0.5, 0.44, x)
    a = np.where(u < 0.5, a, pied)
    rouille = lisse(0.45, 0.7, voile) * (u < 0.5)
    c = melange((0.13, 0.12, 0.105), (0.25, 0.165, 0.11), 0.7 * rouille)
    c = np.where((u < 0.5)[..., None], c, np.array([0.20, 0.175, 0.14]))
    return c, 0 * u, 0.92 + 0 * u, np.clip(a, 0, 0.8)


AFFICHES = {"cafe": (0, 3), "fromage": (1, 3), "carte": (2, 3), "pain": (3, 3),
            "horaires": (0, 2), "tarte": (1, 2), "chaines": (2, 2), "boissons": (3, 2),
            "consignes": (0, 1), "recharge": (1, 1), "menu": (2, 1), "calendrier": (3, 1),
            "tirez": (0, 0), "cartes": (1, 0), "camera": (2, 0), "chien": (3, 0)}


def _police(corps, gras=700):
    from PIL import ImageFont
    import bpy
    f = ImageFont.truetype(str(next(pathlib.Path(bpy.utils.resource_path("LOCAL")).rglob("Inter.woff2"))), corps)
    try:
        f.set_variation_by_axes([gras] if len(f.get_variation_axes()) == 1 else [14, gras])
    except Exception:       # police sans graisse variable : le trait l'épaissit (`stroke_width`)
        f.epaisseur = max(1, corps // 26) if gras >= 600 else 0
    return f


@matiere("affiches", 1.0, taille=1536)
def _affiches(n, r):
    from PIL import Image, ImageDraw
    k = 512
    planche = Image.new("RGB", (4 * k, 4 * k), (240, 238, 230))
    vert, creme, rouge, jaune, bleu, noir, blanc = (22, 74, 52), (244, 233, 208), (178, 44, 34), (242, 178, 38), (28, 72, 132), (30, 30, 32), (250, 249, 244)

    def ecrit(d, x, y, t, corps, coul, gras=750, ancre="mm"):
        f = _police(corps, gras)
        d.multiline_text((x, y), t, font=f, fill=coul, anchor=ancre, align="center" if ancre[0] == "m" else "left",
                         stroke_width=getattr(f, "epaisseur", 0), stroke_fill=coul, spacing=corps * 0.25)

    def monts(d, y, h, couleurs):
        for i, c in enumerate(couleurs):
            pts = [(0, k)] + [(x, y + i * h * 0.55 + h * (0.5 - 0.5 * math.sin(x * (0.012 + 0.004 * i) + 2.1 * i) - 0.28 * abs(math.sin(x * 0.027 + i))))
                              for x in range(0, k + 1, 16)] + [(k, k)]
            d.polygon(pts, fill=c)

    def case(nom, fond):
        im = Image.new("RGB", (k, k), fond)
        return im, ImageDraw.Draw(im)

    def pose(nom, im):
        i, j = AFFICHES[nom]
        planche.paste(im, (i * k, (3 - j) * k))

    im, d = case("cafe", (92, 46, 26))
    d.ellipse((96, 150, 416, 470), fill=(120, 64, 36))
    d.rounded_rectangle((160, 250, 330, 390), 34, fill=creme)
    d.arc((300, 270, 390, 360), -90, 90, fill=creme, width=20)
    d.ellipse((170, 238, 320, 272), fill=(52, 26, 14))
    d.rounded_rectangle((130, 398, 370, 416), 9, fill=creme)
    for x in (205, 245, 285):
        d.line([(x + 9 * math.sin(t / 7), 222 - t) for t in range(0, 70, 4)], fill=(222, 200, 176), width=7)
    ecrit(d, 256, 74, "CAFÉ CHAUD", 68, creme)
    ecrit(d, 256, 468, "1,60 €", 64, jaune)
    pose("cafe", im)
    im, d = case("fromage", (238, 196, 84))
    d.pieslice((70, 170, 470, 470), 150, 215, fill=(250, 226, 140), outline=(170, 110, 30), width=8)
    d.polygon([(90, 330), (420, 250), (420, 350), (90, 430)], fill=(252, 232, 156))
    d.polygon([(90, 330), (420, 250), (330, 210)], fill=(214, 150, 52))
    for x, y, q in ((170, 372, 18), (250, 340, 26), (340, 325, 16), (300, 372, 11), (380, 290, 13)):
        d.ellipse((x - q, y - q, x + q, y + q), fill=(226, 184, 84))
    ecrit(d, 256, 70, "TOMME", 92, (96, 50, 16))
    ecrit(d, 256, 142, "de la vallée", 46, (96, 50, 16), 500)
    ecrit(d, 256, 466, "18 € le kilo", 48, rouge)
    pose("fromage", im)
    im, d = case("carte", (168, 208, 226))
    monts(d, 170, 120, [(206, 220, 228), (120, 152, 150), (70, 112, 84), (40, 78, 58)])
    d.ellipse((370, 110, 440, 180), fill=(252, 236, 180))
    d.line([(60, 500), (150, 450), (330, 440), (390, 400), (260, 380), (190, 350), (290, 325)], fill=creme, width=12, joint="curve")
    ecrit(d, 256, 60, "LE COL", 88, vert)
    ecrit(d, 256, 122, "1 874 mètres", 40, vert, 550)
    pose("carte", im)
    im, d = case("pain", creme)
    for q in range(3):
        y = 235 + q * 62
        d.rounded_rectangle((60 + q * 14, y, 440 + q * 14, y + 54), 27, fill=(196, 122, 52), outline=(140, 78, 28), width=5)
        for x in range(110 + q * 14, 420, 62):
            d.line((x, y + 42, x + 34, y + 12), fill=(244, 206, 146), width=9)
    ecrit(d, 256, 72, "PAIN FRAIS", 72, rouge)
    ecrit(d, 256, 140, "tous les matins", 44, noir, 500)
    ecrit(d, 256, 466, "cuit au feu de bois", 38, noir, 500)
    pose("pain", im)
    im, d = case("horaires", blanc)
    d.rectangle((0, 0, k, 104), fill=vert)
    ecrit(d, 256, 54, "HORAIRES", 72, blanc)
    for i, (j, h) in enumerate((("Lun. – Ven.", "6 h – 21 h"), ("Samedi", "7 h – 22 h"), ("Dimanche", "8 h – 20 h"))):
        ecrit(d, 28, 168 + 78 * i, j, 36, noir, 550, "lm")
        ecrit(d, 484, 168 + 78 * i, h, 36, noir, 750, "rm")
        d.line((28, 208 + 78 * i, 484, 208 + 78 * i), fill=(190, 190, 184), width=3)
    d.rounded_rectangle((28, 398, 484, 484), 14, fill=jaune)
    ecrit(d, 256, 441, "POMPES 24 h / 24", 44, noir)
    pose("horaires", im)
    im, d = case("tarte", (196, 60, 72))
    d.pieslice((90, 190, 422, 522), 200, 340, fill=(246, 214, 150))
    d.polygon([(116, 300), (396, 300), (256, 440)], fill=(70, 38, 86))
    for a in range(44):
        x, y = 256 + (a * 53 % 250 - 125) * 0.95, 308 + (a * 37 % 100)
        if abs(x - 256) < (440 - y) * 0.95:
            d.ellipse((x - 14, y - 14, x + 14, y + 14), fill=(88, 56, 116) if a % 3 else (128, 92, 156))
    ecrit(d, 256, 70, "TARTE", 96, blanc)
    ecrit(d, 256, 146, "aux myrtilles", 52, creme, 550)
    ecrit(d, 256, 472, "3,20 €", 60, blanc)
    pose("tarte", im)
    im, d = case("chaines", bleu)
    d.polygon([(256, 120), (420, 404), (92, 404)], fill=blanc, outline=rouge)
    d.line([(256, 120), (420, 404), (92, 404), (256, 120), (420, 404)], fill=rouge, width=26, joint="curve")
    ecrit(d, 256, 320, "*", 190, bleu)
    ecrit(d, 256, 60, "HIVER", 84, blanc)
    ecrit(d, 256, 458, "Chaînes en location", 42, blanc, 600)
    pose("chaines", im)
    im, d = case("boissons", (20, 108, 142))
    for q in range(60):
        x, y, a = r.uniform(0, k), r.uniform(0, k), r.uniform(3, 12)
        d.ellipse((x - a, y - a, x + a, y + a), outline=(120, 200, 222), width=3)
    for x, c in ((130, (232, 120, 36)), (256, (228, 60, 56)), (382, (140, 190, 60))):
        d.rounded_rectangle((x - 42, 210, x + 42, 420), 18, fill=c)
        d.polygon([(x - 42, 214), (x + 42, 214), (x + 18, 160), (x - 18, 160)], fill=c)
        d.rectangle((x - 18, 140, x + 18, 164), fill=blanc)
        d.rectangle((x - 42, 270, x + 42, 350), fill=creme)
    ecrit(d, 256, 72, "FRAIS !", 104, blanc)
    ecrit(d, 256, 466, "2 achetées = 1 offerte", 40, jaune)
    pose("boissons", im)
    im, d = case("consignes", blanc)
    for i, (t, dessin) in enumerate((("Moteur arrêté", "moteur"), ("Ne pas fumer", "feu"), ("Pas de téléphone", "tel"))):
        y = 92 + i * 164
        d.ellipse((24, y - 68, 160, y + 68), fill=blanc, outline=rouge, width=15)
        if dessin == "moteur":
            d.rectangle((62, y - 22, 122, y + 26), fill=noir)
            d.rectangle((76, y - 36, 108, y - 20), fill=noir)
        elif dessin == "feu":
            d.rectangle((52, y - 7, 122, y + 9), fill=noir)
            d.rectangle((124, y - 7, 134, y + 9), fill=rouge)
        else:
            d.rounded_rectangle((70, y - 40, 114, y + 40), 8, fill=noir)
        d.line((46, y - 46, 138, y + 46), fill=rouge, width=15)
        ecrit(d, 182, y, t.replace(" de ", " de\n").replace("Ne pas ", "Ne pas\n").replace("Moteur ", "Moteur\n"), 46, noir, 700, "lm")
    pose("consignes", im)
    im, d = case("recharge", (18, 96, 164))
    d.polygon([(290, 40), (150, 280), (244, 280), (212, 440), (366, 208), (268, 208)], fill=blanc)
    ecrit(d, 256, 474, "RECHARGE", 62, blanc)
    pose("recharge", im)
    im, d = case("menu", (34, 40, 38))
    d.rectangle((10, 10, 501, 501), outline=(176, 120, 62), width=10)
    ecrit(d, 256, 66, "À EMPORTER", 58, jaune)
    for i, (a, b) in enumerate((("Café", "1,60"), ("Chocolat", "2,40"), ("Croque", "4,50"), ("Soupe", "3,80"), ("Tarte", "3,20"), ("Sandwich", "5,00"))):
        ecrit(d, 40, 146 + 62 * i, a, 42, blanc, 550, "lm")
        ecrit(d, 472, 146 + 62 * i, b, 42, blanc, 650, "rm")
    pose("menu", im)
    im, d = case("calendrier", blanc)
    monts(d, 40, 70, [(150, 190, 214), (90, 134, 120), (48, 88, 66)])
    d.rectangle((0, 236, k, k), fill=blanc)
    ecrit(d, 256, 270, "JUILLET", 48, rouge)
    for q in range(31):
        ecrit(d, 52 + 68 * ((q + 2) % 7), 322 + 38 * ((q + 2) // 7), str(q + 1), 26, rouge if (q + 2) % 7 == 6 else noir, 550)
    pose("calendrier", im)
    im, d = case("tirez", (22, 74, 52))
    ecrit(d, 256, 180, "BIENVENUE", 76, blanc)
    d.line((60, 256, 452, 256), fill=jaune, width=8)
    ecrit(d, 256, 340, "entrez,\nc'est ouvert", 58, creme, 550)
    pose("tirez", im)
    im, d = case("cartes", blanc)
    d.rounded_rectangle((56, 110, 456, 360), 30, fill=bleu)
    d.rectangle((56, 160, 456, 212), fill=noir)
    d.rounded_rectangle((96, 250, 176, 310), 8, fill=jaune)
    ecrit(d, 256, 54, "CARTES", 72, noir)
    ecrit(d, 256, 440, "acceptées dès 1 €", 48, noir, 600)
    pose("cartes", im)
    im, d = case("camera", jaune)
    d.rounded_rectangle((110, 130, 330, 260), 20, fill=noir)
    d.polygon([(330, 170), (410, 130), (410, 260), (330, 220)], fill=noir)
    d.rectangle((200, 260, 232, 330), fill=noir)
    ecrit(d, 256, 416, "SITE SOUS\nVIDÉO", 60, noir)
    pose("camera", im)
    im, d = case("chien", (232, 236, 238))
    d.ellipse((40, 30, 472, 462), outline=rouge, width=34)
    d.rounded_rectangle((170, 210, 360, 300), 30, fill=noir)
    d.polygon([(330, 220), (400, 150), (424, 190), (440, 200), (420, 226), (350, 264)], fill=noir)
    for x in (180, 212, 318, 342):
        d.rectangle((x, 280, x + 16, 370), fill=noir)
    d.line([(172, 226), (130, 170)], fill=noir, width=16)
    d.line((106, 96, 406, 396), fill=rouge, width=34)
    pose("chien", im)
    c = np.asarray(planche.resize((n, n), Image.LANCZOS), float) / 255
    return c, 0 * c[..., 0], 0.38 + 0.03 * flou(r.random((n, n)), 6)
