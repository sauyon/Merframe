// The buff strip against every crosshair the game draws. The crosshairs come out of the local
// game install's content cache, by the `wf-reticles` crate's `extract` example, so the check
// runs wherever the game is installed and is skipped elsewhere. Set `MERFRAME_RETICLES` to a
// folder of an earlier extraction to skip extracting.
//
// The strip and each crosshair are drawn alone at 1080p, centred on the screen as the game
// and the overlay window both are, and the test fails where both draw: the strip's pixels,
// grown by a small margin, against the crosshair's. The default reticle's arms move with
// spread, which the engine drives and the HUD file doesn't hold, so it is also drawn opened
// out as far as it goes when hip firing and when aiming. The strip is drawn at its fullest:
// trays on both sides with every buff running, an urgent buff, every ring late with its
// seconds, both meters, largest text, at the smallest, default and largest size settings.
// Icons are drawn as solid squares, the most room an icon can take. Crosshairs are the
// extractor's pictures of them: as the HUD file has them at their first frame, faint parts in
// full, without the flat fills the game's scripts paint over at run time.
import { execFileSync } from "node:child_process";
import {
  existsSync,
  mkdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { deflateSync } from "node:zlib";
import { Resvg } from "@resvg/resvg-js";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, test, vi } from "vitest";
import type { BuffTimer } from "@/types";

vi.mock("@fontsource/roboto/latin-700.css", () => ({}));
vi.mock("@/components/item-image", () => ({
  useItemImageSrc: () =>
    `data:image/svg+xml;utf8,${encodeURIComponent(
      '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 4 4"><rect width="4" height="4" fill="#fff"/></svg>',
    )}`,
}));

const { BuffStrip } = await import("@/components/buff-strip");

const SCREEN_WIDTH = 1920;
const SCREEN_HEIGHT = 1080;
/** The overlay window: square, the screen's height, its 440 units centred on the screen. */
const WINDOW = 440;
/** The window's corner on the screen. Nothing the strip draws falls outside it, so only it is
 * drawn and compared. */
const LEFT = (SCREEN_WIDTH - WINDOW) / 2;
const TOP = (SCREEN_HEIGHT - WINDOW) / 2;
const WIDTH = WINDOW;
const HEIGHT = WINDOW;
/** A centred crosshair's 100 HUD units, in px at 1080p. */
const HUD_UNIT = 1080 / 900;
/** How far each crosshair's drawing can be from where the strip draws, in px. */
const MARGIN = 2;
/** Alpha above which a pixel counts as drawn. */
const DRAWN = 40;
/** The default reticle opened out as far as its spread goes: hip firing, and aiming. */
const SPREAD: Record<string, number[]> = {
  "default-hip-fire.svg": [1, 1.8],
  "default-aiming.svg": [1, 1.35],
};
/** Crosshairs nothing beside the crosshair can clear, so they are left out; every other one
 * has to be clear. Views the game swaps in while zoomed in or holding a scanner, a scope or
 * gadget's picture over the middle of the screen; and the Mining Laser's and Owl Recon's
 * rings, which fill from the crosshair out to 169 and 130 at its height, leaving no room for a
 * tray inside or outside them short of the next crosshair out (Prime Lightning Gun's marks at
 * 180). */
const UNCLEARABLE = new Set([
  "Codex Scanner Reticle",
  "Collector Scanner",
  "Corpus Gun Scope",
  "Cyte Exalted Sniper",
  "Deimos Sniper Rifle",
  "Five Shot Sniper Scope",
  "Five Shot Sniper Scope Prime",
  "Gorgonesque Scope",
  "Lanka Scope",
  "Mining Laser Reticle",
  "Owl Recon HUD",
  "Priestframe Sniper Scope",
  "Sentient Sniper Rifle",
  "Tranq Scope",
  "Vectis Prime Scope",
  "Vectis Scope",
  "Vulkar Scope",
  "Wolf Sniper Scope",
]);
/** Crosshairs the game draws over its own ability dots and the vitals under them, where the
 * strip's rings and meters sit round the dots. For these the dots' row, `DOTS_ROW` across the
 * middle from the dots down, is left out; the rest of the strip has to be clear of them. */
const OVER_DOTS = new Set([
  "Duelist Bow Reticle",
  "Gunbrella Reticle",
  "Railjack Multi Tool Reticle",
]);
/** The dots' row in the window: from above the rings round the dots (at 283.25) down, this wide. */
const DOTS_ROW = { top: 272, halfWidth: 60 };
/** Size settings: the slider's ends and its default. */
const SCALES = [50, 100, 200];
/** Where failing composites are written, for a look. */
const OUT = join(tmpdir(), "merframe-reticle-check");

interface Reticle {
  name: string;
  file: string;
  stage: boolean;
}

/** The folder holding the extracted crosshairs and their `index.json`, or `null` with no
 * game install to extract them from. */
