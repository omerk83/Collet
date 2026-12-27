// Unfolding a sheet-metal body (ADR-0069). OpenCASCADE has no sheet-metal module, so this walks
// the faces of one side across their tangent edges, lays flat faces out rigidly and unrolls
// cylinders, and returns the boundary of the flat blank. Included by shim.cpp inside its
// anonymous namespace.
//
// The work is two calls, so that the bend rules live only in Rust (`BendRule`): the survey
// answers the bends, the caller turns each into a flat length, and the unfold lays them out.
//
// Survey input: body id, face number. Output: thickness, the number of bends, then per bend the
// face number, inside radius and angle (radians).
// Unfold input: body id, face number, the number of bends, then per bend the face number and
// flat length. Output: thickness, the number of lines, then per line: edge number, 0 outline or
// 1 hole, then 0 and two points, 1 and centre, radius, start angle and swept angle, or 2, a
// count and points; then the number of bends and per bend: face number, signed angle (positive
// folds towards the side seen), inside radius, flat length and the two ends of its centre line.

constexpr double SHEET_LINEAR = 1e-6;    // mm: two planes or radii that are the same
constexpr double SHEET_TANGENT = 1e-6;   // 1 - cos of the angle two tangent faces may make
constexpr double SHEET_CHORD = 1e-3;     // mm: how far a polyline may sag from a curve
constexpr double SHEET_JOIN = 1e-4;      // mm: how far two images of one point may differ
constexpr double TURN = 6.283185307179586;

gp_XY left_of(const gp_XY& d) { return gp_XY(-d.Y(), d.X()); }

// One face of the side being unfolded, and how it is laid flat.
struct SheetFace {
  bool   flat = true;
  // Plane: the point `o3` goes to `o2`, the direction `x3` to `x2`.
  gp_XYZ o3, x3, y3;
  gp_XY  o2, x2;
  // Cylinder: surface parameters (u0, v0) go to `o2`; v runs along `x2`, u across it.
  double u0 = 0, v0 = 0, sv = 1, su = 1, scale = 1;
  // Cylinder: what it is.
  gp_Ax1 axis;
  double radius = 0, inside = 0, angle = 0, allowance = 0;
  bool   toward = false;  // the side seen is the inside of the bend

  gp_XY of_point(const gp_Pnt& p) const {
    gp_XYZ d = p.XYZ() - o3;
    return o2 + x2 * d.Dot(x3) + left_of(x2) * d.Dot(y3);
  }
  gp_XY of_uv(double u, double v) const {
    return o2 + x2 * ((v - v0) * sv) + left_of(x2) * ((u - u0) * su * scale);
  }
};

struct Sheet {
  Body&  body;
  int    from = 0;
  double thickness = 0;

  const TopoDS_Face& face(int i) const { return TopoDS::Face(body.faces(i)); }

  // The other face on an edge of face `i`, or 0.
  int across(const TopoDS_Edge& e, int i) const {
    for (const TopoDS_Shape& f : body.edgeFaces.FindFromKey(e)) {
      int j = body.faces.FindIndex(f);
      if (j != i) return j;
    }
    return 0;
  }

  // Whether faces `i` and `j` run into one another smoothly at the edge they share.
  bool tangent(const TopoDS_Edge& e, int i, int j) const {
    TopoDS_Edge a, b;
    if (!edge_in_face(face(i), e, a) || !edge_in_face(face(j), e, b)) return false;
    BRepAdaptor_Curve c(e);
    double            t = (c.FirstParameter() + c.LastParameter()) / 2;
    gp_Dir            n, m;
    if (!normal_at_edge(face(i), a, t, n) || !normal_at_edge(face(j), b, t, m)) return false;
    return n.Dot(m) > 1 - SHEET_TANGENT;
  }

  // The faces of the body's own edges around face `i`, seams and degenerate edges left out.
  std::vector<TopoDS_Edge> edges_of(int i) const {
    std::vector<TopoDS_Edge> list;
    for (TopExp_Explorer ex(face(i), TopAbs_EDGE); ex.More(); ex.Next()) {
      if (body.edges.Contains(ex.Current())) list.push_back(TopoDS::Edge(ex.Current()));
    }
    return list;
  }

