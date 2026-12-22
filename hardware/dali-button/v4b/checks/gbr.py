import math
import re

from shapely import LineString, Point, Polygon, box, unary_union

MOTION = re.compile(r"(?:G0?([123]))?(?:X(-?\d+))?(?:Y(-?\d+))?(?:I(-?\d+))?(?:J(-?\d+))?D0?([123])")
SCALE = 100000


def arc(start, end, motion):
    sign = 1 if motion[1] == "3" else -1
    x, y = (a + int(motion[i] or 0) / SCALE for i, a in enumerate(start, 4))
    radius = math.dist(start, (x, y))
    if not radius or abs(radius - math.dist(end, (x, y))) > 3 / SCALE:
        raise ValueError(f"Inconsistent arc {motion[0]}")
    a = math.atan2(start[1] - y, start[0] - x)
    b = math.atan2(end[1] - y, end[0] - x)
    sweep = sign * ((sign * (b - a)) % math.tau or math.tau)
    count = math.ceil(abs(sweep) / min(.01, math.sqrt(8 / (SCALE * radius))))
    steps = (a + sweep * n / count for n in range(1, count))
    return [start, *((x + radius * math.cos(t), y + radius * math.sin(t)) for t in steps), end]


def flash(pos, shape, p):
    x, y = pos
    if shape == "C":
        return Point(pos).buffer(p[0] / 2, quad_segs=128)
    if shape == "RoundRect":
        dx, dy = max(abs(p[1]), abs(p[3])), max(abs(p[2]), abs(p[4]))
        return box(x - dx, y - dy, x + dx, y + dy).buffer(p[0] / 2, quad_segs=64)
    w, h = (d / 2 for d in p)
    if shape == "R":
        return box(x - w, y - h, x + w, y + h)
    if shape == "O":
        dx, dy = w - min(w, h), h - min(w, h)
        return LineString([(x - dx, y - dy), (x + dx, y + dy)]).buffer(min(w, h), quad_segs=128)
    raise ValueError(shape)


def commands(path, apertures):
    for raw in path.read_text().splitlines():
        line = raw.strip()
        if m := re.fullmatch(r"%ADD(\d+)(\w+),([-\d.X]+)\*%", line):
            apertures[m[1]] = (m[2], tuple(map(float, m[3].split("X"))))
        elif line in ("", "%FSLAX45Y45*%", "%MOMM*%", "G75*", "M02*") or line.startswith("%AMRoundRect*"):
            continue
        elif line.startswith("%"):
            raise ValueError(f"Unsupported EasyEDA directive {line}")
        elif line.startswith("G04"):
            if " Start*" in line:
                yield line
        else:
            yield from filter(None, line.split("*"))


class Reader:
    def __init__(self):
        self.apertures = {}
        self.selected = None
        self.pos = (0, 0)
        self.group = None
        self.region = None
        self.index = 0
        self.out = []

    def command(self, cmd):
        if cmd.startswith("G04"):
            self.index += 1
            self.group = (cmd[4:].removesuffix(" Start*"), self.index)
        elif cmd == "G36" and self.region is None:
            self.region = []
        elif cmd == "G37" and self.region:
            self.out.append(("region", Polygon(self.region).buffer(0), self.group))
            self.region = None
        elif m := re.fullmatch(r"(?:G54)?D(\d{2,})", cmd):
            self.selected = self.apertures[m[1]]
        elif m := MOTION.fullmatch(cmd):
            self.move(m)
        else:
            raise ValueError(f"Unsupported Gerber command {cmd}")

    def move(self, m):
        end = tuple(int(m[i]) / SCALE if m[i] else p for i, p in enumerate(self.pos, 2))
        if m[6] == "1":
            line = arc(self.pos, end, m) if m[1] in ("2", "3") else [self.pos, end]
            if self.region is not None:
                self.region.extend(line[1:])
            else:
                shape, p = self.selected
                if shape != "C":
                    raise ValueError(shape)
                self.out.append(("stroke", LineString(line).buffer(p[0] / 2, quad_segs=64), self.group))
        elif m[6] == "3":
            self.out.append(("flash", flash(end, *self.selected), self.group))
        elif self.region is not None:
            if self.region:
                raise ValueError("Multiple contours in region")
            self.region.append(end)
        self.pos = end


def read(path):
    reader = Reader()
    for cmd in commands(path, reader.apertures):
        reader.command(cmd)
    if reader.region is not None:
        raise ValueError("Unclosed region")
    return reader.out


def union(path, kinds=None):
    return unary_union([g for k, g, _ in read(path) if kinds is None or k in kinds])
