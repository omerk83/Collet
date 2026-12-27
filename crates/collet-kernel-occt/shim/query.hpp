// Reading a body: meshes, topology and face geometry.
// Included by shim.cpp inside its anonymous namespace.

// ---- Interrogation ----

void mesh(Kernel& k, const TopoDS_Shape& shape, double linear, double angular) {
  BRepTools::Clean(shape);
  IMeshTools_Parameters params;
  params.Deflection = linear;
  params.Angle = angular;
  params.Relative = false;
  params.InParallel = false;
  occ::handle<CancelIndicator> progress = cancel_indicator(k);
  BRepMesh_IncrementalMesh mesher(shape, params, progress->Start());
  stop_if_cancelled(progress);
}

gp_Dir outward(const BRepAdaptor_Surface& s, const TopoDS_Face& face, double u, double v) {
  gp_Pnt p;
  gp_Vec du, dv;
  s.D1(u, v, p, du, dv);
  gp_Vec n = du.Crossed(dv);
  if (n.Magnitude() < 1e-12) fail(FAILED, "a face has no normal where it was asked for");
  if (face.Orientation() == TopAbs_REVERSED) n.Reverse();
  return gp_Dir(n);
}

// A point inside the face, in its surface parameters. It depends only on the face's own
// geometry, so the same face gives the same point after the body is moved or saved and
// loaded: candidates on a grid over the parameter range, the middle ones first, and the first
// that lies inside the boundary wins.
void inside(const TopoDS_Face& face, double& u, double& v) {
  double u0, u1, v0, v1;
  BRepTools::UVBounds(face, u0, u1, v0, v1);
  u = (u0 + u1) / 2, v = (v0 + v1) / 2;
  BRepTopAdaptor_FClass2d inside2d(face, 1e-9);
  for (int n = 2; n <= 64; n *= 2) {
    // Odd multiples of 1/n: each level adds only points the level before did not have.
    std::vector<std::pair<double, std::pair<double, double>>> candidates;
    for (int i = 1; i < n; ++i) {
      for (int j = 1; j < n; ++j) {
        if (n > 2 && i % 2 == 0 && j % 2 == 0) continue;
        double a = double(i) / n, b = double(j) / n;
        candidates.push_back({std::fabs(a - 0.5) + std::fabs(b - 0.5), {a, b}});
      }
    }
    std::stable_sort(candidates.begin(), candidates.end(),
                     [](const auto& x, const auto& y) { return x.first < y.first; });
    for (const auto& c : candidates) {
      gp_Pnt2d p(u0 + (u1 - u0) * c.second.first, v0 + (v1 - v0) * c.second.second);
      if (inside2d.Perform(p) == TopAbs_IN) {
        u = p.X(), v = p.Y();
        return;
      }
    }
  }
}

void put_surface(const BRepAdaptor_Surface& s, const TopoDS_Face& face, double u, double v, Out& out) {
  double d[9] = {5, 0, 0, 0, 0, 0, 0, 0, 0};
  auto   set3 = [&](int at, const gp_XYZ& p) { d[at] = p.X(), d[at + 1] = p.Y(), d[at + 2] = p.Z(); };
  switch (s.GetType()) {
    case GeomAbs_Plane: {
      d[0] = 0;
      set3(1, s.Plane().Location().XYZ());
      set3(4, outward(s, face, u, v).XYZ());
      break;
    }
    case GeomAbs_Cylinder: {
      gp_Cylinder c = s.Cylinder();
      d[0] = 1;
      set3(1, c.Location().XYZ());
      set3(4, c.Axis().Direction().XYZ());
      d[7] = c.Radius();
      break;
    }
    case GeomAbs_Cone: {
      gp_Cone c = s.Cone();
      double  along = c.RefRadius() / std::tan(c.SemiAngle());
      d[0] = 2;
      set3(1, c.Apex().XYZ());
      // From the apex into the cone.
      set3(4, c.Axis().Direction().XYZ() * (along < 0 || (along == 0 && c.SemiAngle() < 0) ? -1.0 : 1.0));
      d[7] = std::fabs(c.SemiAngle());
      break;
    }
    case GeomAbs_Sphere: {
      gp_Sphere c = s.Sphere();
      d[0] = 3;
      set3(1, c.Location().XYZ());
      d[7] = c.Radius();
      break;
    }
    case GeomAbs_Torus: {
      gp_Torus c = s.Torus();
      d[0] = 4;
      set3(1, c.Location().XYZ());
      set3(4, c.Axis().Direction().XYZ());
      d[7] = c.MajorRadius();
      d[8] = c.MinorRadius();
      break;
    }
    default:
      break;
  }
  for (double v2 : d) out.put(v2);
}

