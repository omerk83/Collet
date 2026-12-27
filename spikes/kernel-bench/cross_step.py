#!/usr/bin/env python3
"""Cross-kernel STEP check: read solidcore's STEP files with OCCT (volume, validity, faces)."""
import json, sys, glob, os
from OCP.STEPControl import STEPControl_Reader
from OCP.BRepCheck import BRepCheck_Analyzer
from OCP.BRepGProp import BRepGProp
from OCP.GProp import GProp_GProps
from OCP.TopExp import TopExp_Explorer
from OCP.TopAbs import TopAbs_FACE
ref = {r["case"]: r for r in json.load(open("solidcraft/results.json"))["results"]}
for p in sorted(glob.glob("solidcraft/*.step")):
    c = os.path.basename(p)[:-5]
    r = STEPControl_Reader(); r.ReadFile(p); r.TransferRoots(); s = r.OneShape()
    g = GProp_GProps(); BRepGProp.VolumeProperties_s(s, g)
    n, e = 0, TopExp_Explorer(s, TopAbs_FACE)
    while e.More(): n += 1; e.Next()
    v = ref[c]["volume"]
    print(f"{c:20s} occt_reads_valid={BRepCheck_Analyzer(s).IsValid()} faces={n} (src {ref[c]['faces']}) vol_rel={abs(g.Mass()-v)/v:.2e}")
