#!/usr/bin/env node
// Automates Watabou's One Page Dungeon Generator and saves a pool of unique
// JSON exports for the game's WATABOU campaign.
//
// Usage:
//   npm run fetch-dungeons                 # 512 unique dungeons in assets/watabou/
//   npm run fetch-dungeons -- --count 600  # more unique dungeons
//   npm run fetch-dungeons:smoke            # 5 dungeons in assets/watabou-smoke/
//
// The download is triggered by the app itself: `?seed=N&export=json` makes
// ViewScene.activate() call Bb.exportJSON(), which downloads the dungeon as a
// browser file. We capture that download, validate the JSON, and deduplicate by
// a canonical geometry hash (floor cells, doors, columns and water), never by
// the generated title/story text.

import { createHash, randomInt } from "node:crypto";
import { mkdir, readFile, readdir, rename, unlink, writeFile } from "node:fs/promises";
import path from "node:path";
import process from "node:process";

import { chromium } from "playwright";

const BASE_URL = "https://watabou.github.io/one-page-dungeon/";
const SEED_MAX = 2_147_483_646; // Dungeon.js treats seed 0 as "no seed".
const MANIFEST = "manifest.json";
// The Rust rasterizer scales layouts into a 256x256 map and keeps a wall
// border, so 254 cells per side is the largest usable export. Observed Watabou
// layouts are around 100 cells or smaller and are scaled up by 2x..4x.
const MAX_EXTENT = 254;

function parseArgs(argv) {
  const opts = {
    count: 512,
    out: "assets/watabou",
    concurrency: 4,
    timeout: 30_000,
    start: null,
    fresh: false,
    help: false,
  };

  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    switch (arg) {
      case "--help":
      case "-h":
        opts.help = true;
        break;
      case "--fresh":
        opts.fresh = true;
        break;
      case "--count":
      case "--out":
      case "--concurrency":
      case "--timeout":
      case "--start": {
        const value = argv[++i];
        if (value === undefined || value.startsWith("--")) {
          throw new Error(`${arg} requires a value`);
        }
        const key = arg.slice(2);
        opts[key] = key === "out" ? value : Number(value);
        break;
      }
      default:
        throw new Error(`unknown argument: ${arg}`);
    }
  }

  if (!Number.isInteger(opts.count) || opts.count < 1) {
    throw new Error("--count must be a positive integer");
  }
  if (!Number.isInteger(opts.concurrency) || opts.concurrency < 1) {
    throw new Error("--concurrency must be a positive integer");
  }
  if (!Number.isInteger(opts.timeout) || opts.timeout < 1_000) {
    throw new Error("--timeout must be at least 1000 milliseconds");
  }
  if (opts.start !== null && (!Number.isInteger(opts.start) || opts.start < 1 || opts.start > SEED_MAX)) {
    throw new Error(`--start must be between 1 and ${SEED_MAX}`);
  }
  return opts;
}

function printHelp() {
  console.log(`Watabou One Page Dungeon JSON fetcher

Options:
  --count N         number of unique dungeons to save (default: 512)
  --out DIR         output directory (default: assets/watabou)
  --concurrency N   parallel browser pages (default: 4)
  --timeout MS      per-download timeout (default: 30000)
  --start SEED      start from a specific seed instead of a random one
  --fresh           ignore JSON files already present in the output directory
  -h, --help        show this help
`);
}

function integer(value, label) {
  if (!Number.isFinite(value) || !Number.isInteger(value)) {
    throw new Error(`${label} must be an integer`);
  }
  return value;
}

function finite(value, label) {
  if (!Number.isFinite(value)) {
    throw new Error(`${label} must be a number`);
  }
  return value;
}