// The edge as `face` runs along it: the orientation it has inside the face.
bool edge_in_face(const TopoDS_Face& face, const TopoDS_Edge& edge, TopoDS_Edge& found) {
  for (TopExp_Explorer ex(face, TopAbs_EDGE); ex.More(); ex.Next()) {
    if (ex.Current().IsSame(edge)) {
      found = TopoDS::Edge(ex.Current());
      return true;
    }
  }
  return false;
}

bool normal_at_edge(const TopoDS_Face& face, const TopoDS_Edge& edge, double t, gp_Dir& n) {
  double                    first, last;
  occ::handle<Geom2d_Curve> pcurve = BRep_Tool::CurveOnSurface(edge, face, first, last);
  if (pcurve.IsNull()) return false;
  gp_Pnt2d            uv = pcurve->Value(t);
  BRepAdaptor_Surface s(face);
  gp_Pnt              p;
  gp_Vec              du, dv;
  s.D1(uv.X(), uv.Y(), p, du, dv);
  gp_Vec v = du.Crossed(dv);
  if (v.Magnitude() < 1e-12) return false;
  if (face.Orientation() == TopAbs_REVERSED) v.Reverse();
  n = gp_Dir(v);
  return true;
}

// 0 unknown, 1 convex, 2 concave, 3 smooth.
int convexity(const TopoDS_Edge& edge, const TopoDS_Face& f1, const TopoDS_Face& f2) {
  TopoDS_Edge in1;
  if (!edge_in_face(f1, edge, in1)) return 0;
  BRepAdaptor_Curve c(in1);
  double            t = (c.FirstParameter() + c.LastParameter()) / 2;
  gp_Pnt            p;
  gp_Vec            tangent;
  c.D1(t, p, tangent);
  if (tangent.Magnitude() < 1e-12) return 0;
  if (in1.Orientation() == TopAbs_REVERSED) tangent.Reverse();
  gp_Dir n1, n2;
  if (!normal_at_edge(f1, in1, t, n1) || !normal_at_edge(f2, edge, t, n2)) return 0;
  if (gp_Vec(n1).Crossed(gp_Vec(n2)).Magnitude() < 1e-6) return 3;
  // Into face 1 from the edge; face 2 leans away from it on an outside corner.
  gp_Vec into1 = gp_Vec(n1).Crossed(tangent);
  return gp_Vec(n2).Dot(into1) < 0 ? 1 : 2;
}

// The area of a face. On a flat or cylindrical face bounded by lines and circles the plain
// Gauss rule is exact to rounding and several times quicker than integrating to a tolerance,
// which was half the time of rebuilding a part with many holes.
double face_area(const TopoDS_Face& face, GeomAbs_SurfaceType surface) {
  bool simple = surface == GeomAbs_Plane || surface == GeomAbs_Cylinder;
  for (TopExp_Explorer ex(face, TopAbs_EDGE); simple && ex.More(); ex.Next()) {
    const TopoDS_Edge& edge = TopoDS::Edge(ex.Current());
    if (BRep_Tool::Degenerated(edge)) continue;
    GeomAbs_CurveType curve = BRepAdaptor_Curve(edge).GetType();
    simple = curve == GeomAbs_Line || curve == GeomAbs_Circle;
  }
  GProp_GProps props;
  if (simple) BRepGProp::SurfaceProperties(face, props);
  else BRepGProp::SurfaceProperties(face, props, 1e-8);
  return props.Mass();
}

