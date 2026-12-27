import { defineFeature, enumOf } from "collet";

// ISO 4032 hexagon nut: width across flats s and height m. Bearing face at z = 0. The bore is
// the nominal diameter (cosmetic thread), so that it does not clash with its screw.
const SIZES: Record<string, [number, number, number]> = {
  // d, s, m
  "M2": [2, 4, 1.6], "M2.5": [2.5, 5, 2], "M3": [3, 5.5, 2.4], "M4": [4, 7, 3.2],
  "M5": [5, 8, 4.7], "M6": [6, 10, 5.2], "M8": [8, 13, 6.8], "M10": [10, 16, 8.4],
  "M12": [12, 18, 10.8], "M16": [16, 24, 14.8], "M20": [20, 30, 18],
};

defineFeature({
  id: "iso4032",
  name: "Hex nut (ISO 4032)",
  group: "Standard parts",
  description: "Metric hexagon nut",
  params: { size: enumOf(Object.keys(SIZES), { default: "M6", label: "Size" }) },
  build(ctx, p) {
    const [d, s, m] = SIZES[p.size];
    const sk = ctx.sketch(ctx.planeXY());
    sk.polygon({ sides: 6, acrossFlats: s });
    sk.circle([0, 0], d / 2, { id: "bore" });
    ctx.extrude(sk, { depth: m });
  },
});
