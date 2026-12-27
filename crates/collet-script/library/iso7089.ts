import { defineFeature, enumOf } from "collet";

// ISO 7089 plain washer: hole d1, outside d2, thickness h. Lies from z = 0 to z = h.
const SIZES: Record<string, [number, number, number]> = {
  // d1, d2, h
  "M2": [2.2, 5, 0.3], "M2.5": [2.7, 6, 0.5], "M3": [3.2, 7, 0.5], "M4": [4.3, 9, 0.8],
  "M5": [5.3, 10, 1], "M6": [6.4, 12, 1.6], "M8": [8.4, 16, 1.6], "M10": [10.5, 20, 2],
  "M12": [13, 24, 2.5], "M16": [17, 30, 3], "M20": [21, 37, 3],
};

defineFeature({
  id: "iso7089",
  name: "Plain washer (ISO 7089)",
  group: "Standard parts",
  description: "Metric plain washer",
  params: { size: enumOf(Object.keys(SIZES), { default: "M6", label: "Size" }) },
  build(ctx, p) {
    const [d1, d2, h] = SIZES[p.size];
    const sk = ctx.sketch(ctx.planeXY());
    sk.circle([0, 0], d2 / 2, { id: "outside" });
    sk.circle([0, 0], d1 / 2, { id: "bore" });
    ctx.extrude(sk, { depth: h });
  },
});
