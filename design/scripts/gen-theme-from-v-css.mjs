#!/usr/bin/env node
/**
 * Parse design/scene/v.css dark+light token blocks into design/theme.json.
 * Keeps the Rust include_str theme aligned with the living mock CSS.
 */
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");
const cssPath = path.join(root, "design/scene/v.css");
const outPath = path.join(root, "design/theme.json");

const css = fs.readFileSync(cssPath, "utf8");

function block(re) {
  const m = css.match(re);
  if (!m) throw new Error(`missing CSS block for ${re}`);
  return m[1];
}

function parseVars(blockText) {
  const vars = {};
  for (const m of blockText.matchAll(/--([a-z0-9-]+)\s*:\s*([^;]+);/gi)) {
    vars[m[1]] = m[2].trim();
  }
  return vars;
}

function toHex(cssColor) {
  const c = cssColor.trim();
  if (c.startsWith("#")) {
    const h = c.slice(1);
    if (h.length === 6) return `#${h.toUpperCase()}FF`;
    if (h.length === 8) return `#${h.toUpperCase()}`;
    throw new Error(`bad hex ${c}`);
  }
  const rgba = c.match(
    /^rgba?\(\s*([0-9.]+)\s*,\s*([0-9.]+)\s*,\s*([0-9.]+)(?:\s*,\s*([0-9.]+))?\s*\)$/i,
  );
  if (!rgba) throw new Error(`unsupported colour ${c}`);
  const [r, g, b] = [rgba[1], rgba[2], rgba[3]].map((n) =>
    Math.round(Number(n)).toString(16).padStart(2, "0"),
  );
  const a =
    rgba[4] === undefined
      ? "ff"
      : Math.round(Number(rgba[4]) * 255)
          .toString(16)
          .padStart(2, "0");
  return `#${r}${g}${b}${a}`.toUpperCase();
}

const darkBlock = block(/\.p3 \.ss-stage \{([\s\S]*?)\n\}/);
const lightBlock = block(/\.p3 \.ss-stage\[data-theme="light"\] \{([\s\S]*?)\n\}/);
const dark = parseVars(darkBlock);
const light = parseVars(lightBlock);

const keys = [
  "bg",
  "panel",
  "hover",
  "hair",
  "hair2",
  "t1",
  "t2",
  "t3",
  "you",
  "you-soft",
  "sherpa",
  "sherpa-soft",
  "sherpa-ring",
  "error",
  "error-soft",
];

const palette = {};
const darkTokens = {};
const lightTokens = {};
for (const k of keys) {
  const id = k.replace(/-/g, "_");
  const darkKey = `${k}-dark`;
  const lightKey = `${k}-light`;
  palette[darkKey] = toHex(dark[k]);
  palette[lightKey] = toHex(light[k]);
  darkTokens[id] = darkKey;
  lightTokens[id] = lightKey;
}

const theme = {
  name: "Sherpa r3",
  blend: { mode: "srgb", over: "bg" },
  palette,
  dark: darkTokens,
  light: lightTokens,
  numbers: JSON.parse(fs.readFileSync(path.join(root, "design/metrics.json"), "utf8"))
    .window
    ? {
        portrait_w: 372,
        portrait_h: 640,
        portrait_min_w: 320,
        titlebar_h: 38,
        place_row_h: 32,
        thread_row_h: 30,
        earlier_row_h: 26,
        composer_h: 40,
        text_button_h: 24,
        allow_button_h: 26,
        sidebar_w: 168,
        nav_row_h: 28,
        settings_row_min_h: 40,
        segmented_h: 24,
        key_chip_h: 18,
        radius_composer: 7,
        radius_allow: 6,
        radius_diff: 6,
        radius_tag: 4,
        radius_key: 4,
        radius_button: 5,
      }
    : {},
};

fs.writeFileSync(outPath, `${JSON.stringify(theme, null, 2)}\n`);
console.log(`wrote ${path.relative(root, outPath)}`);
