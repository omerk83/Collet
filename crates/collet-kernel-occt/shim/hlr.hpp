// Hidden-line views (ADR-0058). OpenCASCADE's exact algorithm (HLRBRep), read through its
// own data structure rather than HLRBRep_HLRToShape, which throws away which model edge each
// drawn line came from. Every piece answers with its source: the edge it is (or is a piece
// of), or the face whose silhouette it is. Nothing is matched by position.

// The faceted mode (HLRBRep_PolyAlgo, on a mesh) is for bodies the exact one is too slow on:
// modelled threads take it over a minute. It names its segments by their source shape.
//
// Several bodies (the components of an assembly) are drawn in one go, so that they hide one
// another; each may be placed by a rigid motion, and every piece says which body it is of.
//
// Input: the number of bodies, then per body its id, 0 or 1 and (if 1) the rotation by rows
// and the translation that place it; the direction towards the viewer, the view's right direction, faceted (0/1). Input body order is the piece's body number.
// Output: the number of HLR curves with no source (expected 0), the number of pieces, then per
// piece: the body number, source kind (0 edge, 1 silhouette of a face), the edge or face number, visible (0/1),
// a 3D point halfway along it, then 0 and two points (a line), 1 and centre, radius, start
// angle, swept angle (an arc in its true shape) or 2, a count and points (anything else).
struct HlrView {
  gp_XYZ right, up, toward;
  gp_Pnt2d at(const gp_Pnt& p) const {
    return gp_Pnt2d(p.XYZ().Dot(right), p.XYZ().Dot(up));
  }
  void put(Out& out, const gp_Pnt2d& p) const {
    out.put(p.X());
    out.put(p.Y());
  }
};

// One body as it stands in the view.
struct HlrBody {
  Body*        body;
  TopoDS_Shape shape;  // placed: a copy of the body's shape, so that no two share a sub-shape
  ShapeMap     edges;  // of the body's own shape
  gp_Trsf      motion; // identity if it is not placed
  std::unique_ptr<BRepBuilderAPI_Transform> make;
  // The image of a sub-shape of the body's own shape.
  TopoDS_Shape placed(const TopoDS_Shape& s) const { return make ? make->ModifiedShape(s) : s; }
};

struct HlrSource {
  int part, kind, number;
};

