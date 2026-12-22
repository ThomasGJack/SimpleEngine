# Voiture d'essai du test crates/render/tests/matieres.rs : une carte de chaque sorte, exportée en
# .glb et rendue par Blender avec la caméra, le soleil et le ciel du test.
#
#   blender -b -P tools/blender/voiture_cartes.py -- <dossier de sortie>
import bpy, math, numpy as np, os, sys
OUT = os.path.abspath(sys.argv[sys.argv.index('--') + 1])
os.makedirs(OUT, exist_ok=True)
bpy.ops.wm.read_factory_settings(use_empty=True)
S=256
def img(name, arr, color):
    im=bpy.data.images.new(name,S,S,alpha=False,is_data=not color)
    a=np.ones((S,S,4),np.float32); a[...,:3]=arr
    im.pixels.foreach_set(a.ravel()); im.pack(); return im
y,x=np.mgrid[0:S,0:S]/S
rng=np.random.default_rng(3)
def normal_of(h,k):
    gx=(np.roll(h,-1,1)-np.roll(h,1,1))*k; gy=(np.roll(h,-1,0)-np.roll(h,1,0))*k
    n=np.dstack([-gx,-gy,np.ones_like(h)]); n/=np.linalg.norm(n,axis=2,keepdims=True); return n*.5+.5
def blur(a,n):
    for _ in range(n): a=(a+np.roll(a,1,0)+np.roll(a,-1,0)+np.roll(a,1,1)+np.roll(a,-1,1))/5
    return a
# pneu : sculptures ; sol : dalles ; jante : trous
tread=((np.abs(((x*24+np.where(y<.5,y,1-y)*4)%1)-.5)<.32)&(np.abs(y-.5)>.03)).astype(np.float32); tread=blur(tread,3)
tiles=((np.abs((x*6)%1-.5)<.47)&(np.abs((y*6)%1-.5)<.47)).astype(np.float32); tiles=blur(tiles,3)
noise=blur(rng.random((S,S)),6); noise=(noise-noise.min())/(noise.max()-noise.min())
flat=lambda c:np.ones((S,S,3))*np.array(c)
floor_c=flat([.32,.33,.36])*(.6+.4*tiles[...,None])*(.85+.3*noise[...,None])
floor_orm=np.dstack([.35+.65*tiles,.25+.5*noise+.2*(1-tiles),np.zeros((S,S))])
scratch=(np.sin(y*900+noise*4)*.5+.5)
rim_orm=np.dstack([np.ones((S,S)),.12+.3*scratch,(noise>.25).astype(float)])
lights=((np.abs((x*8)%1-.5)<.35)&(np.abs((y*4)%1-.5)<.35)).astype(np.float32)
imgs=dict(floor=img('sol',floor_c.clip(0,1),True),floorn=img('sol_relief',normal_of(tiles,4),False),floors=img('sol_surface',floor_orm,False),
 tread=img('pneu_relief',normal_of(tread,3),False),rims=img('jante_surface',rim_orm,False),glow=img('feux',np.dstack([lights,lights*.08,lights*.03]),True),
 flakes=img('peinture_relief',normal_of(blur(rng.random((S,S)),1),.10),False))
def mat(name,base=(.8,.8,.8),rough=.5,metal=0,color=None,normal=None,nscale=1,surface=None,occl=False,emit=None,estr=1,coat=0,trans=0,vcol=False,scale=None,ior=1.5):
    m=bpy.data.materials.new(name); m.use_nodes=True; nt=m.node_tree; b=nt.nodes['Principled BSDF']
    I=b.inputs; I['Base Color'].default_value=(*base,1); I['Roughness'].default_value=rough; I['Metallic'].default_value=metal; I['IOR'].default_value=ior
    I['Coat Weight'].default_value=coat; I['Coat Roughness'].default_value=.03; I['Transmission Weight'].default_value=trans
    def tex(im):
        t=nt.nodes.new('ShaderNodeTexImage'); t.image=im
        if scale:
            u=nt.nodes.new('ShaderNodeUVMap'); mp=nt.nodes.new('ShaderNodeMapping'); mp.inputs['Scale'].default_value=(scale,scale,1)
            nt.links.new(u.outputs[0],mp.inputs[0]); nt.links.new(mp.outputs[0],t.inputs[0])
        return t
    if color: nt.links.new(tex(color).outputs[0],I['Base Color'])
    if normal:
        n=nt.nodes.new('ShaderNodeNormalMap'); n.inputs[0].default_value=nscale; nt.links.new(tex(normal).outputs[0],n.inputs[1]); nt.links.new(n.outputs[0],I['Normal'])
    if surface:
        s=nt.nodes.new('ShaderNodeSeparateColor'); nt.links.new(tex(surface).outputs[0],s.inputs[0]); nt.links.new(s.outputs[1],I['Roughness']); nt.links.new(s.outputs[2],I['Metallic'])
        if occl:
            g=bpy.data.node_groups.get('glTF Material Output') or bpy.data.node_groups.new('glTF Material Output','ShaderNodeTree')
            if not g.interface.items_tree: g.interface.new_socket('Occlusion',in_out='INPUT',socket_type='NodeSocketFloat')
            o=nt.nodes.new('ShaderNodeGroup'); o.node_tree=g; nt.links.new(s.outputs[0],o.inputs[0])
    if emit: nt.links.new(tex(emit).outputs[0],I['Emission Color']); I['Emission Strength'].default_value=estr
    if vcol:
        a=nt.nodes.new('ShaderNodeVertexColor'); a.layer_name='Col'; nt.links.new(a.outputs[0],I['Base Color'])
    return m
