#!/usr/bin/env python3
"""Check 25-0 (Block 11): can our own code unfold OpenCASCADE sheet solids exactly?

Run: python unfold.py   (cadquery-ocp==8.0.1.1.0, shapely). Throwaway evidence, not product code.
Faces of one side are walked across tangent straight edges; planes are laid flat rigidly,
cylinders are unrolled with their pcurves at the neutral radius r + K t.
"""
import math, os, tempfile
from shapely.geometry import Polygon
from shapely.ops import unary_union
from OCP.BRep import BRep_Tool
from OCP.BRepAdaptor import BRepAdaptor_Curve, BRepAdaptor_Surface, BRepAdaptor_Curve2d
from OCP.BRepAlgoAPI import BRepAlgoAPI_Cut, BRepAlgoAPI_Fuse
from OCP.ShapeUpgrade import ShapeUpgrade_UnifySameDomain
from OCP.BRepBuilderAPI import BRepBuilderAPI_MakeEdge, BRepBuilderAPI_MakeFace, BRepBuilderAPI_MakeWire, BRepBuilderAPI_Transform
from OCP.BRepCheck import BRepCheck_Analyzer
from OCP.BRepGProp import BRepGProp
from OCP.BRepPrimAPI import BRepPrimAPI_MakeCylinder, BRepPrimAPI_MakePrism
from OCP.BRepTools import BRepTools_WireExplorer
from OCP.GC import GC_MakeArcOfCircle
from OCP.GeomAbs import GeomAbs_Cylinder, GeomAbs_Line, GeomAbs_Plane
from OCP.GProp import GProp_GProps
from OCP.Message import Message, Message_PrinterOStream
from OCP.STEPControl import STEPControl_AsIs, STEPControl_Reader, STEPControl_Writer
from OCP.TopAbs import TopAbs_EDGE, TopAbs_FACE, TopAbs_REVERSED, TopAbs_WIRE
from OCP.TopExp import TopExp_Explorer
from OCP.TopoDS import TopoDS
from OCP.gp import gp_Ax1, gp_Trsf, gp_Ax2, gp_Dir, gp_Pnt, gp_Vec, gp_Pnt2d

SAMPLES = 400


def sub(s, kind):
    out, e = [], TopExp_Explorer(s, kind)
    while e.More():
        c = e.Current()
        if not any(c.IsSame(x) for x in out):
            out.append(c)
        e.Next()
    return out


def volume(s):
    p = GProp_GProps()
    BRepGProp.VolumeProperties_s(s, p)
    return p.Mass()


def sheet(legs, t, r, width):
    """Cross-section by turtle: legs = [length, (angle_deg, ), length, ...], extruded by width."""
    x = y = h = 0.0
    left, right = [], []
    off = lambda px, py, hd, d: (px - d * math.sin(hd), py + d * math.cos(hd))
    for leg in legs:
        if isinstance(leg, tuple):
            a = math.radians(leg[0])
            s = 1 if a > 0 else -1
            rm = r + t / 2
            cx, cy = off(x, y, h, s * rm)
            at = lambda f: (cx + s * rm * math.sin(h + a * f), cy - s * rm * math.cos(h + a * f), h + a * f)
            (mx, my, mh), (ex, ey, eh) = at(0.5), at(1.0)
            for side, d in ((left, t / 2), (right, -t / 2)):
                side.append(("a", off(x, y, h, d), off(mx, my, mh, d), off(ex, ey, eh, d)))
            x, y, h = ex, ey, eh
        else:
            ex, ey = x + leg * math.cos(h), y + leg * math.sin(h)
            for side, d in ((left, t / 2), (right, -t / 2)):
                side.append(("l", off(x, y, h, d), off(ex, ey, h, d)))
            x, y = ex, ey
    P = lambda p: gp_Pnt(p[0], 0, p[1])
    w = BRepBuilderAPI_MakeWire()

    def add(seg, rev):
        pts = seg[1:][::-1] if rev else seg[1:]
        if seg[0] == "l":
            w.Add(BRepBuilderAPI_MakeEdge(P(pts[0]), P(pts[1])).Edge())
        else:
            w.Add(BRepBuilderAPI_MakeEdge(GC_MakeArcOfCircle(P(pts[0]), P(pts[1]), P(pts[2])).Value()).Edge())

    for s in left:
        add(s, False)
    add(("l", left[-1][-1], right[-1][-1]), False)
    for s in right[::-1]:
        add(s, True)
    add(("l", right[0][1], left[0][1]), False)
    return BRepPrimAPI_MakePrism(BRepBuilderAPI_MakeFace(w.Wire()).Face(), gp_Vec(0, width, 0)).Shape()


