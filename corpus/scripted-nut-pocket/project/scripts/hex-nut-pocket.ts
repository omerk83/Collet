// A hex pocket for a nut, cut into a planar face. Copy this file into a project's `scripts/`
// folder (lower-case name with dashes, ending in .ts) and it appears as a feature in the
// ribbon. Edit it in any outside editor; the feature rebuilds when you save.
import { defineFeature, length, select } from "collet";

export default defineFeature({
  id: "hex-nut-pocket",
  name: "Hex nut pocket",
  description: "A hexagonal pocket for a nut, cut into a planar face",
  params: {
    face: select.face({ label: "Face" }),
    acrossFlats: length({ default: "5.5 mm", min: "1 mm", label: "Across flats" }),
    depth: length({ default: "2.4 mm", min: "0.1 mm", label: "Depth" }),
  },
  build(ctx, p) {
    const [face] = p.face;
    const sketch = ctx.sketch(ctx.planeOf(face));
    // The circumradius of a regular hexagon is the across-flats width over root three.
    const r = p.acrossFlats.mm / Math.sqrt(3);
    const corners = [0, 1, 2, 3, 4, 5].map((i) => [
      r * Math.cos((Math.PI / 3) * i),
      r * Math.sin((Math.PI / 3) * i),
    ]);
    sketch.polyline(corners);
    ctx.extrude(sketch, { depth: p.depth, direction: "reverse", op: "cut" });
  },
});
