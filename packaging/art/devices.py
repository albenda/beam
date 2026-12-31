# Draws the devices that Beam shows, one picture for each kind.
#   python devices.py macbook|mac|desktop|iphone|ipad OUT.png [pixels] [samples]
# Needs Blender's own Python module (pip install bpy).
import bpy, bmesh, sys, math, numpy as np
from mathutils import Vector, Matrix
what, out = sys.argv[1:3]
pixels = int(sys.argv[3]) if len(sys.argv) > 3 else 384
samples = int(sys.argv[4]) if len(sys.argv) > 4 else 64
bpy.ops.wm.read_factory_settings(use_empty=True)
S = bpy.context.scene; C = S.collection

def rgb(h):
    c = [int(h[i:i+2], 16)/255 for i in (1, 3, 5)]
    return [x/12.92 if x <= .04045 else ((x+.055)/1.055)**2.4 for x in c] + [1]

def mat(name, col, rough=.5, metal=0, **kw):
    m = bpy.data.materials.new(name); m.use_nodes = True
    b = m.node_tree.nodes['Principled BSDF']
    b.inputs['Base Color'].default_value = rgb(col)
    b.inputs['Roughness'].default_value = rough
    b.inputs['Metallic'].default_value = metal
    for k, v in kw.items(): b.inputs[k.replace('_', ' ')].default_value = v
    return m

def obj(bm, name, m, parent=None, at=(0, 0, 0), smooth=True):
    me = bpy.data.meshes.new(name); bm.to_mesh(me); bm.free()
    o = bpy.data.objects.new(name, me); C.objects.link(o); me.materials.append(m)
    if smooth: me.polygons.foreach_set('use_smooth', [True]*len(me.polygons)); me.set_sharp_from_angle(angle=math.radians(32))
    o.location = at; o.parent = parent
    return o

def outline(w, h, r, n=14):
    pts = []
    for cx, cy, a in ((w/2-r, h/2-r, 0), (-w/2+r, h/2-r, 90), (-w/2+r, -h/2+r, 180), (w/2-r, -h/2+r, 270)):
        for i in range(n+1):
            t = math.radians(a + 90*i/n); pts.append((cx+r*math.cos(t), cy+r*math.sin(t)))
    return pts

def slab(name, w, h, t, r, m, bev=.0015, seg=4, **kw):
    """A rounded plate, lying in XY, its top at z = t."""
    bm = bmesh.new()
    f = bm.faces.new([bm.verts.new((x, y, 0)) for x, y in outline(w, h, r)])
    ex = bmesh.ops.extrude_face_region(bm, geom=[f])
    bmesh.ops.translate(bm, verts=[v for v in ex['geom'] if isinstance(v, bmesh.types.BMVert)], vec=(0, 0, t))
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    if bev:
        es = [e for e in bm.edges if abs(e.verts[0].co.z-e.verts[1].co.z) < 1e-7]
        bmesh.ops.bevel(bm, geom=es, offset=bev, segments=seg, affect='EDGES', profile=.5)
    return obj(bm, name, m, **kw)

