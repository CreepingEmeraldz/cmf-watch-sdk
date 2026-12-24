// Turns OpenStreetMap elements (Overpass "out geom" JSON) into the watch's map squares.
// Square z/iy/ix: west = ix * 0.005 * F, south = iy * 0.004 * F (degrees), F = 1, 4 or 16 for z = 0, 1, 2.
// Body: "M1", then items. Lines and areas: type, n, n × (x, y). Labels: type, x, y, length, ASCII.
// x runs west→east and y south→north, 0…255 across the square.
// Types: 0 street, 1 main road, 2 path, 3 creek, 4 water, 5 park, 6 street name, 7 place name.
const TLAT = 0.004, TLON = 0.005, FACTOR = [1, 4, 16], LIMIT = 3751;
const MAIN = /^(motorway|trunk|primary|secondary|tertiary)(_link)?$/;
const PATH = /^(footway|path|cycleway|pedestrian|track|bridleway|steps)$/;

function query(z, s, w, n, e) {
  const box = `(${s},${w},${n},${e})`;
  // areas are asked for a little wider, so one that reaches into the square is found
  const wide = `(${s - (n - s) / 2},${w - (e - w) / 2},${n + (n - s) / 2},${e + (e - w) / 2})`;
  const roads = ["", '~"^(motorway|trunk|primary|secondary|tertiary)"', '~"^(motorway|trunk|primary|secondary)"'][z];
  return `[out:json][timeout:20];(way["highway"${roads}]${box};` +
    `way["waterway"~"^(river|stream|canal${z ? "" : "|drain"})$"]${box};` +
    `way["natural"="water"]${wide};relation["natural"="water"]${wide};` +
    `way["leisure"~"^(park|golf_course|nature_reserve)$"]${wide};relation["leisure"="park"]${wide};` +
    `node["place"~"^(suburb|neighbourhood|village|town)$"]${box};);out geom;`;
}

// Liang–Barsky, keeping the pieces of a line that are inside the square
function clipLine(pts) {
  const out = [];
  let cur = [];
  for (let i = 1; i < pts.length; i++) {
    const [x0, y0] = pts[i - 1], [x1, y1] = pts[i];
    let t0 = 0, t1 = 1, seen = true;
    for (const [p, q] of [[x0 - x1, x0], [x1 - x0, 255 - x0], [y0 - y1, y0], [y1 - y0, 255 - y0]]) {
      if (p === 0) { if (q < 0) seen = false; continue; }
      const r = q / p;
      if (p < 0) t0 = Math.max(t0, r); else t1 = Math.min(t1, r);
    }
    if (!seen || t0 > t1) { if (cur.length > 1) out.push(cur); cur = []; continue; }
    const at = t => [x0 + (x1 - x0) * t, y0 + (y1 - y0) * t];
    if (!cur.length || t0 > 0) { if (cur.length > 1) out.push(cur); cur = [at(t0)]; }
    cur.push(at(t1));
    if (t1 < 1) { out.push(cur); cur = []; }
  }
  if (cur.length > 1) out.push(cur);
  return out;
}

// Sutherland–Hodgman
function clipArea(pts) {
  for (const [axis, edge, sign] of [[0, 0, 1], [0, 255, -1], [1, 0, 1], [1, 255, -1]]) {
    const out = [];
    for (let i = 0; i < pts.length; i++) {
      const a = pts[(i + pts.length - 1) % pts.length], b = pts[i];
      const ina = (a[axis] - edge) * sign >= 0, inb = (b[axis] - edge) * sign >= 0;
      if (ina !== inb) {
        const t = (edge - a[axis]) / (b[axis] - a[axis]);
        out.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
      }
      if (inb) out.push(b);
    }
    pts = out;
  }
  return pts;
}

// Douglas–Peucker
function simplify(pts, tol) {
  if (pts.length < 3) return pts;
  const [ax, ay] = pts[0], [bx, by] = pts[pts.length - 1];
  const len = Math.hypot(bx - ax, by - ay);
  let far = 0, at = 0;
  for (let i = 1; i < pts.length - 1; i++) {
    const [x, y] = pts[i];
    const d = len ? Math.abs((bx - ax) * (ay - y) - (ax - x) * (by - ay)) / len : Math.hypot(x - ax, y - ay);
    if (d > far) { far = d; at = i; }
  }
  if (far <= tol) return [pts[0], pts[pts.length - 1]];
  return simplify(pts.slice(0, at + 1), tol).slice(0, -1).concat(simplify(pts.slice(at), tol));
}

