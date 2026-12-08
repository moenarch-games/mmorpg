"""Run in Blender: Greyhaven keep, timber defences, Millbrook buildings and Hollow camp.
Uses Blender's glTF exporter; creates no renderer/runtime dependency.
Coordinates passed to helpers are game metres (Y up, +Z south).

Each piece (the keep, each side of the palisade with its gates and towers, the brook mill, the
well, the bridge, the barn, the windmill, the Hollow's tents, the Redbrand camp, the Greyfang
threshold) is its own entry `greyhaven.fort.<piece>`, drawn where it stands (its frame is the
world's), with four levels of detail (#1742): the full art (`default`), then the same piece
without bevels and with fewer facets (`lod1`), its masses with the larger details (`lod2`) and
its masses alone (`lod3`, also what the far shadow cascades and the water reflections draw,
`mmorpg-client`'s `graphics::frame`). Every level is built
here from simpler geometry, never by a simplifier; the collision comes from `default` only.
One level per run, headless (`-- <level>`, 0 when omitted); each run rewrites the manifest and
the LOD descriptor from the files present:

    for level in 0 1 2 3; do
      blender -b -t 6 --factory-startup --python content/greyhaven/authoring/fortifications.py -- $level
    done
"""
import bpy, math, json, pathlib, hashlib, sys
import numpy as np
from mathutils import Vector
ROOT = pathlib.Path(__file__).resolve().parents[3]
OUT = ROOT / 'web/public/authored/greyhaven-fort'
OUT.mkdir(parents=True, exist_ok=True)
LEVEL = int(sys.argv[sys.argv.index('--') + 1]) if '--' in sys.argv[:-1] else 0
LEVELS = 4
assert 0 <= LEVEL < LEVELS
# The piece the helpers' objects belong to; every section names its own.
PIECE = 'keep'
def upto(level):
    """Whether a detail is drawn at the level being built: up to and including `level`."""
    return LEVEL <= level
def sides(n):
    """A round part's facets at the level being built: fewer at each coarser one."""
    return n if LEVEL == 0 else max(4, round(n * (.75, .5, .34)[LEVEL - 1]))
# Collision is not authored here (#683): content/greyhaven/authoring/collision.py generates it from
# the exported art, each body taking the objects in its region of content/greyhaven/fort-bodies.json.
# The simplified solids recorded below only shaped the art's old collision and are no output.
COLLECTION = 'Greyhaven authored fortifications'
old = bpy.data.collections.get(COLLECTION)
if old:
    for o in list(old.objects): bpy.data.objects.remove(o, do_unlink=True)
    bpy.data.collections.remove(old)
collection = bpy.data.collections.new(COLLECTION)
bpy.context.scene.collection.children.link(collection)
objects, collision = [], []
rng = np.random.default_rng(513)
N = 512
v,u = np.mgrid[0:N,0:N] / N
# Hand-authored tileable coursed stone: staggered blocks, rough mortar, fine grain.
row = np.floor(v*8)
xx = (u*4 + (row%2)*.5) % 1
yy = (v*8) % 1
edge = np.minimum(np.minimum(xx,1-xx)*2, np.minimum(yy,1-yy))
noise = rng.random((N,N))
stone_height = np.clip((edge-.026)*18,0,1) * (.82+.14*noise)
block = np.sin(np.floor(u*4+(row%2)*.5)*17.3+row*39.7)*.055
weather = .025*np.sin(u*math.tau*13)*np.sin(v*math.tau*7)
base = .31 + block + .065*noise + weather
stone = np.stack([base*1.02,base,base*.91],axis=2)
stone *= (.45+.55*stone_height[:,:,None])
wood_height = .5+.16*np.sin(u*math.tau*32+np.sin(v*math.tau*3)*1.7)+.08*noise
wood_base = .14+.075*wood_height+.03*noise
wood = np.stack([wood_base*1.45,wood_base*.97,wood_base*.58],axis=2)
slate_row = np.floor(v*12)
sx=(u*8+(slate_row%2)*.5)%1;sy=(v*12)%1
slate_h=np.clip(np.minimum(np.minimum(sx,1-sx),sy)*30,0,1)*(.7+.2*noise)
slate_b=.11+.045*noise+.025*np.sin(np.floor(u*8+(slate_row%2)*.5)*7+slate_row*13)
slate=np.stack([slate_b*.72,slate_b*.87,slate_b],axis=2)*(.45+.55*slate_h[:,:,None])
def texture(name, pixels, color=True):
    rgba=np.ones((N,N,4),dtype=np.float32);rgba[:,:,:3]=pixels
    path=OUT/(name+'.png')
    if path.exists():
        # The committed texture when it holds these pixels, so a rerun (another Blender's
        # PNG encoder) does not rewrite it.
        image=bpy.data.images.load(str(path))
        if not color: image.colorspace_settings.name='Non-Color'
        loaded=np.empty(N*N*4,dtype=np.float32);image.pixels.foreach_get(loaded)
        if image.size[:]==(N,N) and np.abs(np.round(loaded.reshape(N,N,4)*255)-np.round(rgba*255)).max()<=1:
            image.name='Greyhaven '+name
            return image
        bpy.data.images.remove(image)
    image=bpy.data.images.new('Greyhaven '+name,width=N,height=N)
    if not color: image.colorspace_settings.name='Non-Color'
    image.pixels.foreach_set(rgba.ravel());image.filepath_raw=str(OUT/(name+'.png'));image.file_format='PNG';image.save()
    return image

def material(name, pixels, height, roughness, scale):
    m=bpy.data.materials.new('Greyhaven '+name);m.use_nodes=True
    p=next(n for n in m.node_tree.nodes if n.type=='BSDF_PRINCIPLED');p.inputs['Roughness'].default_value=roughness
    im=m.node_tree.nodes.new('ShaderNodeTexImage');im.image=texture(name+'-color',pixels);m.node_tree.links.new(im.outputs['Color'],p.inputs['Base Color'])
    dx=np.roll(height,-1,1)-np.roll(height,1,1);dy=np.roll(height,-1,0)-np.roll(height,1,0)
    normal=np.stack([-dx*2,-dy*2,np.ones_like(dx)],axis=2);normal/=np.linalg.norm(normal,axis=2)[:,:,None];normal=normal*.5+.5
    nm=m.node_tree.nodes.new('ShaderNodeTexImage');nm.image=texture(name+'-normal',normal,False)
    normal_node=m.node_tree.nodes.new('ShaderNodeNormalMap');m.node_tree.links.new(nm.outputs['Color'],normal_node.inputs['Color']);m.node_tree.links.new(normal_node.outputs['Normal'],p.inputs['Normal'])
    m['tile_metres']=scale
    return m
stone_mat=material('weathered-masonry',stone,stone_height,.88,3.2)
wood_mat=material('weathered-oak',wood,wood_height,.82,2)
slate_mat=material('slate',slate,slate_h,.76,3)
def flat(name,color,metal=0):
    m=bpy.data.materials.new('Greyhaven '+name);m.use_nodes=True;p=next(n for n in m.node_tree.nodes if n.type=='BSDF_PRINCIPLED');p.inputs['Base Color'].default_value=(*color,1);p.inputs['Metallic'].default_value=metal;p.inputs['Roughness'].default_value=.65;return m
trim=flat('limestone dressings',(.43,.40,.33));iron=flat('forged iron',(.055,.064,.069),.65);dark=flat('deep window recess',(.018,.025,.026));blue=flat('indigo linen',(.035,.10,.17));gold=flat('ochre heraldry',(.60,.40,.13))

def mesh(name,vs,fs,mat):
    data=bpy.data.meshes.new(name);data.from_pydata([(x,-z,y) for x,y,z in vs],[],fs);data.materials.append(mat);data.update()
    o=bpy.data.objects.new(name,data);collection.objects.link(o);objects.append(o);o['piece']=PIECE
    uv=data.uv_layers.new(name='Metre projection');scale=mat.get('tile_metres',2)
    for face in data.polygons:
        axis=max(range(3),key=lambda a:abs(face.normal[a]));axes=[a for a in range(3) if a!=axis]
        for loop in face.loop_indices:
            co=data.vertices[data.loops[loop].vertex_index].co;uv.data[loop].uv=(co[axes[0]]/scale,co[axes[1]]/scale)
    return o
