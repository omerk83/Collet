#!/usr/bin/env python3
"""Collect the SolidCraft (solidcore kernel) results for the kernel benchmark spike.
Usage: collect.py /path/to/solidcraft-cli   (run from this folder, after the cases have run)"""
import json, math, subprocess, sys, os
import numpy as np, trimesh
S = sys.argv[1]
pi = math.pi
a = 1 - pi / 4; cx = (0.5 - (pi / 4) * (1 - 4 / (3 * pi))) / a
EXP = {"extrude": (800 - 25 * pi) * 10, "revolve": pi * ((900 - 64) * 6 + (225 - 64) * 44), "sweep3d": None,
       "loft-frustum": pi * 30 / 3 * 700, "loft-sq-circle-sq": None,
       "fillet-on-boolean": (800 - 25 * pi) * 10 - 4 * (4 - pi) * 10 - 2 * pi * (5 + cx) * a,
       "shell": (800 - (4 - pi) * 4) * 10 - (37 * 17 - (4 - pi) * 0.25) * 8.5,
       "move-face": (800 - 25 * pi) * 13}
def ev(path):
    r = subprocess.run([S, "eval", path], capture_output=True, text=True)
    if r.returncode: return None, r.stderr.strip()[-300:]
    return json.loads(r.stdout), None
rows = []
for c, exp in EXP.items():
    row = {"case": c}
    d, err = ev(c + ".json")
    if err or not d["bodies"]:
        row["error"] = err or "no body"; rows.append(row); continue
    b = d["bodies"][0]
    row.update(volume=b["volume_mm3"], expected=exp, faces=b["faces"], valid=bool(b["closed"]) and len(d["bodies"]) == 1,
               feature_errors=[t["error"] for t in d["timeline"] if t["error"]],
               warnings=[t["warning"] for t in d["timeline"] if t["warning"]])
    if exp: row["rel_err"] = abs(b["volume_mm3"] - exp) / exp
    try:
        t = json.load(open(c + ".out")); row["seconds"] = round(t["total_ms"] / 1000, 4)
    except Exception: pass
    if os.path.exists(c + ".step"):
        s, err = ev(c + ".step")
        if s and s["bodies"]:
            row["step_volume_rel"] = abs(s["bodies"][0]["volume_mm3"] - b["volume_mm3"]) / b["volume_mm3"]
            row["step_faces"] = s["bodies"][0]["faces"]
        else: row["step_error"] = err
    if os.path.exists(c + ".stl"):
        m = trimesh.load(c + ".stl", process=False); m.merge_vertices(digits_vertex=6)
        row["watertight"] = bool(m.is_watertight and m.is_winding_consistent); row["triangles"] = len(m.faces)
        row["mesh_volume_rel"] = abs(abs(m.volume) - b["volume_mm3"]) / b["volume_mm3"]
    rows.append(row)
json.dump({"kernel": "solidcore via SolidCraft 0.41.0 CLI (a4816f1, 2026-11-13)", "results": rows}, open("results.json", "w"), indent=1)
