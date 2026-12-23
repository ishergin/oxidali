from collections import defaultdict
from itertools import pairwise
from math import dist
from pathlib import Path
import sys

from shapely import LineString, Point, STRtree

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / 'checks'))
import copper
import place


def points(row):
    return tuple((int(row[i]), int(row[i+1])) for i in (4, 6))


def bend_paths(a, b):
    x, y = a
    dx, dy = b[0] - x, b[1] - y
    if dx * dy == 0 or abs(dx) == abs(dy):
        yield [a, b]
        return
    m = min(abs(dx), abs(dy))
    u, v = (m if dx > 0 else -m), (m if dy > 0 else -m)
    yield [a, (x + u, y + v), b]
    yield [a, (b[0] - u, b[1] - v), b]


def geometry(path):
    return LineString([(u / 10, v / 10) for u, v in path])


def price(path):
    lengths = [dist(a, b) for a, b in pairwise(path)]
    return sum(lengths) + 6 * len(lengths) + sum(max(0, 4 - d) for d in lengths)


def active_graph(rows, vias):
    links = defaultdict(set)
    for row in rows:
        a, b = points(row)
        links[a].add(b)
        links[b].add(a)
    fixed = {p for p, ns in links.items() if len(ns) != 2 or p in vias}
    for a in links:
        for b in links[a]:
            if a > b:
                continue
            for p in links.keys() | vias:
                if p not in (a, b) and abs(dist(a, p) + dist(p, b) - dist(a, b)) < 1e-6:
                    fixed.add(a)
                    fixed.add(b)
                    fixed.add(p)
    return links, fixed


def chains(rows, vias):
    graph, fixed = active_graph(rows, vias)
    seen = set()
    for p in sorted(fixed):
        for n in sorted(graph.get(p, ())):
            if (p, n) in seen:
                continue
            path = [p, n]
            while path[-1] not in fixed:
                nxt, = graph[path[-1]] - {path[-2]}
                path.append(nxt)
            for a, b in pairwise(path):
                seen.update([(a, b), (b, a)])
            yield path
    for row in rows:
        if points(row) not in seen:
            yield list(points(row))


def accepts(test, obstacles, tree, key, pads):
    net, layer, width = key
    line = geometry(test)
    r = float(width) / 20
    for i in tree.query(line, predicate="dwithin", distance=place.FULL + r + .01):
        name, other, face, shape = obstacles[i]
        if other == net:
            continue
        gap = place.required(net, other)
        if gap <= place.LOW and face not in (12, [1, 2, 16][int(layer)]):
            continue
        if line.distance(shape) < max(.17, gap) + r - .00001:
            return False
    return all(line.distance(s) < r / 2 for s in pads)


def trim_options(path, at_start, pads, free):
    start, end = path[:2] if at_start else path[-1:-3:-1]
    if start not in free:
        return [start]
    options = [start]
    for pad in pads:
        if not pad.contains(Point(start[0] / 10, start[1] / 10)):
            continue
        for p in [(start[0], end[1]), (end[0], start[1]), end]:
            if pad.buffer(-.10).contains(Point(p[0] / 10, p[1] / 10)):
                options.append(p)
    return options


def simplify(path, obstacles, tree, key, pads, free):
    if len(path) < 3:
        return path
    best = path
    required = [p for p in pads if geometry(path).distance(p) < .001]
    for a in trim_options(path, True, required, free):
        for b in trim_options(path, False, required, free):
            for test in bend_paths(a, b):
                if price(test) >= price(best) or a == b:
                    continue
                if accepts(test, obstacles, tree, key, required):
                    best = test
    if best != path:
        return best
    for size in range(len(path) - 1, 2, -1):
        for i in range(len(path) - size + 1):
            for inner in bend_paths(path[i], path[i + size - 1]):
                test = path[:i] + inner + path[i+size:]
                if price(test) < price(path) and accepts(test, obstacles, tree, key, required):
                    return simplify(test, obstacles, tree, key, pads, free)
    return path


def context(rows, vias, obstacles, key):
    net, layer, width = key
    face = [1, 2, 16][int(layer)]
    graph, fixed = active_graph(rows, vias)
    free = {p for p in fixed if len(graph.get(p, ())) == 1 and p not in vias}
    for p in list(free):
        for row in rows:
            a, b = points(row)
            if p not in (a, b) and abs(dist(a, p) + dist(p, b) - dist(a, b)) < 1e-6:
                free.discard(p)
    pads = [s for name, n, z, s in obstacles if n == net and z in (12, face) and '.' in name]
    return pads, free


def optimize(rows, board, pads):
    through = {tuple(map(int, line[2:])) for line in rows if line[0] == 'V'}
    groups = defaultdict(list)
    for line in rows:
        if line[0] == 'T':
            groups[tuple(line[1:4])].append(line)
    obstacles = pads + [s for s in copper.routes(board) if s[0] not in board['LINE']]
    for (net, z, w), group in groups.items():
        for line in group:
            shape = geometry(points(line)).buffer(float(w) / 20, 32)
            obstacles.append(('trace', net, [1, 2, 16][int(z)], shape))
    for key, group in groups.items():
        args = context(group, through, obstacles, key)
        tree = STRtree([s[-1] for s in obstacles])
        net, z, w = key
        for path in chains(group, through):
            clean = simplify(path, obstacles, tree, key, *args)
            for a, b in pairwise(clean):
                yield ['T', *key, *a, *b]
            obstacles.append(('trace', net, [1, 2, 16][int(z)], geometry(clean).buffer(float(w)/20, 32)))
    yield from (line for line in rows if line[0] == 'V')


def stats(rows):
    lengths = [dist(*points(row)) / 10 for row in rows if row[0] == 'T']
    print(len(lengths), 'segments', round(sum(lengths), 2), 'mm',
          sum(d < .3 for d in lengths), 'under 0.3 mm', file=sys.stderr)


if __name__ == '__main__':
    library, pcb = copper.read_board()
    original = [line.split() for line in sys.stdin if line.strip()]
    final = list(optimize(original, pcb, list(copper.read_pads(library, pcb))))
    stats(original)
    stats(final)
    for segment in final:
        print(*segment)
