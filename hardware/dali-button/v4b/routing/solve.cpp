#include <algorithm>
#include <cmath>
#include <fstream>
#include <iostream>
#include <map>
#include <queue>
#include <set>
#include <tuple>
#include <vector>
using namespace std;
constexpr int X = 361, Y = 316, A = X * Y, N = A * 2, INF = 100000000;
struct Pos {
  int x, y, z;
  int id() { return x + X * y + z * A; }
};
Pos pos(int i) { return {i % X, i % A / X, i / A}; }
struct Pad {
  string net;
  double x, y, w, h, d;
  string ref;
  int id() { return int(round(x)) + X * int(round(y)); }
};
struct Track {
  string net;
  double w;
  vector<int> path;
};
vector<Pad> pads;
map<string, vector<int>> nets;
vector<Track> tracks, locked;
bool block[N], via[A], goal[N], oldvia[A];
int cong[N], vc[A], hist[N], vh[A], pen = 5;
bool soft;
int costs[N], prevs[N], delta[8] = {1, -1, X, -X, X - 1, X + 1, -X - 1, -X + 1};
double width(string n) {
  if (n == "RECT" || n == "DA_A" || n == "DA_B" || n == "DA_F" || n == "SW")
    return 3.6;
  if (n == "3V3" || n == "GND" || n == "STORE")
    return 2.2;
  if (n == "BST" || n == "VDRV" || n == "CHARGE")
    return 2;
  return 1.6;
}
void obstacle(int z, double x, double y, double a, double b, double r,
              double v) {
  for (int k = max(0, (int)floor(y - b - v - 1));
       k <= min(Y - 1, (int)ceil(y + b + v + 1)); k++)
    for (int j = max(0, (int)floor(x - a - v - 1));
         j <= min(X - 1, (int)ceil(x + a + v + 1)); j++) {
      double dx = max(0., abs(j - x) - a), dy = max(0., abs(k - y) - b),
             d = dx * dx + dy * dy;
      if (d < v * v) {
        if (soft)
          vc[k * X + j] = 1;
        else
          via[k * X + j] = 1;
      }
      if (d < r * r) {
        if (soft)
          cong[k * X + j + z * A] = 1;
        else
          block[k * X + j + z * A] = 1;
      }
    }
}
void paint(Track const &t, string n) {
  soft = n != t.net;
  int last = -1;
  for (int id : t.path) {
    auto [x, y, z] = pos(id);
    if (last != -1 && last % A == id % A) {
      for (int l = 0; l < 2; l++)
        obstacle(l, x, y, 0, 0, t.net == n ? 0 : 3 + width(n) / 2 + 1.8, 7.8);
      if (t.net == n)
        oldvia[id % A] = true;
    }
    if (n != t.net)
      obstacle(z, x, y, 0, 0, (t.w + width(n)) / 2 + 1.8, 3 + t.w / 2 + 1.8);
    last = id;
  }
}
void prep(string n) {
  soft = false;
  fill(cong, cong + N, 0);
  fill(vc, vc + A, 0);
  fill(block, block + N, false);
  fill(via, via + A, false);
  fill(oldvia, oldvia + A, false);
  for (auto p : pads) {
    for (int l = 0; l <= (p.d > 0); l++)
      obstacle(l, p.x, p.y, p.w / 2, p.h / 2,
               p.net == n ? 0 : width(n) / 2 + 1.85, p.net == n ? 4.3 : 4.85);
  }
  if (n != "DA_A") {
    for (int y = 0; y <= 59; y++)
      for (int x = 0; x <= 82; x++)
        block[y * X + x] = block[y * X + x + A] = via[y * X + x] = 1;
  }
  for (auto &t : locked)
    paint(t, n);
  for (int i = 0; i < N; i++)
    block[i] = block[i] || cong[i];
  for (int i = 0; i < A; i++)
    via[i] = via[i] || vc[i];
  for (auto &t : tracks)
    paint(t, n);
}
vector<int> path(int start, vector<int> &tree, bool both) {
  fill(costs, costs + N, INF);
  fill(goal, goal + N, false);
  int xmin = X, xmax = 0, ymin = Y, ymax = 0;
  for (int v : tree) {
    auto [x, y, z] = pos(v);
    goal[v] = 1;
    xmin = min(xmin, x);
    xmax = max(xmax, x);
    ymin = min(ymin, y);
    ymax = max(ymax, y);
  }
  using Item = tuple<int, int, int>;
  priority_queue<Item, vector<Item>, greater<Item>> q;
  for (int i = 0; i <= both; i++) {
    int s = start + i * A;
    costs[s] = 0;
    prevs[s] = -1;
    q.emplace(0, 0, s);
  }
  while (q.size()) {
    auto [f, g, u] = q.top();
    q.pop();
    if (g != costs[u])
      continue;
    if (goal[u]) {
      vector<int> v;
      for (; u >= 0; u = prevs[u])
        v.push_back(u);
      return v;
    }
    auto [x, y, z] = pos(u);
    for (int dir = 0; dir < 9; dir++) {
      int v, nd;
      if (dir == 8) {
        if (via[u % A] && !oldvia[u % A])
          continue;
        v = (u + A) % N;
        nd = g + (oldvia[u % A] ? 1 : 745);
      } else {
        v = u + delta[dir];
        if (v >= N || v < 0)
          continue;
        auto p = pos(v);
        if (p.x < 6 || p.x > X - 7 || p.y < 6 || p.y > Y - 7)
          continue;
        nd = g + (dir >= 4 ? 14 : 10) + (z ? 2 : 0);
        if (prevs[u] != -1 && u - prevs[u] != delta[dir])
          nd += 99;
      }
      nd += pen * cong[v] + hist[v];
      if (dir == 8)
        nd += pen * vc[v % A] * 6 + vh[v % A];
      if (block[v] || costs[v] <= nd)
        continue;
      auto p = pos(v);
      if (dir == 8 && (x < 8 || x > X - 9 || y < 8 || y > Y - 9))
        continue;
      costs[v] = nd;
      prevs[v] = u;
      int dx = max({0, xmin - p.x, p.x - xmax}),
          dy = max({0, ymin - p.y, p.y - ymax});
      q.emplace(nd + max(dx, dy) * 10 + min(dx, dy) * 4, nd, v);
    }
  }
  return {};
}
int route(string n) {
  auto pending = nets[n];
  if (pending.size() < 2)
    return -1;
  prep(n);
  vector<int> tree;
  int seed = pending.front();
  auto push = [&](int i) {
    tree.push_back(pads[i].id());
    if (pads[i].d > 0)
      tree.push_back(pads[i].id() + A);
    pending.erase(find(pending.begin(), pending.end(), i));
  };
  auto grow = [&]() {
    size_t len;
    do {
      len = tree.size();
      for (auto &t : locked)
        if (t.net == n) {
          if (find(tree.begin(), tree.end(), t.path.front()) == tree.end() &&
              find(tree.begin(), tree.end(), t.path.back()) == tree.end())
            continue;
          for (int id : t.path)
            if (find(tree.begin(), tree.end(), id) == tree.end())
              tree.push_back(id);
        }
    } while (tree.size() > len);
  };
  push(seed);
  grow();
  while (pending.size()) {
    int choose = -1;
    double best = 1e20;
    for (int i : pending)
      for (int id : tree) {
        auto p = pos(id);
        auto pd = pads[i];
        double d = hypot(p.x - pd.x, p.y - pd.y) + p.z * 20;
        if (d < best) {
          best = d;
          choose = i;
        }
      }
    auto pd = pads[choose];
    auto v = path(pd.id(), tree, pd.d > 0);
    if (v.empty())
      return choose;
    tracks.push_back({n, width(n), v});
    paint(tracks.back(), n);
    tree.insert(tree.end(), v.begin(), v.end());
    push(choose);
    grow();
  }
  return -1;
}
void dump() {
  ofstream f("routes");
  set<int> viaSet;
  auto all = tracks;
  all.insert(all.end(), locked.begin(), locked.end());
  for (auto &t : all) {
    auto &v = t.path;
    auto seg = [&](int a, int b) {
      auto p = pos(a), q = pos(b);
      if (a == b)
        return;
      if (p.z != q.z) {
        if (viaSet.insert(a % A).second)
          f << "V " << t.net << " " << p.x << " " << p.y << "\n";
      } else
        f << "T " << t.net << " " << p.z << " " << t.w << " " << p.x << " "
          << p.y << " " << q.x << " " << q.y << "\n";
    };
    int k = 0;
    for (int i = 1; i + 1 < v.size(); i++)
      if (v[i + 1] - v[i] != v[i] - v[i - 1]) {
        seg(v[k], v[i]);
        k = i;
      }
    seg(v[k], v.back());
  }
}
bool conflict(string n) {
  fill(cong, cong + N, 0);
  fill(vc, vc + A, 0);
  for (auto &t : tracks)
    if (t.net != n)
      paint(t, n);
  bool bad = 0;
  for (auto &t : tracks)
    if (t.net == n) {
      int last = -1;
      for (int i : t.path) {
        if (cong[i]) {
          bad = 1;
          if (i > X && i < N - X)
            for (int d : {0, 1, -1, X, -X})
              hist[i + d] += 4;
        }
        if (last >= 0 && last % A == i % A && vc[i % A]) {
          bad = 1;
          vh[i % A] += 45;
        }
        last = i;
      }
    }
  return bad;
}