class Refused(Exception):
    pass


def v(p):
    return (p.X(), p.Y(), p.Z())


def sb(a, b): return tuple(i - j for i, j in zip(a, b))
def dot(a, b): return sum(i * j for i, j in zip(a, b))
def cross(a, b): return (a[1]*b[2]-a[2]*b[1], a[2]*b[0]-a[0]*b[2], a[0]*b[1]-a[1]*b[0])
def unit(a):
    n = math.sqrt(dot(a, a))
    return tuple(i / n for i in a)


def normal(face, uv=None, point=None):
    s = BRepAdaptor_Surface(face)
    sign = -1 if face.Orientation() == TopAbs_REVERSED else 1
    if s.GetType() == GeomAbs_Plane:
        ax = s.Plane().Position()
        n = v(cross_dir(ax.XDirection(), ax.YDirection()))
    else:
        cyl = s.Cylinder()
        o, a = v(cyl.Location()), v(cyl.Axis().Direction())
        d = sb(point, o)
        radial = unit(sb(d, tuple(dot(d, a) * i for i in a)))
        n = radial if cyl.Position().Direct() else tuple(-i for i in radial)
    return tuple(sign * i for i in n)


def cross_dir(x, y):
    d = x.Crossed(y)
    return gp_Pnt(d.X(), d.Y(), d.Z())


def mid(edge):
    c = BRepAdaptor_Curve(edge)
    return v(c.Value((c.FirstParameter() + c.LastParameter()) / 2))