def screen(name, w, h, r, parent, at, strength):
    """The lit picture: Beam's cone of light."""
    W, H = 900, max(8, int(900*h/w))
    y, x = np.mgrid[0:H, 0:W]; u = (x/W-.5)*w; v = y/H*h     # v up from the bottom
    d = np.hypot(u, v+.0*h); ang = np.abs(np.arctan2(u, v+1e-6))
    half = math.radians(31); span = h
    edge = .030+.055*np.clip(d/span, 0, 1.4)                       # softer as it gets away from its source
    cone = 1/(1+np.exp((ang-half)/edge)); fall = 1/(1+(d/span*1.25)**1.7)
    vig = np.clip(1.12-.55*(np.abs(u)/(w/2))**2.2-.35*(v/h)**2, .25, 1.2)
    mist = np.exp(-d/span*1.7)
    c = np.array([.016, .050, .235])[None, None]*vig[..., None]
    c = c+mist[..., None]*np.array([.02, .10, .42])
    c = c+(cone*fall)[..., None]*np.array([.080, .262, .93])
    c = c+(cone*np.exp(-d/span*3.4))[..., None]*np.array([.22, .55, .55])
    c = c+np.exp(-(d/span*9)**1.3)[..., None]*np.array([.45, .65, .5])
    img = bpy.data.images.new(name, W, H, float_buffer=True); img.colorspace_settings.name = 'Linear Rec.709'
    img.pixels.foreach_set(np.dstack([c, np.ones((H, W))]).astype(np.float32).ravel())
    m = bpy.data.materials.new(name); m.use_nodes = True; nt = m.node_tree; N = nt.nodes
    b = N['Principled BSDF']; b.inputs['Base Color'].default_value = (0, 0, 0, 1); b.inputs['Roughness'].default_value = .18
    b.inputs['Specular IOR Level'].default_value = .25
    t = N.new('ShaderNodeTexImage'); t.image = img; t.extension = 'EXTEND'
    nt.links.new(t.outputs[0], b.inputs['Emission Color']); b.inputs['Emission Strength'].default_value = strength
    bm = bmesh.new(); f = bm.faces.new([bm.verts.new((a, c_, 0)) for a, c_ in outline(w, h, r)])
    uv = bm.loops.layers.uv.new()
    for l in f.loops: l[uv].uv = (l.vert.co.x/w+.5, l.vert.co.y/h+.5)
    return obj(bm, name, m, parent=parent, at=at, smooth=False)

def empty(at=(0, 0, 0), rot=(0, 0, 0), parent=None):
    e = bpy.data.objects.new('e', None); C.objects.link(e); e.location = at; e.rotation_euler = rot; e.parent = parent; return e


def box(name, a, b_, m, bev=0):
    bm = bmesh.new(); bmesh.ops.create_cube(bm, size=1)
    s = [b_[i]-a[i] for i in range(3)]; c = [(a[i]+b_[i])/2 for i in range(3)]
    bmesh.ops.scale(bm, vec=s, verts=bm.verts)
    if bev: bmesh.ops.bevel(bm, geom=list(bm.edges), offset=bev, segments=3, affect='EDGES')
    return obj(bm, name, m, at=c)

# ---------- A dark studio: one large soft light above, a strip on each side, a bright edge from behind
W = bpy.data.worlds.new('w'); S.world = W; W.use_nodes = True; bg = W.node_tree.nodes['Background']
bg.inputs[0].default_value = (.62, .68, .80, 1); bg.inputs[1].default_value = .16
def area(at, to, sx, sy, power, col='#FFFFFF'):
    l = bpy.data.lights.new('a', 'AREA'); l.shape = 'RECTANGLE'; l.size = sx; l.size_y = sy; l.energy = power; l.color = rgb(col)[:3]
    o = bpy.data.objects.new('a', l); C.objects.link(o); o.location = at; o.rotation_euler = (Vector(to)-Vector(at)).to_track_quat('-Z', 'Y').to_euler(); o.visible_camera = False; return o
area((-.25, -.55, 1.5), (0, 0, .1), 1.5, .8, 17)
area((-1.25, -.5, .55), (0, 0, .15), .25, 1.1, 7, '#F2F6FF')
area((1.25, -.35, .6), (0, 0, .15), .25, 1.1, 9, '#E6EEFF')
area((0, .9, .75), (0, 0, .2), 1.7, .22, 12, '#EAF0FF')

alu = mat('alu', '#D3D6DB', .26, 1); alu_d = mat('alu_d', '#75787E', .30, 1); blk = mat('blk', '#08080A', .30)
glass = mat('glass', '#020203', .06, 0, Specular_IOR_Level=.5); keys = mat('keys', '#17181B', .48); steel = mat('steel', '#E8EAEE', .3, 1)
glow = 1.0

