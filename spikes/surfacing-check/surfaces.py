#!/usr/bin/env python3
"""Check 28-0 (Block 10): what OpenCASCADE's surface operations do on closed-form cases.

Run: python surfaces.py   (cadquery-ocp==8.0.1.1.0). Throwaway evidence, not product code.
"""
import math, os, tempfile
from OCP.BRep import BRep_Tool, BRep_Builder
from OCP.BRepAlgoAPI import BRepAlgoAPI_Splitter, BRepAlgoAPI_Section
from OCP.BRepBuilderAPI import (BRepBuilderAPI_MakeEdge, BRepBuilderAPI_MakeFace, BRepBuilderAPI_MakeSolid,
                                BRepBuilderAPI_MakeWire, BRepBuilderAPI_Sewing)
from OCP.BRepCheck import BRepCheck_Analyzer
from OCP.BRepFill import BRepFill
from OCP.BRepGProp import BRepGProp
from OCP.BRepOffset import BRepOffset_MakeOffset, BRepOffset_Mode, BRepOffset_MakeSimpleOffset
from OCP.BRepOffsetAPI import BRepOffsetAPI_MakeFilling, BRepOffsetAPI_ThruSections, BRepOffsetAPI_MakeThickSolid
from OCP.BRepPrimAPI import BRepPrimAPI_MakeBox, BRepPrimAPI_MakePrism, BRepPrimAPI_MakeRevol, BRepPrimAPI_MakeSphere, BRepPrimAPI_MakeCylinder
from OCP.GC import GC_MakeArcOfCircle
from OCP.GeomAbs import GeomAbs_C0, GeomAbs_G1, GeomAbs_C1, GeomAbs_Intersection
from OCP.GeomAPI import GeomAPI_PointsToBSpline
from OCP.GProp import GProp_GProps
from OCP.Message import Message, Message_PrinterOStream
from OCP.STEPControl import STEPControl_AsIs, STEPControl_Reader, STEPControl_Writer
from OCP.TopAbs import TopAbs_EDGE, TopAbs_FACE, TopAbs_SHELL, TopAbs_SOLID
from OCP.TopExp import TopExp_Explorer
from OCP.TopoDS import TopoDS
from OCP.collections import Array1_gp_Pnt, List_TopoDS_Shape
from OCP.gp import gp_Ax1, gp_Ax2, gp_Circ, gp_Dir, gp_Pln, gp_Pnt, gp_Vec

PI = math.pi
results = []


def sub(s, kind):
    out, e = [], TopExp_Explorer(s, kind)
    while e.More():
        c = e.Current()
        if not any(c.IsSame(x) for x in out):
            out.append(c)
        e.Next()
    return out


def area(s):
    p = GProp_GProps()
    BRepGProp.SurfaceProperties_s(s, p)
    return p.Mass()


def vol(s):
    p = GProp_GProps()
    BRepGProp.VolumeProperties_s(s, p)
    return abs(p.Mass())


def valid(s):
    return BRepCheck_Analyzer(s).IsValid()


def case(op, name, fn):
    """fn returns (shape, measured, expected) or a text verdict."""
    try:
        r = fn()
        if isinstance(r, str):
            verdict = r
        else:
            shape, got, want = r
            err = abs(got - want) / max(abs(want), 1e-12)
            verdict = ("ok" if err < 1e-5 else f"WRONG {got:.4f} != {want:.4f}") if valid(shape) else "INVALID"
    except Exception as e:  # noqa: BLE001 - the point is to record refusals
        verdict = f"refused ({type(e).__name__}: {str(e).splitlines()[0][:70] if str(e) else ''})"
    results.append((op, name, verdict))
    print(f"{op:10} {name:46} {verdict}", flush=True)


def wire(*edges):
    w = BRepBuilderAPI_MakeWire()
    for e in edges:
        w.Add(e)
    return w.Wire()


def line(a, b):
    return BRepBuilderAPI_MakeEdge(gp_Pnt(*a), gp_Pnt(*b)).Edge()


def arc(a, m, b):
    return BRepBuilderAPI_MakeEdge(GC_MakeArcOfCircle(gp_Pnt(*a), gp_Pnt(*m), gp_Pnt(*b)).Value()).Edge()