  // Every face reached from `start` across tangent edges.
  std::vector<int> side(int start) const {
    std::vector<bool> seen(body.faces.Extent() + 1, false);
    std::vector<int>  list{start};
    seen[start] = true;
    for (size_t n = 0; n < list.size(); ++n) {
      int i = list[n];
      for (const TopoDS_Edge& e : edges_of(i)) {
        int j = across(e, i);
        if (j == 0 || seen[j] || !tangent(e, i, j)) continue;
        seen[j] = true;
        list.push_back(j);
      }
    }
    return list;
  }
};

GeomAbs_SurfaceType surface_of(const Sheet& s, int i) { return BRepAdaptor_Surface(s.face(i)).GetType(); }

// The point inside face `i` and the outward normal there.
void sample_face(const Sheet& s, int i, gp_Pnt& p, gp_Dir& n) {
  BRepAdaptor_Surface surface(s.face(i));
  double              u, v;
  inside(s.face(i), u, v);
  p = surface.Value(u, v);
  n = outward(surface, s.face(i), u, v);
}

// The face behind `from`, one thickness away. Rays go in from points spread over `from`, and
// the deepest flat face looking the other way wins: one that lands in a counterbore from the
// other side stops short, and must not give the thickness.
int behind(const Sheet& s, double& distance) {
  const TopoDS_Face&  from = s.face(s.from);
  BRepAdaptor_Surface surface(from);
  gp_Pnt              middle;
  gp_Dir              n;
  sample_face(s, s.from, middle, n);
  std::vector<gp_Pnt>     points{middle};
  BRepTopAdaptor_FClass2d within(from, 1e-9);
  double                  u0, u1, v0, v1;
  BRepTools::UVBounds(from, u0, u1, v0, v1);
  for (int i = 1; i < 8; ++i) {
    for (int j = 1; j < 8; ++j) {
      gp_Pnt2d uv(u0 + (u1 - u0) * i / 8, v0 + (v1 - v0) * j / 8);
      if (within.Perform(uv) == TopAbs_IN) points.push_back(surface.Value(uv.X(), uv.Y()));
    }
  }
  IntCurvesFace_ShapeIntersector ray;
  ray.Load(s.body.shape, 1e-7);
  int found = 0;
  distance = 0;
  for (const gp_Pnt& p : points) {
    ray.Perform(gp_Lin(p, n.Reversed()), 1e-6, RealLast());
    int    face = 0;
    double first = RealLast();
    for (int i = 1; i <= ray.NbPnt(); ++i) {
      int at = s.body.faces.FindIndex(ray.Face(i));
      if (at != 0 && at != s.from && ray.WParameter(i) < first) first = ray.WParameter(i), face = at;
    }
    if (face == 0 || first <= distance || surface_of(s, face) != GeomAbs_Plane) continue;
    gp_Pnt q;
    gp_Dir m;
    sample_face(s, face, q, m);
    if (n.Dot(m) < -1 + SHEET_TANGENT) distance = first, found = face;
  }
  if (found == 0) fail(FAILED, "there is no flat other side behind the face to unfold from");
  return found;
}

// Whether some face of `back` is the other side of face `i`, one thickness away.
bool has_partner(const Sheet& s, int i, const std::vector<int>& back) {
  BRepAdaptor_Surface a(s.face(i));
  gp_Pnt              p;
  gp_Dir              n;
  sample_face(s, i, p, n);
  for (int j : back) {
    BRepAdaptor_Surface b(s.face(j));
    if (a.GetType() != b.GetType()) continue;
    if (a.GetType() == GeomAbs_Plane) {
      gp_Pnt q;
      gp_Dir m;
      sample_face(s, j, q, m);
      if (n.Dot(m) < -1 + SHEET_TANGENT &&
          std::fabs(gp_Vec(q, p).Dot(gp_Vec(n)) - s.thickness) < SHEET_JOIN) {
        return true;
      }
    } else {
      gp_Cylinder c = a.Cylinder(), d = b.Cylinder();
      gp_Lin      line(c.Axis());
      if (c.Axis().IsParallel(d.Axis(), 1e-6) && line.Distance(d.Location()) < SHEET_JOIN &&
          std::fabs(std::fabs(c.Radius() - d.Radius()) - s.thickness) < SHEET_JOIN) {
        return true;
      }
    }
  }
  return false;
}

