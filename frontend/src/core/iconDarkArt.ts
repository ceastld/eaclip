/** Only transparent, near-black monochrome artwork needs a light backing on dark surfaces. */
export function isDarkIconArtRgba(data: ArrayLike<number>): boolean {
  let hasTransparency = false;
  let weight = 0;
  let nearBlackWeight = 0;
  let brightWeight = 0;
  for (let i = 0; i < data.length; i += 4) {
    if (data[i + 3] <= 32) {
      hasTransparency = true;
      continue;
    }
    const alpha = data[i + 3] / 255;
    const red = data[i];
    const green = data[i + 1];
    const blue = data[i + 2];
    weight += alpha;
    if (Math.max(red, green, blue) < 96) {
      nearBlackWeight += alpha;
    }
    if ((0.2126 * red + 0.7152 * green + 0.0722 * blue) / 255 >= 0.55) {
      brightWeight += alpha;
    }
  }
  return hasTransparency && weight > 0
    && nearBlackWeight / weight >= 0.95 && brightWeight / weight < 0.02;
}
