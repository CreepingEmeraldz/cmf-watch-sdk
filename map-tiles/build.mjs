// Builds the static map the figOS Exercises app reads: one file per square, out/<z>/<iy>/<ix>.
// Usage: node build.mjs "south,west,north,east[;south,west,north,east]" out
// Map data © OpenStreetMap contributors (ODbL), downloaded from the Overpass API.
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { TLAT, TLON, FACTOR, query, encode } from "./encode.mjs";

const MAX_DEGREES2 = 1;                     // about 100 km × 110 km in all; more is too much for Overpass and Pages
const [spec = "", out = "out"] = process.argv.slice(2);
const areas = spec.split(";").filter(a => a.trim()).map(a => a.split(",").map(v => v.trim() ? Number(v) : NaN));
const fail = why => { console.error(why); process.exit(1); };
if (!areas.length) fail("No area given. Write it as south,west,north,east in decimal degrees.");
for (const a of areas)
  if (a.length !== 4 || !a.every(Number.isFinite) || a[0] >= a[2] || a[1] >= a[3] ||
      Math.abs(a[0]) > 85 || Math.abs(a[2]) > 85 || Math.abs(a[1]) > 180 || Math.abs(a[3]) > 180)
    fail(`Not an area: "${a}". Write south,west,north,east (south and west are the smaller numbers).`);
if (areas.reduce((sum, [s, w, n, e]) => sum + (n - s) * (e - w), 0) > MAX_DEGREES2)
  fail("Too big: keep all areas together under 1 square degree (about 100 km × 110 km).");

async function download([s, w, n, e]) {
  if (process.env.OVERPASS_JSON) return JSON.parse(readFileSync(process.env.OVERPASS_JSON)).elements;   // for tests
  const q = query(0, s, w, n, e).replace("[timeout:20]", "[timeout:600][maxsize:1073741824]");
  for (let attempt = 1; ; attempt++) {
    try {
      const res = await fetch("https://overpass-api.de/api/interpreter", {
        method: "POST",
        headers: { "User-Agent": "figOS-exercises-map-tiles", "Content-Type": "application/x-www-form-urlencoded" },
        body: "data=" + encodeURIComponent(q),
      });
      if (!res.ok) throw new Error("Overpass answered " + res.status);
      const json = await res.json();
      // Overpass reports running out of time or memory in a remark, with only part of the data
      if (/error/i.test(json.remark || "")) throw new Error(json.remark);
      return json.elements;
    } catch (error) {
      if (attempt === 4) throw error;
      console.log(`${error.message}; trying again in ${attempt} min`);
      await new Promise(r => setTimeout(r, attempt * 60000));
    }
  }
}

// whether a square of zoom z shows this element: further out, only the bigger roads and waterways
function shows(z, tags = {}) {
  if (z && tags.highway && !(z === 1 ? /^(motorway|trunk|primary|secondary|tertiary)/ : /^(motorway|trunk|primary|secondary)/).test(tags.highway)) return false;
  return !(z && tags.waterway === "drain");
}

function bounds(el) {
  const points = el.type === "node" ? [el] : el.geometry || (el.members || []).flatMap(m => m.geometry || []);
  let s = Infinity, w = Infinity, n = -Infinity, e = -Infinity;
  for (const p of points) {
    if (!p) continue;
    s = Math.min(s, p.lat); n = Math.max(n, p.lat); w = Math.min(w, p.lon); e = Math.max(e, p.lon);
  }
  return s <= n ? [s, w, n, e] : null;
}

// every element once, even where areas overlap
const elements = new Map();
for (const area of areas)
  for (const el of await download(area)) elements.set(el.type + el.id, el);
console.log(elements.size, "map elements");
if (!elements.size) fail("OpenStreetMap has nothing there. Is the order south,west,north,east?");

let files = 0, bytes = 0;
for (let z = 0; z < FACTOR.length; z++) {
  const h = TLAT * FACTOR[z], w = TLON * FACTOR[z], squares = new Map();
  // every square of the areas, empty ones too, so the watch doesn't keep asking for them
  for (const [s, west, n, e] of areas)
    for (let iy = Math.floor(s / h); iy <= Math.floor(n / h); iy++)
      for (let ix = Math.floor(west / w); ix <= Math.floor(e / w); ix++) squares.set(`${iy}/${ix}`, []);
  for (const el of elements.values()) {
    const b = shows(z, el.tags) && bounds(el);
    if (!b) continue;
    for (let iy = Math.floor(b[0] / h); iy <= Math.floor(b[2] / h); iy++)
      for (let ix = Math.floor(b[1] / w); ix <= Math.floor(b[3] / w); ix++) squares.get(`${iy}/${ix}`)?.push(el);
  }
  for (const [key, list] of squares) {
    const [iy, ix] = key.split("/").map(Number);
    const body = encode(list, z, iy, ix);
    mkdirSync(`${out}/${z}/${iy}`, { recursive: true });
    writeFileSync(`${out}/${z}/${iy}/${ix}`, body);
    files++; bytes += body.length;
  }
}
// Pages' own "not found" page is bigger than FMC Companion accepts; this one isn't
writeFileSync(`${out}/404.html`, "No map here\n");
writeFileSync(`${out}/index.html`, '<!doctype html><meta charset="utf-8"><title>Map squares</title><p>Map squares for the figOS Exercises app. Map data © <a href="https://www.openstreetmap.org/copyright">OpenStreetMap contributors</a>.</p>\n');
console.log(files, "squares,", (bytes / 1e6).toFixed(1), "MB");