def circle(z, r, x=0.0):
    return BRepBuilderAPI_MakeEdge(gp_Circ(gp_Ax2(gp_Pnt(x, 0, z), gp_Dir(0, 0, 1)), r)).Edge()


def spline(pts):
    a = Array1_gp_Pnt(1, len(pts))
    for i, p in enumerate(pts, 1):
        a.SetValue(i, gp_Pnt(*p))
    return BRepBuilderAPI_MakeEdge(GeomAPI_PointsToBSpline(a).Curve()).Edge()


def plane_face(z=0.0, x0=0, x1=10, y0=0, y1=10):
    return BRepBuilderAPI_MakeFace(gp_Pln(gp_Pnt(0, 0, z), gp_Dir(0, 0, 1)), x0, x1, y0, y1).Face()


def half_cyl(r=10, h=20):
    return BRepPrimAPI_MakePrism(arc((r, 0, 0), (0, r, 0), (-r, 0, 0)), gp_Vec(0, 0, h)).Shape()


def split(obj, tool):
    s = BRepAlgoAPI_Splitter()
    a, t = List_TopoDS_Shape(), List_TopoDS_Shape()
    a.Append(obj)
    t.Append(tool)
    s.SetArguments(a)
    s.SetTools(t)
    s.Build()
    return s.Shape()


def sew(faces, tol=1e-6):
    s = BRepBuilderAPI_Sewing(tol)
    for f in faces:
        s.Add(f)
    s.Perform()
    return s


def thicken(shape, d):
    mk = BRepOffset_MakeOffset()
    mk.Initialize(shape, d, 1e-6, BRepOffset_Mode.BRepOffset_Skin, False, False, GeomAbs_Intersection, True)
    mk.MakeOffsetShape()
    if not mk.IsDone():
        raise RuntimeError(f"offset error {mk.Error()}")
    return mk.Shape()


# --- create ---------------------------------------------------------------
case("create", "extruded arc (half cylinder)", lambda: (half_cyl(), area(half_cyl()), PI * 10 * 20))
rev = lambda: BRepPrimAPI_MakeRevol(line((5, 0, 0), (10, 0, 10)), gp_Ax1(gp_Pnt(0, 0, 0), gp_Dir(0, 0, 1))).Shape()
case("create", "revolved line (cone)", lambda: (rev(), area(rev()), PI * 15 * math.hypot(5, 10)))


def lofted(rs, zs):
    t = BRepOffsetAPI_ThruSections(False, False)
    for r, z in zip(rs, zs):
        t.AddWire(wire(circle(z, r)))
    t.Build()
    return t.Shape()


case("create", "lofted surface between circles", lambda: (lofted([5, 10], [0, 10]), area(lofted([5, 10], [0, 10])), PI * 15 * math.hypot(5, 10)))
ruled = lambda: BRepFill.Shell_s(wire(line((0, 0, 0), (10, 0, 0))), wire(line((0, 0, 5), (10, 0, 5))))
case("create", "ruled between two lines", lambda: (ruled(), area(ruled()), 50))
tw = lambda: BRepFill.Face_s(line((0, 0, 0), (10, 0, 0)), line((0, 10, 0), (10, 10, 5)))
case("create", "ruled, twisted (saddle) face builds", lambda: "ok" if valid(tw()) else "INVALID")

# --- offset ----------------------------------------------------------------
sph = lambda: sub(BRepPrimAPI_MakeSphere(10).Shape(), TopAbs_FACE)[0]
def thicken_surface(face, d):
    mk = BRepOffset_MakeOffset()
    mk.Initialize(face, d, 1e-6, BRepOffset_Mode.BRepOffset_Skin, False, False, GeomAbs_Intersection, False)
    mk.MakeOffsetShape()
    if not mk.IsDone():
        raise RuntimeError(f"offset error {mk.Error()}")
    return mk.Shape()


for d in (2, -3, -9.9):
    case("offset", f"sphere r10 by {d}", lambda d=d: (s := thicken_surface(sph(), d), area(s), 4 * PI * (10 + d) ** 2))
case("offset", "half cylinder by 2", lambda: (s := thicken_surface(half_cyl(), 2), area(s), PI * 12 * 20 if area(s) > PI * 10 * 20 else PI * 8 * 20))
case("offset", "half cylinder inward past its radius (-12)", lambda: (lambda s: f"BUILDS a surface of area {area(s):.1f}, valid={valid(s)}")(thicken_surface(half_cyl(), -12 if area(thicken_surface(half_cyl(), 1)) > area(half_cyl()) else 12)))

