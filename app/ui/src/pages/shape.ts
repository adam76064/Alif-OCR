// How a page is made from its scan. The same as Shape in alif-core, and drawn here so that every move shows at once.

/** Left, top, right and bottom, as shares of the straightened page. */
export type Crop = [number, number, number, number];
export type Shape = {
  /** Quarter turns to the right of the scan. */
  turn: number;
  /** Left and right side of this page on the turned scan, as shares of its width. */
  part: [number, number];
  /** Quarter turns to the right of this part alone. */
  part_turn: number;
  /** A curved page is made flat, which only the app itself can do. */
  flat: boolean;
  /** Degrees that its lines go down towards the right. Without it the app finds it. */
  tilt: number | null;
  crop: Crop | null;
  edges: boolean;
  whiten: boolean;
  specks: boolean;
  black_white: boolean;
};
export type Size = [width: number, height: number];
export const WHOLE: Crop = [0, 0, 1, 1];

export const isWhole = (s: Shape) => s.part[0] === 0 && s.part[1] === 1;
const isAll = (c: Crop) => c.every((v, i) => v === WHOLE[i]);
const swap = ([w, h]: Size, quarters: number): Size => (quarters % 2 ? [h, w] : [w, h]);
const radians = (degrees: number) => (degrees * Math.PI) / 180;

/** The size of the turned scan. */
export const turnedSize = (scan: Size, s: Shape) => swap(scan, s.turn);

/** The size of the page before it is straightened. */
export function partSize(scan: Size, s: Shape): Size {
  const [w, h] = turnedSize(scan, s);
  return swap([w * (s.part[1] - s.part[0]), h], s.part_turn);
}

/** The size once it is straight, when its corners need more room. */
export function straightSize([w, h]: Size, tilt: number): Size {
  const [sin, cos] = [Math.abs(Math.sin(radians(tilt))), Math.cos(radians(tilt))];
  return [w * cos + h * sin, w * sin + h * cos];
}

/** The frame that keeps the same part of the page when it is straightened by another angle. */
export function followTilt(crop: Crop, page: Size, from: number, to: number): Crop {
  if (isAll(crop) || from === to) return crop;
  const [w0, h0] = straightSize(page, from);
  const [w1, h1] = straightSize(page, to);
  const [x, y] = [((crop[0] + crop[2]) / 2 - 0.5) * w0, ((crop[1] + crop[3]) / 2 - 0.5) * h0];
  const turn = radians(from - to);
  const [cx, cy] = [x * Math.cos(turn) - y * Math.sin(turn), x * Math.sin(turn) + y * Math.cos(turn)];
  const [w, h] = [(crop[2] - crop[0]) * w0, (crop[3] - crop[1]) * h0];
  const share = (v: number, whole: number) => Math.min(1, Math.max(0, v / whole + 0.5));
  return [share(cx - w / 2, w1), share(cy - h / 2, h1), share(cx + w / 2, w1), share(cy + h / 2, h1)];
}

/** Moves one corner or side of a frame. What stands across stays, and some of the page is always left. */
export function pull(crop: Crop, sides: string, x: number, y: number): Crop {
  const LEAST = 0.05;
  const [l, t, r, b] = crop;
  const hold = (v: number, low: number, high: number) => Math.min(high, Math.max(low, v));
  return [
    sides.includes("l") ? hold(x, 0, r - LEAST) : l,
    sides.includes("t") ? hold(y, 0, b - LEAST) : t,
    sides.includes("r") ? hold(x, l + LEAST, 1) : r,
    sides.includes("b") ? hold(y, t + LEAST, 1) : b,
  ];
}

/** Draws the scan, or a page of it, as wide as the canvas, whose size was just set. */
export function draw(canvas: HTMLCanvasElement, scan: CanvasImageSource, size: Size, s: Shape, what: "scan" | "page") {
  const ctx = canvas.getContext("2d")!;
  const turned = turnedSize(size, s);
  const page = what === "scan" ? turned : partSize(size, s);
  const tilt = what === "scan" ? 0 : s.tilt ?? 0;
  const [w] = straightSize(page, tilt);
  ctx.imageSmoothingQuality = "high";
  ctx.translate(canvas.width / 2, canvas.height / 2);
  ctx.scale(canvas.width / w, canvas.width / w);
  if (what === "page") {
    ctx.rotate(radians(90 * s.part_turn - tilt));
    const [from, to] = s.part.map((v) => (v - 0.5) * turned[0]);
    ctx.beginPath();
    ctx.rect((from - to) / 2, -turned[1] / 2, to - from, turned[1]);
    ctx.clip();
    ctx.translate(-(from + to) / 2, 0);
  }
  ctx.rotate(radians(90 * s.turn));
  ctx.drawImage(scan, -size[0] / 2, -size[1] / 2, size[0], size[1]);
}