void topology(Kernel& k, In& in, Out& out) {
  Body& body = k.get(in.num());
  int nf = body.faces.Extent(), ne = body.edges.Extent(), nv = body.vertices.Extent();

  out.put(nf);
  for (int i = 1; i <= nf; ++i) {
    const TopoDS_Face&  face = TopoDS::Face(body.faces(i));
    BRepAdaptor_Surface s(face);
    double              u, v;
    inside(face, u, v);
    put_surface(s, face, u, v, out);
    out.put(face_area(face, s.GetType()));
    out.put(s.Value(u, v));
    // Loops, the outer one first.
    TopoDS_Wire               outer = BRepTools::OuterWire(face);
    std::vector<TopoDS_Shape> wires;
    if (!outer.IsNull()) wires.push_back(outer);
    for (TopExp_Explorer ex(face, TopAbs_WIRE); ex.More(); ex.Next()) {
      if (outer.IsNull() || !ex.Current().IsSame(outer)) wires.push_back(ex.Current());
    }
    std::vector<std::vector<int>> loops;
    for (const TopoDS_Shape& wire : wires) {
      std::vector<int> loop;
      for (TopExp_Explorer ex(wire, TopAbs_EDGE); ex.More(); ex.Next()) {
        int at = body.edges.FindIndex(ex.Current());
        bool seen = false;
        for (int have : loop) seen = seen || have == at - 1;
        if (at > 0 && !seen) loop.push_back(at - 1);
      }
      if (!loop.empty()) loops.push_back(loop);
    }
    out.put(static_cast<double>(loops.size()));
    for (const auto& loop : loops) {
      out.put(static_cast<double>(loop.size()));
      for (int e : loop) out.put(e);
    }
  }

  std::vector<std::vector<int>> vertexEdges(nv);
  out.put(ne);
  for (int i = 1; i <= ne; ++i) {
    const TopoDS_Edge& edge = TopoDS::Edge(body.edges(i));
    BRepAdaptor_Curve  c(edge);
    double             d[8] = {2, 0, 0, 0, 0, 0, 0, 0};
    if (c.GetType() == GeomAbs_Line) {
      gp_Dir dir = c.Line().Direction();
      d[0] = 0, d[1] = dir.X(), d[2] = dir.Y(), d[3] = dir.Z();
    } else if (c.GetType() == GeomAbs_Circle) {
      gp_Circ circle = c.Circle();
      d[0] = 1;
      d[1] = circle.Location().X(), d[2] = circle.Location().Y(), d[3] = circle.Location().Z();
      d[4] = circle.Axis().Direction().X(), d[5] = circle.Axis().Direction().Y(),
      d[6] = circle.Axis().Direction().Z();
      d[7] = circle.Radius();
    }
    for (double v : d) out.put(v);
    double length = GCPnts_AbscissaPoint::Length(c);
    out.put(length);
    GCPnts_AbscissaPoint half(c, length / 2, c.FirstParameter());
    out.put(c.Value(half.IsDone() ? half.Parameter() : (c.FirstParameter() + c.LastParameter()) / 2));

    std::vector<int> faces;
    for (const TopoDS_Shape& f : body.edgeFaces.FindFromKey(edge)) {
      int  at = body.faces.FindIndex(f) - 1;
      bool seen = false;
      for (int have : faces) seen = seen || have == at;
      if (at >= 0 && !seen) faces.push_back(at);
    }
    out.put(faces.size() == 2
              ? convexity(edge, TopoDS::Face(body.faces(faces[0] + 1)), TopoDS::Face(body.faces(faces[1] + 1)))
              : 0);
    out.put(static_cast<double>(faces.size()));
    for (int f : faces) out.put(f);

    std::vector<int> ends;
    if (!closed_edge(edge)) {
      TopoDS_Vertex a, b;
      TopExp::Vertices(edge, a, b);
      ends.push_back(body.vertices.FindIndex(a) - 1);
      ends.push_back(body.vertices.FindIndex(b) - 1);
    }
    out.put(static_cast<double>(ends.size()));
    for (int v : ends) {
      out.put(v);
      vertexEdges[v].push_back(i - 1);
    }
  }

  out.put(nv);
  for (int i = 1; i <= nv; ++i) {
    out.put(BRep_Tool::Pnt(TopoDS::Vertex(body.vertices(i))));
    out.put(static_cast<double>(vertexEdges[i - 1].size()));
    for (int e : vertexEdges[i - 1]) out.put(e);
  }
}