// A countersunk or counterbored hole: what is cut is its narrowest circle, and the rest is
// machined afterwards.
struct Recess {
  std::vector<int>         faces;
  std::vector<TopoDS_Edge> through;  // the narrowest circle
};

// Whether the faces in `group` are a stepped or tapered round hole through the sheet, square to
// it and within its thickness. `top` and `n` are a point and the outward normal of `from`.
bool read_recess(const Sheet& s, const std::vector<int>& group, const std::vector<int>& where,
                 const gp_Pnt& top, const gp_Dir& n, Recess& recess) {
  gp_Ax1 axis;
  bool   have = false, on_front = false, on_back = false, tapered = false;
  double narrow = RealLast(), wide = 0, deepest = -RealLast();
  for (int i : group) {
    BRepAdaptor_Surface surface(s.face(i));
    GeomAbs_SurfaceType type = surface.GetType();
    if (type != GeomAbs_Cylinder && type != GeomAbs_Cone) continue;
    gp_Ax1 own = type == GeomAbs_Cylinder ? surface.Cylinder().Axis() : surface.Cone().Axis();
    if (!have) axis = own, have = true;
    if (!own.Direction().IsParallel(n, 1e-6) || gp_Lin(axis).Distance(own.Location()) > SHEET_JOIN) {
      return false;
    }
    tapered = tapered || type == GeomAbs_Cone;
    // The wall of a hole looks at its own axis; the rim of a round plate looks away.
    gp_Pnt p;
    gp_Dir m;
    sample_face(s, i, p, m);
    gp_Vec out(axis.Location(), p);
    out -= gp_Vec(axis.Direction()) * out.Dot(gp_Vec(axis.Direction()));
    if (out.Dot(gp_Vec(m)) >= 0) return false;
  }
  if (!have) return false;
  for (int i : group) {
    GeomAbs_SurfaceType type = surface_of(s, i);
    if (type == GeomAbs_Plane) {
      gp_Pnt p;
      gp_Dir m;
      sample_face(s, i, p, m);
      if (!m.IsParallel(n, 1e-6)) return false;
    } else if (type != GeomAbs_Cylinder && type != GeomAbs_Cone) {
      return false;
    }
    for (const TopoDS_Edge& e : s.edges_of(i)) {
      BRepAdaptor_Curve c(e);
      if (c.GetType() != GeomAbs_Circle) return false;
      gp_Circ circle = c.Circle();
      if (gp_Lin(axis).Distance(circle.Location()) > SHEET_JOIN) return false;
      double depth = -gp_Vec(top, circle.Location()).Dot(gp_Vec(n));
      if (depth < -SHEET_JOIN || depth > s.thickness + SHEET_JOIN) return false;
      int j = s.across(e, i);
      on_front = on_front || where[j] == 1;
      on_back = on_back || where[j] == 2;
      wide = std::max(wide, circle.Radius());
      narrow = std::min(narrow, circle.Radius());
    }
  }
  if (!on_front || !on_back || !(tapered || wide - narrow > SHEET_JOIN)) return false;
  // The narrowest circle, at one depth if it occurs at several.
  for (int i : group) {
    for (const TopoDS_Edge& e : s.edges_of(i)) {
      gp_Circ circle = BRepAdaptor_Curve(e).Circle();
      if (circle.Radius() > narrow + SHEET_JOIN) continue;
      double depth = -gp_Vec(top, circle.Location()).Dot(gp_Vec(n));
      if (depth > deepest + SHEET_JOIN) deepest = depth, recess.through.clear();
      if (depth < deepest - SHEET_JOIN) continue;
      bool seen = false;
      for (const TopoDS_Edge& other : recess.through) seen = seen || other.IsSame(e);
      if (!seen) recess.through.push_back(e);
    }
  }
  recess.faces = group;
  return true;
}

