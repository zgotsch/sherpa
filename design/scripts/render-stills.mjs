#!/usr/bin/env node
/**
 * Re-render design-r3 stills via Stageshow film.mjs.
 *
 * Expects the Stageshow playground (or a host page) to expose the sherpa-design
 * scene. Until the scene is registered in stageshow/examples, this script can
 * still film an already-served URL:
 *
 *   DESIGN_STAGE_URL=http://127.0.0.1:5173/… node design/scripts/render-stills.mjs
 *
 * Default: writes under design/stills/r3/ using --still at 2×, width ≈ 420
 * (stage padding around the 372pt window).
 */
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");
const film = path.join(root, "stageshow/scripts/film.mjs");
const outDir = path.join(root, "design/stills/r3");
const url = process.env.DESIGN_STAGE_URL;

if (!url) {
  console.error(
    "Set DESIGN_STAGE_URL to a Stageshow page that mounts design/scene (Inter @ 372pt).",
  );
  console.error("Example: DESIGN_STAGE_URL=http://127.0.0.1:5173/?example=sherpa-design-r3");
  process.exit(2);
}

const shots = [
  { name: "portrait", select: '[data-still="portrait"]', width: 420 },
  { name: "portrait-expanded", select: '[data-still="portrait-expanded"]', width: 420 },
  { name: "portrait-light", select: '[data-still="portrait-light"]', dark: false, width: 420 },
  { name: "portrait-edit", select: '[data-still="portrait-edit"]', width: 420 },
  { name: "portrait-applied", select: '[data-still="portrait-applied"]', width: 420 },
  { name: "portrait-listening", select: '[data-still="portrait-listening"]', width: 420 },
  { name: "portrait-show", select: '[data-still="portrait-show"]', width: 420 },
  { name: "portrait-paused", select: '[data-still="portrait-paused"]', width: 420 },
  { name: "portrait-missing-key", select: '[data-still="portrait-missing-key"]', width: 420 },
  { name: "portrait-network", select: '[data-still="portrait-network"]', width: 420 },
  { name: "portrait-capture", select: '[data-still="portrait-capture"]', width: 420 },
  { name: "portrait-debug", select: '[data-still="portrait-debug"]', width: 420 },
  { name: "portrait-os-hook", select: '[data-still="portrait-os-hook"]', width: 420 },
  { name: "portrait-screen-recording", select: '[data-still="portrait-screen-recording"]', width: 420 },
  // Settings stages are 720×630 around fixed 672×560 SETTINGS_SIZE windows.
  { name: "settings", select: '[data-still="settings"]', width: 760 },
  { name: "settings-input", select: '[data-still="settings-input"]', width: 760 },
  { name: "settings-window", select: '[data-still="settings-window"]', width: 760 },
  { name: "settings-access", select: '[data-still="settings-access"]', width: 760 },
  { name: "settings-access-ax-off", select: '[data-still="settings-access-ax-off"]', width: 760 },
  { name: "settings-access-mismatch", select: '[data-still="settings-access-mismatch"]', width: 760 },
  { name: "settings-apps", select: '[data-still="settings-apps"]', width: 760 },
  { name: "ring", select: '[data-still="ring"]', width: 920 },
  { name: "status", select: '[data-still="status"]', width: 540 },
];

fs.mkdirSync(outDir, { recursive: true });

let failed = 0;
for (const shot of shots) {
  const out = path.join(outDir, `${shot.name}.png`);
  const args = [
    film,
    url,
    "--still",
    "--out",
    out,
    "--width",
    String(shot.width ?? 420),
    "--select",
    shot.select,
  ];
  if (shot.dark !== false) args.push("--dark");
  console.log(`→ ${shot.name}`);
  const r = spawnSync(process.execPath, args, { cwd: root, stdio: "inherit" });
  if (r.status !== 0) {
    failed += 1;
    console.error(`failed: ${shot.name}`);
  }
}

if (failed) {
  console.error(`${failed} still(s) failed`);
  process.exit(1);
}
console.log(`wrote stills under ${path.relative(root, outDir)}`);
