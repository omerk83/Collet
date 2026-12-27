// A profile carried along a helix about an axis in its own plane: springs and threads.
// Included by shim.cpp inside its namespace.

// The distances from the axis and along it that a profile's vertices span.
struct Spread {
  double near = 1e300, far = 0, low = 1e300, high = -1e300;
};

Spread spread(const Area& area, const gp_Ax1& axis) {
  Spread          out;
  Bnd_Box         box;
  gp_Ax3          along(axis.Location(), axis.Direction());
  gp_Trsf         into;
  into.SetTransformation(along); // world to axis coordinates: z along the axis
  TopoDS_Shape    moved = BRepBuilderAPI_Transform(area.face, into, true).Shape();
  BRepBndLib::AddOptimal(moved, box, false, false);
  out.low = box.CornerMin().Z();
  out.high = box.CornerMax().Z();
  BRepExtrema_DistShapeShape gap(area.face, BRepBuilderAPI_MakeEdge(gp_Lin(axis), -1e6, 1e6));
  if (gap.IsDone()) out.near = gap.Value();
  for (TopExp_Explorer ex(area.face, TopAbs_VERTEX); ex.More(); ex.Next()) {
    gp_Pnt p = BRep_Tool::Pnt(TopoDS::Vertex(ex.Current()));
    out.far = std::max(out.far, gp_Lin(axis).Distance(p));
  }
  return out;
}

// Input: the profile's plane, the axis (a point and its direction), the pitch, the number of
// turns, 1 for a left-hand helix, and the profile. The adapter has checked that the axis lies
// in the plane. Side faces name their profile segment, caps their end.
void helix(Kernel& k, In& in, Out& out) {
  Frame  fr = read_frame(in);
  gp_XYZ at = in.xyz(), dir = in.xyz();
  double pitch = in.num();
  double turns = in.num();
  bool   left = in.num() != 0.0;
  const gp_Ax1    axis{gp_Pnt(at), gp_Dir(dir)};
  BRep_Builder    builder;
  TopoDS_Compound all;
  builder.MakeCompound(all);
  Trace trace;
  for (const Area& area : read_areas(fr, 0.0, in)) {
    Spread s = spread(area, axis);
    if (!(s.near > 1e-6)) fail(INVALID, "the profile must lie on one side of the axis, clear of it");
    if (turns > 1 && !(pitch > s.high - s.low)) {
      fail(FAILED, "the turns would run into each other: the pitch must be more than the "
                   "profile's height along the axis");
    }
    GProp_GProps props;
    BRepGProp::SurfaceProperties(area.face, props);
    gp_Pnt centre = props.CentreOfMass();
    gp_Lin line(axis);
    double radius = line.Distance(centre);
    double height = gp_Vec(axis.Location(), centre).Dot(gp_Vec(axis.Direction()));
    gp_Pnt foot = axis.Location().Translated(gp_Vec(axis.Direction()) * height);
    gp_Ax3 frame(axis.Location(), axis.Direction(), gp_Dir(gp_Vec(foot, centre)));
    Handle(Geom_CylindricalSurface) surface = new Geom_CylindricalSurface(frame, radius);
    gp_Dir2d way(left ? -2 * M_PI : 2 * M_PI, pitch);
    double   length = turns * std::sqrt(4 * M_PI * M_PI + pitch * pitch);
    Handle(Geom2d_Line) flat = new Geom2d_Line(gp_Pnt2d(0, height), way);
    TopoDS_Edge         edge = BRepBuilderAPI_MakeEdge(flat, surface, 0.0, length);
    BRepLib::BuildCurves3d(edge, 1e-9, GeomAbs_C2, 14, static_cast<int>(16 * std::ceil(turns)) + 16);
    BRepOffsetAPI_MakePipeShell make(BRepBuilderAPI_MakeWire(edge).Wire());
    // The profile keeps its angle to the axis, so it follows the screw motion.
    make.SetMode(axis.Direction());
    make.SetTolerance(1e-8, 1e-8, 1e-6);
    make.SetMaxSegments(static_cast<int>(32 * std::ceil(turns)) + 32);
    make.Add(only_wire(area, "helical sweep"), false, false);
    make.Build();
    if (!make.IsDone() || !make.MakeSolid()) {
      fail(FAILED, "the helical sweep could not be built");
    }
    for (size_t i = 0; i < area.edges.size(); ++i) {
      for (const TopoDS_Shape& side : make.Generated(area.edges[i])) trace.add(side, 1, area.tags[i], 0, 2);
    }
    trace.add(make.FirstShape(), 2, 0, 0, 2);
    trace.add(make.LastShape(), 2, 1, 0, 2);
    builder.Add(all, require_valid(right_way_round(make.Shape(), "helical sweep"), "helical sweep"));
  }
  emit(k, all, trace, out);
}