paint=mat('Peinture',(.45,.015,.02),.35,.6,normal=imgs['flakes'],coat=1,scale=6)
glass=mat('Vitre',(.75,.85,.9),.02,0,trans=1,ior=1.45)
rubber=mat('Pneu',(.03,.03,.03),.85,normal=imgs['tread'])
rim=mat('Jante',(.85,.85,.87),surface=imgs['rims'])
glow=mat('Feux',(.05,.01,.01),.3,emit=imgs['glow'],estr=4)
ground=mat('Sol',color=imgs['floor'],normal=imgs['floorn'],surface=imgs['floors'],occl=True,scale=3)
trim=mat('Bandes',(1,1,1),.5,vcol=True)
def smooth(o,bev=None):
    if bev:
        m=o.modifiers.new('b','BEVEL'); m.width=bev; m.segments=4
    bpy.ops.object.shade_smooth(); o.data.use_auto_smooth=True; o.data.auto_smooth_angle=.7
def extrude(name,prof,w0,w1,m,bev):
    # profil (x,z,largeur) fermé, extrudé en y
    n=len(prof); v=[(p[0],-p[2],p[1]) for p in prof]+[(p[0],p[2],p[1]) for p in prof]
    f=[tuple(range(n)),tuple(reversed(range(n,2*n)))]+[(i,i+n,(i+1)%n+n,(i+1)%n) for i in range(n)]
    me=bpy.data.meshes.new(name); me.from_pydata(v,[],f); me.update(); o=bpy.data.objects.new(name,me); bpy.context.collection.objects.link(o)
    bpy.context.view_layer.objects.active=o; o.select_set(True)
    bpy.ops.object.mode_set(mode='EDIT'); bpy.ops.mesh.select_all(action='SELECT'); bpy.ops.mesh.normals_make_consistent(inside=False); bpy.ops.uv.cube_project(cube_size=1); bpy.ops.object.mode_set(mode='OBJECT')
    o.data.materials.append(m); smooth(o,bev); o.select_set(False); return o
body=[(-2.1,.38,.86),(-2.15,.7,.86),(-2.0,.92,.84),(-1.0,1.0,.86),(.9,.96,.86),(1.9,.82,.84),(2.15,.62,.8),(2.12,.36,.82)]
extrude('Caisse',body,1,1,paint,.07)
cab=[(-1.55,.97,.72),(-1.0,1.4,.6),(.1,1.42,.6),(.85,.95,.74)]
extrude('Vitres',cab,1,1,glass,.04)
roof=[(-1.02,1.40,.62),(-.95,1.45,.6),(.05,1.47,.6),(.14,1.42,.62)]
extrude('Toit',roof,1,1,paint,.02)
seat=[(-.9,.95,.5),(-.95,1.25,.45),(-.75,1.25,.45),(-.6,.98,.5)]
extrude('Siege',seat,1,1,rubber,.02)
for cx in (-1.35,1.35):
    for s in (-1,1):
        bpy.ops.mesh.primitive_cylinder_add(vertices=64,radius=.36,depth=.24,location=(cx,s*.8,.36),rotation=(math.pi/2,0,0)); o=bpy.context.object; o.name='Pneu'; o.data.materials.append(rubber); smooth(o,.03)
        bpy.ops.mesh.primitive_cylinder_add(vertices=48,radius=.23,depth=.25,location=(cx,s*.8,.36),rotation=(math.pi/2,0,0)); o=bpy.context.object; o.name='Jante'; o.data.materials.append(rim); smooth(o,.015)
for s in (-1,1):
    for px,sx in ((2.13,.04),(-2.13,.04)):
        bpy.ops.mesh.primitive_cube_add(size=1,location=(px,s*.55,.66 if px>0 else .72)); o=bpy.context.object; o.scale=(sx,.4,.12); bpy.ops.object.transform_apply(location=False,scale=True); o.name='Feu'; o.data.materials.append(glow)
