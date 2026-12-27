// Paths of sweeps, and what turns or grows a profile along one. Included by shim.cpp inside
// its namespace.

// A connected path as `put_path` writes it: its start, then its pieces. `radii` receives the
// radius of each arc.
TopoDS_Wire read_path(In& in, std::vector<double>* radii) {
  gp_Pnt from(in.xyz());
  int    segments = in.count();
  if (segments == 0) fail(INVALID, "the sweep path is empty");
  BRepBuilderAPI_MakeWire wire;
  gp_Pnt                  here = from;
  for (int i = 0; i < segments; ++i) {
    int kind = static_cast<int>(in.num());
    if (kind == 0) {
      gp_Pnt to(in.xyz());
      if (here.Distance(to) < 1e-7) fail(INVALID, "a sweep path segment has no length");
      wire.Add(BRepBuilderAPI_MakeEdge(here, to));
      here = to;
    } else if (kind == 1) {
      gp_Pnt via(in.xyz());
      gp_Pnt to(in.xyz());
      GC_MakeArcOfCircle arc(here, via, to);
      if (!arc.IsDone()) fail(INVALID, "a sweep path arc is not a circle through its three points");
      wire.Add(BRepBuilderAPI_MakeEdge(arc.Value()));
      Handle(Geom_Circle) circle = Handle(Geom_Circle)::DownCast(arc.Value()->BasisCurve());
      if (radii && !circle.IsNull()) radii->push_back(circle->Radius());
      here = to;
    } else {
      fail(INVALID, "unknown kind of path segment");
    }
  }
  if (!wire.IsDone()) fail(INVALID, "the sweep path is not one connected wire");
  return wire.Wire();
}

// What a sweep does to its profile on the way: turns it (an auxiliary spine) or scales it
// (a law). Neither for a plain sweep.
struct Shaping {
  TopoDS_Wire          auxiliary;
  Handle(Law_Function) law;
};

// Reads the twist and the guide that follow a path.
Shaping read_shaping(In& in, const TopoDS_Wire& spine, const Frame& fr) {
  double twist = in.num();
  bool   guided = in.num() != 0.0;
  Shaping shaping;
  if (twist == 0.0 && !guided) return shaping;
  BRepAdaptor_CompCurve path(spine, true);
  double                length = path.LastParameter() - path.FirstParameter();
  if (!(length > 0)) fail(INVALID, "the sweep path has no length");
  auto at = [&](double s, gp_Pnt& p, gp_Vec& tangent) {
    path.D1(path.FirstParameter() + s, p, tangent);
    tangent.Normalize();
  };
  if (guided) {
    TopoDS_Wire guide = read_path(in, nullptr);
    const int   steps = 64;
    NCollection_Array1<gp_Pnt2d> scale(1, steps + 1);
    double first = 0;
    for (int i = 0; i <= steps; ++i) {
      double s = length * i / steps;
      gp_Pnt p;
      gp_Vec t;
      at(s, p, t);
      // Where the guide crosses the plane square to the path here.
      Handle(Geom_Plane) normal = new Geom_Plane(p, gp_Dir(t));
      BRepAlgoAPI_Section cut(guide, gp_Pln(p, gp_Dir(t)), false);
      cut.Build();
      double nearest = -1;
      for (TopExp_Explorer ex(cut.Shape(), TopAbs_VERTEX); ex.More(); ex.Next()) {
        double d = p.Distance(BRep_Tool::Pnt(TopoDS::Vertex(ex.Current())));
        if (nearest < 0 || d < nearest) nearest = d;
      }
      if (!(nearest > 1e-7)) {
        fail(FAILED, "the guide curve does not run beside the whole path");
      }
      if (i == 0) first = nearest;
      scale.SetValue(i + 1, gp_Pnt2d(s, nearest / first));
    }
    Handle(Law_Interpol) law = new Law_Interpol();
    law->Set(scale);
    shaping.law = law;
    return shaping;
  }
  // The auxiliary spine runs one unit from the path, turning by `twist` over its length in a
  // frame that does not turn by itself: the plane of the path's normal and binormal.
  gp_Pnt p;
  gp_Vec t;
  at(0, p, t);
  gp_Vec side = t.Crossed(gp_Vec(fr.n));
  if (side.Magnitude() < 1e-6) side = gp_Vec(fr.x) - t * t.Dot(gp_Vec(fr.x));
  side.Normalize();
  int steps = std::max(96, static_cast<int>(std::ceil(std::abs(twist) / (M_PI / 96))));
  Handle(TColgp_HArray1OfPnt)   points = new TColgp_HArray1OfPnt(1, steps + 1);
  Handle(TColStd_HArray1OfReal) params = new TColStd_HArray1OfReal(1, steps + 1);
  gp_Vec previous = t;
  for (int i = 0; i <= steps; ++i) {
    double s = length * i / steps;
    at(s, p, t);
    // Carry the side vector along without spinning it (rotation-minimising).
    gp_Vec axis = previous.Crossed(t);
    if (axis.Magnitude() > 1e-12) {
      side.Rotate(gp_Ax1(gp_Pnt(0, 0, 0), gp_Dir(axis)), previous.Angle(t));
    }
    previous = t;
    gp_Vec turned = side;
    turned.Rotate(gp_Ax1(gp_Pnt(0, 0, 0), gp_Dir(t)), twist * i / steps);
    points->SetValue(i + 1, p.Translated(turned));
    params->SetValue(i + 1, s);
  }
  GeomAPI_Interpolate fit(points, params, false, 1e-9);
  fit.Perform();
  if (!fit.IsDone()) fail(FAILED, "the twist could not be built");
  shaping.auxiliary = BRepBuilderAPI_MakeWire(BRepBuilderAPI_MakeEdge(fit.Curve()));
  return shaping;
}