void hlr_piece(const BRepAdaptor_Curve& c, double a, double b, const HlrView& view,
               const HlrSource& source, bool visible, Out& out, double& written) {
  constexpr double PI2 = 6.283185307179586;
  if (!(b - a > 1e-9)) return;
  Out piece;
  if (c.GetType() == GeomAbs_Line) {
    gp_Pnt2d p = view.at(c.Value(a)), q = view.at(c.Value(b));
    if (p.Distance(q) < 1e-7) return; // seen end on: a point, not a line
    piece.put(0);
    view.put(piece, p);
    view.put(piece, q);
  } else if (c.GetType() == GeomAbs_Circle &&
             std::abs(std::abs(c.Circle().Axis().Direction().XYZ().Dot(view.toward)) - 1) < 1e-9) {
    gp_Circ  circle = c.Circle();
    gp_Pnt2d centre = view.at(circle.Location()), from = view.at(c.Value(a));
    // The parameter runs counter-clockwise about the circle's axis.
    double   turn = circle.Axis().Direction().XYZ().Dot(view.toward) > 0 ? 1.0 : -1.0;
    piece.put(1);
    view.put(piece, centre);
    piece.put(circle.Radius());
    piece.put(std::atan2(from.Y() - centre.Y(), from.X() - centre.X()));
    piece.put(turn * std::min(b - a, PI2));
  } else if (c.GetType() == GeomAbs_Circle &&
             std::abs(c.Circle().Axis().Direction().XYZ().Dot(view.toward)) < 1e-9) {
    // Seen edge on it is a straight line; its ends are found exactly.
    gp_Circ circle = c.Circle();
    gp_XYZ  along = circle.Axis().Direction().XYZ().Crossed(view.toward);
    along.Normalize();
    double turn = std::atan2(circle.YAxis().Direction().XYZ().Dot(along),
                             circle.XAxis().Direction().XYZ().Dot(along));
    double low = 1e300, high = -1e300;
    gp_Pnt first, last;
    auto take = [&](double t) {
      gp_Pnt p = c.Value(t);
      double d = p.XYZ().Dot(along);
      if (d < low) low = d, first = p;
      if (d > high) high = d, last = p;
    };
    take(a);
    take(b);
    for (int k = -3; k <= 3; ++k) {
      double t = turn + k * PI2 / 2;
      if (t > a && t < b) take(t);
    }
    if (view.at(first).Distance(view.at(last)) < 1e-7) return;
    piece.put(0);
    view.put(piece, view.at(first));
    view.put(piece, view.at(last));
  } else {
    GCPnts_TangentialDeflection points(c, a, b, 0.05, 0.005, 2);
    std::vector<gp_Pnt2d>       flat;
    for (int i = 1; i <= points.NbPoints(); ++i) {
      gp_Pnt2d p = view.at(points.Value(i));
      if (flat.empty() || p.Distance(flat.back()) > 1e-9) flat.push_back(p);
    }
    if (flat.size() < 2) return;
    // A circle or ellipse seen edge on is a straight line, and is given as one.
    gp_Pnt2d far = flat[0];
    for (const gp_Pnt2d& p : flat)
      if (p.Distance(flat[0]) > far.Distance(flat[0])) far = p;
    double length = far.Distance(flat[0]), off = 0;
    if (length < 1e-7) return;
    gp_XY  along = (far.XY() - flat[0].XY()) / length;
    double low = 0, high = 0;
    for (const gp_Pnt2d& p : flat) {
      gp_XY d = p.XY() - flat[0].XY();
      off = std::max(off, std::abs(d.Crossed(along)));
      low = std::min(low, d.Dot(along));
      high = std::max(high, d.Dot(along));
    }
    if (off < 1e-7) {
      piece.put(0);
      view.put(piece, gp_Pnt2d(flat[0].XY() + along * low));
      view.put(piece, gp_Pnt2d(flat[0].XY() + along * high));
    } else {
      piece.put(2);
      piece.put(static_cast<double>(flat.size()));
      for (const gp_Pnt2d& p : flat) view.put(piece, p);
    }
  }
  out.put(source.part);
  out.put(source.kind);
  out.put(source.number);
  out.put(visible ? 1 : 0);
  out.put(c.Value((a + b) / 2));
  out.nums.insert(out.nums.end(), piece.nums.begin(), piece.nums.end());
  written += 1;
}

