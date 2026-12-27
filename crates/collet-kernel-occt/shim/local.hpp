// Fillet, chamfer, shell and draft: operations on the edges and faces of one body.
// Included by shim.cpp inside its anonymous namespace.

template <class Op> void trace_blend(Op& op, const Body& body, Trace& trace) {
  trace_faces(op, body, 0, trace);
  for (int i = 1; i <= body.edges.Extent(); ++i) {
    for (const TopoDS_Shape& g : op.Generated(body.edges(i))) trace.add(g, 3, 0, i - 1, 2);
  }
  for (int i = 1; i <= body.vertices.Extent(); ++i) {
    for (const TopoDS_Shape& g : op.Generated(body.vertices(i))) trace.add(g, 4, 0, i - 1, 2);
  }
}

const TopoDS_Edge& edge_of(const Body& body, double index) {
  int i = static_cast<int>(index) + 1;
  if (index < 0 || i > body.edges.Extent()) fail(STALE, "the body has no such edge");
  return TopoDS::Edge(body.edges(i));
}

const char* stripe_reason(ChFiDS_ErrorStatus status) {
  switch (status) {
    case ChFiDS_WalkingFailure:
      return "the blend could not be followed along the edge; the radius may be too large for "
             "the faces beside it, or the edge runs off the end of a face";
    case ChFiDS_StartsolFailure:
      return "the blend could not be started at the end of the edge; the fillet would run off the "
             "end of a face, which OpenCASCADE cannot build yet";
    case ChFiDS_TwistedSurface:
      return "the blend surface would twist; the radius is too large for this edge";
    default:
      return "the blend could not be built where this edge meets its neighbours; try a smaller "
             "radius or leave out one of the edges";
  }
}

// Fails when `shape` is not a valid solid, so a broken body never leaves the kernel. No repair
// is tried: ShapeFix_Shape works on the sub-shapes the result shares with the body it was made
// from, and so changed that body too (review of R8-2: the untouched half of a split block
// gained 3 mm3 after a fillet that failed).
TopoDS_Shape require_valid(const TopoDS_Shape& shape, const char* what) {
  if (shape.IsNull()) fail(FAILED, std::string("the ") + what + " produced no shape");
  if (BRepCheck_Analyzer(shape).IsValid()) return shape;
  fail(FAILED, std::string("the ") + what +
                 " would give a solid that is not valid; the edges or the size do not allow it "
                 "(try a smaller size, or fewer edges at once)");
  return shape;
}

// One fillet attempt with the given blend shape. Returns false and fills `why` on failure.
bool try_fillet(const Body& body, const std::vector<std::pair<const TopoDS_Edge*, double>>& edges,
                ChFi3d_FilletShape shape, BRepFilletAPI_MakeFillet& make, std::string& why,
                const Message_ProgressRange& range) {
  make = BRepFilletAPI_MakeFillet(body.shape, shape);
  for (const auto& e : edges) make.Add(e.second, *e.first);
  make.Build(range);
  if (make.IsDone()) return true;
  std::ostringstream text;
  text << "the fillet could not be built: ";
  int faulty = make.NbFaultyContours();
  if (faulty == 0) {
    text << "OpenCASCADE gave no reason; this is usual where the fillet would run off the end "
            "of a face or cannot join the edges it meets";
  }
  std::vector<std::string> seen;
  for (int i = 1; i <= faulty; ++i) {
    std::string reason = stripe_reason(make.StripeStatus(make.FaultyContour(i)));
    if (std::find(seen.begin(), seen.end(), reason) != seen.end()) continue;
    if (!seen.empty()) text << "; ";
    seen.push_back(reason);
    text << reason;
  }
  why = text.str();
  return false;
}

// Whether `shape` is one of the faces of `result`.
bool face_of_result(const TopoDS_Shape& result, const TopoDS_Shape& shape) {
  for (TopExp_Explorer ex(result, TopAbs_FACE); ex.More(); ex.Next()) {
    if (ex.Current().IsSame(shape)) return true;
  }
  return false;
}

// Whether the inside walls of a shell keep their distance from the outside faces that stayed:
// an offset past a small blend can turn on itself and still pass for a valid solid.
bool thick_enough(const Trace& trace, const std::vector<int>& open, double thickness) {
  BRep_Builder    builder;
  TopoDS_Compound walls, outside;
  builder.MakeCompound(walls);
  builder.MakeCompound(outside);
  int inner = 0, outer = 0;
  for (const auto& entry : trace.entries) {
    int from = static_cast<int>(entry.second.b) + 1;
    if (std::find(open.begin(), open.end(), from) != open.end()) continue;  // the rim
    if (entry.second.kind == 5) {
      builder.Add(walls, entry.first), ++inner;
    } else {
      builder.Add(outside, entry.first), ++outer;
    }
  }
  if (inner == 0 || outer == 0) return false;
  BRepExtrema_DistShapeShape gap(walls, outside);
  return gap.IsDone() && gap.Value() > thickness * (1 - 1e-4);
}

