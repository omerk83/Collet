#!/usr/bin/env python3
"""Kernel benchmark spike: NVIDIA SMLib (C++) through the usd-brep 1.0.1 Python package.

Same cases as occt_bench.py. SMLib's public SM_API has no STEP reader/writer (USD BRep does STEP
through OCCT translators, which are not in the pip package) and no move-face operation, so those
columns are reported as unsupported. Run: python smlib_bench.py [outdir]  (Python 3.12)
"""
import json
import math
import os
import sys
import time

import numpy as np
import trimesh
import usd_brep as sm

OUT = sys.argv[1] if len(sys.argv) > 1 else "out-smlib"
os.makedirs(OUT, exist_ok=True)


class Unsupported(Exception):
    pass


def poly(pts):
    return [sm.create_line_segment(a, b) for a, b in zip(pts, pts[1:] + pts[:1])]


def volume(s):
    for acc in (1e-8, 1e-7, 1e-6):
        try:
            return s.volume(acc)
        except RuntimeError:
            if acc == 1e-6:
                raise


def plate_with_hole():
    rect = poly([(0, 0, 0), (40, 0, 0), (40, 20, 0), (0, 20, 0)])
    try:  # a profile with an inner loop, swept as one
        return sm.linear_sweep(rect + [sm.create_circle((20, 10, 0), 5)], (0, 0, 1), 10), "profile+hole"
    except RuntimeError:
        plate = sm.linear_sweep(poly([(0, 0, 0), (40, 0, 0), (40, 20, 0), (0, 20, 0)]), (0, 0, 1), 10)
        hole = sm.linear_sweep([sm.create_circle((20, 10, -1), 5)], (0, 0, 1), 12)
        return sm.boolean_difference(plate, hole), "two sweeps + boolean"


def case_extrude():
    s, how = plate_with_hole()
    return s, (800 - 25 * math.pi) * 10, how


def case_revolve():
    pts = [(8, 0, 0), (30, 0, 0), (30, 0, 6), (15, 0, 6), (15, 0, 50), (8, 0, 50)]
    s = sm.rotational_sweep(poly(pts), (0, 0, 0), (0, 0, 1), 360)
    return s, math.pi * ((30**2 - 8**2) * 6 + (15**2 - 8**2) * 44), None


PATH = [(0, 0, 0), (0, 0, 20), (10, 5, 40), (30, 20, 50), (60, 20, 45), (80, 0, 60)]


def case_sweep():
    path = sm.create_curve_interp_points(PATH)
    return sm.pipe_sweep(path, radius=3), None, "pipe_sweep (circular section)"


def case_loft_frustum():
    s = sm.create_skin_primitive([1, 1], [sm.create_circle((0, 0, 0), 20), sm.create_circle((0, 0, 30), 10)], 1, True)
    return s, math.pi * 30 / 3 * (400 + 200 + 100), None


def case_loft_sq_circle():
    sq0 = poly([(-20, -20, 0), (20, -20, 0), (20, 20, 0), (-20, 20, 0)])
    sq1 = poly([(-15, -15, 60), (15, -15, 60), (15, 15, 60), (-15, 15, 60)])
    s = sm.create_skin_primitive([4, 1, 4], sq0 + [sm.create_circle((0, 0, 30), 10)] + sq1, 2, True)
    return s, None, None


def vertical(e):
    a, b = [v.point() for v in e.vertices()]
    return abs(a[0] - b[0]) < 1e-7 and abs(a[1] - b[1]) < 1e-7 and abs(a[2] - b[2]) > 1


def case_fillet_on_boolean():
    box = sm.create_box((0, 0, 0), 40, 20, 10)
    cyl = sm.create_cylinder((20, 10, -5), 5, 20)
    cut = sm.boolean_difference(box, cyl)
    corner = [e for e in cut.edges() if vertical(e) and abs(e.vertices()[0].point()[0] - 20) > 6]
    rim = [e for e in cut.edges()
           if not vertical(e) and all(abs(v.point()[2] - 10) < 1e-7 for v in e.vertices())
           and all(abs(math.hypot(v.point()[0] - 20, v.point()[1] - 10) - 5) < 1e-6 for v in e.vertices())]
    assert len(corner) == 4 and rim, (len(corner), len(rim))
    s = sm.fillet_edges_per_edge(cut, corner + rim, [2.0] * 4 + [1.0] * len(rim),
                                 [sm.FilletXSect.CIRCULAR] * (4 + len(rim)))
    a = 1 - math.pi / 4
    cx = (0.5 - (math.pi / 4) * (1 - 4 / (3 * math.pi))) / a
    exp = (800 - 25 * math.pi) * 10 - 4 * (4 - math.pi) * 10 - 2 * math.pi * (5 + cx) * a
    return s, exp, None


def case_shell():
    box = sm.create_box((0, 0, 0), 40, 20, 10)
    body = sm.fillet_edges(box, [e for e in box.edges() if vertical(e)], radius=2.0)
    top = sm.find_face(body, (20, 10, 10))
    s = sm.shell_brep(body, -1.5, faces_to_shell=[top])
    outer = (800 - (4 - math.pi) * 4) * 10
    inner = (37 * 17 - (4 - math.pi) * 0.25) * 8.5
    return s, outer - inner, None


def case_move_face():
    raise Unsupported("SM_API has no move/offset-face (direct edit) operation")


CASES = [("extrude", case_extrude), ("revolve", case_revolve), ("sweep3d", case_sweep),
         ("loft-frustum", case_loft_frustum), ("loft-sq-circle-sq", case_loft_sq_circle),
         ("fillet-on-boolean", case_fillet_on_boolean), ("shell", case_shell),
         ("move-face", case_move_face)]


def mesh(s, name):
    m = s.tessellate(chord_height_tolerance=0.01)
    pts = np.array(m.get_points())
    stream = m.to_mesh_arrays()["faces"]
    tris, i = [], 0
    while i < len(stream):
        n = stream[i]
        c = stream[i + 1:i + 1 + n]
        for j in range(1, n - 1):
            tris.append((c[0], c[j], c[j + 1]))
        i += 1 + n
    tm = trimesh.Trimesh(pts, np.array(tris), process=False)
    tm.merge_vertices(digits_vertex=6)
    tm.export(os.path.join(OUT, name + ".stl"))
    return bool(tm.is_watertight and tm.is_winding_consistent), len(tris), float(abs(tm.volume))


results = []
for name, fn in CASES:
    row = {"case": name}
    try:
        t = time.perf_counter()
        s, expected, note = fn()
        row["seconds"] = round(time.perf_counter() - t, 4)
        if note:
            row["note"] = note
        row["volume"] = volume(s)
        row["expected"] = expected
        if expected:
            row["rel_err"] = abs(row["volume"] - expected) / expected
        row["faces"] = s.face_count()
        row["valid"] = bool(s.is_manifold_solid())
        row["step"] = "unsupported (no STEP in SM_API)"
        t = time.perf_counter()
        wt, ntri, mvol = mesh(s, name)
        row["mesh_seconds"] = round(time.perf_counter() - t, 4)
        row["watertight"], row["triangles"] = wt, ntri
        row["mesh_volume_rel"] = abs(mvol - row["volume"]) / abs(row["volume"])
    except Unsupported as e:
        row["unsupported"] = str(e)
    except Exception as e:
        row["error"] = f"{type(e).__name__}: {e}"[:300]
    results.append(row)

json.dump({"kernel": "SMLib C++ (usd-brep 1.0.1)", "results": results},
          open(os.path.join(OUT, "results.json"), "w"), indent=1)