bpy.ops.mesh.primitive_uv_sphere_add(segments=48,ring_count=24,radius=.4,location=(.4,-2.1,.4)); o=bpy.context.object; o.name='Boule'; o.data.materials.append(trim); smooth(o)
ca=o.data.color_attributes.new('Col','FLOAT_COLOR','POINT')
for i,v in enumerate(o.data.vertices):
    t=v.co.z/.8+.5; ca.data[i].color=(1-t,.2+.5*t,t,1)
bpy.ops.mesh.primitive_plane_add(size=9); o=bpy.context.object; o.name='Sol'; o.data.materials.append(ground)
bpy.ops.export_scene.gltf(filepath=os.path.join(OUT,'voiture.glb'),export_format='GLB',export_apply=True,export_image_format='AUTO')
# rendu de référence
sc=bpy.context.scene; sc.render.engine='CYCLES'; sc.cycles.samples=128; sc.cycles.use_denoising=False; sc.cycles.device='CPU'
sc.render.resolution_x,sc.render.resolution_y=960,540
w=bpy.data.worlds.new('w'); sc.world=w; w.use_nodes=True; w.node_tree.nodes['Background'].inputs[0].default_value=(.35,.45,.6,1); w.node_tree.nodes['Background'].inputs[1].default_value=1
L=bpy.data.lights.new('s','SUN'); L.energy=3*math.pi/ math.pi*1.0; L.angle=.009; lo=bpy.data.objects.new('s',L); sc.collection.objects.link(lo)
from mathutils import Vector
d=Vector((-.5,.45,-.8)); lo.rotation_euler=d.to_track_quat('-Z','Y').to_euler()
c=bpy.data.cameras.new('c'); co=bpy.data.objects.new('c',c); sc.collection.objects.link(co); sc.camera=co
co.location=(4.2,-4.6,2.0); co.rotation_euler=(Vector((0,-.2,.6))-co.location).to_track_quat('-Z','Y').to_euler(); c.sensor_fit='VERTICAL'; c.angle_y=math.radians(38)
sc.view_settings.view_transform='Standard'
sc.render.filepath=os.path.join(OUT,'blender.png'); bpy.ops.render.render(write_still=True)

# Bras à deux os, plié par une animation, avec un relief posé en miroir sur ses deux moitiés :
# le cas des personnages.
bpy.ops.wm.read_factory_settings(use_empty=True)
S = 64
y, x = np.mgrid[0:S, 0:S] / S
bumps = blur(((np.abs((x*8) % 1-.5) < .3) & (np.abs((y*8) % 1-.5) < .3)).astype(np.float32), 1)
skin = mat('Peau', (.6, .35, .25), .5, normal=img('bras_relief', normal_of(bumps, 3), False), nscale=1)
bpy.ops.mesh.primitive_cylinder_add(vertices=24, radius=.25, depth=2, location=(0, 0, 1))
arm = bpy.context.object
arm.name = 'Bras'
bpy.ops.object.mode_set(mode='EDIT')
bpy.ops.mesh.select_all(action='SELECT')
bpy.ops.mesh.bisect(plane_co=(0, 0, 1), plane_no=(0, 0, 1))
bpy.ops.mesh.select_all(action='SELECT')
bpy.ops.mesh.subdivide(number_cuts=3)
bpy.ops.object.mode_set(mode='OBJECT')
uv = arm.data.uv_layers.active.data
for loop in arm.data.loops:
    p = arm.data.vertices[loop.vertex_index].co
    u = uv[loop.index].uv
    u.x = abs(u.x - .5) * 2
arm.data.materials.append(skin)
smooth(arm)
bpy.ops.object.armature_add(location=(0, 0, 0))
rig = bpy.context.object
bpy.ops.object.mode_set(mode='EDIT')
low = rig.data.edit_bones[0]
low.name, low.head, low.tail = 'bas', (0, 0, 0), (0, 0, 1)
top = rig.data.edit_bones.new('haut')
top.head, top.tail, top.parent = (0, 0, 1), (0, 0, 2), low
bpy.ops.object.mode_set(mode='OBJECT')
groups = {n: arm.vertex_groups.new(name=n) for n in ('bas', 'haut')}
for v in arm.data.vertices:
    t = min(max((v.co.z + .3) / .6, 0), 1)
    groups['bas'].add([v.index], 1-t, 'REPLACE')
    groups['haut'].add([v.index], t, 'REPLACE')
arm.parent = rig
arm.modifiers.new('os', 'ARMATURE').object = rig
bone = rig.pose.bones['haut']
bone.rotation_mode = 'XYZ'
for frame, angle in ((1, 0), (25, 1.2)):
    bone.rotation_euler = (angle, 0, 0)
    bone.keyframe_insert('rotation_euler', frame=frame)
rig.animation_data.action.name = 'plier'
bpy.ops.export_scene.gltf(filepath=os.path.join(OUT, 'bras.glb'), export_format='GLB')
