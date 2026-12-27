// Direct edits of a body's faces: take faces away and heal the gap, or push faces along their
// outward normals with the neighbouring faces extending or shortening to follow.

// Input: the body, the number of faces, then each face. Faces left are modified from
// themselves where healing changed them; the removed ones leave nothing.
void delete_faces(Kernel& k, In& in, Out& out) {
  Body&                   body = k.get(in.num());
  int                     count = in.count();
  if (count == 0) fail(INVALID, "no faces to delete");
  BRepAlgoAPI_Defeaturing make;
  make.SetShape(body.shape);
  for (int i = 0; i < count; ++i) make.AddFaceToRemove(face_at(body, in.num()));
  make.SetToFillHistory(true);
  make.SetRunParallel(false);
  occ::handle<CancelIndicator> progress = cancel_indicator(k);
  make.Build(progress->Start());
  stop_if_cancelled(progress);
  const char* refused = "the faces could not be removed: the faces around them do not close "
                        "the gap when extended";
  if (!make.IsDone() || make.HasErrors()) fail(FAILED, refused);
  // A face that cannot be removed is left in place with only a warning.
  if (make.HasWarnings()) fail(FAILED, refused);
  Trace trace;
  for (int i = 1; i <= body.faces.Extent(); ++i) {
    const TopoDS_Shape& face = body.faces(i);
    if (make.IsDeleted(face)) continue;
    ShapeList modified = make.Modified(face);
    if (modified.IsEmpty()) trace.add(face, 0, 0, i - 1, 0);
    for (const TopoDS_Shape& m : modified) trace.add(m, 0, 0, i - 1, 1);
  }
  emit(k, require_valid(make.Shape(), "delete face"), trace, out);
}

// Pushes each face by its distance along its outward normal.
void offset_by(Kernel& k, const Body& body,
               const std::vector<std::pair<TopoDS_Face, double>>& pushes, Out& out) {
  BRepOffset_MakeOffset make;
  make.Initialize(body.shape, 0.0, 1e-6, BRepOffset_Skin, true, false, GeomAbs_Intersection,
                  false, false);
  for (const auto& [face, distance] : pushes) make.SetOffsetOnFace(face, distance);
  occ::handle<CancelIndicator> progress = cancel_indicator(k);
  make.MakeOffsetShape(progress->Start());
  stop_if_cancelled(progress);
  const char* refused = "the faces could not be offset: the faces around them cannot follow "
                        "(try a smaller distance)";
  // A push past the far side is reported done with no shape at all.
  if (!make.IsDone() || make.Shape().IsNull()) fail(FAILED, refused);
  TopoDS_Shape result = make.Shape();
  if (result.ShapeType() == TopAbs_SHELL) {
    BRepBuilderAPI_MakeSolid solid(TopoDS::Shell(result));
    if (solid.IsDone()) result = solid.Solid();
  }
  // A face pushed flush with its neighbour leaves two faces on one plane, which OpenCASCADE's
  // draft cannot take (it crashes) and its shell gets wrong. They become one, as in a boolean.
  ShapeUpgrade_UnifySameDomain unify(result, true, true, false);
  unify.Build();
  result = unify.Shape();
  const occ::handle<BRepTools_History>& merged = unify.History();
  Trace trace;
  auto give = [&](const ShapeList& faces, int from, int change) {
    for (const TopoDS_Shape& f : follow(*merged, faces)) trace.add(f, 0, 0, from, change);
  };
  const BRepAlgo_Image& images = make.OffsetFacesFromShapes();
  for (int i = 1; i <= body.faces.Extent(); ++i) {
    const TopoDS_Shape& face = body.faces(i);
    if (images.HasImage(face)) {
      ShapeList last;
      images.LastImage(face, last);
      give(last, i - 1, 1);
    } else {
      ShapeList same;
      same.Append(face);
      give(same, i - 1, 0);
    }
  }
  emit(k, require_valid(result, "offset face"), trace, out);
}