# --- thicken ---------------------------------------------------------------
for d in (2, -2):
    case("thicken", f"plane 10x10 by {d}", lambda d=d: (s := thicken(plane_face(), d), vol(s), 200))


def cyl_thick(d):
    s = thicken(half_cyl(), d)
    v = vol(s)
    outer, inner = PI / 2 * (12**2 - 10**2) * 20, PI / 2 * (10**2 - 8**2) * 20
    return s, v, outer if abs(v - outer) < abs(v - inner) else inner


case("thicken", "half cylinder by 2", lambda: cyl_thick(2))
case("thicken", "half cylinder by -2", lambda: cyl_thick(-2))
case("thicken", "cone by 1 (solid, valid)", lambda: "ok" if valid(s := thicken(rev(), 1)) and vol(s) > 0 else "INVALID")


def l_shell():
    return sew([plane_face(), BRepBuilderAPI_MakeFace(wire(line((0, 0, 0), (0, 10, 0)), line((0, 10, 0), (0, 10, 10)), line((0, 10, 10), (0, 0, 10)), line((0, 0, 10), (0, 0, 0)))).Face()]).SewedShape()


case("thicken", "two faces at 90 degrees, outward or inward", lambda: (s := thicken(l_shell(), 1), vol(s), 210 if vol(s) > 200 else 190))
case("thicken", "half cylinder thicker than its radius", lambda: (lambda s: f"BUILDS a solid, valid={valid(s)}, volume {vol(s):.0f}")(thicken(half_cyl(), 12)) )
case("thicken", "half cylinder thicker than its radius, other side", lambda: (lambda s: f"BUILDS a solid, valid={valid(s)}, volume {vol(s):.0f}")(thicken(half_cyl(), -12)))

# --- trim ------------------------------------------------------------------
def pieces(shape, tool, want):
    s = split(shape, tool)
    got = sorted(round(area(f), 4) for f in sub(s, TopAbs_FACE))
    w = sorted(round(x, 4) for x in want)
    if len(got) != len(w) or any(abs(a - b) > 1e-3 for a, b in zip(got, w)):
        return f"WRONG pieces {got} != {w}"
    return "ok" if valid(s) else "INVALID"


xplane = lambda x: BRepBuilderAPI_MakeFace(gp_Pln(gp_Pnt(x, 0, 0), gp_Dir(1, 0, 0)), -50, 50, -50, 50).Face()
case("trim", "plane face by a plane", lambda: pieces(plane_face(), xplane(3), [30, 70]))
case("trim", "half cylinder by a plane", lambda: pieces(half_cyl(), plane_face(5, -20, 20, -20, 20), [PI * 10 * 5, PI * 10 * 15]))
case("trim", "plane face by a cylinder (surface by surface)", lambda: pieces(plane_face(0, -20, 20, -20, 20), BRepPrimAPI_MakeCylinder(5, 10).Shape(), [1600 - PI * 25, PI * 25]))
case("trim", "tool that stops short of the far edge", lambda: pieces(plane_face(), BRepBuilderAPI_MakeFace(gp_Pln(gp_Pnt(3, 0, 0), gp_Dir(1, 0, 0)), -5, 5, -5, 5).Face(), [100]))
case("trim", "tool touching along the face edge", lambda: pieces(plane_face(), xplane(10), [100]))
case("trim", "lofted surface by a plane", lambda: pieces(lofted([5, 10], [0, 10]), plane_face(5, -20, 20, -20, 20), [PI * 12.5 * math.hypot(2.5, 5), PI * 17.5 * math.hypot(2.5, 5)]))

# --- untrim / extend -------------------------------------------------------
def untrim_cyl():
    pieces_ = sub(split(half_cyl(), plane_face(5, -20, 20, -20, 20)), TopAbs_FACE)
    f = TopoDS.Face(min(pieces_, key=area))
    surf = BRep_Tool.Surface_s(f)
    g = BRepBuilderAPI_MakeFace(surf, 0, PI, 0, 20, 1e-7).Face()
    return g, area(g), PI * 10 * 20


case("untrim", "rebuild a trimmed cylinder face on wider bounds", untrim_cyl)


