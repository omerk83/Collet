import { defineFeature, length, angle, select } from "collet";

export default defineFeature({
  id: "hex-nut-pocket",
  name: "Hex nut pocket",
  group: "Holes",
  description: "A hexagonal pocket that holds a nut, cut into a planar face",
  params: {
    face: select.face({ label: "Face" }),
    acrossFlats: length({ default: "13 mm", min: "2 mm", label: "Nut width across flats" }),
    clearance: length({ default: "0.4 mm", min: "0 mm", label: "Clearance (added to the width)" }),
    depth: length({ default: "6.5 mm", min: "0.5 mm", label: "Pocket depth" }),
    rotation: angle({ default: "0 deg", label: "Turn of the hexagon" }),
  },
  build(ctx, p) {
    const [face] = p.face;
    const sk = ctx.sketch(ctx.planeOf(face));
    sk.polygon({
      sides: 6,
      acrossFlats: p.acrossFlats.mm + p.clearance.mm,
      rotation: p.rotation.rad,
    });
    ctx.extrude(sk, { depth: p.depth, direction: "reverse", op: "cut" });
  },
});