function reticles(): string | null {
  const given = process.env.MERFRAME_RETICLES;
  if (given) {
    return given;
  }
  const dir = join(tmpdir(), "merframe-reticles");
  try {
    execFileSync(
      "cargo",
      [
        "run",
        "--quiet",
        "-p",
        "wf-reticles",
        "--example",
        "extract",
        "--",
        dir,
      ],
      { cwd: join(__dirname, "../../.."), stdio: "pipe", timeout: 600_000 },
    );
  } catch (error) {
    // the extractor exits 2 when there is no game install to read
    if ((error as { status?: number }).status === 2) {
      return null;
    }
    throw error;
  }
  return dir;
}

const dir = reticles();

/** An SVG document's root element, placed at `x`, `y` and sized `w` by `h`. */
function placed(svg: string, x: number, y: number, w: number, h: number) {
  return svg.replace(
    /<svg\b([^>]*)>/,
    (_, attrs: string) =>
      `<svg${attrs.replace(/\s(x|y|width|height|class)="[^"]*"/g, "")} x="${x}" y="${y}" width="${w}" height="${h}">`,
  );
}

/** A bold sans face standing in for the HUD's Roboto, which isn't installed: one file, as
 * loading every system font for each drawing runs out of memory. */
const FONT_FILE = [
  "C:/Windows/Fonts/arialbd.ttf",
  "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
  "/System/Library/Fonts/Supplemental/Arial Bold.ttf",
].find((path) => existsSync(path));
const FONT = FONT_FILE
  ? {
      fontFiles: [FONT_FILE],
      loadSystemFonts: false,
      defaultFontFamily: "Arial",
    }
  : { loadSystemFonts: true };

/** Which pixels of the window `inner`, an SVG placed on a 1080p screen, draws. */
function drawn(inner: string) {
  const doc = `<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="${WIDTH}" height="${HEIGHT}" viewBox="${LEFT} ${TOP} ${WIDTH} ${HEIGHT}">${inner}</svg>`;
  const image = new Resvg(doc, {
    background: "rgba(0,0,0,0)",
    font: FONT,
  }).render();
  // `pixels` copies the image each time it is read
  const pixels = image.pixels;
  const mask = new Uint8Array(WIDTH * HEIGHT);
  for (let i = 0; i < mask.length; i++) {
    mask[i] = (pixels[i * 4 + 3] ?? 0) > DRAWN ? 1 : 0;
  }
  return mask;
}

/** `mask` grown by `by` px each way. */
function grown(mask: Uint8Array, by: number) {
  const out = new Uint8Array(mask.length);
  for (let y = 0; y < HEIGHT; y++) {
    for (let x = 0; x < WIDTH; x++) {
      if (!mask[y * WIDTH + x]) {
        continue;
      }
      for (let dy = -by; dy <= by; dy++) {
        const row = y + dy;
        if (row < 0 || row >= HEIGHT) {
          continue;
        }
        for (let dx = -by; dx <= by; dx++) {
          const col = x + dx;
          if (col >= 0 && col < WIDTH) {
            out[row * WIDTH + col] = 1;
          }
        }
      }
    }
  }
  return out;
}

const now = Date.now();
const buff = (
  id: string,
  slot: number | null,
  left: number,
  rank: number | null = null,
): BuffTimer =>
  ({
    id,
    label: id,
    slot,
    rank,
    icon: "icon",
    total: 120,
    ends_at: now + left * 1000,
  }) as BuffTimer;

/** The strip at its fullest: every ring late, two trays stacked on the left and one on the
 * right with three-digit seconds, an urgent buff. */
const FULLEST: BuffTimer[] = [
  ...[4, 150, 160].map((left, i) => buff(`ability0:hud0.${i}`, 1, left, i)),
  ...[0, 1, 2, 3].map((i) => buff(`ability1:hud0.${i}`, 2, 188 + i, i)),
  ...[0, 1, 2, 3].map((i) => buff(`ability2:hud0.${i}`, 3, 177 + i, i)),
  buff("ability3:a", 4, 3),
  buff("arcane", null, 6),
];
const VITALS = {
  health: 300,
  max_health: 1000,
  shield: 0,
  max_shield: 600,
  max_overshield: 1200,
  overguard: 400,
  max_overguard: 1000,
  energy: 150,
  max_energy: 300,
  health_colour: null,
  shield_colour: null,
  overshield_colour: null,
  overguard_colour: null,
};

function strip(scale: number) {
  const svg = renderToStaticMarkup(
    createElement(BuffStrip, {
      buffs: FULLEST,
      opacity: 100,
      textSize: "large",
      layout: null,
      vitals: VITALS as never,
      style: { warn_seconds: 10, scale, offset: 0 } as never,
    }),
  );
  return grown(drawn(placed(svg, LEFT, TOP, WINDOW, WINDOW)), MARGIN);
}