def extend(face, du0, du1, dv0, dv1, want):
    f = TopoDS.Face(face)
    surf = BRep_Tool.Surface_s(f)
    from OCP.BRepTools import BRepTools
    u0, u1, v0, v1 = BRepTools.UVBounds_s(f)
    g = BRepBuilderAPI_MakeFace(surf, u0 - du0, u1 + du1, v0 - dv0, v1 + dv1, 1e-7).Face()
    return g, area(g), want


case("extend", "plane by 5 on one side", lambda: extend(plane_face(), 0, 5, 0, 0, 150))
case("extend", "extruded arc along its axis by 5", lambda: extend(sub(half_cyl(), TopAbs_FACE)[0], 0, 0, 0, 5, PI * 10 * 25))


def extend_bspline():
    from OCP.GeomLib import GeomLib
    from OCP.Geom import Geom_BoundedSurface
    prism = BRepPrimAPI_MakePrism(spline([(0, 0, 0), (5, 3, 0), (10, 0, 0), (15, -3, 0)]), gp_Vec(0, 0, 10)).Shape()
    f = TopoDS.Face(sub(prism, TopAbs_FACE)[0])
    g = BRepBuilderAPI_MakeFace(BRep_Tool.Surface_s(f), 1e-6)
    return "refused (a spline surface cannot go past its own ends without new math)" if not g.IsDone() else "needs GeomLib.ExtendSurfToLength (not tried here)"


case("extend", "spline surface past its end", extend_bspline)

# --- knit ------------------------------------------------------------------
def knit(faces, tol=1e-6):
    s = sew(faces, tol)
    shells = sub(s.SewedShape(), TopAbs_SHELL)
    so = BRepBuilderAPI_MakeSolid(TopoDS.Shell(shells[0])).Solid()
    return so, s.NbFreeEdges()


box_faces = lambda: sub(BRepPrimAPI_MakeBox(10, 10, 10).Shape(), TopAbs_FACE)


def knit_case(faces, tol, want):
    so, free = knit(faces, tol)
    if free:
        return f"left {free} free edges (not closed)"
    return so, vol(so), want


case("knit", "six box faces to a solid", lambda: knit_case(box_faces(), 1e-6, 1000))
case("knit", "box with one face missing", lambda: knit_case(box_faces()[:5], 1e-6, 1000))
for gap, tol in ((1e-4, 1e-6), (1e-4, 1e-3), (0.01, 0.02)):
    def gapped(gap=gap, tol=tol):
        fs = box_faces()[:5] + [plane_face(10 + gap, 0, 10, 0, 10)]
        so, free = knit(fs, tol)
        return f"left {free} free edges" if free else f"closed, valid={valid(so)}, volume {vol(so):.3f}"
    case("knit", f"gap {gap} mm, tolerance {tol}", gapped)
case("knit", "half cylinder, flat back and two end caps", lambda: knit_case(
    sub(half_cyl(), TopAbs_FACE)
    + [BRepBuilderAPI_MakeFace(wire(line((-10, 0, 0), (10, 0, 0)), line((10, 0, 0), (10, 0, 20)), line((10, 0, 20), (-10, 0, 20)), line((-10, 0, 20), (-10, 0, 0)))).Face()]
    + [BRepBuilderAPI_MakeFace(wire(arc((10, 0, z), (0, 10, z), (-10, 0, z)), line((-10, 0, z), (10, 0, z)))).Face() for z in (0, 20)], 1e-6, PI * 50 * 20))

# --- cut a solid with a surface ---------------------------------------------
def cut_with(tool, want):
    s = split(BRepPrimAPI_MakeBox(gp_Pnt(-10, -10, 0), 20, 20, 20).Shape(), tool)
    got = sorted(vol(x) for x in sub(s, TopAbs_SOLID))
    if len(got) != 2:
        return f"made {len(got)} piece(s)"
    return s, got[0], want


case("cut", "box by a plane face", lambda: cut_with(plane_face(5, -20, 20, -20, 20), 2000))
case("cut", "box by a cylinder surface", lambda: cut_with(BRepPrimAPI_MakeCylinder(5, 20).Shape(), PI * 25 * 20))
case("cut", "box by a surface that stops inside it", lambda: cut_with(plane_face(5, -5, 5, -5, 5), 2000))