int id(string ref, int pin) {
  for (auto p : pads)
    if (p.ref == ref && !--pin)
      return p.id();
  cerr << ref << " missing" << endl;
  throw 0;
}
void linkpads(string net, string ref, int pin, string dst, int num) {
  prep(net);
  vector<int> tree = {id(dst, num)};
  auto v = path(id(ref, pin), tree, false);
  if (v.empty()) {
    cerr << "miss " << ref << " " << pin << " " << dst << endl;
    throw 2;
  }
  locked.push_back({net, width(net), v});
}
int main() {
  Pad p;
  while (cin >> p.net >> p.x >> p.y >> p.w >> p.h >> p.d >> p.ref) {
    p.x *= 10;
    p.y *= 10;
    p.w *= 10;
    p.h *= 10;
    nets[p.net].push_back(pads.size());
    pads.push_back(p);
  }

  for (auto [idx, p1, p2, pol] :
       vector<tuple<int, int, int, int>>{{19, 1, 0, 1},
                                         {20, 9, 8, 1},
                                         {21, 24, 23, 2},
                                         {22, 36, 35, 2},
                                         {23, 48, 47, 1}}) {
    auto name = "C" + to_string(idx);
    linkpads("3V3", "U8", p1, name, pol);
    if (p2)
      linkpads("GND", "U8", p2, name, 3 - pol);
  }
  linkpads("3V3", "C20", 1, "C32", 2);
  linkpads("GND", "C20", 2, "C32", 1);
  linkpads("3V3", "U9", 8, "C31", 2);
  linkpads("SW", "U4", 5, "L1", 1);
  linkpads("SW", "U4", 5, "C7", 2);
  linkpads("BST", "U4", 6, "C7", 1);
  linkpads("STORE", "U4", 3, "C6", 1);
  linkpads("GND", "U4", 4, "C6", 2);
  linkpads("GND", "C6", 2, "C8", 1);
  linkpads("3V3", "L1", 2, "C8", 2);
  linkpads("3V3", "C8", 2, "C9", 2);
  linkpads("GND", "C8", 1, "C9", 1);
  linkpads("STORE", "U3", 1, "C4", 1);
  linkpads("VDRV", "U5", 5, "C11", 1);
  linkpads("3V3", "U7", 5, "C15", 2);
  linkpads("3V3", "U6", 1, "C12", 1);
  linkpads("VDRV", "U6", 6, "C13", 2);
  ofstream g("locked");
  for (auto t : locked) {
    g << t.net;
    for (int id : t.path) {
      auto p = pos(id);
      g << " " << p.x << "," << p.y << "," << p.z;
    }
    g << endl;
  }
  vector<string> order = {"DA_A", "DA_B",   "DA_F",  "SW",     "BST",
                          "RECT", "GATE",   "DRV",   "VIN_RX", "IOUT",
                          "ISET", "CHARGE", "AC0",   "AC1",    "VREF",
                          "UVS",  "DLY",    "STORE", "VDRV"};
  for (auto [n, g] : nets)
    if (g.size() > 1 && n != "3V3" && n != "GND" &&
        find(order.begin(), order.end(), n) == order.end())
      order.push_back(n);
  order.push_back("3V3");
  order.push_back("GND");

  vector<string> todo = order;
  int best = 99;
  for (int it = 0; it < 140; it++) {
    pen = 3 + it * 5;
    for (auto n : todo) {
      if (it && !conflict(n))
        continue;
      tracks.erase(remove_if(tracks.begin(), tracks.end(),
                             [&](auto &t) { return t.net == n; }),
                   tracks.end());
      int miss = route(n);
      if (miss >= 0) {
        cerr << "No exit: " << n << " " << pads[miss].ref << endl;
        return 1;
      }
    }
    todo.clear();
    for (auto n : order)
      if (conflict(n))
        todo.push_back(n);
    cerr << it << " " << tracks.size() << " " << todo.size() << " ";
    for (auto n : todo)
      cerr << n << " ";
    cerr << endl;
    if (todo.size() < best) {
      dump();
      best = todo.size();
    }
    if (todo.empty())
      return 0;
    if (it % 2)
      reverse(todo.begin(), todo.end());
  }
  return 1;
}
