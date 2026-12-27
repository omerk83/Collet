#!/usr/bin/env python3
"""Kernel benchmark spike: Open CASCADE 8.0.x through the OCP bindings (cadquery-ocp).

Each case builds a solid, then reports volume, expected volume (closed form where one exists),
face count, validity (BRepCheck_Analyzer), mesh watertightness and the time the kernel spent.
Prints one JSON object. Run: python occt_bench.py [outdir]
"""
import json
import math
import os
import sys
import time

from OCP.BRepAlgoAPI import BRepAlgoAPI_Cut, BRepAlgoAPI_Fuse
from OCP.BRepBuilderAPI import (BRepBuilderAPI_MakeEdge, BRepBuilderAPI_MakeFace,
                                BRepBuilderAPI_MakeWire)
from OCP.BRepCheck import BRepCheck_Analyzer
from OCP.BRepFeat import BRepFeat_MakePrism
from OCP.BRepFilletAPI import BRepFilletAPI_MakeFillet
from OCP.BRepGProp import BRepGProp
from OCP.BRepMesh import BRepMesh_IncrementalMesh
from OCP.BRepOffsetAPI import (BRepOffsetAPI_MakePipeShell, BRepOffsetAPI_MakeThickSolid,
                               BRepOffsetAPI_ThruSections)
from OCP.BRepPrimAPI import BRepPrimAPI_MakeBox, BRepPrimAPI_MakeCylinder, BRepPrimAPI_MakePrism, BRepPrimAPI_MakeRevol
from OCP.BRep import BRep_Tool
from OCP.GC import GC_MakeCircle
from OCP.GeomAPI import GeomAPI_PointsToBSpline
from OCP.GProp import GProp_GProps
from OCP.IFSelect import IFSelect_RetDone
from OCP.STEPControl import STEPControl_AsIs, STEPControl_Reader, STEPControl_Writer
from OCP.collections import Array1_gp_Pnt as TColgp_Array1OfPnt
from OCP.TopAbs import TopAbs_EDGE, TopAbs_FACE, TopAbs_REVERSED
from OCP.TopExp import TopExp_Explorer
from OCP.TopLoc import TopLoc_Location
from OCP.TopoDS import TopoDS
from OCP.collections import List_TopoDS_Shape as TopTools_ListOfShape
from OCP.gp import gp_Ax1, gp_Ax2, gp_Circ, gp_Dir, gp_Pnt, gp_Vec
from OCP.BRepAdaptor import BRepAdaptor_Curve, BRepAdaptor_Surface
from OCP.GeomAbs import GeomAbs_Line, GeomAbs_Plane, GeomAbs_Circle

OUT = sys.argv[1] if len(sys.argv) > 1 else "out-occt"
os.makedirs(OUT, exist_ok=True)


def volume(s):
    p = GProp_GProps()
    BRepGProp.VolumeProperties_s(s, p)
    return p.Mass()


def subshapes(s, kind):
    out, e, seen = [], TopExp_Explorer(s, kind), []
    while e.More():
        c = e.Current()
        if not any(c.IsSame(x) for x in seen):
            seen.append(c)
            out.append(c)
        e.Next()
    return out


def faces(s):
    return [TopoDS.Face(f) for f in subshapes(s, TopAbs_FACE)]


def edges(s):
    return [TopoDS.Edge(f) for f in subshapes(s, TopAbs_EDGE)]


def poly_wire(pts):
    w = BRepBuilderAPI_MakeWire()
    for a, b in zip(pts, pts[1:] + pts[:1]):
        w.Add(BRepBuilderAPI_MakeEdge(gp_Pnt(*a), gp_Pnt(*b)).Edge())
    return w.Wire()


def circle_wire(c, r, n=(0, 0, 1)):
    circ = gp_Circ(gp_Ax2(gp_Pnt(*c), gp_Dir(*n)), r)
    return BRepBuilderAPI_MakeWire(BRepBuilderAPI_MakeEdge(circ).Edge()).Wire()


def mesh(s, defl=0.01):
    """Tessellate and return (vertices, triangles), welding by rounded coordinates."""
    BRepMesh_IncrementalMesh(s, defl, False, 0.3, True)
    verts, tris, index = [], [], {}
    for f in faces(s):
        loc = TopLoc_Location()
        tri = BRep_Tool.Triangulation_s(f, loc)
        if tri is None:
            return None
        trsf = loc.Transformation()
        ids = []
        for i in range(1, tri.NbNodes() + 1):
            p = tri.Node(i).Transformed(trsf)
            key = (round(p.X(), 6), round(p.Y(), 6), round(p.Z(), 6))
            if key not in index:
                index[key] = len(verts)
                verts.append(key)
            ids.append(index[key])
        rev = f.Orientation() == TopAbs_REVERSED
        for i in range(1, tri.NbTriangles() + 1):
            a, b, c = tri.Triangle(i).Get()
            t = (ids[a - 1], ids[b - 1], ids[c - 1])
            if rev:
                t = (t[0], t[2], t[1])
            if len(set(t)) == 3:
                tris.append(t)
    return verts, tris


