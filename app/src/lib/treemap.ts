// Squarified treemap layout (Bruls, Huizing and van Wijk): turns sizes into rectangles
// that are as close to square as possible. Pure drawing code.

export interface Rect {
  x: number;
  y: number;
  w: number;
  h: number;
}

/** `values` must be positive and sorted largest first. Returns one rectangle per value. */
export function squarify(values: number[], width: number, height: number): Rect[] {
  const total = values.reduce((s, v) => s + v, 0);
  if (total <= 0) return [];
  const areas = values.map((v) => (v / total) * width * height);
  const out: Rect[] = [];
  let free: Rect = { x: 0, y: 0, w: width, h: height };
  let i = 0;

  // The worst aspect ratio in a row of the given areas laid along a side of length `side`.
  const worst = (row: number[], side: number) => {
    const sum = row.reduce((s, a) => s + a, 0);
    const max = Math.max(...row);
    const min = Math.min(...row);
    return Math.max((side * side * max) / (sum * sum), (sum * sum) / (side * side * min));
  };

  while (i < areas.length) {
    const side = Math.min(free.w, free.h);
    const row = [areas[i++]];
    while (i < areas.length && worst([...row, areas[i]], side) <= worst(row, side)) row.push(areas[i++]);

    const sum = row.reduce((s, a) => s + a, 0);
    const thickness = side > 0 ? sum / side : 0;
    const vertical = free.w >= free.h; // the row is a column on the left
    let offset = 0;
    for (const a of row) {
      const length = thickness > 0 ? a / thickness : 0;
      out.push(
        vertical
          ? { x: free.x, y: free.y + offset, w: thickness, h: length }
          : { x: free.x + offset, y: free.y, w: length, h: thickness },
      );
      offset += length;
    }
    free = vertical
      ? { x: free.x + thickness, y: free.y, w: free.w - thickness, h: free.h }
      : { x: free.x, y: free.y + thickness, w: free.w, h: free.h - thickness };
  }
  return out;
}