// The faceted view. Meshing is done on a copy, so that a body keeps the mesh it is shown
// with. Straight segments only; model curves are still named, and measured from the model.
void project_faceted(Kernel& k, std::vector<HlrBody>& bodies, const HlrView& view,
                     const gp_Ax2& frame, Out& out) {
  Bnd_Box box;
  for (HlrBody& b : bodies) BRepBndLib::Add(b.shape, box);
  double deflection = std::max(std::sqrt(box.SquareExtent()) * 2e-4, 1e-3);

  NCollection_DataMap<TopoDS_Shape, HlrSource, TopTools_ShapeMapHasher> edge_of, face_of;
  occ::handle<HLRBRep_PolyAlgo> algo = new HLRBRep_PolyAlgo();
  for (int part = 0; part < static_cast<int>(bodies.size()); ++part) {
    HlrBody&            b = bodies[part];
    BRepBuilderAPI_Copy copy(b.shape, true, false);
    TopoDS_Shape        shape = copy.Shape();
    BRepMesh_IncrementalMesh(shape, deflection, false, 0.1, false);
    stop_if_cancelled(cancel_indicator(k));
    for (int i = 1; i <= b.edges.Extent(); ++i)
      edge_of.Bind(copy.ModifiedShape(b.placed(b.edges(i))), HlrSource{part, 0, i});
    for (int i = 1; i <= b.body->faces.Extent(); ++i)
      face_of.Bind(copy.ModifiedShape(b.placed(b.body->faces(i))), HlrSource{part, 1, i - 1});
    algo->Load(shape);
  }
  algo->Projector(HLRAlgo_Projector(frame));
  algo->Update();
  stop_if_cancelled(cancel_indicator(k));

  Out    pieces;
  double written = 0, orphans = 0;
  for (algo->InitHide(); algo->MoreHide(); algo->NextHide()) {
    HLRAlgo_EdgeStatus status;
    TopoDS_Shape       shape;
    bool               rg1, rgn, outline, internal;
    const HLRAlgo_BiPoint::PointsT& points =
      algo->Hide(status, shape, rg1, rgn, outline, internal);
    gp_Pnt a(points.Pnt1), b(points.Pnt2);
    if (shape.IsNull()) {
      orphans += 1;
      continue;
    }
    HlrSource source;
    if (const HlrSource* face = face_of.Seek(shape)) {
      source = *face;
    } else if (const HlrSource* found = edge_of.Seek(shape)) {
      const HlrBody&     of = bodies[found->part];
      const TopoDS_Edge& e = TopoDS::Edge(of.edges(found->number));
      source = HlrSource{found->part, 0, of.body->edges.FindIndex(e) - 1};
      if (source.number < 0) {
        if (BRep_Tool::Degenerated(e) || !outline) continue; // a seam inside a face
        for (const TopoDS_Shape& f : of.body->edgeFaces.FindFromKey(e)) {
          source.kind = 1;
          source.number = of.body->faces.FindIndex(f) - 1;
        }
        if (source.number < 0) continue;
      }
    } else {
      orphans += 1;
      continue;
    }
    auto piece = [&](double s, double t, bool visible) {
      gp_Pnt p(a.XYZ() + (b.XYZ() - a.XYZ()) * s), q(a.XYZ() + (b.XYZ() - a.XYZ()) * t);
      gp_Pnt2d from = view.at(p), to = view.at(q);
      if (from.Distance(to) < 1e-7) return;
      pieces.put(source.part);
      pieces.put(source.kind);
      pieces.put(source.number);
      pieces.put(visible ? 1 : 0);
      pieces.put(gp_Pnt((p.XYZ() + q.XYZ()) / 2));
      pieces.put(0);
      view.put(pieces, from);
      view.put(pieces, to);
      written += 1;
    };
    HLRAlgo_EdgeIterator it;
    for (it.InitVisible(status); it.MoreVisible(); it.NextVisible()) {
      double s, t;
      float  ts, tt;
      it.Visible(s, ts, t, tt);
      piece(s, t, true);
    }
    for (it.InitHidden(status); it.MoreHidden(); it.NextHidden()) {
      double s, t;
      float  ts, tt;
      it.Hidden(s, ts, t, tt);
      piece(s, t, false);
    }
  }
  out.put(orphans);
  out.put(written);
  out.nums.insert(out.nums.end(), pieces.nums.begin(), pieces.nums.end());
}