BOX_FACES=[(0,3,2,1),(4,5,6,7),(0,1,5,4),(1,2,6,5),(2,3,7,6),(3,0,4,7)]
# Box order in game coordinates, outward faces after the right-handed basis change.
def box(name,c,h,mat,bevel=0):
    x,y,z=c;a,b,d=h
    vs=[(x+sx*a,y+sy*b,z+sz*d) for sx,sy,sz in [(-1,-1,-1),(1,-1,-1),(1,-1,1),(-1,-1,1),(-1,1,-1),(1,1,-1),(1,1,1),(-1,1,1)]]
    o=mesh(name,vs,BOX_FACES,mat)
    # Worn arrises only on the full level; the coarser ones are plain boxes.
    if bevel and LEVEL==0:
        mod=o.modifiers.new('Worn stone arris','BEVEL');mod.width=bevel;mod.segments=2
    return o

def beam(name,a,b,r,mat):
    a,b=Vector(a),Vector(b);d=(b-a).normalized();ref=Vector((0,1,0)) if abs(d.y)<.9 else Vector((1,0,0));q=d.cross(ref).normalized()*r;t=d.cross(q).normalized()*r
    vs=[tuple(p+q*s+t*v) for p in [a,b] for s,v in [(-1,-1),(1,-1),(1,1),(-1,1)]]
    return mesh(name,vs,BOX_FACES,mat)

def cylinder(name,c,r,h,mat,n=12,tip=None):
    x,y,z=c;top=r if tip is None else tip;n=sides(n)
    vs=[(x+radius*math.sin(i*math.tau/n),y+dy,z+radius*math.cos(i*math.tau/n)) for dy,radius in [(0,r),(h,top)] for i in range(n)]
    fs=[tuple(range(n-1,-1,-1)),tuple(range(n,2*n))]+[(i,(i+1)%n,(i+1)%n+n,i+n) for i in range(n)]
    return mesh(name,vs,fs,mat)

def sharpened_log(name,c,r,h,crown,mat,n):
    """A coarser level's palisade log: its sides and pointed crown, without the caps its
    crown and the ground hide."""
    x,y,z=c;n=sides(n)
    ring=lambda yy:[(x+r*math.sin(i*math.tau/n),yy,z+r*math.cos(i*math.tau/n)) for i in range(n)]
    vs=ring(y)+ring(y+h)+[(x,y+h+crown,z)]
    fs=[(i,(i+1)%n,(i+1)%n+n,i+n) for i in range(n)]+[(i+n,(i+1)%n+n,2*n) for i in range(n)]
    return mesh(name,vs,fs,mat)
def stockade_run(name,a,b,half,bottom,top,crown,teeth,mat):
    """A palisade run as the far levels draw it: one flat-faced slab of the logs' thickness
    from `a` to `b` (x, z), with `teeth` pointed crowns along its top."""
    ax,az=a;bx,bz=b;dx,dz=bx-ax,bz-az;length=math.hypot(dx,dz);nx,nz=-dz/length*half,dx/length*half
    vs=[(x+nx*s,y,z+nz*s) for y in [bottom,top] for x,z,s in [(ax,az,-1),(bx,bz,-1),(bx,bz,1),(ax,az,1)]]
    mesh(name,vs,BOX_FACES[1:],mat)
    vs,fs=[],[]
    for j in range(teeth):
        t0,t1=j/teeth,(j+1)/teeth;tm=(t0+t1)/2;k=len(vs)
        vs+=[(ax+dx*t+nx*s,top,az+dz*t+nz*s) for t,s in [(t0,-1),(t1,-1),(t1,1),(t0,1)]]
        vs+=[(ax+dx*tm,top+crown,az+dz*tm)]
        fs+=[(k,k+1,k+4),(k+1,k+2,k+4),(k+2,k+3,k+4),(k+3,k,k+4)]
    mesh(name+' crowns',vs,fs,mat)

def solid_record(id,vs,fs):
    triangles=[]
    centre=sum((Vector(v) for v in vs),Vector())/len(vs)
    for face in fs:
        f=list(face)
        a,b,c=(Vector(vs[i]) for i in f[:3])
        if (b-a).cross(c-a).dot((a+b+c)/3-centre)<0:f.reverse()
        for i in range(1,len(f)-1):triangles.append([f[0],f[i],f[i+1]])
    collision.append(dict(id=id,position=[0,0,0],vertices=[[round(v*100) for v in p] for p in vs],triangles=triangles))

def roof(name,x,z,w,d,y,rise,mat,body=None,open_gables=False):
    vs=[(x-w,y,z-d),(x+w,y,z-d),(x+w,y,z+d),(x-w,y,z+d),(x-w,y+rise,z),(x+w,y+rise,z)]
    fs=[(0,3,2,1),(0,1,5,4),(3,4,5,2),(0,4,3),(1,2,5)]
    mesh(name,vs,fs[:3] if open_gables else fs,mat)
    if body is not None:solid_record(body,vs,fs)

# Keep: dressed stone hall, four engaged round turrets, slate roof and an inset portal.
box('Keep ashlar hall',(-17,5,1),(9,5,6),stone_mat,.07)
if upto(2):box('Keep battered plinth',(-17,.3,1),(9.05,.3,6.05),trim,.05)
if upto(1):
    for y in [3.4,7.0,9.85]: box('Keep string course',(-17,y,1),(9.035,.105,6.035),trim,.025)
roof('Keep slate hall roof',-17,1,9.2,6.2,10.05,3.1,slate_mat,65000)
for i,(x,z) in enumerate([(-24.35,-3.35),(-9.65,-3.35),(-24.35,5.35),(-9.65,5.35)]):
    cylinder('Keep round tower',(x,0,z),1.55,12.0,stone_mat,16)
    if upto(2):cylinder('Keep tower cornice',(x,11.6,z),1.6,.4,trim,16)
    cylinder('Keep conical slate cap',(x,12,z),1.6,3.0,slate_mat,16,0)
    # Simple closed sixteen-sided solid through the tower and its cap.
    vs=[(x+1.55*math.sin(j*math.tau/16),h,z+1.55*math.cos(j*math.tau/16)) for h in [0,12] for j in range(16)]+[(x,15,z)]
    fs=[tuple(range(15,-1,-1))]+[(j,(j+1)%16,(j+1)%16+16,j+16) for j in range(16)]+[(j+16,(j+1)%16+16,32) for j in range(16)]
    solid_record(65001+i,vs,fs)
    for h in [5,9.4]:
        if upto(2):box('Tower arrow slit',(x,h,z+1.553),(.11,.6,.012),dark)
        if upto(1):box('Tower slit sill',(x,h-.65,z+1.57),(.22,.08,.09),trim,.02)
for x in [-22,-19,-15,-12]:
    for y in [4.7,8.15]:
        if upto(2):box('Keep window recess',(x,y,7.012),(.35,.75,.014),dark)
        if upto(1):
            for dx in [-.43,.43]:box('Keep window jamb',(x+dx,y,7.045),(.09,.88,.095),trim,.025)
            for dy in [-.84,.84]:box('Keep window lintel',(x,y+dy,7.05),(.48,.095,.10),trim,.025)
            box('Keep window mullion',(x,y,7.08),(.045,.72,.045),iron)
# Portal is closed, as the authoritative keep remains a solid building.
if upto(2):box('Recessed oak double door',(-17,1.55,7.018),(1.1,1.55,.02),wood_mat)
if upto(1):
    for x in [-18.23,-15.77]:box('Portal dressed jamb',(x,1.55,7.12),(.14,1.55,.17),trim,.03)
    for j in range(9):
        a=j*math.pi/8
        o=box('Portal voussoir',(-17+1.22*math.cos(a),3.10+1.22*math.sin(a),7.12),(.22,.17,.18),trim,.025);o.rotation_euler[1]=0 # stones are individual worn dressings
if upto(0):
    for x in [-17.55,-16.45]:
        for y in [.7,2.2]:box('Door iron strap',(x,y,7.05),(.5,.07,.04),iron)
for x in [-21.5,-12.5]:
    if upto(2):box('Indigo keep banner',(x,5.6,7.15),(.48,1.45,.025),blue)
    if upto(1):box('Greyhaven banner device',(x,5.8,7.185),(.10,.55,.015),gold)
