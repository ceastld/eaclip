/** Run with: node --experimental-strip-types scripts/verifyIconDarkArt.mjs */
import assert from "node:assert/strict";
import { isDarkIconArtRgba } from "../src/core/iconDarkArt.ts";

const pixel = (red, green, blue, alpha = 255) => [red, green, blue, alpha];
const repeat = (rgba, count) => Array.from({ length: count }, () => rgba).flat();
const transparent = pixel(0, 0, 0, 0);
const nearBlack = pixel(24, 24, 24);

const cases = [
  ["transparent near-black glyph", [...transparent, ...repeat(nearBlack, 99)], true],
  ["fully transparent icon", repeat(transparent, 100), false],
  ["dark tile with bright subject", [...transparent, ...repeat(nearBlack, 79), ...repeat(pixel(240, 240, 240), 20)], false],
  ["saturated blue artwork", [...transparent, ...repeat(pixel(0, 0, 220), 99)], false],
  ["opaque near-black icon", repeat(nearBlack, 100), false],
  ["hidden transparent RGB", [...repeat(pixel(255, 255, 255, 0), 99), ...nearBlack], true],
  ["alpha cutoff ignores hidden RGB", [...pixel(0, 0, 255, 32), ...nearBlack], true],
  ["partially transparent dark edges", [...transparent, ...repeat(pixel(24, 24, 24, 64), 99)], true],
];

for (const [name, rgba, expected] of cases) {
  assert.equal(isDarkIconArtRgba(new Uint8ClampedArray(rgba)), expected, name);
}
console.log(`Icon dark-art classification: ${cases.length} cases passed.`);
