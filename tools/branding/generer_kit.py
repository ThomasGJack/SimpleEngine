"""Génère tout le kit logo SimpleEngine (SVG + liste des rendus PNG).

Usage (depuis la racine du dépôt) :
    pip install fonttools
    python3 tools/branding/generer_kit.py assets/branding
    node tools/branding/rendre_png.js assets/branding/jobs.json   # Playwright + Chromium
    python3 tools/branding/icones.py assets/branding                # .ico, .icns, favicon
"""
import json, os, sys
sys.path.insert(0, os.path.dirname(__file__))
from icon_glyph import S,E1,E2,E3,d
from fontTools.ttLib import TTFont
from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.pens.transformPen import TransformPen
from fontTools.pens.boundsPen import BoundsPen

BG='#18191c'; OR='#f08a3c'; FG='#e6e6e8'; GW,GH=737,512
OUT=sys.argv[1]; JOBS=[]
POLICE=os.path.join(os.path.dirname(os.path.abspath(__file__)),'..','..','assets','branding','police')

font=TTFont(os.path.join(POLICE,'ChakraPetch-Bold.ttf'))
gs=font.getGlyphSet(); cmap=font.getBestCmap(); upm=font['head'].unitsPerEm
CAP=font['OS/2'].sCapHeight
def text_path(s, x, y_base, cap_px, track=0.0):
    """Return (svg path d, width_px). y_base = baseline y."""
    sc=cap_px/CAP; pen=SVGPathPen(gs); cx=0; parts=[]
    for ch in s:
        g=cmap[ord(ch)]; p=SVGPathPen(gs)
        tp=TransformPen(p,(sc,0,0,-sc,x+cx*sc,y_base))
        gs[g].draw(tp); parts.append(p.getCommands())
        cx+=gs[g].width+track*upm
    cx-=track*upm
    return ' '.join(parts), cx*sc
def text_ink(s, cap_px, track):
    _,w=text_path(s,0,0,cap_px,track); return w

def glyph(x,y,h,fs=FG,fe=OR):
    k=h/GH
    return f'<g transform="translate({x:.2f},{y:.2f}) scale({k:.5f})"><path fill="{fs}" d="{d(S)}"/><path fill="{fe}" d="{d(E1)} {d(E2)} {d(E3)}"/></g>'
def wordmark(x,y_base,cap,c1=FG,c2=OR,track=0.02):
    p1,w1=text_path('Simple',x,y_base,cap,track)
    gap=track*upm*cap/CAP
    p2,w2=text_path('Engine',x+w1+gap,y_base,cap,track)
    return f'<path fill="{c1}" d="{p1}"/><path fill="{c2}" d="{p2}"/>', w1+gap+w2
def wm_width(cap,track=0.02):
    return wordmark(0,0,cap,track=track)[1]

def svg(w,h,body,defs=''):
    return f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}" width="{w}" height="{h}">{defs}{body}</svg>'
def save(rel,content,png=None):
    p=os.path.join(OUT,rel); os.makedirs(os.path.dirname(p),exist_ok=True); open(p,'w').write(content)
    return p

# ---------- building blocks ----------
def icon_svg(size=1024, tile=None, pad=0.12, fs=FG, fe=OR, radius=0.22):
    body=''
    if tile=='round': body+=f'<rect width="{size}" height="{size}" rx="{size*radius:.1f}" fill="{BG}"/>'
    elif tile=='square': body+=f'<rect width="{size}" height="{size}" fill="{BG}"/>'
    elif tile=='circle': body+=f'<circle cx="{size/2}" cy="{size/2}" r="{size/2}" fill="{BG}"/>'
    avail=size*(1-2*pad); k=min(avail/GW,avail/GH); w,h=GW*k,GH*k
    body+=glyph((size-w)/2,(size-h)/2,h,fs,fe)
    return svg(size,size,body)

def lockup(H, fs=FG, fe=OR, c1=FG, c2=OR):
    """horizontal lockup group at origin, icon height H. returns (body,w,h)"""
    gw=GW*H/GH; gap=0.30*H; cap=0.50*H
    wm,ww=wordmark(gw+gap, H/2+cap/2, cap, c1, c2)
    return glyph(0,0,H,fs,fe)+wm, gw+gap+ww, H
def stacked(H, fs=FG, fe=OR, c1=FG, c2=OR):
    gw=GW*H/GH; cap=0.34*H; ww=wm_width(cap); gap=0.28*H
    W=max(gw,ww); body=glyph((W-gw)/2,0,H,fs,fe)
    wm,_=wordmark((W-ww)/2, H+gap+cap, cap, c1, c2)
    return body+wm, W, H+gap+cap*1.32

