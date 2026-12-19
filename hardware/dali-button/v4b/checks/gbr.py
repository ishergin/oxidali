import re
from shapely.geometry import LineString, Point, Polygon, box
from shapely.ops import unary_union
def read(path):
    ap={}; cur=None; pos=(0,0); out=[]; region=None; group=None; gi=0
    macro={}
    for raw in open(path):
        s=raw.strip()
        if not s: continue
        if s.startswith('G04'):
            if 'Start' in s: gi+=1; group=(s[4:-1].replace(' Start',''),gi)
            continue
        m=re.match(r'%ADD(\d+)([A-Za-z_0-9]+),?([^*]*)\*%',s)
        if m:
            ap[int(m[1])]=(m[2],[float(x) for x in m[3].split('X')] if m[3] and re.match(r'^[\d.X-]+$',m[3]) else m[3]); continue
        if s.startswith('%'): continue
        for cmd in s.split('*'):
            if not cmd: continue
            if cmd=='G36': region=[]; continue
            if cmd=='G37':
                if region and len(region)>=3: out.append(('region',Polygon(region).buffer(0),group))
                region=None; continue
            m=re.match(r'(?:G54)?D(\d+)$',cmd)
            if m and int(m[1])>=10: cur=int(m[1]); continue
            m=re.match(r'(?:G0?([123]))?(?:X(-?\d+))?(?:Y(-?\d+))?(?:I(-?\d+))?(?:J(-?\d+))?(?:D0?([123]))?$',cmd)
            if not m: continue
            x=int(m[2])/1e5 if m[2] else pos[0]; y=int(m[3])/1e5 if m[3] else pos[1]
            d=m[6]
            if region is not None:
                if d=='2' and region and len(region)>=3:
                    out.append(('region',Polygon(region).buffer(0),group)); region=[]
                region.append((x,y))
            elif d=='1':
                t,p=ap[cur]; w=p[0] if isinstance(p,list) else 0.15
                out.append(('stroke',LineString([pos,(x,y)]).buffer(w/2,quad_segs=6),group))
            elif d=='3':
                t,p=ap[cur]
                if t=='C': g=Point(x,y).buffer(p[0]/2,quad_segs=16)
                elif t=='R': g=box(x-p[0]/2,y-p[1]/2,x+p[0]/2,y+p[1]/2)
                elif t=='O':
                    w,h=p[0],p[1]; r=min(w,h)/2
                    g=(LineString([(x-(w/2-r),y),(x+(w/2-r),y)]) if w>h else LineString([(x,y-(h/2-r)),(x,y+(h/2-r))])).buffer(r)
                elif t=='RoundRect':
                    ax=max(abs(p[1]),abs(p[3])); ay=max(abs(p[2]),abs(p[4]))
                    g=box(x-ax,y-ay,x+ax,y+ay).buffer(p[0],quad_segs=4)
                else: raise ValueError((t,p))
                out.append(('flash',g,group))
            pos=(x,y)
    return out
def union(path,kinds=None):
    return unary_union([g for k,g,_ in read(path) if kinds is None or k in kinds])