/** Canonical, title-independent fingerprint of a dungeon's geometry. */
export function geometryHash(json) {
  if (!json || !Array.isArray(json.rects) || json.rects.length === 0) {
    throw new Error("JSON has no rects");
  }

  const cells = new Set();
  let minX = Infinity;
  let minY = Infinity;
  let maxX = -Infinity;
  let maxY = -Infinity;

  function note(x, y) {
    cells.add(`${x},${y}`);
    minX = Math.min(minX, x);
    minY = Math.min(minY, y);
    maxX = Math.max(maxX, x);
    maxY = Math.max(maxY, y);
  }

  for (const rect of json.rects) {
    const x = integer(rect.x, "rect.x");
    const y = integer(rect.y, "rect.y");
    const w = integer(rect.w, "rect.w");
    const h = integer(rect.h, "rect.h");
    if (w < 1 || h < 1) {
      throw new Error("rect has non-positive size");
    }
    for (let cy = y; cy < y + h; cy++) {
      for (let cx = x; cx < x + w; cx++) {
        note(cx, cy);
      }
    }
  }

  const doors = (json.doors ?? []).map((door) => {
    const x = integer(door.x, "door.x");
    const y = integer(door.y, "door.y");
    note(x, y);
    return {
      x,
      y,
      dx: integer(door.dir?.x, "door.dir.x"),
      dy: integer(door.dir?.y, "door.dir.y"),
      type: door.type ?? "",
    };
  });

  // Watabou computes round-room columns from polar coordinates, so they are
  // often fractional. Quantise them for deduplication and for placement later.
  const columns = (json.columns ?? []).map((col) => {
    const x = Math.round(finite(col.x, "column.x"));
    const y = Math.round(finite(col.y, "column.y"));
    note(x, y);
    return { x, y };
  });

  const water = (json.water ?? []).map((cell) => {
    const x = Math.round(finite(cell.x, "water.x"));
    const y = Math.round(finite(cell.y, "water.y"));
    note(x, y);
    return { x, y };
  });

  // Doors/columns/water are normalised against the floor's bounding box too;
  // a dungeon translated on the Watabou canvas is still the same dungeon.
  if (!Number.isFinite(minX) || !Number.isFinite(minY)) {
    throw new Error("dungeon has no cells");
  }
  const width = maxX - minX + 1;
  const height = maxY - minY + 1;
  if (width > MAX_EXTENT || height > MAX_EXTENT) {
    throw new Error(`layout ${width}x${height} exceeds ${MAX_EXTENT}x${MAX_EXTENT}`);
  }

  const norm = (x, y) => `${x - minX},${y - minY}`;
  const lines = ["cells"];
  for (const cell of [...cells].sort()) {
    const [x, y] = cell.split(",").map(Number);
    lines.push(norm(x, y));
  }
  lines.push("doors");
  for (const d of doors.sort((a, b) => a.x - b.x || a.y - b.y || a.dx - b.dx || a.dy - b.dy || String(a.type).localeCompare(String(b.type)))) {
    lines.push(`${norm(d.x, d.y)},${d.dx},${d.dy},${d.type}`);
  }
  lines.push("columns");
  for (const c of columns.sort((a, b) => a.x - b.x || a.y - b.y)) {
    lines.push(norm(c.x, c.y));
  }
  lines.push("water");
  for (const c of water.sort((a, b) => a.x - b.x || a.y - b.y)) {
    lines.push(norm(c.x, c.y));
  }

  return createHash("sha256").update(lines.join("\n")).digest("hex").slice(0, 32);
}

async function loadExisting(outDir, fresh) {
  const seeds = new Set();
  const hashes = new Set();
  const entries = [];

  if (fresh) {
    return { seeds, hashes, entries };
  }

  let files;
  try {
    files = await readdir(outDir);
  } catch {
    return { seeds, hashes, entries };
  }

  for (const file of files) {
    const match = /^dungeon_(\d+)\.json$/.exec(file);
    if (!match) {
      continue;
    }
    try {
      const text = await readFile(path.join(outDir, file), "utf8");
      const json = JSON.parse(text);
      const hash = geometryHash(json);
      const seed = Number(match[1]);
      seeds.add(seed);
      hashes.add(hash);
      entries.push({ seed, file, geometry: hash, title: json.title ?? "", rects: json.rects?.length ?? 0, doors: json.doors?.length ?? 0 });
    } catch (error) {
      // Corrupt files and layouts that no longer fit the Catacomb map must be
      // removed, otherwise build.rs would still embed them.
      console.warn(`Discarding ${file}: ${error.message}`);
      await unlink(path.join(outDir, file)).catch(() => {});
    }
  }
  return { seeds, hashes, entries };
}

async function saveManifest(outDir, entries) {
  const manifest = {
    generator: "Watabou One Page Dungeon Generator",
    source: BASE_URL,
    note: `Geometry fingerprints exclude generated titles/stories and are translation invariant. Layouts larger than ${MAX_EXTENT}x${MAX_EXTENT} are rejected.`,
    count: entries.length,
    dungeons: [...entries].sort((a, b) => a.seed - b.seed),
  };
  const target = path.join(outDir, MANIFEST);
  const tmp = `${target}.tmp`;
  await writeFile(tmp, `${JSON.stringify(manifest, null, 2)}\n`, "utf8");
  await rename(tmp, target);
}