// Input: the body, the number of faces, then each face with its distance, positive outward.
void offset_faces(Kernel& k, In& in, Out& out) {
  Body& body = k.get(in.num());
  int   count = in.count();
  if (count == 0) fail(INVALID, "no faces to offset");
  std::vector<std::pair<TopoDS_Face, double>> pushes;
  for (int i = 0; i < count; ++i) {
    TopoDS_Face face = face_at(body, in.num());
    double      distance = in.num();
    if (!(std::abs(distance) > 0)) fail(INVALID, "a face offset must not be zero");
    pushes.push_back({face, distance});
  }
  offset_by(k, body, pushes, out);
}

// What `face` became in a boolean's result: itself where it was not touched.
template <class Op>
ShapeList images(Op& op, const ShapeList& faces) {
  ShapeList out;
  for (const TopoDS_Shape& face : faces) {
    if (op.IsDeleted(face)) continue;
    ShapeList modified = op.Modified(face);
    if (modified.IsEmpty()) out.Append(face);
    for (const TopoDS_Shape& m : modified) out.Append(m);
  }
  return out;
}

bool has_solid(const TopoDS_Shape& shape) {
  return !shape.IsNull() && TopExp_Explorer(shape, TopAbs_SOLID).More();
}

// Moves a feature with curved faces (a hole, a boss, a slot with round ends): takes its faces
// away, finds what healing filled or removed, and cuts and adds that again at the new place.
void move_feature(Kernel& k, const Body& body, const std::vector<TopoDS_Shape>& moved,
                  const gp_Vec& by, Out& out) {
  const char* refused = "the faces could not be moved: together they are not a hole, boss or "
                        "pocket that the faces around can close over";
  occ::handle<CancelIndicator> progress = cancel_indicator(k);
  BRepAlgoAPI_Defeaturing      heal;
  heal.SetShape(body.shape);
  for (const TopoDS_Shape& f : moved) heal.AddFaceToRemove(f);
  heal.SetToFillHistory(true);
  heal.SetRunParallel(false);
  heal.Build(progress->Start());
  stop_if_cancelled(progress);
  if (!heal.IsDone() || heal.HasErrors() || heal.HasWarnings()) fail(FAILED, refused);
  const TopoDS_Shape healed = heal.Shape();
  TopoDS_Shape       result = healed;

  // The images of each face of the old body in the body being built.
  std::vector<ShapeList> now(body.faces.Extent());
  std::vector<bool>      moving(body.faces.Extent(), false);
  for (const TopoDS_Shape& f : moved) moving[body.faces.FindIndex(f) - 1] = true;
  for (int i = 0; i < body.faces.Extent(); ++i) {
    if (moving[i] || heal.IsDeleted(body.faces(i + 1))) continue;
    ShapeList one;
    one.Append(body.faces(i + 1));
    now[i] = images(heal, one);
  }

  bool any = false;
  // First what the healing filled in (holes), which is cut again; then what it took away
  // (bosses), which is added again.
  for (bool hole : {true, false}) {
    BRepAlgoAPI_Cut differ(hole ? healed : body.shape, hole ? body.shape : healed,
                           progress->Start());
    stop_if_cancelled(progress);
    if (!differ.IsDone() || differ.HasErrors()) fail(FAILED, refused);
    if (!has_solid(differ.Shape())) continue;
    any = true;
    gp_Trsf shift;
    shift.SetTranslation(by);
    BRepBuilderAPI_Transform place(differ.Shape(), shift, true);
    std::unique_ptr<BRepAlgoAPI_BooleanOperation> apply;
    if (hole) apply = std::make_unique<BRepAlgoAPI_Cut>(result, place.Shape(), progress->Start());
    else apply = std::make_unique<BRepAlgoAPI_Fuse>(result, place.Shape(), progress->Start());
    stop_if_cancelled(progress);
    if (!apply->IsDone() || apply->HasErrors()) fail(FAILED, refused);
    apply->SimplifyResult();
    stop_if_cancelled(progress);
    for (int i = 0; i < body.faces.Extent(); ++i) {
      if (!moving[i]) {
        now[i] = images(*apply, now[i]);
        continue;
      }
      ShapeList one;
      one.Append(body.faces(i + 1));
      ShapeList placed;
      for (const TopoDS_Shape& f : images(differ, one)) {
        // Only the faces that bound this difference; the rest were not part of it.
        TopTools_IndexedMapOfShape bounds;
        TopExp::MapShapes(differ.Shape(), TopAbs_FACE, bounds);
        if (bounds.Contains(f)) placed.Append(place.ModifiedShape(f));
      }
      for (const TopoDS_Shape& f : images(*apply, placed)) now[i].Append(f);
    }
    result = apply->Shape();
  }
  if (!any) fail(FAILED, refused);

  TopTools_IndexedMapOfShape kept, traced;
  TopExp::MapShapes(result, TopAbs_FACE, kept);
  for (int i = 0; i < body.faces.Extent(); ++i) {
    bool there = false;
    for (const TopoDS_Shape& f : now[i]) {
      if (!kept.Contains(f)) continue;
      traced.Add(f);
      there = true;
    }
    // A hole or boss moved off the body would vanish without a word.
    if (moving[i] && !there) {
      fail(FAILED, "the move would take these faces off the body and lose them (use Delete "
                   "Face to remove them)");
    }
  }
  // A face no old face accounts for: the end of a pocket left closed inside the body.
  if (traced.Extent() < kept.Extent()) {
    fail(FAILED, "the move would leave new faces inside the body: move these faces only "
                 "across the face they open through");
  }

  Trace trace;
  for (int i = 0; i < body.faces.Extent(); ++i) {
    for (const TopoDS_Shape& f : now[i]) {
      trace.add(f, 0, 0, i, moving[i] || !f.IsSame(body.faces(i + 1)) ? 1 : 0);
    }
  }
  emit(k, require_valid(result, "move face"), trace, out);
}