// A sheet is wider than it is thick. Without this, the end of a bent strip would pass as a
// flat plate as thick as the strip is wide.
void check_proportion(const Sheet& s, const std::vector<int>& side) {
  double area = 0, round = 0;
  for (int i : side) {
    GProp_GProps surface, outline;
    BRepGProp::SurfaceProperties(s.face(i), surface);
    BRepGProp::LinearProperties(BRepTools::OuterWire(s.face(i)), outline);
    area += surface.Mass();
    round += outline.Mass();
  }
  // An edge of a sheet is far narrower than what lies behind it; a block is only somewhat so.
  double width = 2 * area / round;
  if (width < 0.4 * s.thickness) {
    fail(FAILED, "the face to unfold from is narrower than the sheet is thick: pick a side, not an edge");
  }
  if (width < s.thickness) {
    fail(FAILED, "this is not a sheet: it is thicker than the face is wide");
  }
}

// Checks that the body is a sheet of one thickness as seen from `from`, and returns the faces
// of that side. A face is on this side, on the other side, or part of the rim, which touches
// both; anything else (a boss, a pocket, a step) is refused.
std::vector<int> sheet_side(Sheet& s, std::vector<Recess>& recesses) {
  if (surface_of(s, s.from) != GeomAbs_Plane) {
    fail(INVALID, "the face to unfold from must be flat");
  }
  double           distance = 0;
  int              other = behind(s, distance);
  std::vector<int> front = s.side(s.from);
  std::vector<int> back = s.side(other);
  s.thickness = distance;
  if (surface_of(s, other) == GeomAbs_Plane) {
    gp_Pnt p, q;
    gp_Dir n, m;
    sample_face(s, s.from, p, n);
    sample_face(s, other, q, m);
    s.thickness = gp_Vec(q, p).Dot(gp_Vec(n));
  }
  int              count = s.body.faces.Extent();
  std::vector<int> where(count + 1, 0);
  for (int i : front) where[i] = 1;
  for (int i : back) {
    if (where[i] == 1) {
      fail(FAILED, "the two sides of the sheet run into one another (a rounded edge or a closed shape)");
    }
    where[i] = 2;
  }
  for (const std::vector<int>* list : {&front, &back}) {
    for (int i : *list) {
      GeomAbs_SurfaceType type = surface_of(s, i);
      if (type != GeomAbs_Plane && type != GeomAbs_Cylinder) {
        fail(FAILED, "a face of the sheet is neither flat nor a cylinder");
      }
    }
  }
  for (int i : front) {
    if (!has_partner(s, i, back)) fail(FAILED, "the body is not a sheet of one thickness");
  }
  for (int i : back) {
    if (!has_partner(s, i, front)) fail(FAILED, "the body is not a sheet of one thickness");
  }
  // What is left over is the rim, taken a connected group at a time.
  gp_Pnt top;
  gp_Dir up;
  sample_face(s, s.from, top, up);
  std::vector<bool> grouped(count + 1, false);
  for (int start = 1; start <= count; ++start) {
    if (where[start] != 0 || grouped[start]) continue;
    std::vector<int> group{start};
    grouped[start] = true;
    bool through = true;
    for (size_t n = 0; n < group.size(); ++n) {
      int  i = group[n];
      bool on_front = false, on_back = false;
      for (const TopoDS_Edge& e : s.edges_of(i)) {
        int j = s.across(e, i);
        if (j == 0) continue;
        on_front = on_front || where[j] == 1;
        on_back = on_back || where[j] == 2;
        if (where[j] == 0 && !grouped[j]) {
          grouped[j] = true;
          group.push_back(j);
        }
      }
      through = through && on_front && on_back;
    }
    Recess recess;
    if (read_recess(s, group, where, top, up, recess)) {
      recesses.push_back(recess);
    } else if (!through) {
      fail(FAILED, "the body is not a sheet of one thickness (a sharp corner, boss, pocket, step or edge chamfer)");
    }
  }
  check_proportion(s, front);
  return front;
}

