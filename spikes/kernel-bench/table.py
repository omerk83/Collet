#!/usr/bin/env python3
"""Render the three result files as the Markdown table used in docs/research/kernels.md."""
import json
src = [("OCCT 8.0.1", "out-occt/results.json"), ("SMLib C++ 1.0.1", "out-smlib/results.json"), ("solidcore (SolidCraft 0.41)", "solidcraft/results.json")]
data = [(n, {r["case"]: r for r in json.load(open(p))["results"]}) for n, p in src]
cases = list(data[0][1])
def cell(r):
    if "unsupported" in r: return "unsupported"
    if "error" in r: return "FAIL: " + r["error"][:40]
    e = f"{r['rel_err']:.0e}" if r.get("rel_err") is not None else "n/a"
    step = f"{r['step_volume_rel']:.0e}/{r['step_faces']}f" if "step_volume_rel" in r else "none"
    return f"{r['volume']:.3f} | {e} | {r['faces']} | {'yes' if r['valid'] else 'NO'} | {step} | {'yes' if r.get('watertight') else 'NO'} | {r.get('seconds', 0)*1000:.1f}"
print("| Case | Kernel | Volume mm³ | Rel. error vs closed form | Faces | Valid solid | STEP round trip (vol. rel. / faces) | Mesh watertight | Build ms |")
print("|---|---|---|---|---|---|---|---|---|")
for c in cases:
    for n, d in data:
        r = d[c]; s = cell(r)
        if "|" not in s: s = f"{s} | | | | | |"
        print(f"| {c} | {n} | {s} |")