def watertight(s, name):
    import numpy as np
    import trimesh
    m = mesh(s)
    if m is None:
        return False, 0, None
    tm = trimesh.Trimesh(np.array(m[0]), np.array(m[1]), process=False)
    tm.export(os.path.join(OUT, name + ".stl"))
    return bool(tm.is_watertight and tm.is_winding_consistent), len(m[1]), float(tm.volume)


def step_roundtrip(s, name):
    path = os.path.join(OUT, name + ".step")
    w = STEPControl_Writer()
    w.Transfer(s, STEPControl_AsIs)
    if w.Write(path) != IFSelect_RetDone:
        return None
    r = STEPControl_Reader()
    if r.ReadFile(path) != IFSelect_RetDone:
        return None
    r.TransferRoots()
    back = r.OneShape()
    return volume(back), len(faces(back)), BRepCheck_Analyzer(back).IsValid()


# ---- cases ---------------------------------------------------------------------------------

def plate_with_hole():
    """40x20 rectangle with an r5 hole at its centre, extruded 10."""
    f = BRepBuilderAPI_MakeFace(poly_wire([(0, 0, 0), (40, 0, 0), (40, 20, 0), (0, 20, 0)]))
    hole = circle_wire((20, 10, 0), 5)
    hole.Reverse()
    f.Add(TopoDS.Wire(hole))
    return BRepPrimAPI_MakePrism(f.Face(), gp_Vec(0, 0, 10)).Shape()


def case_extrude():
    return plate_with_hole(), (800 - 25 * math.pi) * 10


def case_revolve():
    """Flanged bushing: bore 16, OD 30 x 50 long, flange OD 60 x 6. Profile in XZ, about Z."""
    pts = [(8, 0, 0), (30, 0, 0), (30, 0, 6), (15, 0, 6), (15, 0, 50), (8, 0, 50)]
    f = BRepBuilderAPI_MakeFace(poly_wire(pts)).Face()
    s = BRepPrimAPI_MakeRevol(f, gp_Ax1(gp_Pnt(0, 0, 0), gp_Dir(0, 0, 1))).Shape()
    exp = math.pi * ((30**2 - 8**2) * 6 + (15**2 - 8**2) * 44)
    return s, exp


PATH = [(0, 0, 0), (0, 0, 20), (10, 5, 40), (30, 20, 50), (60, 20, 45), (80, 0, 60)]


def case_sweep():
    """Circle r3 swept along a 3D (non-planar) B-spline through PATH. No closed form."""
    arr = TColgp_Array1OfPnt(1, len(PATH))
    for i, p in enumerate(PATH):
        arr.SetValue(i + 1, gp_Pnt(*p))
    curve = GeomAPI_PointsToBSpline(arr, 3, 3).Curve()
    spine = BRepBuilderAPI_MakeWire(BRepBuilderAPI_MakeEdge(curve).Edge()).Wire()
    d1 = curve.DN(curve.FirstParameter(), 1)
    prof = circle_wire(PATH[0], 3, (d1.X(), d1.Y(), d1.Z()))
    mk = BRepOffsetAPI_MakePipeShell(spine)
    mk.Add(prof)
    mk.Build()
    mk.MakeSolid()
    return mk.Shape(), None


def case_loft_frustum():
    """Ruled loft between circles r20 (z=0) and r10 (z=30): a cone frustum."""
    mk = BRepOffsetAPI_ThruSections(True, True)
    mk.AddWire(circle_wire((0, 0, 0), 20))
    mk.AddWire(circle_wire((0, 0, 30), 10))
    mk.Build()
    return mk.Shape(), math.pi * 30 / 3 * (400 + 200 + 100)


def case_loft_sq_circle():
    """Smooth loft: 40 square (z=0) -> circle r10 (z=30) -> 30 square (z=60). No closed form."""
    mk = BRepOffsetAPI_ThruSections(True, False)
    mk.AddWire(poly_wire([(-20, -20, 0), (20, -20, 0), (20, 20, 0), (-20, 20, 0)]))
    mk.AddWire(circle_wire((0, 0, 30), 10))
    mk.AddWire(poly_wire([(-15, -15, 60), (15, -15, 60), (15, 15, 60), (-15, 15, 60)]))
    mk.Build()
    return mk.Shape(), None


def is_vertical_line(e):
    c = BRepAdaptor_Curve(e)
    if c.GetType() != GeomAbs_Line:
        return False
    d = c.Line().Direction()
    return abs(abs(d.Z()) - 1) < 1e-9


