import { defineFeature, enumOf, length } from "collet";

// ISO 2338 parallel pin with chamfered ends (c by diameter). Lies from z = 0 to z = length.
const SIZES: Record<string, [number, number]> = {
  // d, c
  "2": [2, 0.35], "2.5": [2.5, 0.4], "3": [3, 0.5], "4": [4, 0.63], "5": [5, 0.8],
  "6": [6, 1.2], "8": [8, 1.6], "10": [10, 2], "12": [12, 2.5],
};

defineFeature({
  id: "iso2338",
  name: "Parallel pin (ISO 2338)",
  group: "Standard parts",
  description: "Metric parallel dowel pin",
  params: {
    size: enumOf(Object.keys(SIZES), { default: "6", label: "Diameter" }),
    length: length({ default: "20 mm", label: "Length", min: "6 mm", max: "200 mm" }),
  },
  build(ctx, p) {
    const [d, c] = SIZES[p.size];
    const r = d / 2, l = p.length.mm;
    if (l <= 2 * c) throw new RangeError("length: shorter than the two chamfers");
    const sk = ctx.sketch(ctx.plane([0, 0, 0], [1, 0, 0], [0, -1, 0]));
    sk.line([0, 0], [r - c, 0], { id: "start" });
    sk.line([r - c, 0], [r, c], { id: "lead" });
    sk.line([r, c], [r, l - c], { id: "body" });
    sk.line([r, l - c], [r - c, l], { id: "trail" });
    sk.line([r - c, l], [0, l], { id: "end" });
    sk.line([0, l], [0, 0], { id: "axis" });
    ctx.revolve(sk, { axis: [[0, 0], [0, 1]] });
  },
});