async function fetchDungeon(browser, seed, timeout) {
  const context = await browser.newContext({ acceptDownloads: true, viewport: { width: 1280, height: 800 } });
  try {
    // Keep the export deterministic and avoid third-party analytics slowing
    // down hundreds of page loads.
    await context.route(/googletagmanager|google-analytics/, (route) => route.abort());
    const page = await context.newPage();
    const url = `${BASE_URL}?seed=${seed}&export=json`;
    const downloadPromise = page.waitForEvent("download", { timeout });
    await page.goto(url, { waitUntil: "domcontentloaded", timeout });
    const download = await downloadPromise;
    const stream = await download.createReadStream();
    const chunks = [];
    for await (const chunk of stream) {
      chunks.push(chunk);
    }
    const text = Buffer.concat(chunks).toString("utf8");
    const json = JSON.parse(text);
    return { text, json };
  } finally {
    await context.close();
  }
}

async function main() {
  let opts;
  try {
    opts = parseArgs(process.argv.slice(2));
  } catch (error) {
    console.error(`Error: ${error.message}`);
    process.exitCode = 2;
    return;
  }

  if (opts.help) {
    printHelp();
    return;
  }

  const outDir = path.resolve(opts.out);
  await mkdir(outDir, { recursive: true });
  const { seeds, hashes, entries } = await loadExisting(outDir, opts.fresh);
  console.log(`Existing unique dungeons: ${hashes.size}`);
  if (hashes.size >= opts.count) {
    // The manifest stores the current fit rule, so refresh it even when no new
    // dungeons are needed.
    await saveManifest(outDir, entries);
    console.log(`Already have ${hashes.size} unique JSON files; nothing to do.`);
    return;
  }

  const browser = await chromium.launch({ headless: true });
  let nextSeed = opts.start ?? randomInt(1, SEED_MAX + 1);
  function takeSeed() {
    let seed;
    do {
      if (nextSeed > SEED_MAX) {
        nextSeed = 1;
      }
      seed = nextSeed++;
    } while (seeds.has(seed));
    seeds.add(seed);
    return seed;
  }

  let completed = 0;
  let duplicates = 0;
  let failures = 0;
  const target = opts.count;

  async function worker(workerIndex) {
    // `hashes` is shared by every worker; `completed` is only for the final
    // summary. Checking the shared set avoids stopping early with concurrency.
    while (hashes.size < target) {
      const seed = takeSeed();
      try {
        const { text, json } = await fetchDungeon(browser, seed, opts.timeout);
        const geometry = geometryHash(json);
        if (hashes.has(geometry)) {
          duplicates++;
          continue;
        }
        hashes.add(geometry);
        const file = `dungeon_${seed}.json`;
        const finalPath = path.join(outDir, file);
        const tmpPath = `${finalPath}.tmp`;
        await writeFile(tmpPath, text, "utf8");
        await rename(tmpPath, finalPath);
        entries.push({ seed, file, geometry, title: json.title ?? "", rects: json.rects?.length ?? 0, doors: json.doors?.length ?? 0 });
        completed++;
        const total = hashes.size;
        if (total % 25 === 0 || total === target) {
          console.log(`[worker ${workerIndex}] ${total}/${target} unique (duplicates: ${duplicates}, failures: ${failures})`);
          await saveManifest(outDir, entries);
        }
      } catch (error) {
        failures++;
        console.warn(`[worker ${workerIndex}] seed ${seed}: ${error.message}`);
        if (failures > opts.count * 2 + 50) {
          throw new Error("too many consecutive download failures; aborting");
        }
      }
    }
  }

  try {
    const workers = Array.from({ length: Math.min(opts.concurrency, opts.count) }, (_, i) => worker(i + 1));
    await Promise.all(workers);
    await saveManifest(outDir, entries);
    console.log(`Saved ${hashes.size} unique dungeons to ${outDir} (duplicates: ${duplicates}, failures: ${failures}).`);
  } finally {
    await browser.close();
  }
}

main().catch((error) => {
  console.error(`Fatal: ${error.stack ?? error}`);
  process.exitCode = 1;
});