def bg_defs(w,h,glow=(0.5,0.5)):
    return f'''<defs><radialGradient id="g" cx="{glow[0]}" cy="{glow[1]}" r="0.75">
<stop offset="0" stop-color="#2a2420"/><stop offset="0.45" stop-color="#1d1d20"/><stop offset="1" stop-color="{BG}"/></radialGradient>
<pattern id="st" width="28" height="28" patternUnits="userSpaceOnUse" patternTransform="rotate(45)"><rect width="2" height="28" fill="#ffffff" opacity="0.025"/></pattern>
<linearGradient id="bar" x1="0" x2="1"><stop offset="0" stop-color="{OR}" stop-opacity="0"/><stop offset="0.5" stop-color="{OR}"/><stop offset="1" stop-color="{OR}" stop-opacity="0"/></linearGradient></defs>'''
def bg(w,h):
    return f'<rect width="{w}" height="{h}" fill="url(#g)"/><rect width="{w}" height="{h}" fill="url(#st)"/>'

TAG='Le moteur de jeu pour tous'
mfont=TTFont(os.path.join(POLICE,'ChakraPetch-Medium.ttf')); mgs=mfont.getGlyphSet(); mcmap=mfont.getBestCmap(); MCAP=mfont['OS/2'].sCapHeight
def tag_path(s,cap,fill):
    sc=cap/MCAP; cx=0; parts=[]
    for ch in s:
        g=mcmap[ord(ch)]; p=SVGPathPen(mgs); mgs[g].draw(TransformPen(p,(sc,0,0,-sc,cx*sc,0))); parts.append(p.getCommands()); cx+=mgs[g].width+0.06*mfont['head'].unitsPerEm
    return f'<path fill="{fill}" d="{" ".join(parts)}"/>', cx*sc

def banner(w,h, kind='h', scale=0.5, tagline=False, safe=None, transparent=False, align='center'):
    """kind h=horizontal lockup, s=stacked, i=icon only. scale = fraction of the limiting dimension."""
    defs=bg_defs(w,h, glow=(0.5,0.45)); body='' if transparent else bg(w,h)
    if kind=='h':
        b,lw,lh=lockup(100)
        k=min(w*scale/lw, h*0.6/lh)
    elif kind=='s':
        b,lw,lh=stacked(100); k=min(w*0.7/lw, h*scale/lh)
    else:
        b,lw,lh=glyph(0,0,100),GW*100/GH,100; k=min(w*0.6/lw,h*scale/lh)
    LW,LH=lw*k,lh*k
    extra=0
    if tagline:
        tcap=LH*(0.16 if kind=='h' else 0.075); tp,tw=tag_path(TAG,tcap,'#9a9aa0'); extra=tcap*(3.2 if kind!='s' else 4.6)
    x=(w-LW)/2; y=(h-LH-extra)/2
    body+=f'<g transform="translate({x:.2f},{y:.2f}) scale({k:.5f})">{b}</g>'
    if tagline:
        ty=y+LH+extra*0.78 if kind!='s' else y+LH+0.34*100*k*0.06+tcap*1.5
        body+=f'<g transform="translate({(w-tw)/2:.2f},{ty:.2f})">{tp}</g>'
        # orange accent bar
    if not transparent:
        body+=f'<rect x="0" y="{h-max(3,h*0.006):.1f}" width="{w}" height="{max(3,h*0.006):.1f}" fill="url(#bar)"/>'
    return svg(w,h,body,defs)

files=[]
def add(rel, content, renders):
    p=save(rel,content)
    for (out,w,h) in renders: JOBS.append({'svg':p,'png':os.path.join(OUT,out),'w':w,'h':h})

# ---------- SVG masters ----------
add('svg/icone.svg', icon_svg(1024,None,0.04), [(f'png/icone/icone_{s}.png',s,s) for s in (16,24,32,48,64,128,256,512,1024)])
add('svg/icone_tuile_arrondie.svg', icon_svg(1024,'round',0.16), [(f'png/icone_tuile/icone_tuile_{s}.png',s,s) for s in (16,20,24,32,40,48,64,96,128,180,192,256,512,1024)])
add('svg/icone_tuile_carree.svg', icon_svg(1024,'square',0.14), [(f'png/icone_carree/icone_carree_{s}.png',s,s) for s in (32,64,128,256,512,1024)])
add('svg/icone_ronde.svg', icon_svg(1024,'circle',0.22), [(f'png/icone_ronde/icone_ronde_{s}.png',s,s) for s in (128,256,512,1024)])
add('svg/icone_fond_clair.svg', icon_svg(1024,None,0.04,fs=BG), [('png/icone/icone_fond_clair_1024.png',1024,1024)])
add('svg/icone_mono_blanc.svg', icon_svg(1024,None,0.04,fs='#ffffff',fe='#ffffff'), [('png/icone/icone_mono_blanc_1024.png',1024,1024)])
add('svg/icone_mono_noir.svg', icon_svg(1024,None,0.04,fs='#000000',fe='#000000'), [('png/icone/icone_mono_noir_1024.png',1024,1024)])