def case_fillet_on_boolean():
    """Box 40x20x10 minus a through hole r5 (boolean), then fillet the 4 vertical edges r2 and the
    hole's top rim r1."""
    box = BRepPrimAPI_MakeBox(40, 20, 10).Shape()
    cyl = BRepPrimAPI_MakeCylinder(gp_Ax2(gp_Pnt(20, 10, -5), gp_Dir(0, 0, 1)), 5, 20).Shape()
    cut = BRepAlgoAPI_Cut(box, cyl).Shape()
    mk = BRepFilletAPI_MakeFillet(cut)
    for e in edges(cut):
        c = BRepAdaptor_Curve(e)
        if is_vertical_line(e) and abs(c.Value(c.FirstParameter()).X() - 20) > 6:
            mk.Add(2.0, e)
        elif c.GetType() == GeomAbs_Circle and abs(c.Circle().Location().Z() - 10) < 1e-9:
            mk.Add(1.0, e)
    mk.Build()
    # corners: 4 * (4 - pi) * r^2/4... each corner removes (r^2 - pi r^2/4) * h
    corner = 4 * (4 - math.pi) * 10
    # rim fillet r=1 on hole radius R=5 (convex edge, removes material): ring between the sharp
    # corner and the quarter torus. Pappus: area (1 - pi/4), centroid radius from the axis.
    a = 1 - math.pi / 4
    # centroid of the corner region (square minus quarter disc), measured from the sharp corner
    cx = (0.5 - (math.pi / 4) * (1 - 4 / (3 * math.pi))) / a
    rim = 2 * math.pi * (5 + cx) * a
    return mk.Shape(), (800 - 25 * math.pi) * 10 - corner - rim


def case_shell():
    """Box 40x20x10 with the 4 vertical edges filleted r2, top face removed, 1.5 wall inward."""
    box = BRepPrimAPI_MakeBox(40, 20, 10).Shape()
    mk = BRepFilletAPI_MakeFillet(box)
    for e in edges(box):
        if is_vertical_line(e):
            mk.Add(2.0, e)
    mk.Build()
    body = mk.Shape()
    top = [f for f in faces(body) if BRepAdaptor_Surface(f).GetType() == GeomAbs_Plane
           and abs(BRepAdaptor_Surface(f).Plane().Location().Z() - 10) < 1e-9
           and abs(BRepAdaptor_Surface(f).Plane().Axis().Direction().Z()) > 0.99]
    lst = TopTools_ListOfShape()
    lst.Append(top[0])
    sh = BRepOffsetAPI_MakeThickSolid()
    sh.MakeThickSolidByJoin(body, lst, -1.5, 1e-6)
    sh.Build()
    outer = (800 - (4 - math.pi) * 4) * 10
    inner = (37 * 17 - (4 - math.pi) * 0.25) * 8.5
    return sh.Shape(), outer - inner


def case_move_face():
    """The plate with a hole; its top face moved +3 along its normal."""
    s = plate_with_hole()
    top = [f for f in faces(s) if BRepAdaptor_Surface(f).GetType() == GeomAbs_Plane
           and abs(BRepAdaptor_Surface(f).Plane().Location().Z() - 10) < 1e-9
           and abs(BRepAdaptor_Surface(f).Plane().Axis().Direction().Z()) > 0.99][0]
    mk = BRepFeat_MakePrism(s, top, top, gp_Dir(0, 0, 1), 1, True)
    mk.Perform(3.0)
    return mk.Shape(), (800 - 25 * math.pi) * 13


CASES = [("extrude", case_extrude), ("revolve", case_revolve), ("sweep3d", case_sweep),
         ("loft-frustum", case_loft_frustum), ("loft-sq-circle-sq", case_loft_sq_circle),
         ("fillet-on-boolean", case_fillet_on_boolean), ("shell", case_shell),
         ("move-face", case_move_face)]

results = []
for name, fn in CASES:
    row = {"case": name}
    try:
        t = time.perf_counter()
        s, expected = fn()
        row["seconds"] = round(time.perf_counter() - t, 4)
        row["volume"] = volume(s)
        row["expected"] = expected
        if expected:
            row["rel_err"] = abs(row["volume"] - expected) / expected
        row["faces"] = len(faces(s))
        row["valid"] = bool(BRepCheck_Analyzer(s).IsValid())
        t = time.perf_counter()
        rt = step_roundtrip(s, name)
        row["step_seconds"] = round(time.perf_counter() - t, 4)
        if rt:
            row["step_volume_rel"] = abs(rt[0] - row["volume"]) / abs(row["volume"])
            row["step_faces"] = rt[1]
            row["step_valid"] = bool(rt[2])
        t = time.perf_counter()
        wt, ntri, mvol = watertight(s, name)
        row["mesh_seconds"] = round(time.perf_counter() - t, 4)
        row["watertight"], row["triangles"] = wt, ntri
        if mvol:
            row["mesh_volume_rel"] = abs(mvol - row["volume"]) / abs(row["volume"])
    except Exception as e:  # a refusal is a result
        row["error"] = f"{type(e).__name__}: {e}"[:300]
    results.append(row)

json.dump({"kernel": "OCCT 8.0.1 (cadquery-ocp 8.0.1.1.0)", "results": results}, open(os.path.join(OUT, "results.json"), "w"), indent=1)
