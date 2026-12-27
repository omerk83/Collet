import { defineFeature, length, select } from "collet";

export default defineFeature({
  id: "counterbore",
  name: "Counterbore",
  group: "Holes",
  description: "A hole with a wider counterbore, cut into a planar face",
  params: {
    face: select.face({ label: "Face" }),
    hole: length({ default: "6 mm", min: "0.5 mm", label: "Hole diameter" }),
    bore: length({ default: "10 mm", label: "Counterbore diameter" }),
    boreDepth: length({ default: "4 mm", label: "Counterbore depth" }),
    depth: length({ default: "20 mm", label: "Hole depth" }),
  },
  build(ctx, p) {
    // A face handle names the face; its plane normal points out of the material, so "reverse"
    // cuts into it.
    const [face] = p.face;
    const plane = ctx.planeOf(face);

    const bore = ctx.sketch(plane);
    bore.circle([0, 0], p.bore.mm / 2, { id: "bore" });
    ctx.extrude(bore, { depth: p.boreDepth, direction: "reverse", op: "cut" });

    const hole = ctx.sketch(plane);
    hole.circle([0, 0], p.hole.mm / 2, { id: "hole" });
    ctx.extrude(hole, { depth: p.depth, direction: "reverse", op: "cut" });
  },
});
