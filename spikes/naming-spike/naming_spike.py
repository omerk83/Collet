#!/usr/bin/env python3
"""Persistent-naming spike on OCCT 8 (OCP). Throwaway evidence for docs/architecture.md §5.

Question: is the history OCCT reports per operation (Generated / Modified / IsDeleted) enough to
name every face from *feature semantics* (feature id + role + sketch-entity id), name edges by
the faces they separate, and have references survive upstream edits, including edits that
renumber the kernel's faces and edges?

Model (definition-of-done scenario 1): sketch a W x H rectangle (entities l1..l4), extrude T,
cut a through hole sketched on the top face, fillet the four vertical edges. Then:
  edit A: W 40 -> 60 (dimension edit, same topology)
  edit B: insert a pocket cut *before* the fillet (topology and kernel indices change)
For each edit, references stored as names are resolved again, and the same references stored as
kernel indices (the naive scheme) are resolved for comparison.
"""
import math
import sys

from OCP.BRepAdaptor import BRepAdaptor_Curve, BRepAdaptor_Surface
from OCP.BRepAlgoAPI import BRepAlgoAPI_Cut
from OCP.BRepBuilderAPI import BRepBuilderAPI_MakeEdge, BRepBuilderAPI_MakeFace, BRepBuilderAPI_MakeWire
from OCP.BRepCheck import BRepCheck_Analyzer
from OCP.BRepFilletAPI import BRepFilletAPI_MakeFillet
from OCP.BRepGProp import BRepGProp
from OCP.BRepPrimAPI import BRepPrimAPI_MakePrism
from OCP.GeomAbs import GeomAbs_Cylinder, GeomAbs_Plane
from OCP.GProp import GProp_GProps
from OCP.TopAbs import TopAbs_EDGE, TopAbs_FACE
from OCP.TopExp import TopExp, TopExp_Explorer
from OCP.TopoDS import TopoDS
from OCP.collections import IndexedDataMap_TopoDS_Shape_List_TopoDS_Shape_TopTools_ShapeMapHasher as EdgeFaceMap
from OCP.gp import gp_Ax2, gp_Circ, gp_Dir, gp_Pnt, gp_Vec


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


class Names:
    """name -> faces of the current body. A name is a tuple: (feature, role, source...)."""

    def __init__(self):
        self.items = []  # (name, face)

    def add(self, name, face):
        self.items.append((name, face))

    def name_of(self, face):
        return [n for n, f in self.items if f.IsSame(face)]

    def faces(self, name):
        return [f for n, f in self.items if n == name]

    def through(self, op, result, new_names=()):
        """Carry names through an operation using its history; `new_names` are (shape, name)
        pairs for operand shapes that generate new faces (tool faces, filleted edges)."""
        out = Names()
        live = sub(result, TopAbs_FACE)
        for name, face in self.items:
            if op.IsDeleted(face):
                continue
            mod = list(op.Modified(face))
            for f in (mod if mod else [face]):
                if any(f.IsSame(x) for x in live):
                    out.add(name, f)
        for shape, name in new_names:
            gen = list(op.Generated(shape)) + list(op.Modified(shape))
            if not gen and not op.IsDeleted(shape):
                gen = [shape]  # a tool face that passes into the result untouched
            for f in gen:
                if f.ShapeType() == TopAbs_FACE and any(f.IsSame(x) for x in live):
                    out.add(name, f)
        return out


def edge_between(body, names, a, b):
    """Edges separating a face named `a` from a face named `b` (an edge's name is the pair)."""
    m = EdgeFaceMap()
    TopExp.MapShapesAndAncestors_s(body, TopAbs_EDGE, TopAbs_FACE, m)
    found = []
    for i in range(1, m.Extent() + 1):
        fs = list(m.FindFromIndex(i))
        ns = [set(names.name_of(f)) for f in fs]
        if len(fs) == 2 and ((a in ns[0] and b in ns[1]) or (a in ns[1] and b in ns[0])):
            found.append(m.FindKey(i))
    return found