if upto(2):
    for x in [-23,-20,-14,-11]:
        box('South wall buttress',(x,2.8,7.12),(.26,2.8,.18),stone_mat,.045)


# A broken roof silhouette and deeper facade details give the small frontier keep a lived-in
# shape. Dormers and stacks have coarse closed collision; trim stays within those surfaces.
for i,x in enumerate([-20.5,-13.5]):
    front,back=5.95,3.85
    section=[(x-.85,10.45),(x+.85,10.45),(x+.85,12.0),(x,12.85),(x-.85,12.0)]
    vs=[(px,py,z) for z in [back,front] for px,py in section]
    fs=[(4,3,2,1,0),(5,6,7,8,9)]+[(j,(j+1)%5,(j+1)%5+5,j+5) for j in range(5)]
    solid_record(65067+i,vs,fs)
    mesh('Keep stone dormer',vs,fs[:4]+fs[6:],stone_mat)
    mesh('Keep dormer slate slopes',vs,fs[4:6],slate_mat)
    if upto(2):box('Dormer dark glass',(x,11.63,front+.013),(.50,.43,.018),dark)
    if upto(1):
        for dx in [-.56,.56]:box('Dormer stone jamb',(x+dx,11.63,front+.06),(.07,.51,.09),trim,.02)
        for y in [11.12,12.14]:box('Dormer stone sill',(x,y,front+.08),(.63,.07,.12),trim,.02)
        box('Dormer oak mullion',(x,11.64,front+.055),(.035,.43,.04),wood_mat)
        for side in [-1,1]:beam('Dormer gable verge',(x,12.9,front+.06),(x+side*.94,11.96,front+.06),.075,trim)
for i,(x,z) in enumerate([(-22.0,-.6),(-12.0,1.8)]):
    box('Keep masonry chimney',(x,13.1,z),(.48,1.4,.54),stone_mat,.035)
    if upto(2):box('Keep chimney cap',(x,14.45,z),(.60,.14,.66),trim,.025)
    if upto(1):box('Keep soot mouth',(x,14.60,z),(.36,.015,.42),dark)
    vs=[(x+sx*.60,y,z+sz*.66) for y in [11.7,14.60] for sx,sz in [(-1,-1),(1,-1),(1,1),(-1,1)]]
    solid_record(65065+i,vs,BOX_FACES)
if upto(2):
    for z in [-5.2,7.2]:
        beam('Keep roof eave fascia',(-26.25,10.08,z),(-7.75,10.08,z),.095,wood_mat)
    beam('Keep ridge capping',(-26.25,13.17,1),(-7.75,13.17,1),.12,slate_mat)
for x in [-22,-19,-15,-12]:
    for y in [4.7,8.15]:
        if upto(0):box('Keep window crossbar',(x,y,7.105),(.35,.035,.045),iron)
        for side in [-1,1]:
            if upto(1):box('Keep open oak shutter',(x+side*.59,y,7.09),(.14,.72,.055),wood_mat)
            if upto(0):
                for dy in [-.48,.48]:box('Keep shutter hinge',(x+side*.59,y+dy,7.155),(.15,.035,.018),iron)


# The approach from the north and the side lanes sees finished elevations too.
for side in [-1,1]:
    face_x=-17+side*9.015
    for z in [-2.5,1,4.5]:
        for y in [4.7,8.15]:
            if upto(2):box('Keep side window recess',(face_x,y,z),(.015,.75,.35),dark)
            if upto(1):
                for dz in [-.43,.43]:box('Keep side window jamb',(face_x+side*.04,y,z+dz),(.095,.88,.09),trim,.025)
                for dy in [-.84,.84]:box('Keep side head and sill',(face_x+side*.05,y+dy,z),(.10,.095,.48),trim,.025)
            if upto(0):
                box('Keep side mullion',(face_x+side*.08,y,z),(.045,.72,.045),iron)
                box('Keep side transom',(face_x+side*.08,y,z),(.045,.035,.35),iron)
    if upto(2):
        for z in [-3.4,5.4]:box('Keep return buttress',(face_x,2.8,z),(.18,2.8,.26),stone_mat,.045)
for x in [-22,-19,-15,-12]:
    for y in [4.7,8.15]:
        if upto(2):box('Keep north window recess',(x,y,-5.015),(.35,.75,.015),dark)
        if upto(1):
            for dx in [-.43,.43]:box('Keep north window jamb',(x+dx,y,-5.055),(.09,.88,.095),trim,.025)
            for dy in [-.84,.84]:box('Keep north head and sill',(x,y+dy,-5.065),(.48,.095,.10),trim,.025)
        if upto(0):box('Keep north mullion',(x,y,-5.095),(.045,.72,.045),iron)


# The square's well uses a stone ring and a working-looking timber winding frame.
# Its simplified body is closed (the well cannot be entered); the visible shaft is inset.
PIECE='well'
x,z=11,30;n=sides(16)
vs=[(x+r*math.sin(j*math.tau/n),y,z+r*math.cos(j*math.tau/n))
    for y,r in [(0,1),(.98,1),(.98,.68),(.35,.68)] for j in range(n)]
fs=[(row*n+j,row*n+(j+1)%n,(row+1)*n+(j+1)%n,(row+1)*n+j)
    for row in range(3) for j in range(n)]
mesh('Well weathered stone lining',vs,fs,stone_mat)
if upto(1):cylinder('Well dark inset shaft',(x,.34,z),.68,.02,dark,16)
body=[(x+math.sin(j*math.tau/n),y,z+math.cos(j*math.tau/n)) for y in [0,1] for j in range(n)]
body_faces=[tuple(range(n-1,-1,-1)),tuple(range(n,2*n))]+[(j,(j+1)%n,(j+1)%n+n,j+n) for j in range(n)]
solid_record(107,body,body_faces)
for side in [-1,1]:
    box('Well oak upright',(x+side*.84,1.8,z),(.105,1.0,.105),wood_mat,.015)
    if upto(0):
        for y in [1.02,2.3]:box('Well post iron collar',(x+side*.84,y,z),(.115,.055,.115),iron)
    if upto(1):beam('Well canopy knee brace',(x+side*.83,2.05,z),(x+side*.35,2.76,z),.06,wood_mat)
if upto(2):beam('Well winding beam',(x-1.04,1.88,z),(x+1.04,1.88,z),.10,wood_mat)
if upto(1):
    beam('Well crank arm',(x+1.08,1.88,z),(x+1.08,1.56,z),.055,iron)
    beam('Well crank handgrip',(x+1.08,1.56,z),(x+1.28,1.56,z),.055,wood_mat)
rope_mat=flat('well hemp',(.30,.24,.14))
if upto(1):cylinder('Well hanging rope',(x,.62,z),.025,1.27,rope_mat,7)
roof('Well slate canopy',x,z,1.25,.95,2.78,.62,slate_mat,65069)
if upto(1):
    for side in [-1,1]:beam('Well canopy fascia',(x-1.28,2.77,z+side*.95),(x+1.28,2.77,z+side*.95),.06,wood_mat)