// a relation's outer ways, joined end to end into rings
function rings(el) {
  const parts = (el.members || []).filter(m => m.role === "outer" && m.geometry).map(m => m.geometry.slice());
  const same = (a, b) => a.lat === b.lat && a.lon === b.lon;
  const out = [];
  while (parts.length) {
    const ring = parts.shift();
    for (let joined = true; joined && !same(ring[0], ring[ring.length - 1]);) {
      joined = false;
      for (let i = 0; i < parts.length; i++) {
        const p = parts[i], end = ring[ring.length - 1];
        if (same(p[p.length - 1], end)) p.reverse();
        if (same(p[0], end)) { ring.push(...p.slice(1)); parts.splice(i, 1); joined = true; break; }
      }
    }
    out.push(ring);
  }
  return out;
}

function encode(elements, z, iy, ix) {
  const h = TLAT * FACTOR[z], w = TLON * FACTOR[z], south = iy * h, west = ix * w;
  const to = g => [(g.lon - west) / w * 255, (g.lat - south) / h * 255];
  const shapes = [], labels = [], named = new Set();
  const inside = ([x, y]) => x >= 8 && x <= 247 && y >= 8 && y <= 247;
  const label = (type, p, name, rank) => {
    const text = name.normalize("NFD").replace(/[^\x20-\x7e]/g, "").slice(0, 18);
    if (!text || named.has(text) || !inside(p)) return;
    named.add(text);
    labels.push({ type, p, text, rank });
  };
  for (const el of elements) {
    const tags = el.tags || {};
    if (el.type === "node") { if (tags.name) label(7, to(el), tags.name, 0); continue; }
    const area = tags.natural === "water" ? 4 : tags.leisure ? 5 : 0;
    if (area) {
      for (const ring of el.type === "relation" ? rings(el) : [el.geometry || []]) {
        const pts = clipArea(ring.map(to));
        if (pts.length < 3) continue;
        shapes.push({ type: area, pts, area: true });
        if (tags.name) {
          const c = pts.reduce((a, p) => [a[0] + p[0] / pts.length, a[1] + p[1] / pts.length], [0, 0]);
          label(7, c, tags.name, 1);
        }
      }
      continue;
    }
    const type = tags.waterway ? 3 : MAIN.test(tags.highway) ? 1 : PATH.test(tags.highway) ? 2 : 0;
    for (const pts of clipLine((el.geometry || []).map(to))) {
      shapes.push({ type, pts, service: tags.highway === "service" });
      if (tags.name && tags.highway) {
        // on the long enough stretch nearest the square's middle, where it's most likely to be on screen
        const mid = i => [(pts[i][0] + pts[i - 1][0]) / 2, (pts[i][1] + pts[i - 1][1]) / 2];
        const off = i => Math.hypot(mid(i)[0] - 128, mid(i)[1] - 128);
        let best = 0;
        for (let i = 1; i < pts.length; i++)
          if (Math.hypot(pts[i][0] - pts[i - 1][0], pts[i][1] - pts[i - 1][1]) > 30 && (!best || off(i) < off(best))) best = i;
        if (best) label(6, mid(best), tags.name, type === 1 ? 2 : 3);
      }
    }
  }
  labels.sort((a, b) => a.rank - b.rank);
  // too big for one reply: coarser lines, then without paths, then without driveways and names, until it fits
  for (let step = 0; ; step++) {
    const tol = 1 + step;
    const out = [77, 49];
    let fits = true;
    for (const type of [5, 4, 1, 0, 3, 2]) {          // areas first, then main roads: what's cut last is least missed
      for (const s of shapes) {
        if (s.type !== type || (step >= 2 && type === 2) || (step >= 3 && s.service)) continue;
        let pts = simplify(s.area ? s.pts.concat([s.pts[0]]) : s.pts, tol);
        if (s.area) { pts.pop(); if (pts.length < 3) continue; }
        for (let t = tol + 1; s.area && pts.length > 255; t++) pts = simplify(pts, t);
        for (let from = 0; from < pts.length - 1; from += 254) {
          const part = pts.slice(from, from + 255);
          const item = [type, part.length];
          for (const p of part) item.push(Math.round(p[0]), Math.round(p[1]));
          if (out.length + item.length <= LIMIT) out.push(...item);
          else fits = false;
        }
      }
    }
    if (!fits && step < 8) continue;
    for (const l of labels.slice(0, step >= 4 ? 2 : 6)) {
      const item = [l.type, Math.round(l.p[0]), Math.round(l.p[1]), l.text.length, ...[...l.text].map(c => c.charCodeAt(0))];
      if (out.length + item.length <= LIMIT) out.push(...item);
    }
    return new Uint8Array(out);
  }
}

export { TLAT, TLON, FACTOR, LIMIT, query, encode };
