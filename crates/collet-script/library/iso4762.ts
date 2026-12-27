import { defineFeature, enumOf, length } from "collet";

// ISO 4762 hexagon socket head cap screw: head diameter dk, head height k, socket size s and
// depth t. Seat (underside of the head) at z = 0, shank towards -Z. Threads are cosmetic.
const SIZES: Record<string, [number, number, number, number, number]> = {
  // d, dk, k, s, t
  "M2": [2, 3.8, 2, 1.5, 1], "M2.5": [2.5, 4.5, 2.5, 2, 1.1], "M3": [3, 5.5, 3, 2.5, 1.3],
  "M4": [4, 7, 4, 3, 2], "M5": [5, 8.5, 5, 4, 2.5], "M6": [6, 10, 6, 5, 3],
  "M8": [8, 13, 8, 6, 4], "M10": [10, 16, 10, 8, 5], "M12": [12, 18, 12, 10, 6],
  "M16": [16, 24, 16, 14, 8], "M20": [20, 30, 20, 17, 10],
};

defineFeature({
  id: "iso4762",
  name: "Socket head cap screw (ISO 4762)",
  group: "Standard parts",
  description: "Metric socket head cap screw",
  params: {
    size: enumOf(Object.keys(SIZES), { default: "M6", label: "Size" }),
    length: length({ default: "20 mm", label: "Length", min: "2 mm", max: "300 mm" }),
  },
  build(ctx, p) {
    const [d, dk, k, s, t] = SIZES[p.size];
    const r = d / 2, head = dk / 2, l = p.length.mm, c = d * 0.1;
    const sk = ctx.sketch(ctx.plane([0, 0, 0], [1, 0, 0], [0, -1, 0]));
    sk.line([0, -l], [r - c, -l], { id: "tip" });
    sk.line([r - c, -l], [r, -l + c], { id: "point" });
    sk.line([r, -l + c], [r, 0], { id: "shank" });
    sk.line([r, 0], [head, 0], { id: "seat" });
    sk.line([head, 0], [head, k], { id: "side" });
    sk.line([head, k], [0, k], { id: "top" });
    sk.line([0, k], [0, -l], { id: "axis" });
    ctx.revolve(sk, { axis: [[0, 0], [0, 1]] });
    const hex = ctx.sketch(ctx.plane([0, 0, k], [1, 0, 0], [0, 0, 1]));
    hex.polygon({ sides: 6, acrossFlats: s });
    ctx.extrude(hex, { depth: t, direction: "reverse", op: "cut" });
  },
});