# The eight old straight palisades become one faceted perimeter with three road gates and the brook mill.
PATHS={110:[(-3,-10),(-27,-10),(-31,-6)],111:[(3,-10),(27,-10),(31,-6)],112:[(-32,40),(-28,50),(-6.5,50)],113:[(3,50),(28,50),(33,42)],114:[(-31,-6),(-34,5),(-33,13),(-32,17)],115:[(-32,23),(-34,30),(-32,40)],116:[(31,-6),(34,4),(34,13),(32,17)],117:[(32,23),(34,32),(33,42)]}
extra_wall_id=65050
SIDE={110:'north',111:'north',112:'south',113:'south',114:'west',115:'west',116:'east',117:'east'}
for id,points in PATHS.items():
    PIECE='palisade-'+SIDE[id]
    wall_vs,wall_fs=[],[]
    for segment,(a,b) in enumerate(zip(points,points[1:])):
        ax,az=a;bx,bz=b;dx,dz=bx-ax,bz-az;length=math.hypot(dx,dz);nx,nz=-dz/length*.30,dx/length*.30
        vs=[(x+nx*s,y,z+nz*s) for y in [0,3] for x,z,s in [(ax,az,-1),(bx,bz,-1),(bx,bz,1),(ax,az,1)]]
        solid_record(id if segment==0 else extra_wall_id,vs,BOX_FACES)
        if segment: extra_wall_id+=1
        count=math.ceil(length/.43)
        if LEVEL>=2:
            # Far off the logs merge into one flat-faced run with a crown every log (lod2) or
            # every third (lod3).
            stockade_run('Palisade run',a,b,.235,-.12,2.83,.45,count if LEVEL==2 else math.ceil(count/3),wood_mat)
        for j in range(count if LEVEL<2 else 0):
            t=(j+.5)/count;x=ax+dx*t;z=az+dz*t;h=2.95+.17*math.sin(j*17.3+id)
            if LEVEL==0:
                cylinder('Split oak palisade',(x,-.12,z),.235,h,wood_mat,7)
                cylinder('Palisade sharpened crown',(x,h-.12,z),.235,.45,wood_mat,7,0)
            else:
                sharpened_log('Split oak palisade',(x,-.12,z),.235,h,.45,wood_mat,7)
        if upto(2):
            for h in [.8,2.25]:beam('Palisade rail',(ax,h,az),(bx,h,bz),.10,wood_mat)
        for j in range(1,math.ceil(length/3) if upto(1) else 1):
            t=j*3/length
            beam('Palisade inside brace',(ax+dx*t+nx*4,0,az+dz*t+nz*4),(ax+dx*t,2.1,az+dz*t),.10,wood_mat)


# Four timber watchtowers, matching simple solid support bodies, with covered lookout decks.
for i,(x,z) in enumerate([(-27,-7),(27,-7),(-30,40),(31,40)]):
    PIECE='palisade-'+('north' if i<2 else 'south')
    if upto(2):box('Watchtower stone footing',(x,.32,z),(1.4,.32,1.4),stone_mat,.05)
    box('Watchtower timber base',(x,2.65,z),(1.35,2.65,1.35),wood_mat)
    box('Watchtower lookout deck',(x,5.35,z),(1.55,.15,1.55),wood_mat)
    if upto(2):
        for sx in [-1,1]:
            for sz in [-1,1]:
                box('Watchtower upright',(x+sx*1.3,3.65,z+sz*1.3),(.15,3.65,.15),wood_mat)
    for s in [-1,1] if upto(1) else []:
        beam('Tower diagonal brace',(x-1.25,.5,z+s*1.37),(x+1.25,4.9,z+s*1.37),.12,wood_mat)
        for h in [5.8,6.35]:
            beam('Lookout rail',(x-1.35,h,z+s*1.35),(x+1.35,h,z+s*1.35),.085,wood_mat)
            beam('Lookout side rail',(x+s*1.35,h,z-1.35),(x+s*1.35,h,z+1.35),.085,wood_mat)
    roof('Watchtower slate cover',x,z,1.7,1.7,7.1,1.6,slate_mat,65010+i)
    if upto(2):box('Watchtower banner',(x,4.0,z+1.375),(.42,.7,.025),blue)
# Road-gate frames retain their existing openings; the western bay becomes the mill.
for i,(x,z,turn) in enumerate([(0,-10,0),(0,50,0),(-32,20,1),(32,20,1)]):
    PIECE='palisade-'+('north','south','west','east')[i]
    def gatebox(name,c,h,mat):
        dx,y,dz=c
        return box(name,(x+(dz if turn else dx),y,z+(-dx if turn else dz)),(h[2],h[1],h[0]) if turn else h,mat,.025)
    if i == 2:
        # This opening belongs to the brook mill below, not a road gate.
        continue
    gatebox('Gate lintel',(0,4.15,0),(3.15,.22,.4),wood_mat)
    roof_start=len(objects)
    roof('Gate slate canopy',0,0,3.3,.85,4.37,.85,slate_mat)
    canopy=objects[-1]
    for v in canopy.data.vertices:
        gx,gz=v.co.x,-v.co.y
        v.co.x=x+(gz if turn else gx);v.co.y=-(z+(-gx if turn else gz))
    canopy.data.update()
    for side in [-1,1]:
        gatebox('Iron-bound gate pillar',(side*2.6,2,0),(.4,2,.4),wood_mat)
        if upto(0):
            for y in [.5,2.8]:gatebox('Gate pillar iron collar',(side*2.6,y,0),(.425,.10,.425),iron)
        gatebox('Folded gate leaf',(side*3.6,1.35,.4),(.85,1.35,.12),wood_mat)
        if upto(1):
            for y in [.4,2.25]:gatebox('Gate leaf strap',(side*3.6,y,.54),(.8,.07,.04),iron)
    if upto(2):gatebox('Gate heraldic board',(0,4.15,.46),(.5,.45,.06),blue)
    if upto(1):gatebox('Gate board device',(0,4.15,.54),(.12,.3,.025),gold)
    # Header blocks jumping/climbing into the lintel while keeping 3.9 m head clearance.
    hx,hz=(.4,3.15) if turn else (3.15,.4)
    vs=[(x+sx*hx,3.93+sy*.44,z+sz*hz) for sx,sy,sz in [(-1,0,-1),(1,0,-1),(1,0,1),(-1,0,1),(-1,1,-1),(1,1,-1),(1,1,1),(-1,1,1)]]
    solid_record(65020+i,vs,BOX_FACES)
# Western brook mill: the north-bank building grows out of the palisade. Its
# covered southern bay is a water passage, with a narrow towpath on the dry bank.
# Coarse solids are authored here beside the art, never inferred from render detail.
def mill_solid(id, name, c, h, mat):
    box(name,c,h,mat,.025)
    x,y,z=c;hx,hy,hz=h
    vs=[(x+sx*hx,y+sy*hy,z+sz*hz) for sx,sy,sz in
        [(-1,-1,-1),(1,-1,-1),(1,-1,1),(-1,-1,1),(-1,1,-1),(1,1,-1),(1,1,1),(-1,1,1)]]
    solid_record(id,vs,BOX_FACES)

PIECE='mill'
mill_solid(65121,'Brook mill rubble foundation',(-32,.32,14),(3.5,.62,3),stone_mat)
mill_solid(65122,'Brook mill oak upper storey',(-32,2.65,14),(3.5,1.75,3),wood_mat)
# The original western posts and lintel identities remain around the opening.
# Their visible form is masonry supporting the mill's covered wheel bay.
for z in [17.4,22.6]:
    box('Mill passage stone pier',(-32,1.9,z),(.4,2.1,.4),stone_mat,.045)
    if upto(2):box('Mill passage pier cap',(-32,3.85,z),(.48,.12,.48),trim,.02)
mill_solid(65022,'Mill passage oak crossbeam',(-32,4.15,20),(.4,.22,3.15),wood_mat)
roof('Brook mill long slate roof',-32,16.6,3.85,6.85,4.4,2.45,slate_mat,65123)
# Framing, closed loading door, shuttered windows and a hoist make the river-facing
# wall readable at player height; the mill interior is not an accessible room.
if upto(1):
    for x in [-35.42,-32,-28.58]:
        box('Brook mill facade post',(x,2.65,17.035),(.11,1.75,.12),wood_mat)
    for y in [.95,2.7,4.3]:box('Brook mill facade beam',(-32,y,17.055),(3.5,.10,.12),wood_mat)
for x in [-34.05,-29.95]:
    if upto(2):box('Brook mill shutter recess',(x,3.35,17.08),(.58,.58,.025),dark)
    if upto(1):
        for side in [-1,1]:
            box('Brook mill open shutter',(x+side*.72,3.35,17.13),(.14,.58,.07),wood_mat)
        box('Brook mill shutter sill',(x,2.73,17.14),(.72,.08,.18),trim,.025)
if upto(2):box('Brook mill loading door',(-28.47,1.6,14),(.04,1.3,.85),wood_mat)
if upto(1):
    for z in [13.06,14.94]:box('Brook mill door jamb',(-28.40,1.6,z),(.10,1.4,.10),trim)
    box('Brook mill door lintel',(-28.4,3.03,14),(.12,.10,1.04),trim)
    beam('Mill roof knee brace',(-32,3.1,22.6),(-32,4.1,21.5),.12,wood_mat)
    beam('Mill roof inner brace',(-32,3.1,17.4),(-32,4.1,18.5),.12,wood_mat)