double solid_volume(const TopoDS_Shape& shape) {
  GProp_GProps props;
  BRepGProp::VolumeProperties(shape, props);
  return props.Mass();
}

// The thick solid of OpenCASCADE. False if it made none that hollows the body and keeps every
// face that was not opened.
bool thick_solid(Kernel& k, Body& body, const ShapeList& closing, const std::vector<int>& open,
                 double thickness, TopoDS_Shape& result, Trace& trace) {
  BRepOffsetAPI_MakeThickSolid make;
  // Intersection joins keep the inside corners sharp, so a box stays a box of planes.
  occ::handle<CancelIndicator> progress = cancel_indicator(k);
  make.MakeThickSolidByJoin(body.shape, closing, -thickness, 1.0e-3, BRepOffset_Skin, false, false,
                            GeomAbs_Intersection, false, progress->Start());
  stop_if_cancelled(progress);
  if (!make.IsDone()) return false;
  result = make.Shape();
  // With nothing opened, the offset builder returns the inner solid and drops the
  // outside. A shell has to keep every face that was not opened.
  for (int i = 1; i <= body.faces.Extent(); ++i) {
    if (std::find(open.begin(), open.end(), i) != open.end()) continue;
    const TopoDS_Shape& f = body.faces(i);
    bool                kept = face_of_result(result, f);
    if (!kept) {
      for (const TopoDS_Shape& m : make.Modified(f)) kept = kept || face_of_result(result, m);
    }
    if (!kept) return false;
  }
  if (!BRepCheck_Analyzer(result).IsValid()) return false;
  double whole = solid_volume(body.shape);
  double wall = solid_volume(result);
  if (!(wall > 0) || wall > whole * (1 - 1e-7)) return false;
  for (int i = 1; i <= body.faces.Extent(); ++i) {
    const TopoDS_Shape& f = body.faces(i);
    // Modified and Generated hand back the same list, so copy before using both.
    ShapeList modified = make.Modified(f);
    ShapeList generated = make.Generated(f);
    if (!modified.IsEmpty()) {
      for (const TopoDS_Shape& m : modified) trace.add(m, 0, 0, i - 1, 1);
    } else if (!make.IsDeleted(f)) {
      trace.add(f, 0, 0, i - 1, 0);
    }
    for (const TopoDS_Shape& g : generated) {
      bool also_modified = false;
      for (const TopoDS_Shape& m : modified) also_modified = also_modified || m.IsSame(g);
      if (!also_modified) trace.add(g, 5, 0, i - 1, 2);
    }
  }
  return thick_enough(trace, open, thickness);
}

bool gone(BRepAlgoAPI_Cut& op, const TopoDS_Shape& f) { return op.IsDeleted(f); }
bool gone(BRepTools_History& op, const TopoDS_Shape& f) { return op.IsRemoved(f); }

// What a face has become through `op`, a boolean or a unification.
template <class Op>
ShapeList follow(Op& op, const ShapeList& faces) {
  ShapeList out;
  for (const TopoDS_Shape& f : faces) {
    const ShapeList& modified = op.Modified(f);
    if (!modified.IsEmpty()) {
      for (const TopoDS_Shape& m : modified) out.Append(m);
    } else if (!gone(op, f)) {
      out.Append(f);
    }
  }
  return out;
}

// Whether an opened face shares an edge with a face on the same plane that stays closed (two
// collinear lines of a sketch leave such a pair). OpenCASCADE's thick solid then opens the
// closed one too, without a word.
bool opens_part_of_a_plane(const Body& body, const std::vector<int>& open) {
  auto plane_of = [](const TopoDS_Shape& face) -> std::optional<gp_Pln> {
    BRepAdaptor_Surface surface(TopoDS::Face(face));
    if (surface.GetType() != GeomAbs_Plane) return std::nullopt;
    return surface.Plane();
  };
  for (int i : open) {
    std::optional<gp_Pln> mine = plane_of(body.faces(i));
    if (!mine) continue;
    for (TopExp_Explorer ex(body.faces(i), TopAbs_EDGE); ex.More(); ex.Next()) {
      for (const TopoDS_Shape& other : body.edgeFaces.FindFromKey(ex.Current())) {
        const int j = body.faces.FindIndex(other);
        if (j == i || std::find(open.begin(), open.end(), j) != open.end()) continue;
        std::optional<gp_Pln> theirs = plane_of(other);
        if (theirs && mine->Axis().Direction().IsParallel(theirs->Axis().Direction(), 1e-9) &&
            mine->Distance(theirs->Location()) < 1e-7) {
          return true;
        }
      }
    }
  }
  return false;
}