def line_edge(p, q):
    return BRepBuilderAPI_MakeEdge(gp_Pnt(*p), gp_Pnt(*q)).Edge()


def rebuild(W, H=20.0, T=10.0, D=10.0, R=2.0, pocket=False, index_refs=None):
    """Rebuild the whole history. Returns the body, its names and what the references resolved to."""
    log = {}
    # S1: rectangle, entity ids are stable across edits (they belong to the sketch, not the kernel)
    pts = {"l1": ((0, 0, 0), (W, 0, 0)), "l2": ((W, 0, 0), (W, H, 0)),
           "l3": ((W, H, 0), (0, H, 0)), "l4": ((0, H, 0), (0, 0, 0))}
    edges = {k: line_edge(*v) for k, v in pts.items()}
    wire = BRepBuilderAPI_MakeWire()
    for k in ("l1", "l2", "l3", "l4"):
        wire.Add(edges[k])
        edges[k] = wire.Edge()  # MakeWire copies an edge to share vertices: track the copy it kept
    face = BRepBuilderAPI_MakeFace(wire.Wire()).Face()

    # E1: extrude. Sides are named by the sketch entity they were swept from; caps by role.
    mk = BRepPrimAPI_MakePrism(face, gp_Vec(0, 0, T))
    body = mk.Shape()
    names = Names()
    for k, e in edges.items():
        for f in mk.Generated(e):
            names.add(("E1", "side", "S1/" + k), f)
    names.add(("E1", "cap", "start"), mk.FirstShape())
    names.add(("E1", "cap", "end"), mk.LastShape())

    if pocket:  # P1 (inserted later, before the cut and the fillet): a pocket in the l1 wall
        pw = BRepBuilderAPI_MakeWire()
        q = [(W / 2 - 4, -1, 3), (W / 2 + 4, -1, 3), (W / 2 + 4, -1, 7), (W / 2 - 4, -1, 7)]
        pe = {f"p{i+1}": line_edge(q[i], q[(i + 1) % 4]) for i in range(4)}
        for k in pe:
            pw.Add(pe[k])
            pe[k] = pw.Edge()
        pf = BRepBuilderAPI_MakeFace(pw.Wire()).Face()
        tool = BRepPrimAPI_MakePrism(pf, gp_Vec(0, 3, 0))
        tnames = [(f, ("P1", "side", "S3/" + k)) for k, e in pe.items() for f in tool.Generated(e)]
        tnames.append((tool.LastShape(), ("P1", "cap", "end")))
        cut = BRepAlgoAPI_Cut(body, tool.Shape())
        body, names = cut.Shape(), names.through(cut, cut.Shape(), tnames)

    # S2 sits on the face named (E1, cap, end): resolve the reference, by name and by index
    top = names.faces(("E1", "cap", "end"))
    log["sketch_plane_by_name"] = len(top) == 1 and abs(BRepAdaptor_Surface(TopoDS.Face(top[0])).Plane().Location().Z() - T) < 1e-9
    z = T
    log["top_face_index"] = next(i for i, f in enumerate(sub(body, TopAbs_FACE)) if f.IsSame(top[0]))
    if index_refs is not None:  # the naive scheme: "face #k of the body"
        f = TopoDS.Face(sub(body, TopAbs_FACE)[index_refs["top_face"]])
        s = BRepAdaptor_Surface(f)
        log["sketch_plane_by_index"] = (s.GetType() == GeomAbs_Plane and abs(s.Plane().Location().Z() - T) < 1e-9
                                        and abs(s.Plane().Axis().Direction().Z()) > 0.99)
    circ = BRepBuilderAPI_MakeEdge(gp_Circ(gp_Ax2(gp_Pnt(W / 2, H / 2, z), gp_Dir(0, 0, 1)), D / 2)).Edge()
    cw = BRepBuilderAPI_MakeWire(circ)
    circ = cw.Edge()
    cf = BRepBuilderAPI_MakeFace(cw.Wire()).Face()
    tool = BRepPrimAPI_MakePrism(cf, gp_Vec(0, 0, -(T + 2)))
    tnames = [(f, ("C1", "side", "S2/c1")) for f in tool.Generated(circ)]
    cut = BRepAlgoAPI_Cut(body, tool.Shape())
    body, names = cut.Shape(), names.through(cut, cut.Shape(), tnames)

    # F1: fillet the four vertical edges, each stored as the pair of side faces it separates
    refs = [("l1", "l2"), ("l2", "l3"), ("l3", "l4"), ("l4", "l1")]
    by_name = []
    for a, b in refs:
        by_name.append(edge_between(body, names, ("E1", "side", "S1/" + a), ("E1", "side", "S1/" + b)))
    log["fillet_refs_by_name"] = [len(x) for x in by_name]
    all_edges = sub(body, TopAbs_EDGE)
    log["edge_indices"] = [next(i for i, e in enumerate(all_edges) if e.IsSame(x[0])) for x in by_name if x]

    def vertical_corner(e):
        c = BRepAdaptor_Curve(TopoDS.Edge(e))
        p, q = c.Value(c.FirstParameter()), c.Value(c.LastParameter())
        return (abs(p.X() - q.X()) < 1e-9 and abs(p.Y() - q.Y()) < 1e-9
                and min(abs(p.X()), abs(p.X() - W)) < 1e-9 and min(abs(p.Y()), abs(p.Y() - H)) < 1e-9)

    log["by_name_correct"] = all(len(x) == 1 and vertical_corner(x[0]) for x in by_name)
    if index_refs is not None:
        picked = [all_edges[i] for i in index_refs["edges"] if i < len(all_edges)]
        log["by_index_correct"] = len(picked) == 4 and all(vertical_corner(e) for e in picked)

    mkf = BRepFilletAPI_MakeFillet(body)
    gen = []
    for (a, b), es in zip(refs, by_name):
        for e in es:
            mkf.Add(R, TopoDS.Edge(e))
            gen.append((e, ("F1", "blend", f"E1/side/S1/{a}|E1/side/S1/{b}")))
    mkf.Build()
    body, names = mkf.Shape(), names.through(mkf, mkf.Shape(), gen)

    hole = [f for f in names.faces(("C1", "side", "S2/c1"))]
    ax = BRepAdaptor_Surface(TopoDS.Face(hole[0])).Cylinder().Location() if hole else None
    log["hole_centre"] = (round(ax.X(), 6), round(ax.Y(), 6)) if ax else None
    log["volume"] = volume(body)
    exp = W * H * T - math.pi * D * D / 4 * T - (4 - math.pi) * R * R * T - (8 * 2 * 4 if pocket else 0)
    log["volume_expected"] = exp
    log["valid"] = bool(BRepCheck_Analyzer(body).IsValid())
    log["faces"] = len(sub(body, TopAbs_FACE))
    log["unnamed_faces"] = sum(1 for f in sub(body, TopAbs_FACE) if not names.name_of(f))
    log["names"] = sorted({"/".join(n) for n, _ in names.items})
    return log


def show(title, log):
    print(f"\n== {title}")
    for k, v in log.items():
        if k != "names":
            print(f"  {k}: {v}")


base = rebuild(40.0)
show("base (W=40)", base)
print("  names:", *base["names"], sep="\n    ")
idx = {"edges": base["edge_indices"], "top_face": base["top_face_index"]}

a = rebuild(60.0, index_refs=idx)
show("edit A: W=60", a)
b = rebuild(60.0, pocket=True, index_refs=idx)
show("edit B: W=60 and a pocket inserted before the hole and the fillet", b)

ok = (a["by_name_correct"] and b["by_name_correct"] and a["hole_centre"] == (30.0, 10.0)
      and b["hole_centre"] == (30.0, 10.0) and a["unnamed_faces"] == 0 and b["unnamed_faces"] == 0
      and all(abs(x["volume"] - x["volume_expected"]) < 1e-6 for x in (base, a, b)))
print("\nRESULT:", "PASS" if ok else "FAIL",
      "| naive index references after edit B correct:", b.get("by_index_correct"), "/ sketch plane:", b.get("sketch_plane_by_index"))
sys.exit(0 if ok else 1)
