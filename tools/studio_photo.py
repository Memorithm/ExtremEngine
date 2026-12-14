"""Offline closeup of a Studio workshop negative. Run inside Blender 4.3.
This is a photographic presentation of the pool, not a second simulation.
"""
import argparse
import math
import sys
from pathlib import Path
from collections import defaultdict
from math import sin, cos, pi, tau
from random import Random

import bpy
import numpy as np
from mathutils import Vector

def arguments():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("negative", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--lens", choices=("spray", "shore", "pool"), default="spray")
    parser.add_argument("--width", type=int, default=1920)
    parser.add_argument("--samples", type=int, default=64)
    parser.add_argument("--blend", type=Path)
    a = parser.parse_args(sys.argv[sys.argv.index("--") + 1:])
    if not (320 <= a.width <= 4096 and 1 <= a.samples <= 1024):
        parser.error("invalid size or sample count")
    for p, ext in [(a.output, ".png"), (a.blend, ".blend")]:
        if p and (p.suffix.lower() != ext or p.exists() or p.is_symlink()):
            parser.error("expected a fresh " + ext + " output")
    return a

def read_file(path):
    if path.stat().st_size > 8000000:
        raise ValueError("unreasonable input size")
    lengths = dict(EX14=10, H=128, V=6, F=3, Drop=6, Crown=6,
                   Olive=11, Wood=11, Stone=11, Steel=11, Sand=11, Glass=11)
    rows = defaultdict(list)
    for line in path.read_text("ascii").splitlines():
        key, *vals = line.split()
        if key not in lengths or len(vals) != lengths[key]:
            raise ValueError("unknown or malformed row")
        fields = tuple(map(float, vals))
        if not all(abs(v) <= 100000 for v in fields):
            raise ValueError("invalid values")
        rows[key].append(fields)
    if (len(rows["EX14"]) != 1 or rows["EX14"][0][1:3] != (128, 64)
            or len(rows["H"]) != 64 or len(rows["Drop"]) > 300
            or len(rows["Crown"]) > 6 or not 1 <= len(rows["V"]) <= 65000
            or not 1 <= len(rows["F"]) <= 90000):
        raise ValueError("invalid workshop dimensions")
    if any(not (i.is_integer() and 0 <= i < len(rows["V"])) for t in rows["F"] for i in t):
        raise ValueError("invalid triangle")
    for key in ["Wood","Steel","Olive","Sand","Glass","Stone"]:
        if len(rows[key]) > 128 or any(min(b[4:7]) <= 0 or max(b[4:7]) > 50 for b in rows[key]):
            raise ValueError("invalid solids")
    return rows

args = arguments()
data = read_file(args.negative)
tick, _, _, cx, cy, cz, width, depth, wx, wz = data["EX14"][0]
if not 0 < width <= 30 or not 0 < depth <= 30:
    raise ValueError("invalid water extent")
rng = Random(48541)
bpy.ops.wm.read_factory_settings(use_empty=True)
sc = bpy.context.scene
sc.render.engine = 'CYCLES'
sc.cycles.device = 'CPU'
sc.cycles.samples = args.samples
sc.cycles.use_denoising = False
sc.cycles.use_adaptive_sampling = False
sc.cycles.max_bounces = 10
sc.cycles.transmission_bounces = 9
sc.cycles.diffuse_bounces = 2
sc.cycles.glossy_bounces = 4
sc.cycles.sample_clamp_indirect = 6
sc.cycles.caustics_reflective = False
sc.cycles.caustics_refractive = False
sc.render.resolution_x = args.width
sc.render.resolution_y = round(args.width * 0.625)
sc.render.resolution_percentage = 100
sc.render.image_settings.file_format = "PNG"
sc.render.image_settings.color_mode = 'RGB'
sc.render.image_settings.color_depth = '16'
sc.render.filepath = str(args.output.resolve())
sc.view_settings.view_transform = "AgX"
sc.view_settings.look = "AgX - Medium High Contrast"
sc.view_settings.exposure = -0.65

def obj(name, mesh):
    o = bpy.data.objects.new(name, mesh)
    sc.collection.objects.link(o)
    return o

def geo(name, vertices, faces, mat, smooth=True):
    mesh = bpy.data.meshes.new(name)
    mesh.from_pydata(vertices, [], faces)
    mesh.materials.append(mat)
    mesh.update()
    if smooth:
        mesh.polygons.foreach_set('use_smooth', np.ones(len(faces), dtype=bool))
    return obj(name, mesh)

def connect(tree, socket, value):
    if isinstance(value, bpy.types.NodeSocket):
        tree.links.new(value, socket)
    else:
        socket.default_value = value

def node(tree, typ, **ports):
    n = tree.nodes.new("ShaderNode"+typ)
    for key, value in ports.items():
        connect(tree, n.inputs[key.replace("_", " ")], value)
    return n

def material(name):
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    t = m.node_tree
    t.nodes.clear()
    return m, t, node(t, "OutputMaterial")

def mix(t, a, b, weight):
    n = node(t,"MixRGB")
    for i, val in enumerate([weight,a,b]):
        connect(t,n.inputs[i],val)
    return n.outputs[0]

def surface(name, low, high, rough, metal=0, grain=(1,1,1)):
    m,t,out = material(name)
    co = node(t,"TexCoord").outputs['Object']
    pt = node(t,"Mapping",Vector=co, Scale=grain).outputs[0]
    coarse = node(t,"TexNoise",Vector=pt,Scale=4.2,Detail=7.,Roughness=.7,Distortion=.23).outputs[0]
    fine = node(t,"TexNoise",Vector=pt,Scale=173.,Detail=4.,Roughness=.65).outputs[0]
    ramp = node(t,"ValToRGB", Fac=coarse)
    for e, pos, col in zip(ramp.color_ramp.elements,[.29,.71],[low,high]):
        e.position, e.color = pos, (*col,1)
    bump = node(t,"Bump",Strength=.56,Distance=.0021,Height=fine)
    n = node(t,"Bump",Strength=.37,Distance=.016,Height=coarse,Normal=bump.outputs[0])
    gloss = mix(t, (rough*.36,)*3+(1,), (rough*1.52,)*3+(1,),fine)
    bs = node(t,"BsdfPrincipled",Base_Color=ramp.outputs[0], Metallic=metal,
              Roughness=gloss,Normal=n.outputs[0])
    connect(t,out.inputs[0],bs.outputs[0])
    return m

stone = surface("Travertin",(.105,.081,.064),(.55,.47,.36),.55)
wood = surface("Chêne",(.037,.011,.003),(.48,.205,.065),.41,0,(.58,18,24))
steel = surface("Inox brossé",(.18,.16,.135),(.6,.65,.7),.26,1,(1,1,28))
sand = surface("Sable",(.14,.08,.04),(.56,.38,.17),.8)
bottom = surface("Bassin",(.014,.035,.045),(.073,.135,.17),.52)
tree, t, out = material("Olivier")
colors = node(t,"VertexColor")
colors.layer_name = 'Tints'
bs = node(t,"BsdfPrincipled",Base_Color=colors.outputs[0],Roughness=.57)
connect(t,out.inputs[0],bs.outputs[0])

def liquid(name, pool):
    m,t,out = material(name)
    co = node(t,"TexCoord").outputs['Object']
    tex = node(t,"TexNoise",Vector=co,Scale=37 if pool else 72,Detail=3.,Roughness=.54)
    bump = node(t,"Bump",Height=tex.outputs[0],Distance=.0016 if pool else .0007,Strength=.29)
    glass = node(t,"BsdfGlass",Color=(.993,1,1,1),Roughness=.007,IOR=1.333,Normal=bump.outputs[0])
    # Straight-through shadow rays avoid black shadows without a caustic solver.
    path = node(t,"LightPath").outputs["Is Shadow Ray"]
    trans = node(t,"BsdfTransparent", Color=(.84,.94,.98,1) if pool else (.98,.99,1.,1))
    sh = node(t,"MixShader",Fac=path)
    connect(t,sh.inputs[1],glass.outputs[0])
    connect(t,sh.inputs[2],trans.outputs[0])
    connect(t,out.inputs[0],sh.outputs[0])
    if pool:
        absorption = node(t,"VolumeAbsorption",Color=(.17,.79,.85,1),Density=.41)
        connect(t,out.inputs[1],absorption.outputs[0])
    return m

water = liquid("Eau",True)
spray = liquid("Embruns",False)
foam,t,out = material("Air")
connect(t,out.inputs[0],node(t,"BsdfPrincipled",Base_Color=(.73,.88,.92,1),Roughness=.26).outputs[0])

# Right-handed Y-up to right-handed Z-up.
def place(x,y,z):
    return (x,-z,y)

def block(name, center, size, mat, bevel=.006, rotation=(1,0,0,0)):
    x,y,z = size
    v = [(i*x/2,j*y/2,k*z/2) for k in (-1,1) for j in (-1,1) for i in (-1,1)]
    f = [(0,2,3,1),(4,5,7,6),(0,1,5,4),(1,3,7,5),(3,2,6,7),(2,0,4,6)]
    o = geo(name,v,f,mat,False)
    o.location = center
    o.rotation_mode = 'QUATERNION'
    o.rotation_quaternion = rotation
    b = o.modifiers.new("Arêtes", "BEVEL")
    b.width, b.segments, b.harden_normals = min(bevel,min(size)*.2),4,True
    o.modifiers.new("Normales","WEIGHTED_NORMAL")
    return o

verts = [place(*v[:3]) for v in data["V"]]
tris = [tuple(map(int,f)) for f in data["F"]]
first = geo("Olivier",verts,tris,tree)
attr = first.data.color_attributes.new(name="Tints",type="FLOAT_COLOR",domain="POINT")
attr.data.foreach_set("color",np.array([(*v[3:],1) for v in data["V"]],dtype='f').ravel())
for i, (_,x,y,z,w,h,d,r,a,b,c) in enumerate(sorted(data["Olive"])):
    stem = obj("Olivier",first.data) if i else first
    stem.location = place(x,y,z)
    stem.scale = (w,d,h)
    stem.rotation_mode = 'QUATERNION'
    stem.rotation_quaternion = (r,a,-c,b)

for key, mat in dict(Stone=stone,Wood=wood,Steel=steel,Sand=sand).items():
    for moving,x,y,z,w,h,d,r,a,b,c in sorted(data[key]):
        if key=="Stone" and y < 0:
            mat0 = bottom
        else:
            mat0 = mat
        tile = not moving and h>.6 and (key=="Wood" or key=="Stone") and y>.1
        nx = math.ceil(w/1.1) if tile else 1
        ny = math.ceil(d/(.16 if key=="Wood" else .62)) if tile else 1
        gap = .0025 if tile else 0
        for i in range(nx):
            for j in range(ny):
                pos = (x+w*((i+.5)/nx-.5),-z+d*((j+.5)/ny-.5),y)
                block(key,pos,(w/nx-gap,d/ny-gap,h),mat0,.014 if moving else .0035,(r,a,-c,b))

# Base waves are the simulation grid. Interpolate, then add optical capillary detail.
def grid_faces(nx,ny):
    return [(k,k+nx,k+nx+1,k+1) for j in range(ny-1) for k in range(j*nx,(j+1)*nx-1)]

def surface_grid():
    field = np.array(data['H'])
    nx,ny = 510,380
    xs = np.linspace(cx-width/2,cx+width/2,nx)
    zs = np.linspace(cz-depth/2,cz+depth/2,ny)
    x,z = np.meshgrid(xs,zs)
    u = np.linspace(0,127,nx)
    v = np.linspace(0,63,ny)
    rows = np.array([np.interp(u,np.arange(128),row) for row in field])
    y = cy+np.array([np.interp(v,np.arange(64),col) for col in rows.T]).T
    for _ in range(3):
        y[1:-1,1:-1] = (y[:-2,1:-1]+y[2:,1:-1]+y[1:-1,:-2]+y[1:-1,2:]+y[1:-1,1:-1]*4.)/8
    for i in range(19):
        k = 18 * 1.15**i
        a = rng.uniform(-1.3,1.3)
        y += (.031/k)*np.sin(k*(x*cos(a)+z*sin(a))+rng.random()*tau)
    for px,_,pz,rad,age,energy in data["Crown"]:
        d = np.hypot(x-px,z-pz)+.008*np.sin(39*z+8*x)
        front = rad*(1.02+.94*age)
        y += .028*np.sin(50*(d-front))*np.exp(-8*np.abs(d-front))*energy
    geo("Grille de vagues",np.stack((x,-z,y),axis=2).reshape(-1,3).tolist(),grid_faces(nx,ny),water)

    return y

waterline = surface_grid()

def interface(x,y):
    # Anchor the aerated band to the deformed water, not the resting plane.
    ny,nx = waterline.shape
    i = round(((x-cx)/width+.5)*(nx-1))
    j = round(((-y-cz)/depth+.5)*(ny-1))
    if 0 <= i < nx and 0 <= j < ny:
        return waterline[j,i]
    return None

# Batch droplets into a single mesh. Small satellites and the rim filaments
# are interpolated detail, not independent physics bodies.
class Beads:
    def __init__(self):
        self.v, self.f = [], []
    def add(self,point,r,stretch=1.,detail=5):
        x,y,z = point
        n = detail
        base = len(self.v)
        self.v.append((x,y,z-r*stretch))
        for j in range(1,n):
            d = r*sin(pi*j/n)
            for i in range(2*n):
                a = tau*i/(2*n)
                self.v.append((x+d*cos(a),y+d*sin(a),z-r*stretch*cos(pi*j/n)))
        top = len(self.v)
        self.v.append((x,y,z+r*stretch))
        for i in range(2*n):
            k = (i+1)%(2*n)
            self.f.append((base,base+1+k,base+1+i))
            self.f.append((top,top-2*n+i,top-2*n+k))
            for j in range(n-2):
                h = base+1+j*2*n
                self.f.append((h+i,h+k,h+k+2*n,h+i+2*n))
    def mesh(self, name, mat):
        if self.f:
            geo(name,self.v,self.f,mat)

drops = Beads()
air = Beads()
for px,py,pz,r,_,_ in data["Drop"]:
    drops.add(place(px,py,pz),r*.59,rng.uniform(.88,1.56),7)
    for i in range(9):
        x,y,z = [rng.gauss(q,r*2.7) for q in (px,py,pz)]
        drops.add(place(x,y,z),r*rng.uniform(.039,.21),rng.uniform(.8,2.),3)

def sheet(x,y,z,rad,age,energy):
    peak = 4*age*(1-age)
    height = (.22+.79*energy)*peak*min(.66,rad*1.63)
    base = rad*(1.02+.94*age)
    n,m = 840,38
    v,f = [],[]
    def direction(a):
        return cos(a),sin(a)
    for i in range(n):
        a = i*tau/n
        dx,dz = direction(a)
        q = a+1.5*x
        ridge = (.42+.21*sin(4*q+sin(q*5))+.09*sin(13*q-2)
                 +.065*sin(21*q+1)+.05*sin(33*q+1.7*sin(q*7)))
        tip = max(0,sin(26*q+2.7*sin(7*q)))**8
        edge = height*max(.095,ridge+.21*tip+.05*sin(54*q)+.035*sin(122*q))
        flare = rad*(.38*peak+.09*sin(11*q)+.19*cos(5*q)+.12*tip)
        def p(h):
            ripple = sin(77*q+5*h+sin(11*q))+.46*sin(119*q-7*h)+.32*sin(182*q+12*h)
            radius = base+flare*h**1.45+.027*sin(q*9+2*h)+(.013+.010*h)*ripple+.009*sin(q*17+10*h)
            rise = -.143*(1-h)+edge*h+.018*sin(q*30-7*h)+.008*sin(q*92-4*h)
            drift = age**2*h*.058
            return place(x+dx*radius+wx*drift,y+rise,z+dz*radius+wz*drift)
        for j in range(m):
            h = j/(m-1)
            v.append(p(h))
            if j:
                k = i*m+j
                l = ((i+1)%n)*m+j
                f.append((k-1,k,l,l-1))
        if i%2 == 0:
            drops.add(p(1.),.006+rng.random()*.004,1.1,3)
        if i%2==0:
            pt = p(1.+rng.expovariate(4.5))
            drops.add(pt,rng.uniform(.001,.007),rng.uniform(.92,2.1),4)
        for _ in range(6):
            pos = p(rng.uniform(.23,1.32))
            drops.add((pos[0]+rng.gauss(0,.044),pos[1]+rng.gauss(0,.042),pos[2]+rng.gauss(.035,.081)),
                      rng.uniform(.00065,.0042),rng.uniform(.8,2.4),3)
        for _ in range(7):
            pt = p(rng.uniform(.18,.48))
            ax,ay = pt[0]+rng.gauss(0,.053),pt[1]+rng.gauss(0,.052)
            level = interface(ax,ay)
            if level is not None:
                air.add((ax,ay,level+rng.gauss(.002,.006)),rng.uniform(.001,.006),1.,3)
    o = geo("Lèvre liquide",v,f,spray)
    solid = o.modifiers.new("Film","SOLIDIFY")
    solid.thickness=.0045
for crown in data["Crown"]:
    sheet(*crown)
drops.mesh("Gouttelettes",spray)
air.mesh("Écume",foam)

# Bundled CC0 map by Greg Zaal, Poly Haven. Captured illumination,
# not a camera-facing background plate. The garden casts real shadows.
world = bpy.data.worlds.new("Sous-bois")
sc.world = world
world.use_nodes = True
t = world.node_tree
co = node(t,"TexCoord").outputs['Generated']
rot = node(t,"Mapping",Vector=co,Rotation=(0,0,1.34))
env = node(t,"TexEnvironment",Vector=rot.outputs[0])
path = Path(bpy.utils.system_resource("DATAFILES"))/"studiolights"/"world"/"sunrise.exr"
env.image = bpy.data.images.load(str(path))
env.image.pack()
connect(t,t.nodes.get("Background").inputs[0],env.outputs[0])
t.nodes.get("Background").inputs[1].default_value = 1.63

def light(name,kind,position,target,power,color,size):
    source = bpy.data.lights.new(name,kind)
    source.energy = power
    source.color = color
    if kind == "SUN":
        source.angle = size
    else:
        source.shape = 'DISK'
        source.size = size
    o = obj(name,source)
    o.location = position
    o.rotation_euler = (Vector(target)-Vector(position)).to_track_quat('-Z','Y').to_euler()
    return o

light("Soleil","SUN",(-3.55,3.2,1.4),(0,0,0),4.1,(1.,.74,.5),.042)
light("Ciel","AREA",(3,1,7),(1,-2,1),480,(.72,.88,1),5.)
light("Contre-jour","AREA",(-1.1,2.6,2.32),(2.7,-1.6,1),780,(1,.72,.39),1.2)
cam = obj("Optique",bpy.data.cameras.new("Plein format"))
sc.camera = cam
eye, target, focus, lens, aperture = {
    "spray": ((4.51,-3.39,1.18),(2.72,-1.6,1.22),(3.09,-2.02,1.12),38,1.48),
    "shore": ((1.85,-4.58,1.43),(1.18,-2.51,.986),(1.18,-2.81,1.06),54,3.2),
    "pool": ((3.76,-6.93,2.15),(1.92,-2.21,1.12),(1.32,-2.86,1.1),41,3.2),
}[args.lens]
cam.location=eye
direction = (Vector(target)-Vector(eye)).normalized()
cam.rotation_euler=direction.to_track_quat('-Z','Y').to_euler()
cam.data.lens = lens
cam.data.dof.use_dof = True
cam.data.dof.focus_distance = (Vector(focus)-Vector(eye)).dot(direction)
cam.data.dof.aperture_fstop = aperture
cam.data.dof.aperture_blades = 9
# Spatial filtering for builds lacking Open Image Denoise. Restrict its
# influence at contrast edges, then retain a fraction of the raw signal.
sc.use_nodes = True
comp = sc.node_tree
layer = comp.nodes.get("Render Layers")
raw = layer.outputs["Image"]
blur = comp.nodes.new("CompositorNodeBlur")
blur.filter_type = "GAUSS"
blur.size_x = blur.size_y = 2
comp.links.new(raw,blur.inputs[0])
b = comp.nodes.new("CompositorNodeBilateralblur")
b.sigma_space,b.sigma_color,b.iterations = 1.84,.22,2
comp.links.new(raw,b.inputs[0])
comp.links.new(blur.outputs[0],b.inputs[1])
m = comp.nodes.new("CompositorNodeMixRGB")
m.inputs[0].default_value = .84
comp.links.new(raw,m.inputs[1])
comp.links.new(b.outputs[0],m.inputs[2])
gl = comp.nodes.new("CompositorNodeGlare")
gl.glare_type = 'FOG_GLOW'
gl.quality = 'HIGH'
gl.size = 7
gl.threshold = 1.65
gl.mix = -.86
comp.links.new(m.outputs[0],gl.inputs[0])
comp.links.new(gl.outputs[0],comp.nodes.get("Composite").inputs[0])
# Keep the packed study editable without superposed shader nodes.
def arrange(tree):
    layers = {}
    def find(n, depth):
        if layers.get(n, -1) >= depth:
            return
        layers[n] = depth
        for input_socket in n.inputs:
            for link in input_socket.links:
                find(link.from_node, depth+1)
    for n in tree.nodes:
        if not any(o.is_linked for o in n.outputs):
            find(n,0)
    cols = defaultdict(int)
    for n, depth in layers.items():
        n.location = (450-330*depth,300-725*cols[depth])
        cols[depth] += 1

for graph in [comp,world.node_tree]+[mat.node_tree for mat in bpy.data.materials if mat.use_nodes]:
    arrange(graph)
for area in bpy.context.screen.areas:
    if area.type == "VIEW_3D":
        area.spaces.active.region_3d.view_perspective = "CAMERA"
if args.blend:
    bpy.ops.wm.save_as_mainfile(filepath=str(args.blend.resolve()),compress=True)
bpy.ops.render.render(write_still=True)
