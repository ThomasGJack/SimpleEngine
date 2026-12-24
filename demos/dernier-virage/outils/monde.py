"""Construit la carte libre par MCP."""
import json,sys
sys.stdout.reconfigure(encoding='utf8')
import client_mcp as mcp; mcp.start()
def c(tool,**a):
    r=mcp.call(tool,a); print('##',tool,r[:500].replace('\n',' ') if not r.startswith('ERREUR') else r[:1500]); return r
T='terrains/col.seterrain'
ROAD=[[-40,-60],[60,-60],[170,-70],[260,-130],[280,-230],[200,-300],[110,-260],[30,-290],[-50,-370],[-160,-380],[-250,-310],[-230,-210],[-150,-170],[-130,-100],[-40,-60]]
c('new_scene',confirm=True)
c('terrain_create',path=T,confirm=True,recipe={"size":[1400,1400],"resolution":2,"seed":7,"base_height":0,"roughness":2,"water_level":-50,"features":[
 {"type":"plateau","center":[-20,-350],"radius":260,"height":30},
 {"type":"mountain","center":[-20,-610],"radius":190,"height":190,"snow":True,"sharpness":.6},
 {"type":"mountain","center":[430,-420],"radius":210,"height":150,"snow":True,"sharpness":.6},
 {"type":"mountain","center":[-470,-400],"radius":210,"height":160,"snow":True,"sharpness":.6},
 {"type":"hill","center":[-560,60],"radius":140,"height":60},{"type":"hill","center":[570,40],"radius":140,"height":70},
 {"type":"hill","center":[60,470],"radius":190,"height":50}]})
def flat(pts,r,h): c('terrain_sculpt',path=T,kind='flatten',points=pts,radius=r,strength=1,falloff='smooth',target=h)
def disc(pts,r,h): c('terrain_sculpt',path=T,kind='flatten',points=pts,radius=r,strength=1,falloff='constant',target=h)
for r,f in((75,flat),(48,disc)):
    f([[x,0] for x in(-30,0,30)],r,0)
    f([[x,50] for x in(130,230,330,-110,-210,-310)],r,0)
    f([[60,-170]],r,28); f([[-60,-230]],r,30)
    f([[x,200] for x in range(-200,201,25)],r-10,0)
flat([[-185,-185],[-165,-175]],45,8); flat([[-145,-135],[-130,-100]],45,4); flat([[-90,-75],[-60,-62]],35,1)
c('terrain_add_spline',path=T,kind='road',points=ROAD,width=10)
c('terrain_add_spline',path=T,kind='road',points=[[0,-20],[0,-40],[0,-60]],width=9)
c('terrain_add_spline',path=T,kind='road',points=[[110,-260],[85,-235],[70,-205]],width=6)
c('terrain_add_spline',path=T,kind='road',points=[[30,-290],[0,-275],[-30,-250]],width=6)
c('terrain_paint',path=T,auto=True)
c('terrain_paint',path=T,layer='road',points=[[x,z] for x in range(-39,40,6) for z in range(-24,25,6)],radius=6,strength=1,falloff='constant')
c('terrain_paint',path=T,layer='road',points=[[x,z] for x in range(-195,196,8) for z in(190,200,210)],radius=8,strength=1,falloff='constant')

import math,random
c('terrain_bake',path=T,confirm=True,chunk_size=200,texture_size=512)
c('create_entity',components={"Name":"Soleil","DirectionalLight":{"direction":[-0.55,-0.75,-0.35],"color":[1.0,0.96,0.9],"intensity":3.2,"ambient":[0.18,0.2,0.24],"shadows":True}})
# Caméras du joueur : à pied (épaule, yeux), en voiture (derrière, capot, intérieur, dessus).
c('create_entity',components={"Name":"Vue du joueur","PlayerCamera":{}})
c('set_time_of_day',hour=14,day_length=1200); c('set_weather',weather='clear')
# Longueur réelle des modèles, pare-chocs compris.
for n,p,L in(('orvane','sportive',4.92),('molosse','muscle',5.18),('lisiere','berline',4.87)):
    c('vehicle_create_type',name=n,preset=p,params={'length':L},seats=4 if n=='lisiere' else 2,model=f'models/voitures/{n}.glb',confirm=True)
for i in range(11):
    n=('orvane','molosse','lisiere')[i%3]
    r=c('vehicle_spawn',type=f'vehicles/{n}.sevehicle',position=[-30+6*i,0,-15],yaw=0,name=f'{n.capitalize()} {i+1}')
    # new_scene garde le sol d'une course ouverte avant : les voitures seraient posées en l'air.
    if json.JSONDecoder().raw_decode(r)[0]['position'][1]>1.5: sys.exit('sol d\'une ancienne scène : redémarrer le moteur, puis relancer monde.py')
import zones
rnd=random.Random(11); pts=[]
road=ROAD; clear=[(0,0,75),(130,50,48),(230,50,48),(330,50,48),(-110,50,48),(-210,50,48),(-310,50,48),(60,-170,48),(-60,-230,48)]+[(x,200,40) for x in range(-200,201,20)]+[(0,-40,20)]
# La courbe de la route s'écarte un peu des segments : marge large.
def seg(p,a,b):
    dx,dz=b[0]-a[0],b[1]-a[1]; t=max(0,min(1,((p[0]-a[0])*dx+(p[1]-a[1])*dz)/(dx*dx+dz*dz)))
    return math.hypot(p[0]-a[0]-t*dx,p[1]-a[1]-t*dz)
while len(pts)<420:
    p=(rnd.uniform(-420,420),rnd.uniform(-480,300))
    if all(math.hypot(p[0]-x,p[1]-z)>r for x,z,r in clear) and min(seg(p,a,b) for a,b in zip(road,road[1:]))>24 and all(math.dist(p,q)>7 for q in pts): pts.append(p)
hs=[]
for i in range(0,len(pts),60): hs+=zones.heights([list(p) for p in pts[i:i+60]])
n=0
for (x,z),h in zip(pts,hs):
    if h>75: continue
    r=mcp.call('create_entity',{"components":{"Name":f"foret/sapin_{n}","Model3d":{"model":"models/race/"+rnd.choice(["sapin","sapin_haut","sapin"])+".glb"},"Transform3d":{"translation":[round(x,2),round(h-.1,2),round(z,2)],"rotation":[0,rnd.randrange(360),0],"scale":[1,1,1]}}}); n+=1
    if r.startswith('ERREUR'): print(r); break
print(n,'sapins')
# Les décors et les portes du chrono viennent ensuite : outils/decorer.py.
c('save_scene',path='scenes/rassemblement.sescene',confirm=True)
