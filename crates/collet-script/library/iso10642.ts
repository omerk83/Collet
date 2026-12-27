import { defineFeature, enumOf, length } from "collet";

// ISO 10642 hexagon socket countersunk head screw (90 degrees): head diameter dk (theoretical),
// head height k, socket size s and depth t. Top of the head at z = 0, tip towards -Z; the
// length includes the head.
const SIZES: Record<string, [number, number, number, number, number]> = {
  // d, dk, k, s, t
  "M3": [3, 6.72, 1.86, 2, 1.1], "M4": [4, 8.96, 2.48, 2.5, 1.5], "M5": [5, 11.2, 3.1, 3, 1.9],
  "M6": [6, 13.44, 3.72, 4, 2.2], "M8": [8, 17.92, 4.96, 5, 3], "M10": [10, 22.4, 6.2, 6, 3.6],
  "M12": [12, 26.88, 7.44, 8, 4.3],
};

defineFeature({
  id: "iso10642",
  name: "Countersunk socket screw (ISO 10642)",
  group: "Standard parts",
  description: "Metric countersunk socket head screw",
  params: {
    size: enumOf(Object.keys(SIZES), { default: "M6", label: "Size" }),
    length: length({ default: "20 mm", label: "Length", min: "4 mm", max: "300 mm" }),
  },
  build(ctx, p) {
    const [d, dk, k, s, t] = SIZES[p.size];
    const r = d / 2, head = dk / 2, l = p.length.mm, c = d * 0.1;
    if (l <= k + c) throw new RangeError("length: shorter than the head");
    const sk = ctx.sketch(ctx.plane([0, 0, 0], [1, 0, 0], [0, -1, 0]));
    sk.line([0, -l], [r - c, -l], { id: "tip" });
    sk.line([r - c, -l], [r, -l + c], { id: "point" });
    sk.line([r, -l + c], [r, -k], { id: "shank" });
    sk.line([r, -k], [head, 0], { id: "cone" });
    sk.line([head, 0], [0, 0], { id: "top" });
    sk.line([0, 0], [0, -l], { id: "axis" });
    ctx.revolve(sk, { axis: [[0, 0], [0, 1]] });
    const hex = ctx.sketch(ctx.plane([0, 0, 0], [1, 0, 0], [0, 0, 1]));
    hex.polygon({ sides: 6, acrossFlats: s });
    ctx.extrude(hex, { depth: t, direction: "reverse", op: "cut" });
  },
});
