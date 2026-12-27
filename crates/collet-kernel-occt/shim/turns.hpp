// Faces that wind many turns, cut into pieces before a boolean or a mesh. Included by shim.cpp inside its
// namespace.
//
// A helical sweep gives one B-spline face per side of the profile, however many turns it makes.
// OpenCASCADE's boolean loses the intersection of such a face with a flat face often enough that
// a cut comes back unchanged or empty, with no error. Pieces of about a turn intersect reliably,
// and the unification after the boolean joins what is left of them again. Meshing one face of
// two hundred turns also takes five times as long as meshing its pieces.

struct Unwound {
  TopoDS_Shape           shape;   // the body, its long faces cut up
  std::vector<ShapeList> pieces;  // what each face of the body became, by face index less one
  std::vector<ShapeList> edges;   // the same for its edges
  bool                   split = false;  // whether any face was cut up
};

// More knots than this along one direction, and the face is taken to wind several turns. The
// sweep puts about two spans on a turn.
constexpr int LONG_KNOTS = 7, TURN_SPANS = 4;

// The split gives every piece a surface of its own, a trimmed copy. Put the pieces back on the
// face's surface (the same parameters), so that the unification after a boolean sees that they
// belong together and makes one face of what is left.
void share_surface(const TopoDS_Shape& pieces, const TopoDS_Face& whole) {
  BRep_Builder              builder;
  TopLoc_Location           at;
  occ::handle<Geom_Surface> surface = BRep_Tool::Surface(whole, at);
  for (TopExp_Explorer f(pieces, TopAbs_FACE); f.More(); f.Next()) {
    TopoDS_Face piece = TopoDS::Face(f.Current());
    for (TopExp_Explorer e(piece, TopAbs_EDGE); e.More(); e.Next()) {
      const TopoDS_Edge&        edge = TopoDS::Edge(e.Current());
      double                    first = 0, last = 0;
      occ::handle<Geom2d_Curve> curve = BRep_Tool::CurveOnSurface(edge, piece, first, last);
      if (curve.IsNull()) continue;
      builder.UpdateEdge(edge, curve, surface, at, BRep_Tool::Tolerance(edge));
      builder.Range(edge, surface, at, first, last);
    }
    builder.UpdateFace(piece, surface, at, BRep_Tool::Tolerance(whole));
  }
}

// `rejoin`: the pieces are going into a boolean, whose unification should make them one again.
Unwound unwind(const Body& body, bool rejoin) {
  Unwound out;
  out.shape = body.shape;
  occ::handle<ShapeBuild_ReShape> context = new ShapeBuild_ReShape;
  bool                            any = false;
  for (int i = 1; i <= body.faces.Extent(); ++i) {
    TopoDS_Face                      face = TopoDS::Face(body.faces(i));
    occ::handle<Geom_BSplineSurface> surface =
      occ::handle<Geom_BSplineSurface>::DownCast(BRep_Tool::Surface(face));
    if (surface.IsNull()) continue;
    int u = surface->NbUKnots(), v = surface->NbVKnots();
    if (std::max(u, v) <= LONG_KNOTS) continue;
    int parts = (std::max(u, v) - 1 + TURN_SPANS - 1) / TURN_SPANS;
    ShapeUpgrade_ShapeDivideArea divide(face);
    divide.SetContext(context);
    // Keep the surface itself, so that the pieces join into one face again afterwards.
    divide.SetSurfaceSegmentMode(false);
    divide.SetSplittingByNumber(true);
    divide.SetNumbersUVSplits(u > v ? parts : 1, u > v ? 1 : parts);
    divide.NbParts() = parts;
    any = divide.Perform(false) || any;
  }
  if (any) out.shape = context->Apply(body.shape);
  out.split = any;
  if (any && rejoin) {
    for (int i = 1; i <= body.faces.Extent(); ++i) {
      TopoDS_Shape pieces = context->Apply(body.faces(i));
      if (!pieces.IsSame(body.faces(i))) share_surface(pieces, TopoDS::Face(body.faces(i)));
    }
  }
  for (int i = 1; i <= body.faces.Extent(); ++i) {
    ShapeList pieces;
    if (!any) {
      pieces.Append(body.faces(i));
    } else {
      for (TopExp_Explorer ex(context->Apply(body.faces(i)), TopAbs_FACE); ex.More(); ex.Next()) {
        pieces.Append(ex.Current());
      }
    }
    out.pieces.push_back(pieces);
  }
  for (int i = 1; i <= body.edges.Extent(); ++i) {
    ShapeList pieces;
    if (!any) {
      pieces.Append(body.edges(i));
    } else {
      for (TopExp_Explorer ex(context->Apply(body.edges(i)), TopAbs_EDGE); ex.More(); ex.Next()) {
        pieces.Append(ex.Current());
      }
    }
    out.edges.push_back(pieces);
  }
  return out;
}
