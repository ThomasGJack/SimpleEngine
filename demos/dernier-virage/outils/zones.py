"""Vérifie que les emplacements de zones sont plats."""
import json,sys
sys.stdout.reconfigure(encoding='utf8')
import client_mcp as mcp; mcp.start(); dec=json.JSONDecoder()
def heights(pts):
    d,_=dec.raw_decode(mcp.call('terrain_height_at',{"path":'terrains/col.seterrain',"points":pts}))
    l=d if isinstance(d,list) else next(v for v in d.values() if isinstance(v,list)); return [p['height'] for p in l]
if __name__=='__main__':
    Z=dict(parking=(0,0),E1=(130,50),E2=(230,50),E3=(330,50),O1=(-110,50),O2=(-210,50),O3=(-310,50),N1=(60,-170),N2=(-60,-230),S1=(0,200),S1o=(-160,200),S1e=(160,200))
    for k,(x,z) in Z.items():
        w=18 if k[0] in 'S' else 28
        h=heights([[x+a,z+b] for a in(-28,-14,0,14,28) for b in(-w,-w/2,0,w/2,w)]); print(k,round(min(h),2),round(max(h),2))
    R=[[-40,-60],[60,-60],[170,-70],[260,-130],[280,-230],[200,-300],[110,-260],[30,-290],[-50,-370],[-160,-380],[-250,-310],[-230,-210],[-150,-170],[-130,-100]]
    print('route',[round(h,1) for h in heights(R)])