def unfold(shape, t, k):
    faces = [TopoDS.Face(f) for f in sub(shape, TopAbs_FACE)]
    edges_of = [[TopoDS.Edge(e) for e in sub(f, TopAbs_EDGE)] for f in faces]
    area = []
    for f in faces:
        p = GProp_GProps()
        BRepGProp.SurfaceProperties_s(f, p)
        area.append(p.Mass())
    planar = [i for i, f in enumerate(faces) if BRepAdaptor_Surface(f).GetType() == GeomAbs_Plane]
    base = max(planar, key=lambda i: area[i])

    def plane_map(i, p3, p2, d3, d2):
        """Rigid map of plane face i with p3 -> p2 and direction d3 -> d2, normal -> +z."""
        n = normal(faces[i])
        e1 = unit(d3)
        e2 = cross(n, e1)
        u = unit(d2)
        w = (-u[1], u[0])
        return ("plane", lambda x: tuple(p2[j] + dot(sb(x, p3), e1) * u[j] + dot(sb(x, p3), e2) * w[j] for j in (0, 1)))

    def cyl_map(i, edge, p3, p2, d3, d2):
        """Unrolled cylinder: (axis position, neutral arc) with the shared edge on p2/d2."""
        s = BRepAdaptor_Surface(faces[i])
        cyl = s.Cylinder()
        pos = cyl.Position()
        o, X, Y = v(cyl.Location()), v(pos.XDirection()), v(pos.YDirection())
        a = cross(X, Y)
        d = sb(p3, o)
        u0 = math.atan2(dot(d, Y), dot(d, X))
        n = normal(faces[i], point=p3)
        radial = unit(sb(d, tuple(dot(d, a) * i for i in a)))
        convex = dot(n, radial) > 0
        rn = cyl.Radius() + (-(1 - k) * t if convex else k * t)
        along = unit(d3)
        if abs(dot(along, a)) < 1 - 1e-6:
            raise Refused("bend line is not parallel to the bend axis")
        sg = 1 if dot(along, a) > 0 else -1
        u = unit(d2)
        w = (-u[1], u[0])
        # u parameter near the face's own range
        pc = BRepAdaptor_Curve2d(edge, faces[i])
        ue = pc.Value((pc.FirstParameter() + pc.LastParameter()) / 2).X()
        h0 = dot(sb(p3, o), a)

        flip = 1 if dot(a, v(pos.Direction())) > 0 else -1  # v runs along Direction, not X x Y

        def m(uv):
            h = (uv[1] * flip - h0) * sg
            arc = (uv[0] - ue) * rn * sg * (-1 if convex else 1)
            return tuple(p2[j] + h * u[j] + arc * w[j] for j in (0, 1))

        return ("cyl", m, rn, ue, sg, convex)

    c0 = mid(edges_of[base][0])
    first = next(e for e in edges_of[base] if BRepAdaptor_Curve(e).GetType() == GeomAbs_Line)
    c = BRepAdaptor_Curve(first)
    d3 = sb(v(c.Value(c.LastParameter())), v(c.Value(c.FirstParameter())))
    maps = {base: plane_map(base, mid(first), (0.0, 0.0), d3, (1.0, 0.0))}
    queue = [base]

    def image(i, x3, edge):
        m = maps[i]
        if m[0] == "plane":
            return m[1](x3)
        pc = BRepAdaptor_Curve2d(edge, faces[i])
        c3 = BRepAdaptor_Curve(edge)
        a, b = c3.FirstParameter(), c3.LastParameter()
        ts = min((a + (b - a) * j / 50 for j in range(51)), key=lambda t_: math.dist(v(c3.Value(t_)), x3))
        q = pc.Value(ts)
        return m[1]((q.X(), q.Y()))

    while queue:
        i = queue.pop(0)
        for e in edges_of[i]:
            if BRepAdaptor_Curve(e).GetType() != GeomAbs_Line:
                continue
            for j, f in enumerate(faces):
                if j == i or not any(e.IsSame(x) for x in edges_of[j]):
                    continue
                pm = mid(e)
                if dot(normal(faces[i], point=pm), normal(f, point=pm)) < 1 - 1e-6:
                    continue  # a thickness face, not a tangent neighbour
                kind = BRepAdaptor_Surface(f).GetType()
                if kind not in (GeomAbs_Plane, GeomAbs_Cylinder):
                    raise Refused("a face that is neither flat nor a cylinder")
                c = BRepAdaptor_Curve(e)
                p, q = v(c.Value(c.FirstParameter())), v(c.Value(c.LastParameter()))
                p2, q2 = image(i, p, e), image(i, q, e)
                if j in maps:
                    if math.dist(image(j, p, e), p2) > 1e-4:
                        raise Refused("the faces form a closed loop; it needs a rip")
                    continue
                d2 = (q2[0] - p2[0], q2[1] - p2[1])
                if kind == GeomAbs_Plane:
                    maps[j] = plane_map(j, p, p2, sb(q, p), d2)
                else:
                    maps[j] = cyl_map(j, e, p, p2, sb(q, p), d2)
                queue.append(j)

    polys = []
    for i in maps:
        rings = []
        for w in sub(faces[i], TopAbs_WIRE):
            pts = []
            we = BRepTools_WireExplorer(TopoDS.Wire(w), faces[i])
            while we.More():
                e = we.Current()
                rev = e.Orientation() == TopAbs_REVERSED
                if maps[i][0] == "plane":
                    c = BRepAdaptor_Curve(e)
                else:
                    c = BRepAdaptor_Curve2d(e, faces[i])
                a, b = c.FirstParameter(), c.LastParameter()
                for n in range(SAMPLES):
                    s = a + (b - a) * ((SAMPLES - n) if rev else n) / SAMPLES
                    q = c.Value(s)
                    pts.append(maps[i][1](v(q) if maps[i][0] == "plane" else (q.X(), q.Y())))
                we.Next()
            rings.append(pts)
        rings.sort(key=lambda r: -Polygon(r).area)
        polys.append(Polygon(rings[0], rings[1:]))
    flat = unary_union([p.buffer(1e-6) for p in polys])
    overlap = sum(p.area for p in polys) - flat.area
    return flat, len(maps), overlap


def check(name, shape, t, k, expect_area, expect_len=None, note=""):
    try:
        flat, n, overlap = unfold(shape, t, k)
    except Refused as e:
        print(f"{name:34} REFUSED: {e}")
        return
    x0, y0, x1, y1 = flat.bounds
    err = "" if expect_area is None else f"area {flat.area:10.3f} expected {expect_area:10.3f} err {abs(flat.area-expect_area)/expect_area:.1e}"
    ln = "" if expect_len is None else f" | length {max(x1-x0,y1-y0):.4f} expected {expect_len:.4f}"
    print(f"{name:34} faces {n:2} {flat.geom_type:8} overlap {overlap:8.3f} {err}{ln} {note}")