def laptop():
    root = empty((0, -.10, 0)); w, d = .316, .222
    slab('base', w, d, .0125, .012, alu, .0028, 5, parent=root, at=(0, 0, .002))
    top = .0146
    slab('well', w*.885, .098, .0002, .004, blk, 0, parent=root, at=(0, .036, top))
    kw, kh = .0162, .0152
    for r in range(6):
        y = .036+.041-r*.0163; row = 14; x = -w*.885/2+.0055
        if r == 5: ws = [1, 1, 1, 1.28, 5.4, 1.28, 1, .95, .95, .95]
        else: ws = [[1]*14, [1]*13+[1.5], [1.5]+[1]*13, [1.75]+[1]*11+[1.75], [2.3]+[1]*10+[2.2]][r]
        unit = (w*.885-.011-.0026*(len(ws)-1))/sum(ws)
        for k in ws:
            ww = unit*k; slab('k', ww, .0082 if r == 0 else .0137, .0011, .0021, keys, .0004, 2, parent=root, at=(x+ww/2, y-(.0016 if r == 0 else 0), top)); x += ww+.0026
    slab('pad', .122, .074, .0002, .005, mat('pad', '#BFC1C6', .36, 1), 0, parent=root, at=(0, -.064, top))
    slab('lip', .05, .004, .0016, .0018, alu_d, 0, parent=root, at=(0, -d/2+.0015, .0127))
    hinge = empty((0, d/2-.006, .0135), (math.radians(90-15), 0, 0), root)
    h = .209
    slab('lid', w, h, .0052, .012, alu, .0018, 4, parent=hinge, at=(0, h/2, -.0052))
    slab('bez', w-.003, h-.003, .0006, .0108, glass, .0002, 1, parent=hinge, at=(0, h/2, 0))
    screen('scr', w-.0125, h-.0165, .006, hinge, (0, h/2+.0012, .00085), glow)
    slab('notch', .030, .0062, .0002, .0022, blk, 0, parent=hinge, at=(0, h-.0058, .0009))


def stand_screen(w, h, bez, chin, lift, body, back_t=.011, tilt=4, stand=True):
    piv = empty((0, .0, lift), (math.radians(90-tilt), 0, 0))
    H = h+chin
    slab('b', w, H, back_t, .013, body, .003, 4, parent=piv, at=(0, H/2, -back_t))
    return piv, H

def imac():
    w, h, chin = .547, .335, .072
    pale = mat('pale', '#DCE0E8', .38, .35)
    piv, H = stand_screen(w, h, 0, chin, .118, pale)
    slab('f', w-.004, h-.002, .0007, .0112, mat('white', '#EDEFF3', .3), .0002, 1, parent=piv, at=(0, chin+h/2, 0))
    screen('scr', w-.030, h-.028, .004, piv, (0, chin+h/2, .0011), glow)
    leg = empty((0, .075, .003), (math.radians(90+3), 0, 0)); slab('leg', .150, .225, .006, .004, pale, .0015, parent=leg, at=(0, .1175, 0))
    slab('foot', .150, .165, .0055, .008, pale, .0018, parent=empty((0, .0, 0)), at=(0, 0, .0005))