void project(Kernel& k, In& in, Out& out) {
  int                  count = static_cast<int>(in.num());
  std::vector<HlrBody> bodies(count);
  for (HlrBody& b : bodies) {
    b.body = &k.get(in.num());
    b.shape = b.body->shape;
    TopExp::MapShapes(b.body->shape, TopAbs_EDGE, b.edges);
    if (in.num() != 0) {
      double m[12];
      for (double& v : m) v = in.num();
      b.motion.SetValues(m[0], m[1], m[2], m[9], m[3], m[4], m[5], m[10], m[6], m[7], m[8], m[11]);
    }
  }
  // Each body gets a shape of its own, so that one inserted twice is told apart.
  if (count > 1 || bodies[0].motion.Form() != gp_Identity)
    for (HlrBody& b : bodies) {
      b.make = std::make_unique<BRepBuilderAPI_Transform>(b.body->shape, b.motion, true);
      b.shape = b.make->Shape();
    }
  gp_XYZ toward = in.xyz(), right = in.xyz();
  bool   faceted = in.num() != 0;
  gp_Ax2 frame(gp_Pnt(0, 0, 0), gp_Dir(toward), gp_Dir(right));
  HlrView view{frame.XDirection().XYZ(), frame.YDirection().XYZ(), frame.Direction().XYZ()};

  if (faceted) return project_faceted(k, bodies, view, frame, out);

  occ::handle<HLRBRep_Algo> algo = new HLRBRep_Algo();
  for (HlrBody& b : bodies) algo->Add(b.shape, 0);
  algo->Projector(HLRAlgo_Projector(frame));
  algo->Update();
  stop_if_cancelled(cancel_indicator(k));
  algo->Hide();
  stop_if_cancelled(cancel_indicator(k));

  // Where each curve HLR may hold came from. The outline builder records which pieces it cut
  // an edge into and which silhouette curves it made on each face.
  NCollection_DataMap<TopoDS_Shape, HlrSource, TopTools_ShapeMapHasher> piece_of, outline_of;
  for (int part = 0; part < count; ++part) {
    HlrBody&          b = bodies[part];
    HLRTopoBRep_Data& made = algo->ShapeBounds(part + 1).Shape()->DataStructure();
    for (int i = 1; i <= b.edges.Extent(); ++i) {
      TopoDS_Shape       shape = b.placed(b.edges(i));
      const TopoDS_Edge& e = TopoDS::Edge(shape);
      piece_of.Bind(e, HlrSource{part, 0, i});
      if (made.EdgeHasSplE(e))
        for (const TopoDS_Shape& s : made.EdgeSplE(e)) piece_of.Bind(s, HlrSource{part, 0, i});
    }
    for (int i = 1; i <= b.body->faces.Extent(); ++i) {
      TopoDS_Shape       shape = b.placed(b.body->faces(i));
      const TopoDS_Face& f = TopoDS::Face(shape);
      HlrSource          from{part, 1, i - 1};
      if (made.FaceHasOutL(f))
        for (const TopoDS_Shape& s : made.FaceOutL(f)) outline_of.Bind(s, from);
      if (made.FaceHasIntL(f))
        for (const TopoDS_Shape& s : made.FaceIntL(f)) outline_of.Bind(s, from);
    }
  }

  Out    pieces;
  double written = 0, orphans = 0;
  occ::handle<HLRBRep_Data> data = algo->DataStructure();
  for (int i = 1; i <= data->NbEdges(); ++i) {
    HLRBRep_EdgeData&        edge = data->EDataArray().ChangeValue(i);
    const BRepAdaptor_Curve& c = edge.Geometry().GetCurve();
    const TopoDS_Edge&       shape = c.Edge();
    HlrSource                source;
    if (const HlrSource* from = piece_of.Seek(shape)) {
      const HlrBody&     of = bodies[from->part];
      const TopoDS_Edge& e = TopoDS::Edge(of.edges(from->number));
      source = HlrSource{from->part, 0, of.body->edges.FindIndex(e) - 1};
      if (source.number < 0) {
        // A seam or a degenerate edge: not an edge of the solid. A seam that lies on the
        // silhouette is that face's outline; otherwise it is not drawn.
        if (BRep_Tool::Degenerated(e)) continue;
        // The view as the body's own shape sees it.
        gp_Dir own = gp_Dir(view.toward).Transformed(of.motion.Inverted());
        for (const TopoDS_Shape& f : of.body->edgeFaces.FindFromKey(e)) {
          gp_Dir n;
          if (normal_at_edge(TopoDS::Face(f), e, (c.FirstParameter() + c.LastParameter()) / 2, n) &&
              std::abs(n.Dot(own)) < 1e-6) {
            source.kind = 1;
            source.number = of.body->faces.FindIndex(f) - 1;
          }
        }
        if (source.number < 0) continue;
      }
    } else if (const HlrSource* face = outline_of.Seek(shape)) {
      source = *face;
    } else {
      orphans += 1;
      continue;
    }
    HLRAlgo_EdgeIterator it;
    for (it.InitVisible(edge.Status()); it.MoreVisible(); it.NextVisible()) {
      double a, b;
      float  ta, tb;
      it.Visible(a, ta, b, tb);
      hlr_piece(c, a, b, view, source, true, pieces, written);
    }
    for (it.InitHidden(edge.Status()); it.MoreHidden(); it.NextHidden()) {
      double a, b;
      float  ta, tb;
      it.Hidden(a, ta, b, tb);
      hlr_piece(c, a, b, view, source, false, pieces, written);
    }
  }
  out.put(orphans);
  out.put(written);
  out.nums.insert(out.nums.end(), pieces.nums.begin(), pieces.nums.end());
}