if upto(2):
    for x in [-35.55,-28.45]:beam('Mill roof long fascia',(x,4.39,9.7),(x,4.39,23.5),.085,wood_mat)
# Undershot wheel: its lower paddles meet the existing shallow water. A closed
# 16-sided envelope is the simplified static contact shape, independent of spokes.
x,y,z=-33.1,1.03,19.65;radius=1.22;width=1.0;n=16
vs=[(x+radius*math.cos(j*math.tau/n),y+radius*math.sin(j*math.tau/n),z+dz)
    for dz in [-width/2,width/2] for j in range(n)]
fs=[tuple(range(n-1,-1,-1)),tuple(range(n,2*n))]+[(j,(j+1)%n,(j+1)%n+n,j+n) for j in range(n)]
solid_record(65124,vs,fs)
if LEVEL>=2:
    # Far off the wheel is its closed envelope.
    m=sides(16)
    vs=[(x+radius*math.cos(j*math.tau/m),y+radius*math.sin(j*math.tau/m),z+dz)
        for dz in [-width/2,width/2] for j in range(m)]
    mesh('Brook wheel envelope',vs,[tuple(range(m-1,-1,-1)),tuple(range(m,2*m))]+[(j,(j+1)%m,(j+1)%m+m,j+m) for j in range(m)],wood_mat)
rim=sides(32)
for dz in [-.48,.48] if upto(1) else []:
    # Open annular rim, leaving visible gaps between the spokes.
    vs=[(x+r*math.cos(j*math.tau/rim),y+r*math.sin(j*math.tau/rim),z+dz+d)
        for d,r in [(-.055,radius),(.055,radius),(.055,radius-.14),(-.055,radius-.14)] for j in range(rim)]
    fs=[(row*rim+j,row*rim+(j+1)%rim,((row+1)%4)*rim+(j+1)%rim,((row+1)%4)*rim+j)
        for row in range(4) for j in range(rim)]
    mesh('Brook wheel open oak rim',vs,fs,wood_mat)
    for spoke in range(8):
        a=spoke*math.tau/8
        beam('Brook wheel spoke',(x,y,z+dz),(x+1.14*math.cos(a),y+1.14*math.sin(a),z+dz),.065,wood_mat)
for paddle in range(16) if upto(1) else []:
    a=paddle*math.tau/16
    o=box('Brook wheel worn paddle',(x+1.12*math.cos(a),y+1.12*math.sin(a),z),(.055,.19,.57),wood_mat,.012)
    # Rotate around each paddle's own centre in the vertical wheel plane.
    centre=Vector((x+1.12*math.cos(a),-z,y+1.12*math.sin(a)))
    for v in o.data.vertices:
        q=v.co-centre;v.co=centre+Vector((q.x*math.cos(a)-q.z*math.sin(a),q.y,q.x*math.sin(a)+q.z*math.cos(a)))
if upto(2):
    beam('Brook mill wheel axle',(x,y,16.95),(x,y,20.45),.14,wood_mat)
    box('Brook wheel axle bearing',(x,y,17.15),(.29,.30,.18),stone_mat,.035)
# A rough stone towpath bridges the soft bank cut, clear of the wheel at z <=20.15.
# Its top meets the surrounding terrain; it does not dam the watercourse.
mill_solid(65125,'Mill bank towpath',(-32,-.04,21.35),(3.6,.10,.65),stone_mat)
if upto(1):
    for px in [-35.2,-34.3,-33.4,-32.5,-31.6,-30.7,-29.8,-28.9]:
        box('Mill worn towpath flag',(px,.073,21.35),(.43,.013,.62),trim,.012)

# Taper the two land approaches into the lower bank. The south apron stops
# before the downstream bend, keeping the stream's bed and water passage open.
for id,name,outline,tops in [
    (65126,'Mill village-side stone apron',[(-28.4,20.7),(-26.9,20.7),(-26.9,22),(-28.4,22)],[.06,-.35,-.35,.06]),
    (65127,'Mill west-bank stone apron',[(-35.6,22),(-31.5,22),(-31.5,23.2),(-35.6,23.2)],[.06,.06,-.35,-.35]),
]:
    vs=[(x,-.5,z) for x,z in outline]+[(x,y,z) for (x,z),y in zip(outline,tops)]
    mesh(name,vs,BOX_FACES,stone_mat)
    solid_record(id,vs,BOX_FACES)

# Millbrook's three existing closed buildings: local geometry is placed on their unchanged
# content footprints. The windmill keeps the game's shared animated sail assembly.
red_mat=material('barn-oxblood',np.clip(wood*np.array([1.25,.72,.56]),0,1),wood_height,.9,2)
pv,pu=np.mgrid[0:N,0:N]/N
plaster_h=.5+.055*noise+.025*np.sin(pu*math.tau*3)*np.sin(pv*math.tau*5)
plaster_base=.48+.055*noise+.025*np.sin(pu*math.tau*3)*np.sin(pv*math.tau*2)
plaster_mat=material('lime-plaster',np.stack([plaster_base,plaster_base*.94,plaster_base*.79],axis=2),plaster_h,.96,2.8)
warm_window=flat('farm warm glass',(.20,.12,.052))

def farm_place(start,solid_start,x,z,quarter,base=11):
    # Positive game yaw turns +Z toward +X, as the shared procedural building placement does.
    a=quarter*math.pi/2;c,s=math.cos(a),math.sin(a)
    def world(gx,gy,gz):return (x+c*gx+s*gz,base+gy,z-s*gx+c*gz)
    for obj in objects[start:]:
        for v in obj.data.vertices:
            gx,gy,gz=v.co.x,v.co.z,-v.co.y;px,py,pz=world(gx,gy,gz);v.co=(px,-pz,py)
        obj.data.update()
    for record in collision[solid_start:]:
        record['vertices']=[[round(v*100) for v in world(*(q/100 for q in p))] for p in record['vertices']]

def gable_panel(name,w,d,base,rise,mat):
    for sign in [-1,1]:mesh(name,[(-w,base,sign*d),(w,base,sign*d),(0,base+rise,sign*d)],[(0,1,2)],mat)

def farm_window(x,y,z,side=False,outward=1):
    # Recess and shallow mullions sit against the solid wall; no extra movement blockers.
    def detail(name,c,h,mat):
        xx,yy,zz=c
        return box(name,(x+zz*outward if side else x+xx,y+yy,z+xx if side else z+zz*outward),(h[2],h[1],h[0]) if side else h,mat,.015)
    detail('Farm window recess',(0,0,0),(.48,.64,.025),dark)
    detail('Farm amber glass',(0,0,.03),(.37,.53,.012),warm_window)
    for dx in [-.45,.45]:detail('Farm window jamb',(dx,0,.055),(.065,.66,.06),wood_mat)
    for dy in [-.61,.61]:detail('Farm window head and sill',(0,dy,.065),(.52,.065,.08),wood_mat)
    detail('Farm window mullion',(0,0,.07),(.035,.55,.045),wood_mat)
    detail('Farm window transom',(0,0,.07),(.39,.035,.045),wood_mat)

# Barn: oxblood plank walls over a stone sill, heavy bracing, a steep roof and closed loft.
PIECE='barn'
start,solid_start=len(objects),len(collision)
box('Millbrook barn masonry sill',(0,.30,0),(6,.30,8),stone_mat,.05)
box('Millbrook barn plank hall',(0,3.8,0),(6,3.2,8),red_mat,.025)
# Long ridge runs along local Z; rotate the existing roof primitive through a quarter turn.
roof_start=len(objects);roof('Millbrook barn slate roof',0,0,8.25,6.25,7,4.2,slate_mat,65060,open_gables=True)
for obj in objects[roof_start:]:
    for v in obj.data.vertices:v.co.x,v.co.y=-v.co.y,v.co.x
    obj.data.update()
for record in collision[solid_start:]:
    record['vertices']=[[p[2],p[1],-p[0]] for p in record['vertices']]