void tessellate(Kernel& k, In& in, Out& out) {
  Body&  body = k.get(in.num());
  double linear = in.num(), angular = in.num();
  if (!(linear > 0) || !(angular > 0)) fail(INVALID, "mesh tolerances must be above zero");
  Unwound long_ones = unwind(body, false);
  mesh(k, long_ones.shape, linear, angular);

  std::vector<double> positions, triangles, lines;
  int                 base = 0, nlines = 0;
  for (int i = 1; i <= body.faces.Extent(); ++i) {
    for (const TopoDS_Shape& piece : long_ones.pieces[i - 1]) {
      const TopoDS_Face& face = TopoDS::Face(piece);
      TopLoc_Location    loc;
      const auto&        tri = BRep_Tool::Triangulation(face, loc);
      if (tri.IsNull()) fail(FAILED, "a face could not be meshed");
      gp_Trsf move = loc.Transformation();
      for (int n = 1; n <= tri->NbNodes(); ++n) {
        gp_Pnt p = tri->Node(n).Transformed(move);
        positions.push_back(p.X()), positions.push_back(p.Y()), positions.push_back(p.Z());
      }
      bool flip = face.Orientation() == TopAbs_REVERSED;
      for (int t = 1; t <= tri->NbTriangles(); ++t) {
        int a, b, c;
        tri->Triangle(t).Get(a, b, c);
        if (flip) std::swap(b, c);
        triangles.push_back(base + a - 1), triangles.push_back(base + b - 1);
        triangles.push_back(base + c - 1), triangles.push_back(i - 1);
      }
      base += tri->NbNodes();
    }
  }
  for (int i = 1; i <= body.edges.Extent(); ++i) {
    for (const TopoDS_Shape& piece : long_ones.edges[i - 1]) {
      occ::handle<Poly_PolygonOnTriangulation> polygon;
      occ::handle<Poly_Triangulation>          tri;
      TopLoc_Location                          loc;
      BRep_Tool::PolygonOnTriangulation(TopoDS::Edge(piece), polygon, tri, loc);
      if (polygon.IsNull() || tri.IsNull()) continue;
      gp_Trsf move = loc.Transformation();
      lines.push_back(i - 1), lines.push_back(polygon->NbNodes());
      for (int n = 1; n <= polygon->NbNodes(); ++n) {
        gp_Pnt p = tri->Node(polygon->Node(n)).Transformed(move);
        lines.push_back(p.X()), lines.push_back(p.Y()), lines.push_back(p.Z());
      }
      ++nlines;
    }
  }
  out.put(static_cast<double>(positions.size() / 3));
  out.nums.insert(out.nums.end(), positions.begin(), positions.end());
  out.put(static_cast<double>(triangles.size() / 4));
  out.nums.insert(out.nums.end(), triangles.begin(), triangles.end());
  out.put(nlines);
  out.nums.insert(out.nums.end(), lines.begin(), lines.end());
}

// True if a face lies on a surface other than a plane, cylinder, cone, sphere or torus.
bool free_form(const TopoDS_Shape& shape) {
  for (TopExp_Explorer ex(shape, TopAbs_FACE); ex.More(); ex.Next()) {
    switch (BRepAdaptor_Surface(TopoDS::Face(ex.Current())).GetType()) {
      case GeomAbs_Plane:
      case GeomAbs_Cylinder:
      case GeomAbs_Cone:
      case GeomAbs_Sphere:
      case GeomAbs_Torus:
        break;
      default:
        return true;
    }
  }
  return false;
}