// What a cylindrical face of the side is as a bend.
void read_bend(const Sheet& s, int i, SheetFace& f) {
  BRepAdaptor_Surface a(s.face(i));
  gp_Cylinder         c = a.Cylinder();
  double              u0, u1, v0, v1;
  BRepTools::UVBounds(s.face(i), u0, u1, v0, v1);
  f.flat = false;
  f.axis = c.Axis();
  f.radius = c.Radius();
  f.angle = u1 - u0;
  if (!(f.angle < TURN - 1e-6)) fail(FAILED, "a bend closes on itself; a tube needs a rip");
  gp_Pnt p;
  gp_Dir n;
  sample_face(s, i, p, n);
  gp_Vec from_axis(f.axis.Location(), p);
  gp_Vec radial = from_axis - gp_Vec(f.axis.Direction()) * from_axis.Dot(gp_Vec(f.axis.Direction()));
  f.toward = radial.Dot(gp_Vec(n)) < 0;
  f.inside = f.toward ? f.radius : std::max(0.0, f.radius - s.thickness);
}

gp_XY image(const Sheet& s, const SheetFace& f, int i, const TopoDS_Edge& e,
            const BRepAdaptor_Curve& c, double t) {
  if (f.flat) return f.of_point(c.Value(t));
  TopoDS_Edge in;
  if (!edge_in_face(s.face(i), e, in)) fail(FAILED, "an edge is missing from its face");
  double                    first, last;
  occ::handle<Geom2d_Curve> pcurve = BRep_Tool::CurveOnSurface(in, s.face(i), first, last);
  if (pcurve.IsNull()) fail(FAILED, "an edge has no curve on its face");
  gp_Pnt2d uv = pcurve->Value(t);
  return f.of_uv(uv.X(), uv.Y());
}

// Lays every face of the side flat, walking out from `from` across straight tangent edges.
// `faces` is indexed by face number; a bend's allowance is already in it.
void lay_out(const Sheet& s, const std::vector<int>& side, std::vector<SheetFace>& faces,
             std::vector<bool>& placed) {
  // `from` stays in place: it is seen along its own normal.
  {
    gp_Pnt p;
    gp_Dir n;
    sample_face(s, s.from, p, n);
    gp_XYZ z(0, 0, 1);
    gp_XYZ x = std::fabs(n.Z()) > 0.999999 ? gp_XYZ(1, 0, 0) - n.XYZ() * n.X() : z.Crossed(n.XYZ());
    x.Normalize();
    SheetFace& f = faces[s.from];
    f.o3 = gp_XYZ(0, 0, 0), f.x3 = x, f.y3 = n.XYZ().Crossed(x);
    f.o2 = gp_XY(0, 0), f.x2 = gp_XY(1, 0);
    placed[s.from] = true;
  }
  std::vector<int> queue{s.from};
  for (size_t at = 0; at < queue.size(); ++at) {
    int i = queue[at];
    for (const TopoDS_Edge& e : s.edges_of(i)) {
      int j = s.across(e, i);
      if (j == 0 || !s.tangent(e, i, j)) continue;
      const SheetFace&  parent = faces[i];
      SheetFace&        child = faces[j];
      BRepAdaptor_Curve c(e);
      double            a = c.FirstParameter(), b = c.LastParameter(), mid = (a + b) / 2;
      // One plane cut into two faces is laid out by one motion, whatever the edge between.
      if (parent.flat && child.flat) {
        if (!placed[j]) {
          child = parent;
          placed[j] = true;
          queue.push_back(j);
        }
      } else if (c.GetType() != GeomAbs_Line) {
        continue;
      }
      gp_XY p2 = image(s, parent, i, e, c, mid);
      if (!placed[j]) {
        if (!parent.flat && !child.flat && std::fabs(parent.radius - child.radius) < SHEET_JOIN &&
            gp_Lin(parent.axis).Distance(child.axis.Location()) < SHEET_JOIN) {
          fail(FAILED, "a bend is split into two faces");
        }
        gp_XY d2 = image(s, parent, i, e, c, mid + (b - a) / 4) - p2;
        if (d2.Modulus() < 1e-9) fail(FAILED, "a bend line has no length");
        d2.Normalize();
        gp_Dir d3 = c.Line().Direction();
        gp_Pnt p3 = c.Value(mid);
        TopoDS_Edge in;
        if (!edge_in_face(s.face(j), e, in)) fail(FAILED, "an edge is missing from its face");
        gp_Dir n;
        if (!normal_at_edge(s.face(j), in, mid, n)) fail(FAILED, "a face has no normal at a bend line");
        gp_XYZ across = n.XYZ().Crossed(d3.XYZ());
        child.o2 = p2, child.x2 = d2;
        if (child.flat) {
          child.o3 = p3.XYZ(), child.x3 = d3.XYZ(), child.y3 = across;
        } else {
          double                    first, last;
          occ::handle<Geom2d_Curve> pcurve = BRep_Tool::CurveOnSurface(in, s.face(j), first, last);
          if (pcurve.IsNull()) fail(FAILED, "an edge has no curve on its face");
          gp_Pnt2d            uv = pcurve->Value(mid);
          BRepAdaptor_Surface surface(s.face(j));
          gp_Pnt              p;
          gp_Vec              du, dv;
          surface.D1(uv.X(), uv.Y(), p, du, dv);
          child.u0 = uv.X(), child.v0 = uv.Y();
          child.sv = dv.Dot(gp_Vec(d3)) > 0 ? 1 : -1;
          child.su = du.Dot(gp_Vec(across.X(), across.Y(), across.Z())) > 0 ? 1 : -1;
          child.scale = child.allowance / child.angle;
        }
        placed[j] = true;
        queue.push_back(j);
      } else if (!(parent.flat && child.flat)) {
        gp_XY again = image(s, child, j, e, c, mid);
        if ((again - p2).Modulus() > SHEET_JOIN) {
          fail(FAILED, "the faces form a closed loop; the sheet needs a rip");
        }
      }
    }
  }
  for (int i : side) {
    if (!placed[i]) fail(FAILED, "a face of the sheet is joined by something other than a bend line");
  }
}

