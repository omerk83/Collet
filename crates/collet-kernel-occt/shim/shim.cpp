// The only C++ in Collet: one C entry point over OpenCASCADE.
//
// Everything crosses the boundary as flat arrays of doubles (and bytes for files), so the
// Rust side needs one `extern "C"` function and no knowledge of any OCCT type. Bodies stay
// here, in a table owned by a `ck_kernel`, and are named by number.
//
// Every call is wrapped: an OCCT exception becomes an error string, never an abort.

#include <BRepAdaptor_Curve.hxx>
#include <BRepAdaptor_Surface.hxx>
#include <BRepAlgoAPI_Common.hxx>
#include <BRepAlgoAPI_Cut.hxx>
#include <BRepAlgoAPI_Defeaturing.hxx>
#include <BRepBuilderAPI_MakeSolid.hxx>
#include <BRepAlgo_Image.hxx>
#include <BRepAlgoAPI_Fuse.hxx>
#include <BRepAlgoAPI_Splitter.hxx>
#include <BRepBndLib.hxx>
#include <ShapeBuild_ReShape.hxx>
#include <ShapeUpgrade_ShapeDivideArea.hxx>
#include <Geom_BSplineSurface.hxx>
#include <BRepOffsetAPI_MakeOffset.hxx>
#include <TopTools_IndexedMapOfShape.hxx>
#include <BRepTools_History.hxx>
#include <Standard_ErrorHandler.hxx>
#include <BRepBuilderAPI_MakeSolid.hxx>
#include <BRepOffset_MakeOffset.hxx>
#include <gp_Dir2d.hxx>
#include <gp_Lin.hxx>
#include <Geom_CylindricalSurface.hxx>
#include <Geom2d_Line.hxx>
#include <BRepLib.hxx>
#include <BRepExtrema_DistShapeShape.hxx>
#include <Bnd_Box2d.hxx>
#include <IntCurvesFace_ShapeIntersector.hxx>
#include <Bnd_Box.hxx>
#include <BRepBuilderAPI_MakeEdge.hxx>
#include <BRepBuilderAPI_MakeWire.hxx>
#include <BRepAlgoAPI_Section.hxx>
#include <BRepAdaptor_CompCurve.hxx>
#include <GeomAPI_Interpolate.hxx>
#include <Geom_Plane.hxx>
#include <Law_Function.hxx>
#include <Law_Interpol.hxx>
#include <NCollection_Array1.hxx>
#include <TColStd_HArray1OfReal.hxx>
#include <TColgp_HArray1OfPnt.hxx>
#include <gp_Pnt2d.hxx>
#include <GC_MakeArcOfCircle.hxx>
#include <Geom_BSplineCurve.hxx>
#include <NCollection_Array1.hxx>
#include <gp_Elips.hxx>
#include <Geom_Circle.hxx>
#include <BRepBuilderAPI_MakeFace.hxx>
#include <BRepBuilderAPI_MakeVertex.hxx>
#include <BRepBuilderAPI_Transform.hxx>
#include <BRepBuilderAPI_Copy.hxx>
#include <HLRBRep_PolyAlgo.hxx>
#include <GCPnts_TangentialDeflection.hxx>
#include <HLRAlgo_EdgeIterator.hxx>
#include <HLRAlgo_Projector.hxx>
#include <HLRBRep_Algo.hxx>
#include <HLRBRep_Data.hxx>
#include <HLRBRep_EdgeData.hxx>
#include <HLRBRep_ShapeBounds.hxx>
#include <HLRTopoBRep_Data.hxx>
#include <HLRTopoBRep_OutLiner.hxx>
#include <NCollection_DataMap.hxx>
#include <BRepCheck_Analyzer.hxx>
#include <ShapeUpgrade_UnifySameDomain.hxx>
#include <BRepFilletAPI_MakeChamfer.hxx>
#include <BRepFilletAPI_MakeFillet.hxx>
#include <BRepGProp.hxx>
#include <BRepMesh_IncrementalMesh.hxx>
#include <IMeshTools_Parameters.hxx>
#include <BRepOffsetAPI_DraftAngle.hxx>
#include <BRepOffsetAPI_MakePipeShell.hxx>
#include <BRepOffsetAPI_ThruSections.hxx>
#include <BRepOffsetAPI_MakeThickSolid.hxx>
#include <BRepOffset_Mode.hxx>
#include <BRepPrimAPI_MakePrism.hxx>
#include <BRepPrimAPI_MakeRevol.hxx>
#include <BRepSweep_Revol.hxx>
#include <BRepTools.hxx>
#include <ChFi3d_FilletShape.hxx>
#include <ChFiDS_ErrorStatus.hxx>
#include <BRepTopAdaptor_FClass2d.hxx>
#include <BRep_Builder.hxx>
#include <BRep_Tool.hxx>
#include <GCPnts_AbscissaPoint.hxx>
#include <GProp_GProps.hxx>
#include <Geom2d_Curve.hxx>
#include <GeomAbs_JoinType.hxx>
#include <Message.hxx>
#include <Message_Messenger.hxx>
#include <NCollection_IndexedDataMap.hxx>
#include <NCollection_IndexedMap.hxx>
#include <NCollection_List.hxx>
#include <Poly_PolygonOnTriangulation.hxx>
#include <Poly_Triangulation.hxx>
#include <STEPCAFControl_Writer.hxx>
#include <STEPControl_Reader.hxx>
#include <STEPControl_Writer.hxx>
#include <TDataStd_Name.hxx>
#include <TDocStd_Document.hxx>
#include <TDF_Label.hxx>
#include <TopLoc_Location.hxx>
#include <XCAFDoc_DocumentTool.hxx>
#include <XCAFDoc_ShapeTool.hxx>
#include <Standard_Failure.hxx>
#include <Standard_Version.hxx>
#include <TopExp.hxx>
#include <TopExp_Explorer.hxx>
#include <TopTools_ShapeMapHasher.hxx>
#include <TopoDS.hxx>
#include <TopoDS_Compound.hxx>
#include <TopoDS_Edge.hxx>
#include <TopoDS_Face.hxx>
#include <TopoDS_Shape.hxx>
#include <TopoDS_Vertex.hxx>
#include <TopoDS_Wire.hxx>
#include <gp_Circ.hxx>
#include <gp_Mat.hxx>
#include <gp_Cone.hxx>
#include <gp_Cylinder.hxx>
#include <gp_Pln.hxx>
#include <gp_Sphere.hxx>
#include <gp_Torus.hxx>
#include <gp_Trsf.hxx>

#include <algorithm>
#include <cmath>
#include <Message_ProgressIndicator.hxx>
#include <atomic>
#include <cstdint>
#include <cstdlib>
#include <cstring>
#include <map>
#include <mutex>
#include <sstream>
#include <stdexcept>
#include <string>
#include <vector>

extern "C" {
struct ck_out {
  double* nums;
  size_t  n_nums;
  char*   bytes;
  size_t  n_bytes;
  char*   error;
};
struct ck_kernel;
ck_kernel* ck_new(void);
void       ck_free(ck_kernel*);
int        ck_call(ck_kernel*, int op, const double* nums, size_t n_nums, const char* bytes,
                   size_t n_bytes, uintptr_t cancel, ck_out* out);
void       ck_out_free(ck_out*);
}