gable_panel('Millbrook barn gable',6,8,7,4.2,red_mat)
for side in [-1,1] if upto(1) else []:
    for z in [-7.8,-3.9,0,3.9,7.8]:
        box('Barn side post',(side*6.025,3.8,z),(.10,3.2,.14),wood_mat)
    for y in [.7,4.4,6.9]:box('Barn long rail',(side*6.04,y,0),(.11,.11,7.95),wood_mat)
    for z in [-5.9,2.0]:
        beam('Barn side diagonal',(side*6.07,.8,z-1.75),(side*6.07,4.3,z+1.75),.105,wood_mat)
for side in [-1,1] if upto(2) else []:
    beam('Barn gable rake',(-6,7,side*8.04),(0,11.2,side*8.04),.11,wood_mat)
    beam('Barn gable rake',(0,11.2,side*8.04),(6,7,side*8.04),.11,wood_mat)
    if upto(1):beam('Barn gable king post',(0,7,side*8.05),(0,11.2,side*8.05),.10,wood_mat)
    box('Barn closed loft hatch',(0,8.1,side*8.08),(.65,.9,.06),wood_mat)
if upto(2):box('Barn double oak door',(0,2.2,8.065),(1.65,2.2,.065),wood_mat)
if upto(1):
    for x in [-1.7,1.7]:box('Barn door frame',(x,2.25,8.12),(.14,2.25,.13),wood_mat)
    box('Barn door lintel',(0,4.5,8.12),(1.85,.16,.14),wood_mat)
    for side in [-1,1]:
        beam('Barn door diagonal',(side*.12,.25,8.15),(side*1.55,4.1,8.15),.085,wood_mat)
        if upto(0):
            for y in [.7,3.6]:box('Barn forged hinge',(side*.85,y,8.17),(.65,.055,.025),iron)
farm_place(start,solid_start,80,44,2)

# Millbrook's farmhouse is the Outpost kit's walk-in farmhouse (#886), placed by the world dressing.

# Tapered mill tower: exact closed 20-sided collision instead of the old invisible square
# corners. Its animated sails retain their existing hub at local (0,8.9,2.85).
PIECE='windmill'
start,solid_start=len(objects),len(collision)
n=sides(20);vs=[(r*math.sin(j*math.tau/n),y,r*math.cos(j*math.tau/n)) for y,r in [(0,2.5),(8,1.95)] for j in range(n)]
fs=[tuple(range(n-1,-1,-1)),tuple(range(n,2*n))]+[(j,(j+1)%n,(j+1)%n+n,j+n) for j in range(n)]
mesh('Millbrook tapering stone windmill',vs,fs,stone_mat);solid_record(202,vs,fs)
if upto(1):
    for y,r in [(.15,2.50),(3.0,2.30),(6.5,2.06)]:cylinder('Mill stone belt',(0,y,0),r,.13,trim,20,r-.012)
cylinder('Mill conical slate cap',(0,8,0),2.24,2.6,slate_mat,20,0)
vs=[(2.24*math.sin(j*math.tau/n),8,2.24*math.cos(j*math.tau/n)) for j in range(n)]+[(0,10.6,0)]
solid_record(65062,vs,[tuple(range(n-1,-1,-1))]+[(j,(j+1)%n,n) for j in range(n)])
if upto(2):box('Mill closed oak door',(0,1.1,2.43),(.47,1.1,.055),wood_mat)
if upto(1):
    for x in [-.54,.54]:box('Mill door stone jamb',(x,1.18,2.44),(.09,1.18,.09),trim,.025)
    box('Mill portal lintel',(0,2.36,2.44),(.63,.10,.13),trim,.035)
    farm_window(0,4.9,2.18)
if upto(2):box('Mill timber axle housing',(0,8.9,2.35),(.22,.22,.50),wood_mat)
vs=[(sx*.22,8.68+sy*.44,2.35+sz*.50) for sx,sy,sz in [(-1,0,-1),(1,0,-1),(1,0,1),(-1,0,1),(-1,1,-1),(1,1,-1),(1,1,1),(-1,1,1)]]
solid_record(65064,vs,BOX_FACES)
# The existing hoist must disembark beside the axle, rather than into its solid housing.
# Keep the complete shaft open (world x <= 89 m), with the gallery at its 8 m stop.
gallery_parts=[(65103,'Mill east gallery deck',(-2.75,7.9,3.02),(1.75,.10,1.60))]
for i,(x,z) in enumerate([(-1.15,1.57),(-1.15,4.47),(-4.35,1.57),(-4.35,4.47)]):
    gallery_parts.append((65104+i,'Mill gallery upright',(x,4.55,z),(.12,4.55,.12)))
gallery_parts += [(65108,'Mill gallery outer rail',(-4.35,8.85,3.02),(.08,.08,1.50)),
    (65109,'Mill gallery front rail',(-2.75,8.85,4.47),(1.68,.08,.08)),
    (65110,'Mill gallery back rail',(-2.75,8.85,1.57),(1.68,.08,.08))]
for id,name,c,h in gallery_parts:
    if upto(1 if 'rail' in name else 2):box(name,c,h,wood_mat,.015)
    x,y,z=c;hx,hy,hz=h
    vs=[(x+sx*hx,y+sy*hy,z+sz*hz) for sx,sy,sz in
        [(-1,-1,-1),(1,-1,-1),(1,-1,1),(-1,-1,1),(-1,1,-1),(1,1,-1),(1,1,1),(-1,1,1)]]
    solid_record(id,vs,BOX_FACES)
farm_place(start,solid_start,88,21,2)

# The Redbrand quarry's three closed tents and four supply crates (#1195). Cloth folds are visual;
# each tent's simplified filled prism supplies stable-ID collision independently of them.
cv,cu=np.mgrid[0:N,0:N]/N
weave=.5+.018*np.sin(cu*math.tau*128)*np.sin(cv*math.tau*128)+.02*noise
cloth_base=.43+.07*noise+.035*np.sin(cu*math.tau*3)*np.cos(cv*math.tau*2)
cloth=material('weathered-canvas',np.stack([cloth_base,cloth_base*.90,cloth_base*.72],axis=2),weave,.97,1.5)
seam=flat('canvas binding',(.28,.23,.15))
camp=json.loads((ROOT/'content/greyhaven/landscape.json').read_text())['redbrandCamp']
camp_tents=[(tent['id'],*tent['at'],camp['base'],tent['quarter']) for tent in camp['shelters']]
# The Hollow's three tents and supply crates, then the Redbrand camp's tents and stockade.
for id,x,z,base,quarter in [(420,-2.5,-127,11,0),(421,0.5,-100.5,11,2),(422,-12.5,-126.5,11,0)]+camp_tents:
    PIECE='hollow' if id in (420,421,422) else 'redbrand'
    start,solid_start=len(objects),len(collision)
    section=[(-1.5,0),(1.5,0),(1.5,.35),(0,2.2),(-1.5,.35)]
    vs=[(xx,yy,zz) for zz in [-1.5,1.5] for xx,yy in section]
    fs=[(4,3,2,1,0),(5,6,7,8,9)]+[(j,(j+1)%5,(j+1)%5+5,j+5) for j in range(5)]
    solid_record(id,vs,fs)
    # Low canvas skirts and closed end flaps follow the same contact footprint; far off the
    # prism's own slopes stand for the draped canvas.
    mesh('Hollow tent canvas skirt',vs,[fs[2],fs[3],fs[-1]]+(fs[4:6] if LEVEL>=2 else []),cloth)
    mesh('Hollow tent closed flaps',vs,fs[:2],cloth)
    for side in [-1,1] if upto(1) else []:
        vs=[];rows,cols=(8,7) if LEVEL==0 else (4,3)
        for r in range(rows+1):
            zz=-1.5+3*r/rows
            for c in range(cols+1):
                t=c/cols;xx=side*1.5*t
                fold=.025*math.sin(t*math.pi)*math.sin(zz*math.pi*3)**2
                yy=2.2-1.85*t+fold
                vs.append((xx,yy,zz))
        fs=[]
        for r in range(rows):
            for c in range(cols):
                a=r*(cols+1)+c;face=(a,a+1,a+cols+2,a+cols+1);fs.append(face[::-1] if side>0 else face)
        mesh('Hollow tent draped canvas',vs,fs,cloth)
    for zz in [-1.48,1.48] if upto(1) else []:
        beam('Hollow tent ridge pole',(0,0,zz),(0,2.2,zz),.035,wood_mat)
        if upto(0):
            for side in [-1,1]:beam('Hollow tent bound seam',(side*1.5,.35,zz),(0,2.2,zz),.018,seam)
    if upto(0):
        beam('Hollow tent closed flap seam',(0,.04,1.515),(0,2.17,1.515),.012,seam)
        beam('Hollow tent ridge binding',(0,2.2,-1.5),(0,2.2,1.5),.018,seam)
    farm_place(start,solid_start,x,z,quarter,base)

