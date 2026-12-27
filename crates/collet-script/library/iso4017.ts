import { defineFeature, enumOf, length } from "collet";

// ISO 4017 hexagon head screw, full thread: width across flats s and head height k. Seat at
// z = 0, shank towards -Z. Threads are cosmetic; the head's washer face and chamfer are left out.
const SIZES: Record<string, [number, number, number]> = {
  // d, s, k
  "M3": [3, 5.5, 2], "M4": [4, 7, 2.8], "M5": [5, 8, 3.5], "M6": [6, 10, 4],
  "M8": [8, 13, 5.3], "M10": [10, 16, 6.4], "M12": [12, 18, 7.5], "M16": [16, 24, 10],
  "M20": [20, 30, 12.5],
};

defineFeature({
  id: "iso4017",
  name: "Hex head screw (ISO 4017)",
  group: "Standard parts",
  description: "Metric hexagon head screw",
  params: {
    size: enumOf(Object.keys(SIZES), { default: "M6", label: "Size" }),
    length: length({ default: "20 mm", label: "Length", min: "2 mm", max: "300 mm" }),
  },
  build(ctx, p) {
    const [d, s, k] = SIZES[p.size];
    const r = d / 2, l = p.length.mm, c = d * 0.1;
    const sk = ctx.sketch(ctx.plane([0, 0, 0], [1, 0, 0], [0, -1, 0]));
    sk.line([0, -l], [r - c, -l], { id: "tip" });
    sk.line([r - c, -l], [r, -l + c], { id: "point" });
    sk.line([r, -l + c], [r, 0], { id: "shank" });
    sk.line([r, 0], [0, 0], { id: "neck" });
    sk.line([0, 0], [0, -l], { id: "axis" });
    ctx.revolve(sk, { axis: [[0, 0], [0, 1]] });
    const head = ctx.sketch(ctx.planeXY());
    head.polygon({ sides: 6, acrossFlats: s });
    ctx.extrude(head, { depth: k, op: "join" });
  },
});
