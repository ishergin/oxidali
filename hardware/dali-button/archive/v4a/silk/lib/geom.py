from load import *
import math, json
from shapely.geometry import Point, LineString, Polygon, box, MultiPolygon
from shapely.ops import unary_union
from shapely import affinity
PU=0.254

import load as _l; docs=read_docs(_l.SRC); pcb=pcb_doc(docs); A=attrs(pcb)
FPS={u:d for (k,u),d in docs.items() if k=='FOOTPRINT'}
DEVS={u:d for (k,u),d in docs.items() if k=='DEVICE'}
W,H,R=36.0,31.5,0.8
BOARD=box(R,R,W-R,H-R).buffer(R,quad_segs=64)

def rot(u,v,ang):
    for _ in range(int(ang//90)%4): u,v=-v,u
    return u,v

class Pad: pass
PADS=[]; COMPS={}
for cid,c in pcb['COMPONENT'].items():
    ref=A[cid,'Designator']; fp=FPS[A[cid,'Footprint']]
    dev=DEVS[A[cid,'Device']]['META']['META']['attributes']
    ang=c['angle']%360
    comp=dict(ref=ref,x=c['x']*MM,y=c['y']*MM,ang=ang,fp=fp['META']['META']['title'],dev=dev,pads=[],shape=None)
    COMPS[ref]=comp
    for pid,p in fp['PAD'].items():
        u,v=rot(p['centerX'],p['centerY'],ang)
        x,y=(u+c['x'])*MM,(v+c['y'])*MM
        dp=p['defaultPad']; w,h=dp['width']*MM,dp['height']*MM
        if ang%180: w,h=h,w
        if dp['padType']=='RECT': g=box(x-w/2,y-h/2,x+w/2,y+h/2)
        else:
            assert abs(w-h)<1e-9; g=Point(x,y).buffer(w/2,quad_segs=32)
        P=Pad(); P.ref=ref; P.num=p['num']; P.name=ref+'.'+p['num']
        P.net=pcb['PAD_NET'][json.dumps(["PAD_NET",cid,p['num'],pid],separators=(",",":"))]['padNet']
        P.layer=p['layerId']; P.x=x; P.y=y; P.w=w; P.h=h; P.g=g; P.kind=dp['padType']
        P.hole=p['hole']['width']*MM if p['hole'] else 0
        P.mask_top=p['topSolderExpansion']*MM; P.mask_bot=p['bottomSolderExpansion']*MM
        P.paste=p['topPasteExpansion']
        PADS.append(P); comp['pads'].append(P)
    polys=[]
    for q in fp.get('POLY',{}).values():
        if q['layerId']==48:
            polys.append(q['path'])
    comp['shape_raw']=polys

def shape48(comp):
    out=[]
    for path in comp['shape_raw']:
        if path and path[0]=='R':
            _,x,y,w,h,r0,rad=path[:7]
            pts=[(x,y),(x+w,y),(x+w,y-h),(x,y-h)]
        else:
            nums=[t for t in path if not isinstance(t,str)]
            pts=list(zip(nums[::2],nums[1::2]))
        pts=[rot(u,v,comp['ang']) for u,v in pts]
        pts=[((u)*MM+comp['x'],(v)*MM+comp['y']) for u,v in pts]
        out.append(Polygon(pts))
    return unary_union(out) if out else None
for c in COMPS.values(): c['shape']=shape48(c)

class Trk: pass
TRACKS=[]
for i,l in pcb['LINE'].items():
    if l['layerId'] in (1,2,15,16):
        T=Trk(); T.id=i; T.net=l['netName']; T.layer=l['layerId']; T.w=l['width']*MM
        T.a=(l['startX']*MM,l['startY']*MM); T.b=(l['endX']*MM,l['endY']*MM)
        T.g=LineString([T.a,T.b]).buffer(T.w/2,quad_segs=16)
        T.len=math.dist(T.a,T.b)
        TRACKS.append(T)
class Via: pass
VIAS=[]
for i,v in pcb['VIA'].items():
    V=Via(); V.id=i; V.net=v['netName']; V.x=v['centerX']*MM; V.y=v['centerY']*MM
    V.d=v['viaDiameter']*MM; V.hole=v['holeDiameter']*MM
    V.g=Point(V.x,V.y).buffer(V.d/2,quad_segs=32); V.name='via@%.2f,%.2f'%(V.x,V.y)
    VIAS.append(V)

def arc_pts(p0,ang,p1,n=None):
    x0,y0=p0; x1,y1=p1
    th=math.radians(ang)
    c=math.dist(p0,p1)
    if c<1e-12 or abs(th)<1e-9: return [p1]
    r=c/(2*math.sin(abs(th)/2))
    mx,my=(x0+x1)/2,(y0+y1)/2
    d=math.sqrt(max(r*r-(c/2)**2,0))
    ux,uy=(x1-x0)/c,(y1-y0)/c
    nx,ny=-uy,ux
    s=1 if th>0 else -1
    if abs(th)>math.pi: s=-s
    cx,cy=mx+s*d*nx,my+s*d*ny
    a0=math.atan2(y0-cy,x0-cx)
    n=n or max(4,int(abs(ang)/5))
    return [(cx+r*math.cos(a0+th*k/n),cy+r*math.sin(a0+th*k/n)) for k in range(1,n+1)], (cx,cy,r)

def contour(path,collect=None):
    pts=[(path[0],path[1])]; i=2; mode='L'
    while i<len(path):
        t=path[i]
        if isinstance(t,str):
            mode=t; i+=1; continue
        if mode=='L':
            pts.append((path[i],path[i+1])); i+=2
        elif mode=='ARC':
            ang=path[i]; end=(path[i+1],path[i+2]); i+=3
            res=arc_pts(pts[-1],ang,end)
            if isinstance(res,tuple):
                pts.extend(res[0])
                if collect is not None: collect.append((res[1],ang))
            else: pts.extend(res)
        else: raise ValueError(mode)
    return [(x*PU,y*PU) for x,y in pts]

PEN=8*MM
RAWFILLS={}
POURS={}
ARCS={}
for k,v in pcb['POURED'].items():
    pid=json.loads(k)[1]; layer=pcb['POUR'][pid]['layerId']
    fills=[]; strokes=[]; arcs=[]
    for f in v['pourFill']:
        if f['fill']:
            cs=[contour(p,arcs) for p in f['path']]
            polys=[Polygon(c) for c in cs]
            polys=[p if p.is_valid else p.buffer(0) for p in polys]
            polys.sort(key=lambda p:-p.area)
            g=polys[0]
            for h in polys[1:]:
                g=g.difference(h) if polys[0].contains(h.representative_point()) else g.union(h)
            RAWFILLS.setdefault(layer,[]).append(g)
            fills.append(g.buffer(PEN/2,quad_segs=8))
        else:
            for p in f['path']:
                c=contour(p,arcs)
                strokes.append((LineString(c),f['strokeWidth']*PU))
    POURS[layer]=dict(fills=fills,strokes=strokes)
    ARCS[layer]=arcs
    merged=unary_union(fills)
    POURS[layer]['fills']=list(merged.geoms) if hasattr(merged,'geoms') else [merged]
    POURS[layer]['all']=unary_union(fills+[ls.buffer(w/2,quad_segs=8) for ls,w in strokes])
(pk,pv),=[(k,v) for k,v in list(pcb['POUR'].items())[:1]]
pp=pv['path'][0]; nums=[t for t in pp if not isinstance(t,str)]
POUR_OUTLINE=Polygon([(x*MM,y*MM) for x,y in zip(nums[::2],nums[1::2])])
LNAME={1:'L1 Top',15:'L2 Inner1',16:'L3 Inner2',2:'L4 Bottom'}
def on_layer(obj_layer,layer): return obj_layer==layer or obj_layer==12
