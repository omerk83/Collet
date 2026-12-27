import { defineFeature, enumOf } from "collet";

// Deep groove ball bearing, ISO 15 boundary dimensions (bore d, outside D, width B), drawn
// shielded: inner and outer rings joined by a recessed web. Lies from z = 0 to z = B.
const SIZES: Record<string, [number, number, number]> = {
  // d, D, B
  "608": [8, 22, 7], "625": [5, 16, 5], "6000": [10, 26, 8], "6001": [12, 28, 8],
  "6002": [15, 32, 9], "6003": [17, 35, 10], "6004": [20, 42, 12], "6200": [10, 30, 9],
  "6201": [12, 32, 10], "6202": [15, 35, 11], "6203": [17, 40, 12], "6204": [20, 47, 14],
};

defineFeature({
  id: "ball-bearing",
  name: "Deep groove ball bearing",
  group: "Standard parts",
  description: "Metric deep groove ball bearing",
  params: { size: enumOf(Object.keys(SIZES), { default: "608", label: "Designation" }) },
  build(ctx, p) {
    const [bore, outside, b] = SIZES[p.size];
    const ri = bore / 2, ro = outside / 2;
    const ring = (ro - ri) * 0.3, e = b * 0.15;
    const sk = ctx.sketch(ctx.plane([0, 0, 0], [1, 0, 0], [0, -1, 0]));
    const points: [number, number][] = [
      [ri, 0], [ri + ring, 0], [ri + ring, e], [ro - ring, e], [ro - ring, 0], [ro, 0],
      [ro, b], [ro - ring, b], [ro - ring, b - e], [ri + ring, b - e], [ri + ring, b], [ri, b],
    ];
    const names = ["faceinner", "stepa", "webfront", "stepb", "faceouter", "outside",
      "backouter", "stepc", "webback", "stepd", "backinner", "bore"];
    points.forEach((q, i) => sk.line(q, points[(i + 1) % points.length], { id: names[i] }));
    ctx.revolve(sk, { axis: [[0, 0], [0, 1]] });
  },
});
