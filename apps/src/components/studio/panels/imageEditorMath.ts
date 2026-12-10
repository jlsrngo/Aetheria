// Image editor math (roadmap M32, headless-first): pure pixel-buffer operations
// (flips, rotation, crop, histogram) shared by the minimal editor surface and LLM
// tools. Buffers are plain row-major number arrays with an explicit channel count;
// values are expected in [0, 1] but operations preserve whatever range is given
// (except adjust, which clamps its input parameters).

export interface PixelImage {
  width: number;
  height: number;
  channels: number;
  data: number[];
}

function assertShape(img: PixelImage): void {
  if (img.width <= 0 || img.height <= 0 || img.channels <= 0) {
    throw new Error("image dimensions and channels must be positive");
  }
  if (img.data.length !== img.width * img.height * img.channels) {
    throw new Error("image data length does not match width*height*channels");
  }
}

export function flipHorizontal(img: PixelImage): PixelImage {
  assertShape(img);
  const { width: w, height: h, channels: c } = img;
  const data = new Array<number>(img.data.length);
  for (let y = 0; y < h; y += 1) {
    for (let x = 0; x < w; x += 1) {
      const src = (y * w + x) * c;
      const dst = (y * w + (w - 1 - x)) * c;
      for (let ch = 0; ch < c; ch += 1) data[dst + ch] = img.data[src + ch];
    }
  }
  return { width: w, height: h, channels: c, data };
}

export function flipVertical(img: PixelImage): PixelImage {
  assertShape(img);
  const { width: w, height: h, channels: c } = img;
  const data = new Array<number>(img.data.length);
  for (let y = 0; y < h; y += 1) {
    for (let x = 0; x < w; x += 1) {
      const src = (y * w + x) * c;
      const dst = ((h - 1 - y) * w + x) * c;
      for (let ch = 0; ch < c; ch += 1) data[dst + ch] = img.data[src + ch];
    }
  }
  return { width: w, height: h, channels: c, data };
}

/** Rotate 90° clockwise; dimensions swap. */
export function rotate90Cw(img: PixelImage): PixelImage {
  assertShape(img);
  const { width: w, height: h, channels: c } = img;
  const data = new Array<number>(img.data.length);
  for (let y = 0; y < h; y += 1) {
    for (let x = 0; x < w; x += 1) {
      const src = (y * w + x) * c;
      const dst = (x * h + (h - 1 - y)) * c;
      for (let ch = 0; ch < c; ch += 1) data[dst + ch] = img.data[src + ch];
    }
  }
  return { width: h, height: w, channels: c, data };
}

/** Crops with bounds clamped to the image; empty intersections are rejected. */
export function cropImage(
  img: PixelImage,
  x: number,
  y: number,
  width: number,
  height: number,
): PixelImage {
  assertShape(img);
  const x0 = Math.max(0, Math.floor(x));
  const y0 = Math.max(0, Math.floor(y));
  const x1 = Math.min(img.width, Math.ceil(x + width));
  const y1 = Math.min(img.height, Math.ceil(y + height));
  if (x1 <= x0 || y1 <= y0) {
    throw new Error("crop rectangle does not intersect the image");
  }
  const c = img.channels;
  const data: number[] = [];
  for (let row = y0; row < y1; row += 1) {
    for (let col = x0; col < x1; col += 1) {
      const src = (row * img.width + col) * c;
      for (let ch = 0; ch < c; ch += 1) data.push(img.data[src + ch]);
    }
  }
  return { width: x1 - x0, height: y1 - y0, channels: c, data };
}

/** Per-channel histogram over `[0, 1]` with `bins` buckets (values clamped into range). */
export function channelHistogram(
  img: PixelImage,
  channel: number,
  bins: number,
): number[] {
  assertShape(img);
  if (channel < 0 || channel >= img.channels) {
    throw new Error(`channel ${channel} out of range for ${img.channels} channels`);
  }
  if (bins <= 0) {
    throw new Error("histogram bins must be positive");
  }
  const hist = new Array<number>(bins).fill(0);
  for (let i = channel; i < img.data.length; i += img.channels) {
    const v = Math.max(0, Math.min(1, img.data[i]));
    hist[Math.min(bins - 1, Math.floor(v * bins))] += 1;
  }
  return hist;
}