namespace {

using ShapeMap  = NCollection_IndexedMap<TopoDS_Shape, TopTools_ShapeMapHasher>;
using ShapeList = NCollection_List<TopoDS_Shape>;
using Ancestors =
  NCollection_IndexedDataMap<TopoDS_Shape, NCollection_List<TopoDS_Shape>, TopTools_ShapeMapHasher>;

// Status codes, mirrored in src/ffi.rs.
enum { OK = 0, INVALID = 1, FAILED = 2, STALE = 3, CANCELLED = 4 };

struct Error {
  int         code;
  std::string message;
};

[[noreturn]] void fail(int code, const std::string& message) { throw Error{code, message}; }

// Reads one byte that another thread may set. OpenCASCADE is not safe to call from two
// threads, so this flag is the only shared word: `UserBreak` loads it and the algorithm stops.
class CancelIndicator : public Message_ProgressIndicator {
  DEFINE_STANDARD_RTTI_INLINE(CancelIndicator, Message_ProgressIndicator)
public:
  explicit CancelIndicator(std::atomic<bool>* flag) : flag(flag) {}
  bool UserBreak() override {
    return flag != nullptr && flag->load(std::memory_order_relaxed);
  }
  void Show(const Message_ProgressScope&, const bool) override {}

private:
  std::atomic<bool>* flag;
};

static_assert(sizeof(std::atomic<bool>) == 1, "the cancel flag is one byte, matching Rust");

// A body: its shape and the numbering of its faces, edges and vertices. Seam and degenerate
// edges are artefacts of how OCCT closes periodic surfaces, not edges of the solid; they are
// left out, and so are vertices that only they use.
struct Body {
  TopoDS_Shape shape;
  ShapeMap     faces;    // index - 1 is the face number
  ShapeMap     edges;
  ShapeMap     vertices;
  Ancestors    edgeFaces;
};

bool closed_edge(const TopoDS_Edge& e) {
  TopoDS_Vertex a, b;
  TopExp::Vertices(e, a, b);
  return a.IsNull() || b.IsNull() || a.IsSame(b);
}

void number(Body& body) {
  TopExp::MapShapes(body.shape, TopAbs_FACE, body.faces);
  TopExp::MapShapesAndAncestors(body.shape, TopAbs_EDGE, TopAbs_FACE, body.edgeFaces);
  ShapeMap all;
  TopExp::MapShapes(body.shape, TopAbs_EDGE, all);
  for (int i = 1; i <= all.Extent(); ++i) {
    const TopoDS_Edge& e = TopoDS::Edge(all(i));
    if (BRep_Tool::Degenerated(e)) continue;
    bool seam = false;
    for (const TopoDS_Shape& f : body.edgeFaces.FindFromKey(e)) {
      if (BRep_Tool::IsClosed(e, TopoDS::Face(f))) seam = true;
    }
    if (seam) continue;
    body.edges.Add(e);
    if (!closed_edge(e)) {
      TopoDS_Vertex a, b;
      TopExp::Vertices(e, a, b);
      body.vertices.Add(a);
      body.vertices.Add(b);
    }
  }
}

struct Kernel {
  std::map<uint64_t, Body> bodies;
  uint64_t                 next = 1;
  // Set for the duration of one call. Null when the caller did not pass a flag.
  std::atomic<bool>* cancel = nullptr;

  Body& get(double id) {
    auto it = bodies.find(static_cast<uint64_t>(id));
    if (it == bodies.end()) fail(STALE, "unknown or released body");
    return it->second;
  }