def desktop():
    g = mat('graph', '#9A9EA6', .32, .85); steel = mat('steel', '#C4C8D0', .38, .45)
    w, h = .500, .292; mon = empty((-.075, 0, 0))
    piv = empty((0, 0, .142), (math.radians(88), 0, 0), mon)
    slab('b', w, h, .011, .010, g, .0022, 5, parent=piv, at=(0, h/2, -.011))
    slab('f', w-.0025, h-.0025, .0006, .0088, glass, .0002, 1, parent=piv, at=(0, h/2, 0))
    screen('scr', w-.013, h-.017, .0045, piv, (0, h/2+.0015, .001), glow)
    leg = empty((0, .036, .004), (math.radians(90), 0, 0), mon); slab('leg', .044, .25, .012, .005, steel, .002, parent=leg, at=(0, .125, 0))
    slab('foot', .200, .150, .0055, .016, steel, .002, 5, parent=mon, at=(0, .008, .0005))
    # The tower: a slim case, its front one fine grille
    tx, tw, th, td = .262, .112, .262, .24
    p2 = empty((tx, -.03, .006), (math.radians(90), 0, 0))
    slab('case', tw, th, td, .012, g, .003, 5, parent=p2, at=(0, th/2, -td))
    slab('front', tw-.012, th-.012, .0008, .0085, mat('frontm', '#0B0C0E', .5), .0003, 1, parent=p2, at=(0, th/2, 0))
    bar = mat('bar', '#747983', .36, .8); n = 22; sw = (tw-.022)/n
    for i in range(n): slab('bar', sw*.52, th-.052, .0016, .0008, bar, .0004, 2, parent=p2, at=(-(tw-.022)/2+sw*(i+.5), (th-.052)/2+.011, .0008))
    led = mat('led', '#FFFFFF', .4, 0, Emission_Color=(.55, .75, 1, 1), Emission_Strength=2.6); slab('led', .0072, .0072, .0006, .0035, led, 0, parent=p2, at=(0, th-.022, .0009))

def hand(w, h, r, t, bez, cam_):
    root = empty((0, -.02, 0), (0, 0, math.radians(-15 if w < .1 else -13)))
    piv = empty((0, 0, .002), (math.radians(90-3), 0, 0), root)
    fr = mat('titan', '#B9B6B0', .28, 1) if w < .1 else alu
    slab('body', w, h, t, r, fr, .0021, 6, parent=piv, at=(0, h/2, -t))
    slab('f', w-.0028, h-.0028, .0005, r-.0014, glass, .0002, 1, parent=piv, at=(0, h/2, 0))
    screen('scr', w-bez*2, h-bez*2, r-bez, piv, (0, h/2, .0008), glow)
    if cam_:
        slab('isl', .0205, .0060, .0002, .0029, blk, 0, parent=piv, at=(0, h-bez-.0066, .0010))
        for y, l in ((.112, .0105), (.098, .0105), (.124, .006)): slab('key', .0006, l, .0026, .0003, fr, .0002, 1, parent=piv, at=(-w/2-.0002, y, -.0056))


# ---------- The same view for all of them: from the front, a little above, through a long lens
box_ = dict(macbook=(0, .092, .375), mac=(0, .232, .640), desktop=(-.002, .212, .668), iphone=(0, .076, .180), ipad=(0, .125, .292))[what]
dict(macbook=laptop, mac=imac, desktop=desktop, iphone=lambda: hand(.0715, .1496, .0125, .0083, .0022, 1), ipad=lambda: hand(.1795, .2475, .010, .0062, .0080, 0))[what]()
floor = box('floor', (-3, -3, -.02), (3, 3, 0), mat('floor', '#5A5E66', .9)); floor.visible_camera = False
cam = bpy.data.cameras.new('c'); co = bpy.data.objects.new('c', cam); C.objects.link(co); S.camera = co
size = box_[2]; dist = 3.4; up = math.radians({'macbook': 15, 'iphone': 5, 'ipad': 5}.get(what, 7))
aim = Vector((box_[0], 0, box_[1])); co.location = aim+Vector((0, -math.cos(up)*dist, math.sin(up)*dist))
co.rotation_euler = (aim-co.location).to_track_quat('-Z', 'Y').to_euler()
cam.sensor_width = 36; cam.lens = 36*dist/size
S.render.resolution_x = S.render.resolution_y = pixels; S.render.film_transparent = True
S.render.engine = 'CYCLES'; S.cycles.samples = samples; S.cycles.use_denoising = True; S.cycles.denoiser = 'OPENIMAGEDENOISE'
S.cycles.max_bounces = 6; S.cycles.sample_clamp_indirect = 4
S.view_settings.view_transform = 'Standard'
S.render.image_settings.file_format = 'PNG'; S.render.image_settings.color_mode = 'RGBA'; S.render.filepath = out
bpy.ops.render.render(write_still=True)