def step_roundtrip(s):
    Message.DefaultMessenger_s().RemovePrinters(Message_PrinterOStream.get_type_descriptor_s())
    path = os.path.join(tempfile.mkdtemp(), "p.step")
    w = STEPControl_Writer()
    w.Transfer(s, STEPControl_AsIs)
    w.Write(path)
    r = STEPControl_Reader()
    r.ReadFile(path)
    r.TransferRoots()
    return r.OneShape()


def ba(a, r, t, k):
    return math.radians(abs(a)) * (r + k * t)


if __name__ == "__main__":
    t, r, k, W = 2.0, 3.0, 0.44, 40.0
    cases = {
        "L 90": [30, (90,), 20],
        "L acute (135 bend)": [30, (135,), 20],
        "L obtuse (30 bend)": [30, (30,), 20],
        "U channel": [20, (90,), 50, (90,), 20],
        "Z (opposite bends)": [20, (90,), 15, (-90,), 20],
        "hem (180)": [30, (180,), 8],
        "hat, four bends": [10, (90,), 15, (-90,), 30, (-90,), 15, (90,), 10],
    }
    for name, legs in cases.items():
        s = sheet(legs, t, r, W)
        assert BRepCheck_Analyzer(s).IsValid(), name
        L = sum(leg for leg in legs if not isinstance(leg, tuple)) + sum(ba(l[0], r, t, k) for l in legs if isinstance(l, tuple))
        check(name, s, t, k, L * W, L)
        check(name + " after STEP", step_roundtrip(s), t, k, L * W, L)
    L = 50 + ba(90, r, t, k)
    s = sheet(cases["L 90"], t, r, W)
    for name, kk in (("K = 0.33", 0.33), ("K = 0.50", 0.5)):
        lk = 50 + ba(90, r, t, kk)
        check("L 90, " + name, s, t, kk, lk * W, lk)
    # A round hole drilled straight through the bend: its flat outline is not a circle.
    drill = BRepPrimAPI_MakeCylinder(gp_Ax2(gp_Pnt(24, 20, 10), gp_Dir(1, 0, -1)), 4.0, 40).Shape()
    d = gp_Dir(1, 0, -1)
    drill = BRepPrimAPI_MakeCylinder(gp_Ax2(gp_Pnt(24, 20, 14), gp_Dir(1, 0, -1)), 4.0, 40).Shape()
    cut = BRepAlgoAPI_Cut(s, drill).Shape()
    check("L 90 with a hole across the bend", cut, t, k, None,
          note=f"volume removed {volume(s)-volume(cut):.1f}")
    flat = unfold(cut, t, k)[0]
    holes = [Polygon(h) for h in flat.interiors]
    print(f"    flat holes {len(holes)}, sizes {[(round(b[2]-b[0],2), round(b[3]-b[1],2)) for b in (h.bounds for h in holes)]}, area removed {L*W-flat.area:.2f}")
    # Branching: a base with a flange on each of its four sides.
    hgt = 15
    u = sheet([hgt, (90,), W, (90,), hgt], t, r, W)
    trsf = gp_Trsf()
    trsf.SetRotation(gp_Ax1(gp_Pnt(hgt + r + t / 2, W / 2, r + t / 2 + W / 2), gp_Dir(1, 0, 0)), math.pi / 2)
    fuse = BRepAlgoAPI_Fuse(u, BRepBuilderAPI_Transform(u, trsf, True).Shape()).Shape()
    uni = ShapeUpgrade_UnifySameDomain(fuse, True, True, True)
    uni.Build()
    box = uni.Shape()
    assert BRepCheck_Analyzer(box).IsValid()
    check("tray: four flanges on one base", box, t, k, W * W + 4 * (hgt + ba(90, r, t, k)) * W)
    check("unfold refusal: closed square tube",
          sheet([20, (90,), 30, (90,), 30, (90,), 30, (90,), 10], t, r, W), t, k, None)