  uint64_t add(const TopoDS_Shape& shape) {
    uint64_t id = next++;
    Body&    body = bodies[id];
    body.shape = shape;
    number(body);
    return id;
  }
};

occ::handle<CancelIndicator> cancel_indicator(Kernel& k) { return new CancelIndicator(k.cancel); }

void stop_if_cancelled(const occ::handle<CancelIndicator>& progress) {
  if (!progress.IsNull() && progress->UserBreak()) fail(CANCELLED, "cancelled");
}

// Reads the flat input.
struct In {
  const double* p;
  size_t        left;
  double        num() {
    if (left == 0) fail(INVALID, "the call is too short");
    --left;
    return *p++;
  }
  int count() {
    double v = num();
    if (!(v >= 0.0) || v > 1e7) fail(INVALID, "a count is out of range");
    return static_cast<int>(v);
  }
  gp_XYZ xyz() {
    double x = num(), y = num(), z = num();
    return gp_XYZ(x, y, z);
  }
};

struct Out {
  std::vector<double> nums;
  std::string         bytes;
  void                put(double v) { nums.push_back(v); }
  void                put(const gp_Pnt& p) { put(p.X()), put(p.Y()), put(p.Z()); }
  void                put(const gp_Dir& d) { put(d.X()), put(d.Y()), put(d.Z()); }
};

// Where the faces of a result came from: per face, (kind, a, b) triples and how it changed.
// Kinds: 0 input face (operand, face), 1 profile segment (tag), 2 cap (0 start, 1 end),
// 3 input edge (operand, edge), 4 input vertex (operand, vertex),
// 5 offset of an input face (operand, face).
// Changes: 0 kept, 1 modified, 2 generated.
struct Origin {
  double kind, a, b;
  bool   operator==(const Origin& o) const { return kind == o.kind && a == o.a && b == o.b; }
};

struct Trace {
  std::vector<std::pair<TopoDS_Shape, Origin>> entries;
  std::vector<int>                             changes;
  void add(const TopoDS_Shape& face, double kind, double a, double b, int change) {
    if (face.IsNull() || face.ShapeType() != TopAbs_FACE) return;
    entries.push_back({face, Origin{kind, a, b}});
    changes.push_back(change);
  }
};

// Registers each solid of `result` as a body and writes them with their history.
void emit(Kernel& k, const TopoDS_Shape& result, const Trace& trace, Out& out) {
  std::vector<TopoDS_Shape> solids;
  if (!result.IsNull()) {
    for (TopExp_Explorer ex(result, TopAbs_SOLID); ex.More(); ex.Next()) solids.push_back(ex.Current());
  }
  out.put(static_cast<double>(solids.size()));
  for (const TopoDS_Shape& solid : solids) {
    uint64_t id = k.add(solid);
    Body&    body = k.bodies[id];
    int      n = body.faces.Extent();
    std::vector<std::vector<Origin>> origins(n);
    std::vector<int>                 change(n, 2);
    for (size_t i = 0; i < trace.entries.size(); ++i) {
      int at = body.faces.FindIndex(trace.entries[i].first);
      if (at == 0) continue;
      auto&         list = origins[at - 1];
      const Origin& o = trace.entries[i].second;
      bool          seen = false;
      for (const Origin& have : list) seen = seen || have == o;
      if (!seen) list.push_back(o);
      change[at - 1] = trace.changes[i];
    }
    out.put(static_cast<double>(id));
    out.put(n);
    for (int f = 0; f < n; ++f) {
      out.put(change[f]);
      out.put(static_cast<double>(origins[f].size()));
      for (const Origin& o : origins[f]) out.put(o.kind), out.put(o.a), out.put(o.b);
    }
  }
}

// ---- Extrude ----

struct Frame {
  gp_XYZ o, x, y, n;
  gp_Pnt at(double u, double v, double h) const { return gp_Pnt(o + x * u + y * v + n * h); }
};

#include "curves.hpp"

// Twice the signed area of a loop in sketch coordinates, arcs taken as polylines.
double signed_area(const std::vector<Seg>& loop) {
  std::vector<std::pair<double, double>> pts;
  for (const Seg& s : loop) {
    if (s.kind == 0) {
      pts.push_back({s.d[0], s.d[1]});
    } else if (s.kind == 1) {
      double cx = s.d[4], cy = s.d[5];
      double a0 = std::atan2(s.d[1] - cy, s.d[0] - cx), a1 = std::atan2(s.d[3] - cy, s.d[2] - cx);
      double r = std::hypot(s.d[0] - cx, s.d[1] - cy);
      bool   ccw = s.d[6] != 0.0;
      double sweep = a1 - a0;
      if (ccw && sweep <= 0) sweep += 2 * M_PI;
      if (!ccw && sweep >= 0) sweep -= 2 * M_PI;
      for (int i = 0; i < 16; ++i) {
        double a = a0 + sweep * i / 16.0;
        pts.push_back({cx + r * std::cos(a), cy + r * std::sin(a)});
      }
    } else if (s.kind == 4) {
      sample_spline(s, pts);
    } else if (s.kind == 3) {
      return 2 * M_PI * std::hypot(s.d[2], s.d[3]) * s.d[4]; // built counter-clockwise
    } else {
      return 2 * M_PI * s.d[2] * s.d[2]; // a circle is built counter-clockwise
    }
  }
  double area = 0;
  for (size_t i = 0; i < pts.size(); ++i) {
    const auto& p = pts[i];
    const auto& q = pts[(i + 1) % pts.size()];
    area += p.first * q.second - q.first * p.second;
  }
  return area;
}

// A wire whose edges are exactly the ones made here, so that the sweep's history can be
// asked about them. `edges` receives one edge per segment.
TopoDS_Wire make_wire(const Frame& fr, double h, const std::vector<Seg>& loop,
                      std::vector<TopoDS_Edge>& edges) {
  BRep_Builder builder;
  TopoDS_Wire  wire;
  builder.MakeWire(wire);
  size_t n = loop.size();
  if (n == 1 && closed_alone(loop[0])) {
    TopoDS_Edge e = closed_edge(fr, h, loop[0]);
    builder.Add(wire, e);
    edges.push_back(e);
    wire.Closed(true);
    return wire;
  }
  std::vector<TopoDS_Vertex> starts;
  for (const Seg& s : loop) {
    if (s.kind == 2 || s.kind == 3) {
      fail(INVALID, "a circle or an ellipse must be a loop of its own");
    }
    std::pair<double, double> start = start_of(s);
    starts.push_back(BRepBuilderAPI_MakeVertex(fr.at(start.first, start.second, h)));
  }
  for (size_t i = 0; i < n; ++i) {
    const Seg&           s = loop[i];
    const TopoDS_Vertex& a = starts[i];
    const TopoDS_Vertex& b = starts[(i + 1) % n];
    BRepBuilderAPI_MakeEdge make;
    if (s.kind == 0) {
      make = BRepBuilderAPI_MakeEdge(a, b);
    } else if (s.kind == 4) {
      make = BRepBuilderAPI_MakeEdge(spline_curve(fr, h, s), a, b);
    } else {
      double r = std::hypot(s.d[0] - s.d[4], s.d[1] - s.d[5]);
      if (!(r > 0)) fail(INVALID, "an arc needs a radius above zero");
      gp_Dir  axis = s.d[6] != 0.0 ? gp_Dir(fr.n) : gp_Dir(fr.n.Reversed());
      gp_Circ circle(gp_Ax2(fr.at(s.d[4], s.d[5], h), axis), r);
      make = BRepBuilderAPI_MakeEdge(circle, a, b);
    }
    if (!make.IsDone()) fail(INVALID, "a profile segment could not be built (zero length?)");
    TopoDS_Edge e = make.Edge();
    builder.Add(wire, e);
    edges.push_back(e);
  }
  wire.Closed(true);
  return wire;
}

// One area of a profile as a planar face, with the edges made for its segments and their
// tags, in the same order.
struct Area {
  TopoDS_Face              face;
  std::vector<TopoDS_Edge> edges;
  std::vector<double>      tags;
};

// Reads the areas of a profile (as `put_loop` in adapter.rs writes them) and builds each as a
// face in the plane of `fr`, `h` along its normal.
std::vector<Area> read_areas(const Frame& fr, double h, In& in) {
  int regions = in.count();
  if (regions == 0) fail(INVALID, "the profile is empty");
  BRep_Builder      builder;
  std::vector<Area> areas;
  for (int r = 0; r < regions; ++r) {
    int loops = in.count();
    if (loops == 0) fail(INVALID, "a profile area has no boundary");
    Area area;
    for (int l = 0; l < loops; ++l) {
      int              count = in.count();
      std::vector<Seg> loop(count);
      for (Seg& s : loop) {
        s.tag = in.num();
        s.kind = static_cast<int>(in.num());
        if (s.kind == 4) {
          read_spline(in, s);
        } else {
          int fields = s.kind == 0 ? 4 : s.kind == 1 ? 7 : s.kind == 2 ? 3 : s.kind == 3 ? 5 : -1;
          if (fields < 0) fail(INVALID, "unknown kind of profile segment");
          for (int i = 0; i < fields; ++i) s.d[i] = in.num();
        }
        area.tags.push_back(s.tag);
      }
      if (loop.empty()) fail(INVALID, "a profile loop is empty");
      TopoDS_Wire wire = make_wire(fr, h, loop, area.edges);
      // The outer boundary runs counter-clockwise about the normal, holes clockwise.
      bool ccw = signed_area(loop) > 0;
      if (ccw != (l == 0)) wire.Reverse();
      if (l == 0) {
        gp_Pln plane(gp_Ax3(fr.at(0, 0, h), gp_Dir(fr.n), gp_Dir(fr.x)));
        BRepBuilderAPI_MakeFace make(plane, wire, true);
        if (!make.IsDone()) fail(INVALID, "the profile does not bound an area");
        area.face = make.Face();
        // A boundary that crosses itself still makes a face; the checker sees it.
        if (!BRepCheck_Analyzer(area.face).IsValid()) {
          fail(INVALID, "the profile's boundary crosses itself");
        }
      } else {
        builder.Add(area.face, wire);
      }
    }
    areas.push_back(area);
  }
  return areas;
}

Frame read_frame(In& in) {
  Frame fr;
  fr.o = in.xyz(), fr.x = in.xyz(), fr.n = in.xyz();
  fr.y = fr.n.Crossed(fr.x);
  return fr;
}

void extrude(Kernel& k, In& in, Out& out) {
  Frame  fr = read_frame(in);
  double from = in.num(), to = in.num();
  if (!(to > from)) fail(INVALID, "the extent is empty");

  BRep_Builder    builder;
  TopoDS_Compound all;
  builder.MakeCompound(all);
  Trace trace;
  for (const Area& area : read_areas(fr, from, in)) {
    BRepPrimAPI_MakePrism prism(area.face, gp_Vec(fr.n * (to - from)));
    prism.Build();
    if (!prism.IsDone()) fail(FAILED, "the sweep failed");
    for (size_t i = 0; i < area.edges.size(); ++i) {
      for (const TopoDS_Shape& side : prism.Generated(area.edges[i])) {
        trace.add(side, 1, area.tags[i], 0, 2);
      }
    }
    trace.add(prism.FirstShape(), 2, 0, 0, 2);
    trace.add(prism.LastShape(), 2, 1, 0, 2);
    builder.Add(all, prism.Shape());
  }
  emit(k, all, trace, out);
}

// ---- Sweep and loft ----

TopoDS_Shape require_valid(const TopoDS_Shape& shape, const char* what);

// The one outer wire of a profile area; sweeps and lofts take no holes yet.
TopoDS_Wire only_wire(const Area& area, const char* what) {
  int wires = 0;
  for (TopExp_Explorer ex(area.face, TopAbs_WIRE); ex.More(); ex.Next()) ++wires;
  if (wires != 1) fail(INVALID, std::string("a ") + what + " profile cannot have holes yet");
  return BRepTools::OuterWire(area.face);
}

// A swept or lofted solid that came out inside out is turned right way round.
TopoDS_Shape right_way_round(const TopoDS_Shape& solid, const char* what) {
  GProp_GProps props;
  BRepGProp::VolumeProperties(solid, props);
  if (std::abs(props.Mass()) < 1e-9) {
    fail(FAILED, std::string("the ") + what + " has no volume: its sections or path lie in one "
                                              "plane");
  }
  if (props.Mass() < 0) return solid.Reversed();
  return solid;
}

// How far the profile reaches from `at`, in any direction (edges sampled).
double profile_reach(const Area& area, const gp_Pnt& at) {
  double reach = 0;
  for (const TopoDS_Edge& edge : area.edges) {
    BRepAdaptor_Curve curve(edge);
    for (int i = 0; i <= 32; ++i) {
      double t = curve.FirstParameter() + (curve.LastParameter() - curve.FirstParameter()) * i / 32.0;
      reach = std::max(reach, at.Distance(curve.Value(t)));
    }
  }
  return reach;
}

#include "sweep_shaping.hpp"

// Input: the profile's plane, the path (its start, a count, then per segment 0 and the end
// point for a line or 1, a point on the arc and the end point for an arc), the twist, the guide,
// and the profile. Side faces name their profile segment, caps their end.
void sweep(Kernel& k, In& in, Out& out) {
  Frame               fr = read_frame(in);
  std::vector<double> radii; // of the path's arcs
  TopoDS_Wire         spine = read_path(in, &radii);
  Shaping             shaping = read_shaping(in, spine, fr);
  gp_Pnt              start =
      BRep_Tool::Pnt(TopExp::FirstVertex(TopoDS::Edge(TopExp_Explorer(spine, TopAbs_EDGE).Current()), true));
  BRep_Builder    builder;
  TopoDS_Compound all;
  builder.MakeCompound(all);
  Trace trace;
  for (const Area& area : read_areas(fr, 0.0, in)) {
    // A profile that reaches past a bend's centre turns inside out there; OpenCASCADE builds
    // a body that passes its checks but is not the sweep.
    double reach = profile_reach(area, start);
    for (double radius : radii) {
      if (reach >= radius * 0.999) {
        fail(FAILED, "the sweep could not be built: the profile is wider than the tightest bend "
                     "of the path");
      }
    }
    BRepOffsetAPI_MakePipeShell make(spine);
    // Where two pieces of the path meet at an angle, mitre the corner.
    make.SetTransitionMode(BRepBuilderAPI_RightCorner);
    if (shaping.auxiliary.IsNull()) {
      if (shaping.law.IsNull()) {
        make.Add(only_wire(area, "sweep"), false, false);
      } else {
        make.SetLaw(only_wire(area, "sweep"), shaping.law, false, false);
      }
    } else {
      make.SetMode(shaping.auxiliary, false, BRepFill_NoContact);
      make.Add(only_wire(area, "sweep"), false, false);
    }
    make.Build();
    if (!make.IsDone() || !make.MakeSolid()) {
      fail(FAILED, "the sweep could not be built: the profile may be too large for the bends "
                   "of the path");
    }
    for (size_t i = 0; i < area.edges.size(); ++i) {
      for (const TopoDS_Shape& side : make.Generated(area.edges[i])) {
        trace.add(side, 1, area.tags[i], 0, 2);
      }
    }
    trace.add(make.FirstShape(), 2, 0, 0, 2);
    trace.add(make.LastShape(), 2, 1, 0, 2);
    builder.Add(all, require_valid(right_way_round(make.Shape(), "sweep"), "sweep"));
  }
  emit(k, all, trace, out);
}

// The outline of one section of a loft.
Area read_section(In& in) {
  Frame             fr = read_frame(in);
  std::vector<Area> areas = read_areas(fr, 0.0, in);
  if (areas.size() != 1) fail(INVALID, "each section of a loft is one outline");
  return areas[0];
}

// The faces grown from the first section's edges, and the two ends.
template <class Maker>
void emit_loft(Kernel& k, Maker& make, const Area& first, Out& out) {
  Trace trace;
  for (size_t i = 0; i < first.edges.size(); ++i) {
    for (const TopoDS_Shape& side : make.Generated(first.edges[i])) {
      trace.add(side, 1, first.tags[i], 0, 2);
    }
  }
  trace.add(make.FirstShape(), 2, 0, 0, 2);
  trace.add(make.LastShape(), 2, 1, 0, 2);
  emit(k, require_valid(right_way_round(make.Shape(), "loft"), "loft"), trace, out);
}

// Input: whether the sides are ruled (straight between sections), the number of sections,
// whether a centreline follows (and then its path), and per section its plane and profile (one
// outline each). Sides name the segment of the first section they grow from; caps their end.
void loft(Kernel& k, In& in, Out& out) {
  bool ruled = in.num() != 0.0;
  int  sections = in.count();
  if (sections < 2) fail(INVALID, "a loft needs two sections at least");
  const char* refused = "the loft could not be built: the sections may cross, or be too "
                        "different to join";
  Area first;
  if (in.num() == 0.0) {
    BRepOffsetAPI_ThruSections make(true, ruled);
    for (int i = 0; i < sections; ++i) {
      Area area = read_section(in);
      make.AddWire(only_wire(area, "loft"));
      if (i == 0) first = area;
    }
    make.Build();
    if (!make.IsDone()) fail(FAILED, refused);
    emit_loft(k, make, first, out);
    return;
  }
  TopoDS_Wire                 spine = read_path(in, nullptr);
  BRepOffsetAPI_MakePipeShell make(spine);
  for (int i = 0; i < sections; ++i) {
    Area area = read_section(in);
    make.Add(only_wire(area, "loft"), false, false);
    if (i == 0) first = area;
  }
  make.Build();
  if (!make.IsDone() || !make.MakeSolid()) fail(FAILED, refused);
  emit_loft(k, make, first, out);
}

#include "helix.hpp"

// ---- Revolve ----

// Input: the plane, a point on the axis and its direction, the angle (radians; a full turn
// when `full` is set) and the profile. The adapter has checked that the axis lies in the
// plane and that the profile stays on one side of it.
void revolve(Kernel& k, In& in, Out& out) {
  Frame  fr = read_frame(in);
  gp_XYZ at = in.xyz(), dir = in.xyz();
  double angle = in.num();
  bool   full = in.num() != 0.0;
  if (dir.Modulus() < 1e-12) fail(INVALID, "the axis has no direction");
  if (!full && !(angle > 0 && angle < 2 * M_PI)) fail(INVALID, "the angle is out of range");
  const gp_Ax1 axis{gp_Pnt(at), gp_Dir(dir)};

  BRep_Builder    builder;
  TopoDS_Compound all;
  builder.MakeCompound(all);
  Trace trace;
  for (const Area& area : read_areas(fr, 0.0, in)) {
    BRepPrimAPI_MakeRevol revol(area.face, axis, full ? 2 * M_PI : angle);
    revol.Build();
    if (!revol.IsDone()) fail(FAILED, "the revolve failed");
    for (size_t i = 0; i < area.edges.size(); ++i) {
      // An edge on the axis sweeps no area: OCCT gives it no face, or a degenerate one that
      // is not part of the solid (and so finds no place in the result).
      const ShapeList& generated = revol.Generated(area.edges[i]);
      for (const TopoDS_Shape& side : generated) trace.add(side, 1, area.tags[i], 0, 2);
      if (generated.IsEmpty()) {
        // In a full turn `Generated` answers nothing for some edges (OCCT 8.0.1: the sweep's
        // "used" bookkeeping of a closed sweep), although the sweep made their face. Ask the
        // sweep itself, which is the same record `Generated` reads.
        auto& sweep = const_cast<BRepSweep_Revol&>(revol.Revol());
        trace.add(sweep.Shape(area.edges[i]), 1, area.tags[i], 0, 2);
      }
    }
    if (!full) {
      trace.add(revol.FirstShape(), 2, 0, 0, 2);
      trace.add(revol.LastShape(), 2, 1, 0, 2);
    }
    builder.Add(all, revol.Shape());
  }
  emit(k, all, trace, out);
}

// ---- History of operations on existing bodies ----

// Faces of `body` (operand `operand`) through an operation that answers Modified/IsDeleted.
#include "turns.hpp"

template <class Op> void trace_faces(Op& op, const Body& body, int operand, Trace& trace) {
  for (int i = 1; i <= body.faces.Extent(); ++i) {
    const TopoDS_Shape& f = body.faces(i);
    const ShapeList&    modified = op.Modified(f);
    if (!modified.IsEmpty()) {
      for (const TopoDS_Shape& m : modified) trace.add(m, 0, operand, i - 1, 1);
    } else if (!op.IsDeleted(f)) {
      trace.add(f, 0, operand, i - 1, 0);
    }
  }
}

// The same for a body whose long faces were cut up first.
template <class Op>
void trace_pieces(Op& op, const Unwound& body, int operand, Trace& trace) {
  for (size_t i = 0; i < body.pieces.size(); ++i) {
    TopTools_IndexedMapOfShape seen;
    auto                       give = [&](const TopoDS_Shape& f, int change) {
      if (seen.Contains(f)) return;
      seen.Add(f);
      trace.add(f, 0, operand, static_cast<int>(i), change);
    };
    bool cut_up = body.pieces[i].Size() > 1;
    for (const TopoDS_Shape& piece : body.pieces[i]) {
      const ShapeList& modified = op.Modified(piece);
      if (!modified.IsEmpty()) {
        for (const TopoDS_Shape& m : modified) give(m, 1);
      } else if (!op.IsDeleted(piece)) {
        give(piece, cut_up ? 1 : 0);
      }
    }
  }
}

// A boolean that leaves no solid (subtract everything) is an empty result, not an error; one
// that leaves a solid which is not valid never leaves the kernel (gap C1 of docs/plan/kernel-gaps.md).
TopoDS_Shape boolean_checked(const TopoDS_Shape& shape) {
  if (shape.IsNull()) return shape;
  TopExp_Explorer solids(shape, TopAbs_SOLID);
  if (!solids.More()) return shape;
  if (BRepCheck_Analyzer(shape).IsValid()) return shape;
  fail(FAILED, "the boolean would give a solid that is not valid; the shapes may touch along "
               "edges or faces that do not match (try moving one a little)");
  return shape;
}

void boolean(Kernel& k, In& in, Out& out) {
  int   kind = static_cast<int>(in.num());
  Body& target = k.get(in.num());
  int   count = in.count();
  if (count == 0) fail(INVALID, "a boolean needs at least one tool");
  std::vector<Body*> tools;
  for (int i = 0; i < count; ++i) tools.push_back(&k.get(in.num()));

  ShapeList arguments, toolShapes;
  Unwound              first = unwind(target, true);
  std::vector<Unwound> rest;
  arguments.Append(first.shape);
  for (Body* t : tools) rest.push_back(unwind(*t, true)), toolShapes.Append(rest.back().shape);
  // Joining the edge pieces of a split helix into one again is most of the time a thread
  // takes, and cannot be cancelled. The faces are still joined; the edges stay in pieces.
  bool split = first.split;
  for (const Unwound& u : rest) split = split || u.split;
  BRepAlgoAPI_Fuse   fuse;
  BRepAlgoAPI_Cut    cut;
  BRepAlgoAPI_Common common;
  BRepAlgoAPI_BooleanOperation* op =
    kind == 0 ? static_cast<BRepAlgoAPI_BooleanOperation*>(&fuse)
    : kind == 1 ? static_cast<BRepAlgoAPI_BooleanOperation*>(&cut)
    : kind == 2 ? static_cast<BRepAlgoAPI_BooleanOperation*>(&common)
                : nullptr;
  if (!op) fail(INVALID, "unknown boolean");
  op->SetArguments(arguments);
  op->SetTools(toolShapes);
  op->SetRunParallel(false);
  occ::handle<CancelIndicator> progress = cancel_indicator(k);
  op->Build(progress->Start());
  stop_if_cancelled(progress);
  if (!op->IsDone() || op->HasErrors()) {
    std::ostringstream why;
    op->DumpErrors(why);
    fail(FAILED, why.str().empty() ? "the boolean failed" : why.str());
  }
  // Faces that end up on one surface side by side become one face, as a user expects of a
  // join; the history follows.
  op->SimplifyResult(!split, true);
  stop_if_cancelled(progress);
  Trace trace;
  trace_pieces(*op, first, 0, trace);
  for (size_t i = 0; i < rest.size(); ++i) trace_pieces(*op, rest[i], static_cast<int>(i) + 1, trace);
  emit(k, boolean_checked(op->Shape()), trace, out);
}

#include "local.hpp"

// ---- Direct edits ----

TopoDS_Face face_at(const Body& body, double index) {
  int face = static_cast<int>(index) + 1;
  if (index < 0 || face > body.faces.Extent()) fail(STALE, "the body has no such face");
  return TopoDS::Face(body.faces(face));
}

#include "direct.hpp"

// ---- Full round ----

// A planar face's plane and its outward normal.
void plane_of_face(const TopoDS_Face& face, const char* role, gp_Pnt& at, gp_Dir& normal) {
  BRepAdaptor_Surface surface(face);
  if (surface.GetType() != GeomAbs_Plane) {
    fail(INVALID, std::string("a full round needs the ") + role + " face to be flat");
  }
  gp_Pln plane = surface.Plane();
  at = plane.Location();
  normal = plane.Axis().Direction();
  if (face.Orientation() == TopAbs_REVERSED) normal.Reverse();
}

// Rounds the centre face away completely: between two parallel flat side faces a distance t
// apart, the flat centre face (square to both, a rectangle spanning them) becomes a half
// cylinder of radius t/2 tangent to both sides. OpenCASCADE's fillet fails at that radius
// (the centre face shrinks to nothing), so the two corner pieces are cut away instead.
// History: the half cylinder is the centre face, modified; the sides are modified.
void full_round(Kernel& k, In& in, Out& out) {
  Body& body = k.get(in.num());
  int   index[3];
  for (int& i : index) {
    double v = in.num();
    if (v < 0 || static_cast<int>(v) + 1 > body.faces.Extent()) fail(STALE, "the body has no such face");
    i = static_cast<int>(v) + 1;
  }
  if (index[0] == index[1] || index[1] == index[2] || index[0] == index[2]) {
    fail(INVALID, "a full round needs three different faces: a side, the centre and the other side");
  }
  TopoDS_Face side_a = TopoDS::Face(body.faces(index[0]));
  TopoDS_Face centre = TopoDS::Face(body.faces(index[1]));
  TopoDS_Face side_b = TopoDS::Face(body.faces(index[2]));
  gp_Pnt      pa, pb, pc;
  gp_Dir      na, nb, nc;
  plane_of_face(side_a, "side", pa, na);
  plane_of_face(side_b, "side", pb, nb);
  plane_of_face(centre, "centre", pc, nc);
  if (gp_Vec(na).Crossed(gp_Vec(nb)).Magnitude() > 1e-9) {
    fail(FAILED, "a full round needs the two side faces to be parallel; for other faces use a "
                 "fillet with a smaller radius");
  }
  if (std::abs(na.Dot(nc)) > 1e-9) {
    fail(FAILED, "a full round needs the centre face to be square to the side faces");
  }
  gp_Vec across(na);
  double t = std::abs(gp_Vec(pa, pb).Dot(across));
  if (t < 1e-6) fail(INVALID, "the two side faces are the same plane");
  double r = t / 2.0;
  gp_Dir along(across.Crossed(gp_Vec(nc)));
  // The centre face's extent across and along the sides, and whether it is a rectangle.
  double lo_a = 1e300, hi_a = -1e300, lo_e = 1e300, hi_e = -1e300;
  for (TopExp_Explorer ex(centre, TopAbs_VERTEX); ex.More(); ex.Next()) {
    gp_Pnt p = BRep_Tool::Pnt(TopoDS::Vertex(ex.Current()));
    double x = gp_Vec(gp_Pnt(0, 0, 0), p).Dot(across);
    double y = gp_Vec(gp_Pnt(0, 0, 0), p).Dot(gp_Vec(along));
    lo_a = std::min(lo_a, x), hi_a = std::max(hi_a, x);
    lo_e = std::min(lo_e, y), hi_e = std::max(hi_e, y);
  }
  GProp_GProps props;
  BRepGProp::SurfaceProperties(centre, props);
  double length = hi_e - lo_e;
  if (std::abs((hi_a - lo_a) - t) > 1e-6 * std::max(1.0, t) ||
      std::abs(props.Mass() - t * length) > 1e-6 * std::max(1.0, t * length)) {
    fail(FAILED, "a full round needs the centre face to be a rectangle that spans both side faces");
  }
  // The point on the mid plane and the centre plane, at the start of the centre face.
  double mid = (gp_Vec(gp_Pnt(0, 0, 0), pa).Dot(across) + gp_Vec(gp_Pnt(0, 0, 0), pb).Dot(across)) / 2.0;
  gp_Vec shift = across * (mid - gp_Vec(gp_Pnt(0, 0, 0), pc).Dot(across));
  gp_Pnt origin = pc.Translated(shift);
  origin.Translate(gp_Vec(along) * (lo_e - gp_Vec(gp_Pnt(0, 0, 0), origin).Dot(gp_Vec(along))));
  auto at = [&](double x, double y) {
    return origin.Translated(across * x + gp_Vec(nc) * y);
  };
  ShapeList tools;
  TopoDS_Shape arcs[2];
  for (int side = 0; side < 2; ++side) {
    double s = side == 0 ? -1.0 : 1.0;
    double c = std::sqrt(0.5) * r;
    gp_Pnt corner = at(s * r, 0), foot = at(s * r, -r), top = at(0, 0);
    Handle(Geom_TrimmedCurve) arc = GC_MakeArcOfCircle(top, at(s * c, -r + c), foot).Value();
    BRepBuilderAPI_MakeWire wire;
    wire.Add(BRepBuilderAPI_MakeEdge(foot, corner));
    wire.Add(BRepBuilderAPI_MakeEdge(corner, top));
    wire.Add(BRepBuilderAPI_MakeEdge(arc));
    if (!wire.IsDone()) fail(FAILED, "the full round could not be set up");
    BRepBuilderAPI_MakeFace profile(wire.Wire(), true);
    if (!profile.IsDone()) fail(FAILED, "the full round could not be set up");
    BRepPrimAPI_MakePrism prism(profile.Face(), gp_Vec(along) * length);
    if (!prism.IsDone()) fail(FAILED, "the full round could not be set up");
    tools.Append(prism.Shape());
    for (TopExp_Explorer ex(prism.Shape(), TopAbs_FACE); ex.More(); ex.Next()) {
      if (BRepAdaptor_Surface(TopoDS::Face(ex.Current())).GetType() == GeomAbs_Cylinder) {
        arcs[side] = ex.Current();
      }
    }
  }
  ShapeList arguments;
  arguments.Append(body.shape);
  BRepAlgoAPI_Cut cut;
  cut.SetArguments(arguments);
  cut.SetTools(tools);
  cut.SetRunParallel(false);
  cut.Build();
  if (!cut.IsDone() || cut.HasErrors()) {
    fail(FAILED, "the full round could not be built: the faces around the centre face are in "
                 "the way");
  }
  cut.SimplifyResult();
  Trace trace;
  trace_faces(cut, body, 0, trace);
  for (const TopoDS_Shape& arc : arcs) {
    for (const TopoDS_Shape& m : cut.Modified(arc)) trace.add(m, 0, 0, index[1] - 1, 1);
  }
  emit(k, require_valid(cut.Shape(), "full round"), trace, out);
}

// ---- Split ----

// Cuts a body in two along a plane. Every face keeps its history; the new faces on the cut
// (one on each piece) come from the plane and are reported as the end cap, which is how the
// naming layer calls a face this operation made.
void split(Kernel& k, In& in, Out& out) {
  Body&  body = k.get(in.num());
  gp_XYZ origin = in.xyz();
  gp_XYZ normal = in.xyz();
  if (normal.Modulus() < 1e-12) fail(INVALID, "the splitting plane has no normal");
  gp_Pnt at(origin);
  gp_Dir direction(normal);
  gp_Pln plane(at, direction);
  Bnd_Box box;
  BRepBndLib::Add(body.shape, box);
  if (box.IsVoid()) fail(FAILED, "the body has no extent to split");
  double reach = std::sqrt(box.SquareExtent()) + at.Distance(gp_Pnt(
      (box.CornerMin().X() + box.CornerMax().X()) / 2, (box.CornerMin().Y() + box.CornerMax().Y()) / 2,
      (box.CornerMin().Z() + box.CornerMax().Z()) / 2));
  BRepBuilderAPI_MakeFace sheet(plane, -reach - 1.0, reach + 1.0, -reach - 1.0, reach + 1.0);
  if (!sheet.IsDone()) fail(FAILED, "the splitting plane could not be set up");
  ShapeList arguments, tools;
  arguments.Append(body.shape);
  tools.Append(sheet.Face());
  BRepAlgoAPI_Splitter splitter;
  splitter.SetArguments(arguments);
  splitter.SetTools(tools);
  splitter.SetRunParallel(false);
  splitter.Build();
  if (!splitter.IsDone() || splitter.HasErrors()) fail(FAILED, "the body could not be split");
  TopoDS_Shape result = splitter.Shape();
  int          solids = 0;
  for (TopExp_Explorer ex(result, TopAbs_SOLID); ex.More(); ex.Next()) ++solids;
  if (solids < 2) fail(FAILED, "the plane does not cross the body, so nothing is split");
  Trace trace;
  trace_faces(splitter, body, 0, trace);
  for (const TopoDS_Shape& m : splitter.Modified(sheet.Face())) trace.add(m, 2, 1, 0, 2);
  emit(k, require_valid(result, "split"), trace, out);
}

// A tight box around a body: its smallest and then its largest corner.
void bounds(Kernel& k, In& in, Out& out) {
  Body&   body = k.get(in.num());
  Bnd_Box box;
  BRepBndLib::AddOptimal(body.shape, box, false, false);
  if (box.IsVoid()) fail(FAILED, "the body has no extent");
  out.put(box.CornerMin());
  out.put(box.CornerMax());
}

// Input: two items, each a body, a kind (0 the body, 1 a face, 2 an edge, 3 a vertex) and an
// index. The least distance and the closest point on each.
void distance(Kernel& k, In& in, Out& out) {
  auto item = [&]() -> TopoDS_Shape {
    Body& body = k.get(in.num());
    int   kind = static_cast<int>(in.num());
    int   index = in.count();
    if (kind == 0) return body.shape;
    if (kind < 0 || kind > 3) fail(INVALID, "unknown kind of thing to measure");
    const ShapeMap& map = kind == 1 ? body.faces : kind == 2 ? body.edges : body.vertices;
    if (index >= map.Extent()) fail(STALE, "the body has no such face, edge or vertex");
    return map(index + 1);
  };
  TopoDS_Shape               a = item();
  TopoDS_Shape               b = item();
  occ::handle<CancelIndicator> progress = cancel_indicator(k);
  BRepExtrema_DistShapeShape gap;
  gap.LoadS1(a);
  gap.LoadS2(b);
  gap.Perform(progress->Start());
  stop_if_cancelled(progress);
  if (!gap.IsDone() || gap.NbSolution() < 1) fail(FAILED, "the distance could not be measured");
  out.put(gap.Value());
  out.put(gap.PointOnShape1(1));
  out.put(gap.PointOnShape2(1));
}

// Where a face crosses a plane: lines, circles and arcs; anything else is only counted. A
// circle the kernel cut at its seam is put back together.
void section_curves(Kernel& k, In& in, Out& out) {
  Body&       body = k.get(in.num());
  int index = in.count();
  if (index >= body.faces.Extent()) fail(STALE, "the body has no such face");
  TopoDS_Face face = TopoDS::Face(body.faces(index + 1));
  Frame       fr = read_frame(in);
  BRepAlgoAPI_Section cut(face, gp_Pln(gp_Pnt(fr.o), gp_Dir(fr.n)), false);
  cut.Build();
  if (!cut.IsDone()) fail(FAILED, "the face could not be cut by the plane");
  struct Round {
    gp_Circ circle;
    double  angle = 0;
    std::vector<std::pair<gp_Pnt, gp_Pnt>> pieces;
  };
  std::vector<std::pair<gp_Pnt, gp_Pnt>> lines;
  std::vector<Round>                     rounds;
  int                                    others = 0;
  for (TopExp_Explorer ex(cut.Shape(), TopAbs_EDGE); ex.More(); ex.Next()) {
    BRepAdaptor_Curve c(TopoDS::Edge(ex.Current()));
    double            a = c.FirstParameter(), b = c.LastParameter();
    if (c.GetType() == GeomAbs_Line) {
      lines.push_back({c.Value(a), c.Value(b)});
    } else if (c.GetType() == GeomAbs_Circle) {
      gp_Circ circle = c.Circle();
      Round*  found = nullptr;
      for (Round& r : rounds) {
        if (r.circle.Location().Distance(circle.Location()) < 1e-7 &&
            std::abs(r.circle.Radius() - circle.Radius()) < 1e-7) {
          found = &r;
        }
      }
      if (!found) rounds.push_back({circle}), found = &rounds.back();
      found->angle += b - a;
      // Each piece runs counter-clockwise about the first piece's axis.
      bool same = found->circle.Axis().Direction().Dot(circle.Axis().Direction()) > 0;
      found->pieces.push_back(same ? std::make_pair(c.Value(a), c.Value(b))
                                   : std::make_pair(c.Value(b), c.Value(a)));
    } else {
      ++others;
    }
  }
  // Arcs that together miss part of the circle stay as they are.
  int arcs = 0;
  for (const Round& r : rounds) {
    arcs += r.angle > 2 * M_PI - 1e-7 ? 1 : static_cast<int>(r.pieces.size());
  }
  out.put(static_cast<double>(lines.size() + arcs + others));
  for (const auto& line : lines) out.put(0), out.put(line.first), out.put(line.second);
  for (const Round& r : rounds) {
    gp_Dir axis = r.circle.Axis().Direction();
    if (r.angle > 2 * M_PI - 1e-7) {
      out.put(1), out.put(r.circle.Location()), out.put(axis), out.put(r.circle.Radius());
      continue;
    }
    for (const auto& piece : r.pieces) {
      out.put(2), out.put(r.circle.Location()), out.put(axis);
      out.put(piece.first), out.put(piece.second);
    }
  }
  for (int i = 0; i < others; ++i) out.put(3);
}

void transform(Kernel& k, In& in, Out& out) {
  Body&  body = k.get(in.num());
  double m[12];
  for (double& v : m) v = in.num();
  gp_Trsf t;
  t.SetValues(m[0], m[1], m[2], m[9], m[3], m[4], m[5], m[10], m[6], m[7], m[8], m[11]);
  BRepBuilderAPI_Transform make(body.shape, t, true);
  if (!make.IsDone()) fail(FAILED, "the body could not be moved");
  Trace trace;
  for (int i = 1; i <= body.faces.Extent(); ++i) {
    trace.add(make.ModifiedShape(body.faces(i)), 0, 0, i - 1, 0);
  }
  emit(k, make.Shape(), trace, out);
}

#include "query.hpp"

#include "hlr.hpp"
#include "unfold.hpp"

void mass(Kernel& k, In& in, Out& out) {
  Body&        body = k.get(in.num());
  GProp_GProps volume, surface;
  BRepGProp::VolumeProperties(body.shape, volume);
  // The inertia stays with the fixed rule: integrating it too takes ten times as long.
  GProp_GProps inertia = volume;
  if (free_form(body.shape)) {
    // The fixed rule is off by 1e-4 across the joints of a spline; integrate to a tolerance.
    // The Gauss-Kronrod integrator follows every knot span, but takes ten seconds to find the
    // centroid of one swept face of degree six (not the volume alone). So take its volume,
    // and the centroid from the adaptive Gauss rule wherever that rule finds the same volume.
    GProp_GProps spans;
    BRepGProp::VolumePropertiesGK(body.shape, spans, 1e-9, false, true, false, false);
    stop_if_cancelled(cancel_indicator(k));
    volume = GProp_GProps();
    BRepGProp::VolumeProperties(body.shape, volume, 1e-9, false);
    if (std::abs(volume.Mass() - spans.Mass()) > 1e-9 * std::abs(spans.Mass())) {
      volume = GProp_GProps();
      stop_if_cancelled(cancel_indicator(k));
      BRepGProp::VolumePropertiesGK(body.shape, volume, 1e-9, false, true, true, false);
    }
    stop_if_cancelled(cancel_indicator(k));
    BRepGProp::SurfaceProperties(body.shape, surface, 1e-8);
  } else {
    BRepGProp::SurfaceProperties(body.shape, surface);
  }
  out.put(volume.Mass());
  out.put(surface.Mass());
  out.put(volume.CentreOfMass());
  // The tensor of inertia about the centre of mass, for a density of one: the three
  // diagonal terms, then xy, xz and yz.
  gp_Mat m = inertia.MatrixOfInertia();
  out.put(m.Value(1, 1));
  out.put(m.Value(2, 2));
  out.put(m.Value(3, 3));
  out.put(m.Value(1, 2));
  out.put(m.Value(1, 3));
  out.put(m.Value(2, 3));
}

void check(Kernel& k, In& in, Out& out) {
  Body&              body = k.get(in.num());
  BRepCheck_Analyzer analyzer(body.shape);
  bool               closed = true;
  for (int i = 1; i <= body.edgeFaces.Extent(); ++i) {
    const TopoDS_Edge& e = TopoDS::Edge(body.edgeFaces.FindKey(i));
    if (BRep_Tool::Degenerated(e)) continue;
    // A seam is listed twice by its one face.
    if (body.edgeFaces(i).Extent() != 2) closed = false;
  }
  out.put(analyzer.IsValid() ? 1 : 0);
  out.put(closed ? 1 : 0);
}

// ---- Files ----

void export_step(Kernel& k, In& in, Out& out) {
  int               count = in.count();
  STEPControl_Writer writer;
  for (int i = 0; i < count; ++i) {
    if (writer.Transfer(k.get(in.num()).shape, STEPControl_AsIs) != IFSelect_RetDone) {
      fail(FAILED, "a body could not be written as STEP");
    }
  }
  std::ostringstream stream;
  if (writer.WriteStream(stream) != IFSelect_RetDone) fail(FAILED, "the STEP file could not be written");
  out.bytes = stream.str();
}

#include "assembly.hpp"

void import_step(Kernel& k, const std::string& bytes, Out& out) {
  std::istringstream stream(bytes);
  STEPControl_Reader reader;
  if (reader.ReadStream("import.step", stream) != IFSelect_RetDone) {
    fail(INVALID, "this is not a STEP file that can be read");
  }
  reader.TransferRoots();
  TopoDS_Shape shape = reader.OneShape();
  std::vector<double> ids;
  if (!shape.IsNull()) {
    for (TopExp_Explorer ex(shape, TopAbs_SOLID); ex.More(); ex.Next()) {
      // Coplanar and coaxial faces a file leaves split become one, so draft and shell (which
      // fail on split faces) work on an imported body. Kept as it was if unifying fails.
      TopoDS_Shape solid = ex.Current();
      try {
        ShapeUpgrade_UnifySameDomain unify(solid, true, true, true);
        unify.Build();
        TopExp_Explorer merged(unify.Shape(), TopAbs_SOLID);
        if (merged.More() && BRepCheck_Analyzer(merged.Current()).IsValid()) solid = merged.Current();
      } catch (const Standard_Failure&) {
      }
      ids.push_back(static_cast<double>(k.add(solid)));
    }
  }
  out.put(static_cast<double>(ids.size()));
  for (double id : ids) out.put(id);
}

void save(Kernel& k, In& in, Out& out) {
  std::ostringstream stream;
  // Without the display mesh: it is not part of the body and differs from run to run of
  // the mesher's settings.
  BRepTools::Write(k.get(in.num()).shape, stream, false, false, TopTools_FormatVersion_CURRENT);
  out.bytes = stream.str();
}

void load(Kernel& k, const std::string& bytes, Out& out) {
  std::istringstream stream(bytes);
  TopoDS_Shape       shape;
  BRep_Builder       builder;
  BRepTools::Read(shape, stream, builder);
  if (shape.IsNull() || shape.ShapeType() != TopAbs_SOLID) fail(INVALID, "not a saved body");
  out.put(static_cast<double>(k.add(shape)));
}

void dispatch(Kernel& k, int op, In& in, const std::string& bytes, Out& out) {
  // Once a build is cancelled, nothing further of it starts. Releasing still has to work.
  if (op != 14) stop_if_cancelled(cancel_indicator(k));
  switch (op) {
    case 0: out.bytes = OCC_VERSION_COMPLETE; break;
    case 1: extrude(k, in, out); break;
    case 2: boolean(k, in, out); break;
    case 3: fillet(k, in, out); break;
    case 4: chamfer(k, in, out); break;
    case 5: transform(k, in, out); break;
    case 6: topology(k, in, out); break;
    case 7: tessellate(k, in, out); break;
    case 8: mass(k, in, out); break;
    case 9: check(k, in, out); break;
    case 10: export_step(k, in, out); break;
    case 11: import_step(k, bytes, out); break;
    case 12: save(k, in, out); break;
    case 13: load(k, bytes, out); break;
    case 14: k.bodies.erase(static_cast<uint64_t>(in.num())); break;
    case 15: revolve(k, in, out); break;
    case 16: shell(k, in, out); break;
    case 17: draft(k, in, out); break;
    case 18: full_round(k, in, out); break;
    case 19: split(k, in, out); break;
    case 20: sweep(k, in, out); break;
    case 21: loft(k, in, out); break;
    case 22: section_curves(k, in, out); break;
    case 23: bounds(k, in, out); break;
    case 24: helix(k, in, out); break;
    case 25: distance(k, in, out); break;
    case 26: delete_faces(k, in, out); break;
    case 27: offset_faces(k, in, out); break;
    case 28: move_faces(k, in, out); break;
    case 29: export_assembly(k, in, bytes, out); break;
    case 30: project(k, in, out); break;
    case 31: unfold_survey(k, in, out); break;
    case 32: unfold(k, in, out); break;
    default: fail(INVALID, "unknown operation");
  }
}

char* copy(const std::string& text) {
  char* p = static_cast<char*>(std::malloc(text.size() + 1));
  if (p) std::memcpy(p, text.c_str(), text.size() + 1);
  return p;
}

} // namespace