// The body less an inner solid offset from it by `thickness`. With `outward`, the open faces
// are offset the other way, so that the inner solid breaks through them. Without, every face
// is offset inward and each open face's inner face is drawn out through the opening: the way
// for openings that blends run into.
bool cut_wall(Kernel& k, Body& body, const std::vector<int>& open, double thickness, bool outward,
              TopoDS_Shape& result, Trace& trace) {
  BRepOffset_MakeOffset offset;
  offset.Initialize(body.shape, -thickness, 1.0e-6, BRepOffset_Skin, false, false,
                    GeomAbs_Intersection, false, false);
  if (outward) {
    for (int face : open) offset.SetOffsetOnFace(TopoDS::Face(body.faces(face)), thickness);
  }
  occ::handle<CancelIndicator> progress = cancel_indicator(k);
  offset.MakeOffsetShape(progress->Start());
  stop_if_cancelled(progress);
  if (!offset.IsDone()) return false;
  TopoDS_Shape inner = offset.Shape();
  if (inner.IsNull()) return false;
  if (inner.ShapeType() == TopAbs_SHELL) {
    inner = BRepBuilderAPI_MakeSolid(TopoDS::Shell(inner)).Solid();
  }
  double core = solid_volume(inner);
  if (core < 0) inner.Reverse(), core = -core;
  if (!(core > 0) || !BRepCheck_Analyzer(inner).IsValid()) return false;

  // The inside wall grown from each face of the body.
  std::vector<ShapeList> walls(body.faces.Extent() + 1);
  for (int i = 1; i <= body.faces.Extent(); ++i) {
    for (const TopoDS_Shape& g : offset.Generated(body.faces(i))) walls[i].Append(g);
  }
  ShapeList tools;
  tools.Append(inner);
  if (!outward) {
    for (int face : open) {
      const TopoDS_Face& mouth = TopoDS::Face(body.faces(face));
      BRepAdaptor_Surface surface(mouth);
      if (surface.GetType() != GeomAbs_Plane) return false;
      gp_Dir out = surface.Plane().Axis().Direction();
      if (mouth.Orientation() == TopAbs_REVERSED) out.Reverse();
      // The opening is the face's outline drawn in by the thickness, pushed through the wall
      // into the hollow.
      int wires = 0;
      for (TopExp_Explorer ex(mouth, TopAbs_WIRE); ex.More(); ex.Next()) ++wires;
      if (wires != 1) return false;
      BRepOffsetAPI_MakeOffset inset(mouth, GeomAbs_Intersection);
      inset.Perform(-thickness);
      if (!inset.IsDone() || inset.Shape().IsNull()) return false;
      TopExp_Explorer ring(inset.Shape(), TopAbs_WIRE);
      if (!ring.More()) return false;
      BRepBuilderAPI_MakeFace sheet(surface.Plane(), TopoDS::Wire(ring.Current()), true);
      if (!sheet.IsDone()) return false;
      gp_Trsf lift;
      lift.SetTranslation(gp_Vec(out) * (thickness * 0.5));
      BRepBuilderAPI_Transform above(sheet.Face(), lift, true);
      BRepPrimAPI_MakePrism    prism(above.Shape(), gp_Vec(out) * (-thickness * 2.0));
      tools.Append(prism.Shape());
      walls[face].Clear();
    }
  }
  ShapeList arguments;
  arguments.Append(body.shape);
  BRepAlgoAPI_Cut cut;
  cut.SetArguments(arguments);
  cut.SetTools(tools);
  cut.SetRunParallel(false);
  cut.Build();
  if (!cut.IsDone() || cut.HasErrors()) return false;
  // Faces on one plane stay apart when only some of them are open: joined, the rim of the
  // opening and the closed part would be one face.
  const bool apart = opens_part_of_a_plane(body, open);
  ShapeUpgrade_UnifySameDomain unify(cut.Shape(), true, !apart, false);
  unify.Build();
  result = unify.Shape();
  const occ::handle<BRepTools_History>& merged = unify.History();
  int solids = 0;
  for (TopExp_Explorer ex(result, TopAbs_SOLID); ex.More(); ex.Next()) ++solids;
  double whole = solid_volume(body.shape);
  double wall = solid_volume(result);
  if (solids != 1 || !(wall > 0) || wall > whole * (1 - 1e-7)) return false;
  if (!BRepCheck_Analyzer(result).IsValid()) return false;
  TopTools_IndexedMapOfShape named;
  auto give = [&](const ShapeList& faces, double kind, int from, int change) {
    for (const TopoDS_Shape& f : follow(*merged, faces)) {
      if (named.Contains(f)) continue;
      named.Add(f);
      trace.add(f, kind, 0, from, change);
    }
  };
  // Every face that was not opened is still there.
  for (int i = 1; i <= body.faces.Extent(); ++i) {
    ShapeList was;
    was.Append(body.faces(i));
    ShapeList kept = follow(cut, was);
    bool opened = std::find(open.begin(), open.end(), i) != open.end();
    if (kept.IsEmpty() && !opened) return false;
    bool same = kept.Size() == 1 && kept.First().IsSame(body.faces(i));
    give(kept, 0, i - 1, same ? 0 : 1);
  }
  for (int i = 1; i <= body.faces.Extent(); ++i) give(follow(cut, walls[i]), 5, i - 1, 2);
  // What is left is the side of a drawn-out opening where no wall continues it.
  for (int face : open) {
    for (TopExp_Explorer ex(result, TopAbs_FACE); ex.More(); ex.Next()) {
      if (!named.Contains(ex.Current())) {
        named.Add(ex.Current());
        trace.add(ex.Current(), 5, 0, face - 1, 2);
      }
    }
  }
  return thick_enough(trace, open, thickness);
}