PIECE='hollow'
for x,z in [(7.5,-107.5),(7.5,-106.3),(6.3,-106.9),(5.5,-119.5)]:
    start,solid_start=len(objects),len(collision)
    if upto(2):box('Hollow supply crate boards',(0,.5,0),(.475,.5,.475),wood_mat,.018)
    for side in [-1,1] if upto(1) else []:
        for axis in [-1,1]:
            box('Hollow crate corner',(side*.455,.5,axis*.455),(.045,.5,.045),wood_mat,.01)
        for y in [.055,.945] if upto(0) else []:
            box('Hollow crate front rim',(0,y,side*.455),(.5,.055,.045),wood_mat)
            box('Hollow crate side rim',(side*.455,y,0),(.045,.055,.5),wood_mat)
        beam('Hollow crate diagonal',(-.40,.14,side*.49),(.40,.86,side*.49),.028,wood_mat)
        if upto(0):
            for xx in [-.43,.43]:
                for yy in [.14,.86]:box('Hollow crate iron nail',(xx,yy,side*.495),(.018,.018,.005),iron)
    farm_place(start,solid_start,x,z,0)

# The north-side hideout follows the low cave shoulder, leaving a six-metre gate.
# Decorative log tips are separate from the closed low-detail collision prisms.
PIECE='redbrand'
for segment in camp['palisades']:
    ax,az=segment['from'];bx,bz=segment['to'];base=camp['base']
    dx,dz=bx-ax,bz-az;length=math.hypot(dx,dz);nx,nz=-dz/length*.16,dx/length*.16
    outline=[(ax+nx,az+nz),(bx+nx,bz+nz),(bx-nx,bz-nz),(ax-nx,az-nz)]
    vs=[(x,y,z) for y in [base-.15,base+2.25] for x,z in outline]
    solid_record(segment['id'],vs,BOX_FACES)
    count=math.ceil(length/.28)
    if LEVEL>=2:
        stockade_run('Redbrand stockade run',(ax,az),(bx,bz),.155,base-.15,base+2.05,.28,count+1 if LEVEL==2 else math.ceil((count+1)/3),wood_mat)
    for i in range(count+1 if LEVEL<2 else 0):
        t=i/count;x,z=ax+dx*t,az+dz*t
        height=2.20+.09*math.sin(i*2.3+segment['id'])
        if LEVEL==0:
            cylinder('Redbrand sharpened stockade',(x,base-.15,z),.155,height,wood_mat,7)
            cylinder('Redbrand pointed stockade crown',(x,base+height-.15,z),.155,.28,wood_mat,7,tip=0)
        else:
            sharpened_log('Redbrand sharpened stockade',(x,base-.15,z),.155,height,.28,wood_mat,7)
    if upto(2):
        for y in [base+.6,base+1.6]:beam('Redbrand stockade binding rail',(ax,y,az),(bx,y,bz),.065,wood_mat)
# Reuse the game's animated fire and light. This preview is intentionally outside the
# exported static bundle, so it cannot duplicate the shared presentation flame/ring.
x,z=camp['fire']['at'];base=camp['base'];n=12
vs=[(x+.65*math.sin(i*math.tau/n),y,z+.65*math.cos(i*math.tau/n)) for y in [base-.05,base+.15] for i in range(n)]
fs=[tuple(range(n-1,-1,-1)),tuple(range(n,2*n))]+[(i,(i+1)%n,(i+1)%n+n,i+n) for i in range(n)]
solid_record(camp['fire']['id'],vs,fs)
preview_fire=mesh('Redbrand campfire authoring preview',vs,fs,stone_mat)
objects.remove(preview_fire)

# The deeper public-cave threshold stays sealed. Dress its unchanged solid footprint with
# closed oak boards and heavy braces, rather than suggesting an open continuation.
PIECE='threshold'
box('Greyfang sealed timber threshold',(79.6,12.75,-138),(.3,1.75,2),wood_mat,.025)
if upto(2):
    for z in [-139.85,-136.15]:box('Greyfang threshold upright',(79.325,12.75,z),(.025,1.75,.12),wood_mat)
    for y in [11.15,14.35]:box('Greyfang threshold header',(79.325,y,-138),(.025,.13,1.95),wood_mat)
if upto(1):
    beam('Greyfang threshold diagonal',(79.31,11.3,-139.7),(79.31,14.2,-136.3),.07,wood_mat)
    for z in [-139.6,-136.4]:
        for y in [11.4,14.1]:box('Greyfang threshold iron strap',(79.29,y,z),(.015,.06,.24),iron)

# The brook crossing dresses the existing deck, rails and approach ramp bodies. The
# shared procedural bridge remains the fallback until the settlement art is ready.
def bridge_grain(obj,axis):
    along=Vector((axis[0],-axis[2],axis[1])).normalized();data=obj.data
    uv=data.uv_layers.active;tile=wood_mat['tile_metres']
    for face in data.polygons:
        across=along.cross(face.normal)
        if across.length<.001:continue
        across.normalize()
        for loop in face.loop_indices:
            co=data.vertices[data.loops[loop].vertex_index].co
            uv.data[loop].uv=(co.dot(across)/tile,co.dot(along)/tile)

PIECE='bridge'
for i in range(40) if LEVEL<2 else []:
    z=30.05+i*.1
    plank=box('Brook weathered deck plank',(0,.065,z),(1.5,.055,.046),wood_mat,.006)
    bridge_grain(plank,(1,0,0))
    if upto(0):
        for x in [-1.27,1.27]:cylinder('Brook deck iron peg',(x,.121,z),.018,.006,iron,6)
if LEVEL>=2:
    # Far off the deck is one board.
    bridge_grain(box('Brook deck',(0,.065,32),(1.5,.055,2),wood_mat),(1,0,0))
for x in [-1.8,1.8]:
    for z in [30,31,32,33,34] if upto(2) else []:
        post=box('Brook fitted oak post',(x,.49,z),(.10,.71,.10),wood_mat,.015)
        bridge_grain(post,(0,1,0))
        if upto(0):
            for y in [.25,1.08]:box('Brook post iron collar',(x,y,z),(.105,.035,.105),iron)
            for y in [.50,1.05]:box('Brook rail iron pin',(x+math.copysign(.085,x),y,z),(.012,.025,.025),iron)
    for y in [.50,1.05]:
        rail=box('Brook oak handrail',(x,y,32),(.07,.06,2.3),wood_mat,.012)
        bridge_grain(rail,(0,0,1))
    for z in [30,31,32,33] if upto(1) else []:
        a=(x,.30,z+.08);b=(x,1.02,z+.92)
        brace=beam('Brook rail diagonal',a,b,.035,wood_mat)
        bridge_grain(brace,tuple(b[i]-a[i] for i in range(3)))
for z in [30,31,32,33,34] if upto(1) else []:
    bearer=box('Brook outrigger crossbearer',(0,-.12,z),(1.95,.10,.12),wood_mat,.015)
    bridge_grain(bearer,(1,0,0))
for x in [-1.2,1.2] if upto(1) else []:
    stringer=box('Brook timber stringer',(x,-.12,32),(.10,.08,2.05),wood_mat)
    bridge_grain(stringer,(0,0,1))
for south in [False,True]:
    vs=[(-1.5,0,28),(1.5,0,28),(1.5,0,30),(-1.5,0,30),(-1.5,.12,30),(1.5,.12,30)]
    if south:vs=[(x,y,64-z) for x,y,z in vs]
    ramp=mesh('Brook approach frame',vs,[(0,3,2,1),(3,4,5,2),(0,4,3),(1,2,5)],wood_mat)
    bridge_grain(ramp,(0,0,1))
    for i in range(20) if upto(1) else []:
        a,b=28+i*.1+.004,28+(i+1)*.1-.004
        board=[(x,.06*(z-28)-drop,64-z if south else z)
            for drop in [.025,0] for x,z in [(-1.5,a),(1.5,a),(1.5,b),(-1.5,b)]]
        plank=mesh('Brook sloped approach plank',board,BOX_FACES,wood_mat)
        bridge_grain(plank,(1,0,0))
    if upto(2):box('Brook bedded stone sill',(0,-.12,36 if south else 28),(1.52,.12,.12),stone_mat,.02)

