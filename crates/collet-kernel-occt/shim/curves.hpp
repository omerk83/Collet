// Profile segments, and the edges of ellipses and splines. Included by shim.cpp after `Frame`,
// `In` and `fail`, inside its namespace: the OpenCASCADE headers are included there.

struct Seg {
  double              tag;
  int                 kind; // 0 line, 1 arc, 2 circle, 3 ellipse, 4 spline
  double              d[7];
  std::vector<double> spans; // a spline's Bézier spans, eight numbers each
};

// A spline as `put_loop` writes it: the number of spans, then their poles.
void read_spline(In& in, Seg& s) {
  int count = in.count();
  if (count == 0) fail(INVALID, "a spline has no spans");
  s.spans.resize(8 * static_cast<size_t>(count));
  for (double& v : s.spans) v = in.num();
}

// Where a segment that has ends starts, in sketch coordinates.
std::pair<double, double> start_of(const Seg& s) {
  if (s.kind == 4) return {s.spans[0], s.spans[1]};
  return {s.d[0], s.d[1]};
}

// True if the segment is a loop by itself.
bool closed_alone(const Seg& s) {
  if (s.kind == 2 || s.kind == 3) return true;
  if (s.kind != 4) return false;
  size_t n = s.spans.size();
  return std::hypot(s.spans[n - 2] - s.spans[0], s.spans[n - 1] - s.spans[1]) < 1e-6;
}

// The spans as one B-spline curve, smooth (C2) across the joints where they are.
Handle(Geom_BSplineCurve) spline_curve(const Frame& fr, double h, const Seg& s) {
  int count = static_cast<int>(s.spans.size() / 8);
  NCollection_Array1<gp_Pnt> poles(1, 3 * count + 1);
  NCollection_Array1<double> knots(1, count + 1);
  NCollection_Array1<int>    mults(1, count + 1);
  poles.SetValue(1, fr.at(s.spans[0], s.spans[1], h));
  for (int i = 0; i < count; ++i) {
    for (int p = 1; p < 4; ++p) {
      const double* at = &s.spans[8 * i + 2 * p];
      poles.SetValue(3 * i + p + 1, fr.at(at[0], at[1], h));
    }
  }
  // Knots by chord length, as the sketch parameterises the spline: its joints are then
  // smooth in the parameter too.
  double knot = 0;
  for (int i = 0; i <= count; ++i) {
    knots.SetValue(i + 1, knot);
    mults.SetValue(i + 1, i == 0 || i == count ? 4 : 3);
    if (i < count) {
      const double* b = &s.spans[8 * i];
      knot += std::max(std::hypot(b[6] - b[0], b[7] - b[1]), 1e-9);
    }
  }
  Handle(Geom_BSplineCurve) curve = new Geom_BSplineCurve(poles, knots, mults, 3);
  // A joint that is smooth to the second derivative needs its knot only once.
  for (int i = count; i >= 2; --i) curve->RemoveKnot(i, 1, 1e-9);
  return curve;
}

// The one edge of a segment that closes on itself.
TopoDS_Edge closed_edge(const Frame& fr, double h, const Seg& s) {
  gp_Dir normal(fr.n), x(fr.x);
  if (s.kind == 2) {
    if (!(s.d[2] > 0)) fail(INVALID, "a circle needs a radius above zero");
    gp_Circ circle(gp_Ax2(fr.at(s.d[0], s.d[1], h), normal, x), s.d[2]);
    return BRepBuilderAPI_MakeEdge(circle);
  }
  if (s.kind == 3) {
    double a = std::hypot(s.d[2], s.d[3]), b = s.d[4];
    if (!(a > 0 && b > 0)) fail(INVALID, "an ellipse needs axes above zero");
    gp_XYZ along = (fr.x * s.d[2] + fr.y * s.d[3]) / a;
    // OpenCASCADE wants the longer axis first.
    if (b > a) {
      along = fr.n.Crossed(along);
      std::swap(a, b);
    }
    gp_Elips ellipse(gp_Ax2(fr.at(s.d[0], s.d[1], h), normal, gp_Dir(along)), a, b);
    return BRepBuilderAPI_MakeEdge(ellipse);
  }
  return BRepBuilderAPI_MakeEdge(spline_curve(fr, h, s));
}

// Points along a spline for finding which way a loop runs.
void sample_spline(const Seg& s, std::vector<std::pair<double, double>>& pts) {
  for (size_t i = 0; i + 8 <= s.spans.size(); i += 8) {
    const double* b = &s.spans[i];
    for (int k = 0; k < 16; ++k) {
      double t = k / 16.0, u = 1 - t;
      double w[4] = {u * u * u, 3 * u * u * t, 3 * u * t * t, t * t * t};
      double x = 0, y = 0;
      for (int p = 0; p < 4; ++p) x += w[p] * b[2 * p], y += w[p] * b[2 * p + 1];
      pts.push_back({x, y});
    }
  }
}