/** Where `r` draws: the extractor's picture of it, placed on the screen as the game does. */
function reticle(dir: string, r: Reticle, spread: number) {
  const png = readFileSync(join(dir, r.file.replace(/\.svg$/, ".png")));
  const href = `data:image/png;base64,${png.toString("base64")}`;
  const [x, y, w, h] = r.stage
    ? [0, 0, SCREEN_WIDTH, SCREEN_HEIGHT]
    : [
        SCREEN_WIDTH / 2 - 50 * HUD_UNIT * spread,
        SCREEN_HEIGHT / 2 - 50 * HUD_UNIT * spread,
        100 * HUD_UNIT * spread,
        100 * HUD_UNIT * spread,
      ];
  return drawn(
    `<image href="${href}" x="${x}" y="${y}" width="${w}" height="${h}" preserveAspectRatio="none"/>`,
  );
}

/** A PNG of `rgba`, `w` by `h`. */
function png(rgba: Uint8Array, w: number, h: number) {
  const crcTable = Array.from({ length: 256 }, (_, n) => {
    let c = n;
    for (let k = 0; k < 8; k++) {
      c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    }
    return c >>> 0;
  });
  const crc = (bytes: Uint8Array) => {
    let c = 0xffffffff;
    for (const byte of bytes) {
      c = (crcTable[(c ^ byte) & 0xff] ?? 0) ^ (c >>> 8);
    }
    return (c ^ 0xffffffff) >>> 0;
  };
  const chunk = (type: string, data: Uint8Array) => {
    const out = Buffer.alloc(12 + data.length);
    out.writeUInt32BE(data.length, 0);
    out.write(type, 4, "latin1");
    out.set(data, 8);
    out.writeUInt32BE(crc(out.subarray(4, 8 + data.length)), 8 + data.length);
    return out;
  };
  const header = Buffer.alloc(13);
  header.writeUInt32BE(w, 0);
  header.writeUInt32BE(h, 4);
  header.set([8, 6, 0, 0, 0], 8);
  const rows = Buffer.alloc((w * 4 + 1) * h);
  for (let y = 0; y < h; y++) {
    rows.set(rgba.subarray(y * w * 4, (y + 1) * w * 4), y * (w * 4 + 1) + 1);
  }
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk("IHDR", header),
    chunk("IDAT", deflateSync(rows)),
    chunk("IEND", new Uint8Array()),
  ]);
}

/** `mask` without the dots' row. */
function withoutDotsRow(mask: Uint8Array) {
  const out = mask.slice();
  for (let y = DOTS_ROW.top; y < HEIGHT; y++) {
    out.fill(
      0,
      y * WIDTH + WIDTH / 2 - DOTS_ROW.halfWidth,
      y * WIDTH + WIDTH / 2 + DOTS_ROW.halfWidth,
    );
  }
  return out;
}

/** How many pixels both draw. Where any do, a picture of the window is written for a
 * look: the crosshair white, the strip blue, where both draw magenta. */
function overlap(a: Uint8Array, b: Uint8Array, name: string) {
  let count = 0;
  for (let i = 0; i < a.length; i++) {
    count += (a[i] ?? 0) & (b[i] ?? 0);
  }
  if (count > 0) {
    const [w, h] = [WIDTH, HEIGHT];
    const [left, top] = [0, 0];
    const rgba = new Uint8Array(w * h * 4);
    for (let y = 0; y < h; y++) {
      for (let x = 0; x < w; x++) {
        const i = (top + y) * WIDTH + left + x;
        const colour =
          a[i] && b[i]
            ? [255, 0, 255]
            : a[i]
              ? [255, 255, 255]
              : b[i]
                ? [70, 130, 255]
                : [42, 39, 48];
        rgba.set([...colour, 255], (y * w + x) * 4);
      }
    }
    mkdirSync(OUT, { recursive: true });
    writeFileSync(join(OUT, `${name}.png`), png(rgba, w, h));
  }
  return count;
}

describe.skipIf(dir === null)("buff strip clear of every crosshair", () => {
  rmSync(OUT, { recursive: true, force: true });
  const list: Reticle[] = dir
    ? JSON.parse(readFileSync(join(dir, "index.json"), "utf8"))
    : [];
  const strips = new Map(SCALES.map((scale) => [scale, strip(scale)]));
  const cases = list
    .filter((r) => !UNCLEARABLE.has(r.name))
    .flatMap((r) => (SPREAD[r.file] ?? [1]).map((spread) => ({ r, spread })));

  test("every crosshair named here is one the game still has", () => {
    const names = new Set(list.map((r) => r.name));
    expect(
      [...UNCLEARABLE, ...OVER_DOTS].filter((name) => !names.has(name)),
    ).toEqual([]);
  });

  test.each(cases)("$r.name at spread $spread", ({ r, spread }) => {
    const drawnMask = reticle(dir as string, r, spread);
    const mask = OVER_DOTS.has(r.name) ? withoutDotsRow(drawnMask) : drawnMask;
    const hits = SCALES.map((scale) => {
      const name = `${r.file.replace(/\.svg$/, "")}-${spread}-${scale}`;
      return [
        scale,
        overlap(mask, strips.get(scale) as Uint8Array, name),
      ] as const;
    }).filter(([, count]) => count > 0);
    expect(
      hits,
      `strip overlaps ${r.name} at sizes ${hits.map(([s, c]) => `${s}% (${c} px)`).join(", ")}; pictures in ${OUT}`,
    ).toEqual([]);
  });
});