# The fern bed north of the north wall is the old-growth kit's ferns now, placed as world
# dressing (content/greyhaven/dressing/outpost.json, #1742).

# Short brook turf is shared instanced presentation geometry. The former isolated
# garden/bank blade clumps are removed from this static architecture bundle.

# Apply bevels and join each piece by material for compact, standard static glTFs, the
# materials in one order (the coarser levels lack only some of them).
import bmesh
ORDER=[stone_mat,wood_mat,slate_mat,red_mat,cloth,trim,dark,iron,blue,gold,rope_mat,warm_window,seam]
PIECES=['keep','palisade-north','palisade-south','palisade-west','palisade-east','mill','well',
    'bridge','barn','windmill','hollow','redbrand','threshold']
assert {o['piece'] for o in objects}<=set(PIECES)
assert all(o.data.materials[0] in ORDER for o in objects)
options=bpy.ops.export_scene.gltf.get_rna_type().properties['export_format'].enum_items
formats=[v.identifier for v in options]
if not formats:
    try: bpy.ops.export_scene.gltf(export_format='DISCOVER_FORMATS')
    except TypeError as error:
        import re
        formats=re.findall(r"'([^']+)'",str(error))
fmt=next(v for v in formats if 'SEPARATE' in v)
depsgraph=bpy.context.evaluated_depsgraph_get()
def file_name(piece,level):
    return piece if level==0 else f'{piece}-lod{level}'
for piece in PIECES:
    parts=[o for o in objects if o['piece']==piece]
    mats=[m for m in ORDER if any(o.data.materials[0]==m for o in parts)]
    bm=bmesh.new()
    for o in parts:
        evaluated=o.evaluated_get(depsgraph);data=evaluated.to_mesh()
        first=len(bm.faces);bm.from_mesh(data);evaluated.to_mesh_clear()
        bm.faces.ensure_lookup_table()
        for face in bm.faces[first:]:face.material_index=mats.index(o.data.materials[0])
    # Recalculate outside normals explicitly after the Y-up to Z-up transformation.
    bmesh.ops.recalc_face_normals(bm,faces=list(bm.faces))
    data=bpy.data.meshes.new('Greyhaven fort '+piece);bm.to_mesh(data);bm.free()
    for m in mats:data.materials.append(m)
    joined=bpy.data.objects.new('Greyhaven fort '+piece,data);collection.objects.link(joined)
    bpy.ops.object.select_all(action='DESELECT');joined.select_set(True)
    bpy.context.view_layer.objects.active=joined
    bpy.ops.export_scene.gltf(filepath=str(OUT/(file_name(piece,LEVEL)+'.gltf')),export_format=fmt,use_selection=True,use_active_scene=True,export_yup=True,export_animations=False,export_extras=False)

# One declaration for the existing static bundle loaders, from every level's files present,
# and the levels of detail the native client selects by (the nature descriptor's format,
# `mmorpg_presentation::lod`): each piece in its own sphere, a level until it shrinks under
# its `minScreenSize`, about twice as far each time.
def triangles(gltf):
    return sum(gltf['accessors'][p['indices']]['count']//3 for m in gltf['meshes'] for p in m['primitives'])
def resources(gltf):
    uris=[v['uri'] for key in ['buffers','images'] for v in gltf.get(key,[]) if 'uri' in v]
    return [dict(path=p,byteLength=(OUT/p).stat().st_size,sha256=hashlib.sha256((OUT/p).read_bytes()).hexdigest()) for p in sorted(set(uris))]
TAN=math.tan(math.radians(30))
assets,described=[],[]
for piece in PIECES:
    levels=[]
    for level in range(LEVELS):
        path=OUT/(file_name(piece,level)+'.gltf')
        if path.exists():levels.append((level,path.name,json.loads(path.read_text())))
    if not levels or levels[0][0]!=0:continue
    key='greyhaven.fort.'+piece
    for level,path,gltf in levels:
        assets.append(dict(key=key,variant='default' if level==0 else f'lod{level}',path=path,
            observations=dict(triangles=triangles(gltf)),resources=resources(gltf)))
    positions=[a for m in levels[0][2]['meshes'] for p in m['primitives'] for a in [levels[0][2]['accessors'][p['attributes']['POSITION']]]]
    low=[min(a['min'][i] for a in positions) for i in range(3)]
    high=[max(a['max'][i] for a in positions) for i in range(3)]
    centre=[round((low[i]+high[i])/2,3) for i in range(3)]
    radius=round(math.dist(low,high)/2,3)
    # The full art to 40 m past the piece's own size, then double the distance per level.
    near=1.2*radius+40
    described.append(dict(key=key,bounds=dict(min=[round(v,3) for v in low],max=[round(v,3) for v in high]),
        triangles=triangles(levels[0][2]),lods=dict(boundingSphere=dict(center=centre,radius=radius),levels=[
            dict(variant='default' if level==0 else f'lod{level}',triangles=triangles(gltf),
                minScreenSize=0 if index==len(levels)-1 else round(radius/(near*2**index*TAN),4),
                referenceMaxDistance=None if index==len(levels)-1 else round(near*2**index))
            for index,(level,path,gltf) in enumerate(levels)])))
descriptor=dict(schema='greyhaven-fort-lods',units='metre',up='+Y',handedness='right',
    lodSelection=dict(metric='projected-bounding-sphere-height-fraction',referenceFovYDegrees=60),
    assets=described)
(OUT/'descriptor.json').write_text(json.dumps(descriptor,indent=2)+'\n')
data=(OUT/'descriptor.json').read_bytes()
assets[0]['attachments']=[dict(name='greyhaven-fort-descriptor',path='descriptor.json',mediaType='application/json',
    byteLength=len(data),sha256=hashlib.sha256(data).hexdigest())]
manifest=dict(assets=assets,authoring='content/greyhaven/authoring/fortifications.py',license='MIT',coordinateSystem='right-handed-y-up',unit='metre')
(OUT/'manifest.json').write_text(json.dumps(manifest,indent=2)+'\n')
# The basin crags (65030-65032), basin buttresses (65094-65102), brook spurs (65128-65136) and
# Stillwater shore rocks (65070-65093) are world dressing now (#683):
# content/greyhaven/dressing/vale.json places the crag kit's outcrops and talus. collision.py
# generates their collision, and this bundle's, from the art: rerun it after this script.
for asset in assets:print('Authored',asset['key'],asset['variant'],asset['observations']['triangles'],'triangles')

# Authoring-only preview of the existing shared animated sail assembly; excluded from glTF.
# The game keeps Motion::Sail and reduced-motion behaviour in mmorpg-presentation.
preview_name='Millbrook sails - game animation preview'
old=bpy.data.collections.get(preview_name)
if old:
    for obj in list(old.objects):bpy.data.objects.remove(obj,do_unlink=True)
    bpy.data.collections.remove(old)
collection=bpy.data.collections.new(preview_name);bpy.context.scene.collection.children.link(collection)
canvas=flat('sail linen preview',(.65,.58,.44))
start,solid_start=len(objects),len(collision)
box('Mill animated hub preview',(0,8.9,2.85),(.32,.32,.22),wood_mat)
for arm in range(4):
    a=arm*math.pi/2;begin=len(objects)
    box('Mill sail spar preview',(0,12.0,2.90),(.1,3.1,.1),wood_mat)
    box('Mill sail linen preview',(.62,12.5,2.93),(.5,2.3,.03),canvas)
    for y in [1.6,2.8,4.,5.2]:box('Mill sail lath preview',(.62,8.9+y,2.97),(.56,.04,.03),wood_mat)
    for obj in objects[begin:]:
        for v in obj.data.vertices:
            x,y=v.co.x,v.co.z-8.9;v.co.x=x*math.cos(a)-y*math.sin(a);v.co.z=8.9+x*math.sin(a)+y*math.cos(a)
farm_place(start,solid_start,88,21,2)