struct ck_kernel {
  Kernel kernel;
};

// OCCT keeps some process-wide state that is not safe to touch from two threads, even on
// unrelated shapes (two kernels working at once crashed in testing). Every entry into OCCT
// therefore takes this lock: kernels in different threads take turns.
static std::mutex occt_lock;

// Opening and closing a kernel must not wait for another kernel's long operation: the window
// does both. A kernel closed while the lock is held is freed by whoever holds it next.
static std::mutex              closed_lock;
static std::vector<ck_kernel*> closed;

static void free_closed() { // the caller holds occt_lock
  std::vector<ck_kernel*> dead;
  {
    std::lock_guard<std::mutex> guard(closed_lock);
    dead.swap(closed);
  }
  for (ck_kernel* k : dead) delete k;
}

ck_kernel* ck_new(void) {
  try {
    // OCCT prints progress and warnings to standard output; a library must not. Done once,
    // before any kernel exists, so nothing else is using the messenger.
    static std::once_flag quiet;
    std::call_once(quiet, [] {
      std::lock_guard<std::mutex> guard(occt_lock);
      Message::DefaultMessenger()->ChangePrinters().Clear();
    });
    return new ck_kernel();
  } catch (...) {
    return nullptr;
  }
}

void ck_free(ck_kernel* k) {
  {
    std::lock_guard<std::mutex> guard(closed_lock);
    closed.push_back(k);
  }
  if (occt_lock.try_lock()) {
    free_closed();
    occt_lock.unlock();
  }
}

