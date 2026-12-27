"""The same mechanisms in OndselSolver, through FreeCAD's Assembly workbench (ADR-0047).

    freecadcmd spikes/mate-solver/ondsel_compare.py      (FreeCAD 1.0 or later)
"""

import os
import sys
import time

import FreeCAD as App

sys.path.append(App.getHomePath() + "Mod/Assembly")
sys.path.append(os.path.dirname(os.path.abspath(__file__)))
import JointObject  # noqa: E402

from mechanisms import MECHANISMS  # noqa: E402


def run(name, count, joints, start):
    doc = App.newDocument()
    asm = doc.addObject("Assembly::AssemblyObject", "Assembly")
    group = asm.newObject("Assembly::JointGroup", "Joints")
    parts = []
    for b in range(count):
        part = asm.newObject("Part::Box", f"B{b}")
        x, y, z, turn = (*start.get(b, (0, 0, 0)), 0)[:4]
        part.Placement = App.Placement(App.Vector(x, y, z), App.Rotation(App.Vector(0, 0, 1), turn))
        parts.append(part)
    doc.recompute()
    ground = group.newObject("App::FeaturePython", "ground")
    JointObject.GroundedJoint(ground, parts[0])
    for i, (_, a, pa, b, pb, _axis) in enumerate(joints):
        joint = group.newObject("App::FeaturePython", f"j{i}")
        JointObject.Joint(joint, JointObject.JointTypes.index("Revolute"))
        joint.Detach1 = joint.Detach2 = True
        joint.Placement1 = App.Placement(App.Vector(*pa), App.Rotation())
        joint.Placement2 = App.Placement(App.Vector(*pb), App.Rotation())
        joint.Reference1 = [parts[a], ["", ""]]
        joint.Reference2 = [parts[b], ["", ""]]
    began = time.perf_counter()
    code = asm.solve()
    took = 1000 * (time.perf_counter() - began)
    worst = 0.0
    for _, a, pa, b, pb, _axis in joints:
        x = parts[a].Placement.multVec(App.Vector(*pa))
        y = parts[b].Placement.multVec(App.Vector(*pb))
        worst = max(worst, (x - y).Length)
    print(f"RESULT {name:26} code {code:3} worst point error {worst:.2e} {took:.1f} ms")
    App.closeDocument(doc.Name)


for name, (count, joints, start, _dof, _state) in MECHANISMS.items():
    run(name, count, joints, start)