// One line of the flat boundary: its points, material on the left, and how it is written.
struct FlatLine {
  int                edge = 0;  // number in the body
  int                face = 0;
  std::vector<gp_XY> points;
  int                kind = 2;  // 0 line, 1 arc, 2 points
  gp_XY              centre;
  double             radius = 0, start = 0, sweep = 0;
};

bool straight(const std::vector<gp_XY>& p) {
  gp_XY  d = p.back() - p.front();
  double length = d.Modulus();
  if (length < 1e-9) return false;
  for (const gp_XY& q : p) {
    if (std::fabs((q - p.front()).Crossed(d)) / length > 1e-7) return false;
  }
  return true;
}

FlatLine flat_line(const Sheet& s, const SheetFace& f, int i, const TopoDS_Edge& e) {
  BRepAdaptor_Curve c(e);
  double            a = c.FirstParameter(), b = c.LastParameter();
  bool              reversed = e.Orientation() == TopAbs_REVERSED;
  FlatLine          line;
  line.edge = s.body.edges.FindIndex(e);
  line.face = i;
  GCPnts_TangentialDeflection points(c, a, b, 0.05, SHEET_CHORD, c.GetType() == GeomAbs_Line ? 2 : 9);
  int                         n = points.NbPoints();
  for (int k = 0; k < n; ++k) {
    double t = points.Parameter(reversed ? n - k : k + 1);
    line.points.push_back(image(s, f, i, e, c, t));
  }
  if (line.points.size() < 2) fail(FAILED, "an edge of the sheet could not be traced");
  if (straight(line.points)) {
    line.kind = 0;
  } else if (f.flat && c.GetType() == GeomAbs_Circle) {
    gp_Circ circle = c.Circle();
    gp_XYZ  normal = f.x3.Crossed(f.y3);
    double  facing = circle.Axis().Direction().XYZ().Dot(normal);
    if (std::fabs(std::fabs(facing) - 1) < 1e-9) {
      line.kind = 1;
      line.centre = f.of_point(circle.Location());
      line.radius = circle.Radius();
      gp_XY d = line.points.front() - line.centre;
      line.start = std::atan2(d.Y(), d.X());
      line.sweep = std::min(b - a, TURN) * (facing > 0 ? 1 : -1) * (reversed ? -1 : 1);
    }
  }
  return line;
}