// A translation along a direction every picked surface runs along (a through hole or slot
// moved along its own axis) changes nothing, so that part of it is dropped.
gp_Vec without_sliding(const std::vector<TopoDS_Shape>& faces, const gp_Vec& by) {
  std::optional<gp_Dir> axis;
  for (const TopoDS_Shape& f : faces) {
    BRepAdaptor_Surface surface(TopoDS::Face(f));
    if (surface.GetType() == GeomAbs_Cylinder) {
      axis = surface.Cylinder().Axis().Direction();
      break;
    }
  }
  if (!axis) return by;
  for (const TopoDS_Shape& f : faces) {
    BRepAdaptor_Surface surface(TopoDS::Face(f));
    const bool runs_along =
        (surface.GetType() == GeomAbs_Cylinder &&
         surface.Cylinder().Axis().Direction().IsParallel(*axis, 1e-9)) ||
        (surface.GetType() == GeomAbs_Plane &&
         surface.Plane().Axis().Direction().IsNormal(*axis, 1e-9));
    if (!runs_along) return by;
  }
  return by - gp_Vec(*axis) * by.Dot(gp_Vec(*axis));
}

// Input: the body, the translation, the number of faces, then each face. Flat faces only are
// pushed along their normals by the part of the translation that lies along each.
void move_faces(Kernel& k, In& in, Out& out) {
  Body&  body = k.get(in.num());
  gp_Vec by(in.xyz());
  int    count = in.count();
  if (count == 0) fail(INVALID, "no faces to move");
  if (!(by.Magnitude() > 1e-9)) fail(INVALID, "the move has no length");
  std::vector<TopoDS_Shape>                    picked;
  std::vector<std::pair<TopoDS_Face, double>> pushes;
  bool                                         flat = true;
  for (int i = 0; i < count; ++i) {
    TopoDS_Face face = face_at(body, in.num());
    picked.push_back(face);
    BRepAdaptor_Surface surface(face);
    if (surface.GetType() != GeomAbs_Plane) {
      flat = false;
      continue;
    }
    gp_Dir normal = surface.Plane().Axis().Direction();
    if (!surface.Plane().Direct()) normal.Reverse();
    if (face.Orientation() == TopAbs_REVERSED) normal.Reverse();
    double distance = by.Dot(gp_Vec(normal));
    if (std::abs(distance) > 1e-9) pushes.push_back({face, distance});
  }
  if (!flat) {
    gp_Vec across = without_sliding(picked, by);
    if (!(across.Magnitude() > 1e-9)) {
      fail(INVALID, "these faces only slide along themselves: nothing would change");
    }
    return move_feature(k, body, picked, across, out);
  }
  if (pushes.empty()) fail(INVALID, "these faces only slide along themselves: nothing would change");
  offset_by(k, body, pushes, out);
}