int ck_call(ck_kernel* k, int op, const double* nums, size_t n_nums, const char* bytes,
            size_t n_bytes, uintptr_t cancel, ck_out* out) {
  if (!k || !out) return INVALID;
  std::lock_guard<std::mutex> guard(occt_lock);
  free_closed();
  *out = ck_out{nullptr, 0, nullptr, 0, nullptr};
  int         code = OK;
  std::string error;
  Out         result;
  // A body registered by a call that then fails must not stay behind.
  uint64_t before = k->kernel.next;
  k->kernel.cancel = reinterpret_cast<std::atomic<bool>*>(cancel);
  try {
    In in{nums, n_nums};
    dispatch(k->kernel, op, in, std::string(bytes ? bytes : "", bytes ? n_bytes : 0), result);
  } catch (const Error& e) {
    code = e.code, error = e.message;
  } catch (const Standard_Failure& e) {
    code = FAILED, error = e.what();
  } catch (const std::exception& e) {
    code = FAILED, error = e.what();
  } catch (...) {
    code = FAILED, error = "unknown failure in the kernel";
  }
  k->kernel.cancel = nullptr;
  if (code != OK) {
    for (uint64_t id = before; id < k->kernel.next; ++id) k->kernel.bodies.erase(id);
    out->error = copy(error.empty() ? "the kernel gave no reason" : error);
    return code;
  }
  out->n_nums = result.nums.size();
  out->nums = static_cast<double*>(std::malloc(sizeof(double) * (result.nums.size() + 1)));
  out->n_bytes = result.bytes.size();
  out->bytes = static_cast<char*>(std::malloc(result.bytes.size() + 1));
  if (!out->nums || !out->bytes) {
    ck_out_free(out);
    out->error = copy("out of memory");
    return FAILED;
  }
  if (!result.nums.empty()) std::memcpy(out->nums, result.nums.data(), sizeof(double) * result.nums.size());
  if (!result.bytes.empty()) std::memcpy(out->bytes, result.bytes.data(), result.bytes.size());
  return OK;
}

void ck_out_free(ck_out* out) {
  if (!out) return;
  std::free(out->nums);
  std::free(out->bytes);
  std::free(out->error);
  *out = ck_out{nullptr, 0, nullptr, 0, nullptr};
}