// A circle of a hole, dropped onto the flat face `i` and run with the material outside it.
FlatLine hole_arc(const Sheet& s, const SheetFace& f, int i, const TopoDS_Edge& e) {
  FlatLine line = flat_line(s, f, i, e);
  gp_XY    centre = f.of_point(BRepAdaptor_Curve(e).Circle().Location());
  gp_XY    a = line.points[0] - centre, b = line.points[1] - centre;
  if (a.Crossed(b) > 0) {
    std::reverse(line.points.begin(), line.points.end());
    if (line.kind == 1) {
      line.start += line.sweep;
      line.sweep = -line.sweep;
    }
  }
  return line;
}

// How many layers of material lie at `p`: the winding number of the boundary about it.
int layers(const std::vector<FlatLine>& lines, const gp_XY& p) {
  int winding = 0;
  for (const FlatLine& line : lines) {
    for (size_t k = 1; k < line.points.size(); ++k) {
      const gp_XY& a = line.points[k - 1];
      const gp_XY& b = line.points[k];
      if ((a.Y() > p.Y()) == (b.Y() > p.Y())) continue;
      double x = a.X() + (p.Y() - a.Y()) * (b.X() - a.X()) / (b.Y() - a.Y());
      if (x > p.X()) winding += b.Y() > a.Y() ? 1 : -1;
    }
  }
  return winding;
}

// Just inside every stretch of the boundary there must be exactly one layer.
void check_overlap(Kernel& k, const std::vector<FlatLine>& lines) {
  occ::handle<CancelIndicator> progress = cancel_indicator(k);
  for (const FlatLine& line : lines) {
    stop_if_cancelled(progress);
    for (size_t n = 1; n < line.points.size(); ++n) {
      gp_XY  d = line.points[n] - line.points[n - 1];
      double length = d.Modulus();
      if (length < 1e-4) continue;
      // Off the middle, so that a corner of another line is not met head on.
      gp_XY p = line.points[n - 1] + d * 0.4871 + left_of(d / length) * 1e-5;
      if (layers(lines, p) != 1) fail(FAILED, "the flat pattern would lie over itself");
    }
  }
}

// For each line, 0 if it is part of the outline and 1 if it bounds a hole. Lines that share a
// corner are one loop; the outline is the loop with the largest box.
std::vector<int> boundaries(const Sheet& s, const std::vector<FlatLine>& lines) {
  std::vector<size_t> parent(lines.size());
  for (size_t i = 0; i < parent.size(); ++i) parent[i] = i;
  auto root = [&](size_t i) {
    while (parent[i] != i) i = parent[i] = parent[parent[i]];
    return i;
  };
  std::map<int, size_t> corner;
  for (size_t i = 0; i < lines.size(); ++i) {
    const TopoDS_Edge& e = TopoDS::Edge(s.body.edges(lines[i].edge));
    if (closed_edge(e)) continue;
    TopoDS_Vertex a, b;
    TopExp::Vertices(e, a, b);
    for (int v : {s.body.vertices.FindIndex(a), s.body.vertices.FindIndex(b)}) {
      auto have = corner.insert({v, i});
      if (!have.second) parent[root(i)] = root(have.first->second);
    }
  }
  std::map<size_t, Bnd_Box2d> boxes;
  for (size_t i = 0; i < lines.size(); ++i) {
    for (const gp_XY& p : lines[i].points) boxes[root(i)].Add(gp_Pnt2d(p));
  }
  size_t outline = 0;
  double largest = -1;
  for (const auto& box : boxes) {
    double x0, y0, x1, y1;
    box.second.Get(x0, y0, x1, y1);
    double area = (x1 - x0) * (y1 - y0);
    if (area > largest) largest = area, outline = box.first;
  }
  std::vector<int> kind(lines.size());
  for (size_t i = 0; i < lines.size(); ++i) kind[i] = root(i) == outline ? 0 : 1;
  return kind;
}

Sheet read_sheet(Kernel& k, In& in) {
  Body& body = k.get(in.num());
  int   from = static_cast<int>(in.num()) + 1;
  if (from < 1 || from > body.faces.Extent()) fail(STALE, "unknown face");
  return Sheet{body, from};
}