// Hollows a solid, removing `open` faces and leaving a wall of `thickness` inward.
// A face that stays is kept, or modified when its boundary changes. The new inside
// wall is generated from that face. An opened face becomes the end of the wall
// (the rim around the hole), so it is modified rather than deleted.
void shell(Kernel& k, In& in, Out& out) {
  Body&  body = k.get(in.num());
  int    count = in.count();
  double thickness = in.num();
  if (!(thickness > 0)) fail(INVALID, "the wall thickness must be above zero");
  ShapeList        closing;
  std::vector<int> open;
  for (int i = 0; i < count; ++i) {
    double index = in.num();
    int    face = static_cast<int>(index) + 1;
    if (index < 0 || face > body.faces.Extent()) fail(STALE, "the body has no such face");
    closing.Append(body.faces(face));
    open.push_back(face);
  }
  const char* refused = "the shell could not be built: the thickness may be too large, or the "
                        "open faces do not allow a wall";
  Trace        trace;
  TopoDS_Shape result;
  // OpenCASCADE's own thick solid first. It can fail, or hand back the body unhollowed, when a
  // blend meets an opened face; a closed shell it cannot do at all. Then the wall is cut out.
  bool       done = false;
  const bool part = opens_part_of_a_plane(body, open);
  try {
    OCC_CATCH_SIGNALS
    done = !part && thick_solid(k, body, closing, open, thickness, result, trace);
  } catch (const Standard_Failure&) {
    done = false;
  }
  stop_if_cancelled(cancel_indicator(k));
  for (bool outward : {true, false}) {
    // Growing the opened faces outward would take the closed part of their plane along.
    if (done || (!outward && open.empty())) break;
    if (outward && part) continue;
    trace = Trace();
    try {
      OCC_CATCH_SIGNALS
      done = cut_wall(k, body, open, thickness, outward, result, trace);
    } catch (const Standard_Failure&) {
      done = false;
    }
    stop_if_cancelled(cancel_indicator(k));
  }
  if (!done) fail(FAILED, refused);
  result = require_valid(result, "shell");
  emit(k, result, trace, out);
}

void fillet(Kernel& k, In& in, Out& out) {
  Body& body = k.get(in.num());
  int   count = in.count();
  if (count == 0) fail(INVALID, "no edges to round");
  std::vector<std::pair<const TopoDS_Edge*, double>> edges;
  for (int i = 0; i < count; ++i) {
    const TopoDS_Edge& e = edge_of(body, in.num());
    double             radius = in.num();
    if (!(radius > 0)) fail(INVALID, "a fillet radius must be above zero");
    edges.push_back({&e, radius});
  }
  // The default blend shape first; when the builder gives up, the other two get a go before
  // the operation is reported as failed (what OpenCASCADE does differs by shape).
  BRepFilletAPI_MakeFillet make(body.shape);
  std::string              why, first_why;
  bool                     built = false;
  occ::handle<CancelIndicator> progress = cancel_indicator(k);
  for (ChFi3d_FilletShape shape : {ChFi3d_Rational, ChFi3d_QuasiAngular, ChFi3d_Polynomial}) {
    built = try_fillet(body, edges, shape, make, why, progress->Start());
    stop_if_cancelled(progress);
    if (first_why.empty()) first_why = why;
    if (built) break;
  }
  if (!built) fail(FAILED, first_why);
  Trace trace;
  trace_blend(make, body, trace);
  TopoDS_Shape result = require_valid(make.Shape(), "fillet");
  emit(k, result, trace, out);
}