def wm_svg(c1,c2):
    cap=100; body,w=wordmark(0,cap,cap,c1,c2); pad=0
    return svg(round(w)+2,round(cap*1.32)+2,f'<g transform="translate(1,1)">{body}</g>')
for name,c1,c2 in (('texte',FG,OR),('texte_fond_clair',BG,OR),('texte_mono_blanc','#fff','#fff'),('texte_mono_noir','#000','#000')):
    s=wm_svg(c1,c2); import re; W=int(re.search(r'width="(\d+)"',s).group(1)); H=int(re.search(r'height="(\d+)"',s).group(1))
    add(f'svg/logo_{name}.svg', s, [(f'png/logo/logo_{name}_{int(W*k)}.png',int(W*k),int(H*k)) for k in (2,6)])

for name,args in (('horizontal',{}),('horizontal_fond_clair',dict(fs=BG,c1=BG)),('horizontal_mono_blanc',dict(fs='#fff',fe='#fff',c1='#fff',c2='#fff'))):
    body,w,h=lockup(200,**args); W,H=int(w+2),int(h+2)
    add(f'svg/logo_{name}.svg', svg(W,H,f'<g transform="translate(1,1)">{body}</g>'), [(f'png/logo/logo_{name}_{int(W*k)}.png',int(W*k),int(H*k)) for k in (1,2.5,5)])
for name,args in (('vertical',{}),('vertical_fond_clair',dict(fs=BG,c1=BG))):
    body,w,h=stacked(300,**args); W,H=int(w+2),int(h+2)
    add(f'svg/logo_{name}.svg', svg(W,H,f'<g transform="translate(1,1)">{body}</g>'), [(f'png/logo/logo_{name}_{int(W*k)}.png',int(W*k),int(H*k)) for k in (1,2)])

# ---------- banners ----------
B=[('reseaux/github_apercu_social_1280x640',1280,640,'h',0.62,True),
   ('reseaux/readme_banniere_1600x400',1600,400,'h',0.5,False),
   ('reseaux/x_twitter_banniere_1500x500',1500,500,'h',0.45,True),
   ('reseaux/youtube_banniere_2560x1440',2560,1440,'h',0.32,True),  # safe zone 1546x423 centre
   ('reseaux/discord_banniere_960x540',960,540,'h',0.6,True),
   ('reseaux/linkedin_banniere_1584x396',1584,396,'h',0.45,False),
   ('reseaux/facebook_couverture_1640x624',1640,624,'h',0.45,True),
   ('steam/capsule_entete_920x430',920,430,'h',0.75,False),
   ('steam/capsule_petite_462x174',462,174,'h',0.82,False),
   ('steam/capsule_principale_1232x706',1232,706,'h',0.7,True),
   ('steam/capsule_verticale_748x896',748,896,'s',0.5,True),
   ('steam/capsule_bibliotheque_600x900',600,900,'s',0.42,False),
   ('steam/bibliotheque_hero_3840x1240',3840,1240,'h',0.3,False),
   ('fonds/fond_ecran_1920x1080',1920,1080,'h',0.42,True),
   ('fonds/fond_ecran_3840x2160',3840,2160,'h',0.42,True),
   ('fonds/ecran_demarrage_editeur_1200x675',1200,675,'h',0.6,True),
   ('fonds/installeur_banniere_493x58',493,58,'h',0.62,False),
   ('fonds/installeur_cote_164x314',164,314,'s',0.6,False)]
for rel,w,h,kind,sc,tag in B:
    add(f'svg/{rel}.svg', banner(w,h,kind,sc,tag), [(f'png/{rel}.png',w,h)])
add('svg/steam/bibliotheque_logo_1280x720.svg', banner(1280,720,'h',0.8,False,transparent=True), [('png/steam/bibliotheque_logo_1280x720.png',1280,720)])

# windows store tiles
for n,w,h,kind,pad in (('Square44x44Logo',44,44,'i',0.06),('Square71x71Logo',71,71,'i',0.14),('Square150x150Logo',150,150,'i',0.2),('Square310x310Logo',310,310,'i',0.2),('StoreLogo',50,50,'i',0.08)):
    add(f'svg/windows/{n}.svg', icon_svg(w,'square' if n!='Square44x44Logo' else None,pad), [(f'windows/tuiles/{n}.png',w,h)])
add('svg/windows/Wide310x150Logo.svg', banner(310,150,'h',0.78,False), [('windows/tuiles/Wide310x150Logo.png',310,150)])
add('svg/windows/SplashScreen.svg', banner(620,300,'h',0.6,False), [('windows/tuiles/SplashScreen.png',620,300)])

json.dump(JOBS,open(os.path.join(OUT,'jobs.json'),'w'))
print(len(JOBS),'renders')