void unfold_survey(Kernel& k, In& in, Out& out) {
  Sheet            s = read_sheet(k, in);
  std::vector<Recess> recesses;
  std::vector<int>    side = sheet_side(s, recesses);
  std::vector<int>    bends;
  for (int i : side) {
    if (surface_of(s, i) == GeomAbs_Cylinder) bends.push_back(i);
  }
  out.put(s.thickness);
  out.put(static_cast<double>(bends.size()));
  for (int i : bends) {
    SheetFace f;
    read_bend(s, i, f);
    out.put(i - 1);
    out.put(f.inside);
    out.put(f.angle);
  }
}

void unfold(Kernel& k, In& in, Out& out) {
  Sheet                  s = read_sheet(k, in);
  std::vector<Recess>    recesses;
  std::vector<int>       side = sheet_side(s, recesses);
  std::vector<SheetFace> faces(s.body.faces.Extent() + 1);
  std::vector<bool>      placed(faces.size(), false);
  for (int i : side) {
    if (surface_of(s, i) == GeomAbs_Cylinder) read_bend(s, i, faces[i]);
  }
  for (int n = in.count(); n > 0; --n) {
    int    i = in.count() + 1;
    double allowance = in.num();
    if (i >= static_cast<int>(faces.size()) || faces[i].flat) fail(INVALID, "not a bend face");
    faces[i].allowance = allowance;
  }
  for (int i : side) {
    if (!faces[i].flat && !(faces[i].allowance > 0)) fail(INVALID, "a bend has no flat length");
  }
  lay_out(s, side, faces, placed);

  std::vector<int> recess_of(faces.size(), 0);
  for (size_t r = 0; r < recesses.size(); ++r) {
    for (int i : recesses[r].faces) recess_of[i] = static_cast<int>(r) + 1;
  }
  std::vector<bool>     drawn(recesses.size(), false);
  std::vector<FlatLine> lines;
  for (int i : side) {
    for (const TopoDS_Edge& e : s.edges_of(i)) {
      int j = s.across(e, i);
      if (j != 0 && s.tangent(e, i, j)) continue;  // the faces run on; nothing is cut here
      int r = recess_of[j] - 1;
      if (r < 0) {
        lines.push_back(flat_line(s, faces[i], i, e));
      } else if (!drawn[r]) {
        if (!faces[i].flat) fail(FAILED, "a countersink or counterbore lies on a bend");
        drawn[r] = true;
        for (const TopoDS_Edge& circle : recesses[r].through) {
          lines.push_back(hole_arc(s, faces[i], i, circle));
        }
      }
    }
  }
  check_overlap(k, lines);
  std::vector<int> kind = boundaries(s, lines);

  out.put(s.thickness);
  out.put(static_cast<double>(lines.size()));
  for (size_t n = 0; n < lines.size(); ++n) {
    const FlatLine& line = lines[n];
    out.put(line.edge - 1);
    out.put(kind[n]);
    out.put(line.kind);
    auto point = [&](const gp_XY& p) { out.put(p.X()), out.put(p.Y()); };
    if (line.kind == 0) {
      point(line.points.front());
      point(line.points.back());
    } else if (line.kind == 1) {
      point(line.centre);
      out.put(line.radius), out.put(line.start), out.put(line.sweep);
    } else {
      out.put(static_cast<double>(line.points.size()));
      for (const gp_XY& p : line.points) point(p);
    }
  }
  std::vector<int> bends;
  for (int i : side) {
    if (!faces[i].flat) bends.push_back(i);
  }
  out.put(static_cast<double>(bends.size()));
  for (int i : bends) {
    const SheetFace& f = faces[i];
    double           u0, u1, v0, v1;
    BRepTools::UVBounds(s.face(i), u0, u1, v0, v1);
    gp_XY a = f.of_uv((u0 + u1) / 2, v0), b = f.of_uv((u0 + u1) / 2, v1);
    out.put(i - 1);
    out.put(f.toward ? f.angle : -f.angle);
    out.put(f.inside);
    out.put(f.allowance);
    out.put(a.X()), out.put(a.Y()), out.put(b.X()), out.put(b.Y());
  }
}