void chamfer(Kernel& k, In& in, Out& out) {
  Body& body = k.get(in.num());
  int   count = in.count();
  if (count == 0) fail(INVALID, "no edges to bevel");
  BRepFilletAPI_MakeChamfer make(body.shape);
  for (int i = 0; i < count; ++i) {
    const TopoDS_Edge& e = edge_of(body, in.num());
    // Mode 0: two distances (equal for a plain chamfer); mode 1: a distance and an angle.
    int    mode = static_cast<int>(in.num());
    double d1 = in.num(), d2 = in.num();
    // The first distance is measured on the first face the edge lists.
    const ShapeList& faces = body.edgeFaces.FindFromKey(e);
    if (mode == 1) {
      if (!(d1 > 0)) fail(INVALID, "a chamfer distance must be above zero");
      if (!(d2 > 0) || !(d2 < M_PI / 2)) fail(INVALID, "a chamfer angle must be between 0 and 90 degrees");
      make.AddDA(d1, d2, e, TopoDS::Face(faces.First()));
      continue;
    }
    if (mode != 0) fail(INVALID, "unknown chamfer size");
    if (!(d1 > 0) || !(d2 > 0)) fail(INVALID, "a chamfer distance must be above zero");
    if (d1 == d2) {
      make.Add(d1, e);
    } else {
      make.Add(d1, d2, e, TopoDS::Face(faces.First()));
    }
  }
  make.Build();
  if (!make.IsDone()) {
    fail(FAILED, "the chamfer could not be built: OpenCASCADE gave no reason (the distance may "
                 "be too large for the faces around the edge)");
  }
  Trace trace;
  trace_blend(make, body, trace);
  TopoDS_Shape result = require_valid(make.Shape(), "chamfer");
  emit(k, result, trace, out);
}

// Tilts faces about where each crosses the neutral plane; the body narrows along the plane's
// normal (the pull direction) for a positive angle. A drafted face is modified from itself.
void draft(Kernel& k, In& in, Out& out) {
  Body&  body = k.get(in.num());
  gp_XYZ origin = in.xyz();
  gp_XYZ normal = in.xyz();
  double angle = in.num();
  int    count = in.count();
  if (count == 0) fail(INVALID, "no faces to draft");
  if (!(std::abs(angle) > 0) || !(std::abs(angle) < M_PI / 2)) {
    fail(INVALID, "a draft angle must be between 0 and 90 degrees");
  }
  if (normal.Modulus() < 1e-12) fail(INVALID, "the neutral plane has no normal");
  gp_Dir pull(normal);
  gp_Pln neutral(gp_Pnt(origin), pull);
  BRepOffsetAPI_DraftAngle make(body.shape);
  for (int i = 0; i < count; ++i) {
    double index = in.num();
    int    face = static_cast<int>(index) + 1;
    if (index < 0 || face > body.faces.Extent()) fail(STALE, "the body has no such face");
    make.Add(TopoDS::Face(body.faces(face)), pull, angle, neutral);
    if (!make.AddDone()) {
      fail(FAILED, "the draft could not be built: a face cannot be tilted about the neutral "
                   "plane (it may be parallel to the plane, or its neighbours do not allow it)");
    }
  }
  make.Build();
  if (!make.IsDone()) {
    fail(FAILED, "the draft could not be built: the faces around the drafted ones could not be "
                 "joined again (try a smaller angle or fewer faces)");
  }
  // `Modified` answers only for the drafted faces; every face is rebuilt, so the others are
  // found through `ModifiedShape`, which maps any sub-shape of the input to its image.
  Trace trace;
  for (int i = 1; i <= body.faces.Extent(); ++i) {
    const TopoDS_Shape& f = body.faces(i);
    ShapeList           modified = make.Modified(f);
    if (!modified.IsEmpty()) {
      for (const TopoDS_Shape& m : modified) trace.add(m, 0, 0, i - 1, 1);
      continue;
    }
    const TopoDS_Shape& image = make.ModifiedShape(f);
    trace.add(image, 0, 0, i - 1, image.IsSame(f) ? 0 : 1);
  }
  TopoDS_Shape result = require_valid(make.Shape(), "draft");
  emit(k, result, trace, out);
}