# --- filled / boundary -----------------------------------------------------
def filled(edges, cont, support=None, want=None):
    m = BRepOffsetAPI_MakeFilling()
    for i, e in enumerate(edges):
        if support and support[i] is not None:
            m.Add(e, support[i], cont)
        else:
            m.Add(e, GeomAbs_C0)
    m.Build()
    if not m.IsDone():
        raise RuntimeError("not done")
    f = m.Shape()
    errs = f"G0 gap {m.G0Error():.1e}"
    if cont == GeomAbs_G1:
        errs += f", tangent error {math.degrees(m.G1Error()):.3f} deg"
    if cont == GeomAbs_C1:
        errs += f", tangent {math.degrees(m.G1Error()):.3f} deg, curvature {m.G2Error():.3f}"
    if want:
        errs += f", area err {abs(area(f) - want) / want:.1e}"
    return ("ok " if valid(f) else "INVALID ") + errs


square = [line((0, 0, 0), (10, 0, 0)), line((10, 0, 0), (10, 10, 0)), line((10, 10, 0), (0, 10, 0)), line((0, 10, 0), (0, 0, 0))]
case("filled", "flat square", lambda: filled(square, GeomAbs_C0, want=100))
case("filled", "saddle from four lines", lambda: filled([line((0, 0, 0), (10, 0, 5)), line((10, 0, 5), (10, 10, 0)), line((10, 10, 0), (0, 10, 5)), line((0, 10, 5), (0, 0, 0))], GeomAbs_C0))
case("filled", "circle", lambda: filled([circle(0, 10)], GeomAbs_C0, want=PI * 100))


def dome(cont):
    # A cap over the rim of a cylinder, asked to be tangent / curvature-continuous with it.
    wall = TopoDS.Face(sub(BRepPrimAPI_MakeCylinder(10, 5).Shape(), TopAbs_FACE)[0])
    rim = max((TopoDS.Edge(e) for e in sub(wall, TopAbs_EDGE) if area_len(e) > 30), key=z_of)
    return filled([rim], cont, [wall])


def area_len(e):
    p = GProp_GProps()
    BRepGProp.LinearProperties_s(e, p)
    return p.Mass()


def z_of(e):
    p = GProp_GProps()
    BRepGProp.LinearProperties_s(e, p)
    return p.CentreOfMass().Z()


case("filled", "cap on a cylinder rim, tangent (G1)", lambda: dome(GeomAbs_G1))
case("filled", "cap on a cylinder rim, curvature (G2)", lambda: dome(GeomAbs_C1))


def patch(cont):
    # Fill a square hole left in a half cylinder, tangent / G2 with the surrounding surface.
    surf_face = TopoDS.Face(sub(half_cyl(), TopAbs_FACE)[0])
    s = BRep_Tool.Surface_s(surf_face)
    small = BRepBuilderAPI_MakeFace(s, 1.0, 2.0, 5.0, 15.0, 1e-7).Face()
    edges = [TopoDS.Edge(e) for e in sub(small, TopAbs_EDGE)]
    return filled(edges, cont, [small] * 4, want=area(small))


case("filled", "patch in a cylinder, tangent (G1)", lambda: patch(GeomAbs_G1))
case("filled", "patch in a cylinder, curvature (G2)", lambda: patch(GeomAbs_C1))  # OCCT takes C1 to mean G2 here
case("boundary", "four splines, position only", lambda: filled([spline([(0, 0, 0), (5, 0, 2), (10, 0, 0)]), spline([(10, 0, 0), (10, 5, -2), (10, 10, 0)]), spline([(10, 10, 0), (5, 10, 2), (0, 10, 0)]), spline([(0, 10, 0), (0, 5, -2), (0, 0, 0)])], GeomAbs_C0))

# --- STEP ------------------------------------------------------------------
def step(shape):
    Message.DefaultMessenger_s().RemovePrinters(Message_PrinterOStream.get_type_descriptor_s())
    path = os.path.join(tempfile.mkdtemp(), "s.step")
    w = STEPControl_Writer()
    w.Transfer(shape, STEPControl_AsIs)
    w.Write(path)
    r = STEPControl_Reader()
    r.ReadFile(path)
    r.TransferRoots()
    out = r.OneShape()
    return out, area(out), area(shape)


case("step", "a lone surface", lambda: step(half_cyl()))
case("step", "an open shell of two faces", lambda: step(l_shell()))
