#!/usr/bin/env python3
"""Regenerates the screenshots of the user manual (docs/manual/images/).

It builds a small sample project through collet-mcp, then drives the real window headless
with collet-pilot and saves the pictures. Run it from the repository root after

    cargo build -p collet-mcp -p collet-pilot        # with OCCT_ROOT set, see docs/building.md
    VK_ICD_FILENAMES=<a software Vulkan .json> python3 scripts/manual-screenshots.py

The pilot window is 1280 x 800 and has no settings file, so the theme is the dark default.
If a button or menu is renamed, change its label here.
"""
import json, os, shutil, subprocess, tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
WORK = tempfile.mkdtemp(prefix="collet-manual-")
PROJECT = os.path.join(WORK, "Bracket")
SHOTS = os.path.join(WORK, "shots")
IMAGES = os.path.join(ROOT, "docs", "manual", "images")


class Server:
    """A collet-mcp or collet-pilot process, spoken to over MCP on stdio."""

    def __init__(self, args):
        self.n = 0
        self.p = subprocess.Popen(args, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        self.rpc("initialize", {"protocolVersion": "2025-06-18", "capabilities": {},
                                "clientInfo": {"name": "manual", "version": "0"}})
        self.send({"jsonrpc": "2.0", "method": "notifications/initialized", "params": {}})

    def send(self, message):
        self.p.stdin.write(json.dumps(message) + "\n")
        self.p.stdin.flush()

    def rpc(self, method, params):
        self.n += 1
        self.send({"jsonrpc": "2.0", "id": self.n, "method": method, "params": params})
        while True:
            line = self.p.stdout.readline()
            if not line:
                raise SystemExit(f"{method}: the program stopped")
            reply = json.loads(line)
            if reply.get("id") == self.n:
                return reply.get("result", reply)

    def call(self, tool, **arguments):
        reply = self.rpc("tools/call", {"name": tool, "arguments": arguments})
        text = "\n".join(c.get("text", "") for c in reply.get("content", []))
        if reply.get("isError"):
            raise SystemExit(f"{tool}: {text[:400]}")
        return text

    def close(self):
        self.p.stdin.close()
        self.p.wait(timeout=60)


def first_json(text):
    return json.JSONDecoder().raw_decode(text[text.index("{"):])[0]


def binary(name):
    return os.path.join(ROOT, "target", "debug", name + (".exe" if os.name == "nt" else ""))


def build_sample():
    """An 80 x 50 x 10 plate with counterbored holes, a fillet and a scripted nut pocket."""
    os.makedirs(os.path.join(PROJECT, "scripts"))
    shutil.copy(os.path.join(ROOT, "docs", "tool-examples", "hex-nut-pocket.ts"),
                os.path.join(PROJECT, "scripts", "hex-nut-pocket.ts"))
    mcp = Server([binary("collet-mcp"), "--project", PROJECT, "--create", "--allow-edits"])
    mcp.call("part_create", name="Bracket")
    part = json.loads(mcp.call("model_tree"))["parts"][0]["id"]

    def feature(type_, name, definition):
        reply = mcp.call("feature_create", part=part, type=type_, name=name, definition=definition)
        return first_json(reply)["result"]["id"]

    for name, expr in [("width", "80 mm"), ("depth", "50 mm"), ("thickness", "10 mm")]:
        mcp.call("parameter_set", part=part, name=name, expr=expr)
    corners = [[-40, -25], [40, -25], [40, 25], [-40, 25]]
    lines = [{"id": f"e_l{i + 1}", "line": {"from": corners[i], "to": corners[(i + 1) % 4]}}
             for i in range(4)]
    relations = [{"id": f"c_{i + 1}", "coincident": [f"e_l{i + 1}.end", f"e_l{(i + 1) % 4 + 1}.start"]}
                 for i in range(4)]
    relations += [{"id": "c_h1", "horizontal": ["e_l1"]}, {"id": "c_h3", "horizontal": ["e_l3"]},
                  {"id": "c_v2", "vertical": ["e_l2"]}, {"id": "c_v4", "vertical": ["e_l4"]},
                  {"id": "c_fx", "fix": ["e_l1.start"], "at": [-40, -25]}]
    dimensions = [{"id": "c_w", "distance": {"of": ["e_l1"]}, "value": "width"},
                  {"id": "c_d", "distance": {"of": ["e_l2"]}, "value": "depth"}]
    sketch = feature("builtin/sketch", "Sketch1", {
        "plane": {"datum": "XY"}, "entities": lines, "constraints": relations,
        "dimensions": dimensions})
    plate = feature("builtin/extrude", "Plate", {
        "profile": {"sketch": sketch}, "depth": "thickness", "operation": "new"})
    points = [{"id": f"e_p{i + 1}", "point": {"at": at}}
              for i, at in enumerate([[-30, -15], [30, -15], [30, 15], [-30, 15]])]
    holes = feature("builtin/sketch", "Hole points", {
        "plane": {"face": f"{plate}/cap-end"}, "entities": points, "constraints": [],
        "dimensions": []})
    feature("builtin/hole", "Mounting holes",
            {"points": {"sketch": holes}, "kind": "counterbore", "size": "M5"})
    edges = [{"edge": {"between": [f"{plate}/side/e_l{i + 1}", f"{plate}/side/e_l{(i + 1) % 4 + 1}"]}}
             for i in range(4)]
    feature("builtin/fillet", "Corner fillet", {"edges": edges, "radius": "6 mm"})
    feature("script/project/hex-nut-pocket@1", "Nut pocket",
            {"face": [{"face": f"{plate}/cap-end"}], "acrossFlats": "13 mm", "depth": "5 mm"})
    mcp.call("requirement_add", part=part, name="Mass", kind="mass_below", limit=60)
    mcp.call("configuration_create", part=part, name="Thick")
    mcp.call("save")
    mcp.close()


def take_pictures():
    w = Server([binary("collet-pilot"), "--project", PROJECT, "--kernel", "occt", "--shots", SHOTS])
    taken = []

    def shot(name):
        w.call("ui_wait", frames=20)
        path = json.loads(w.call("ui_screenshot", name=name))["path"]
        shutil.copy(path, os.path.join(IMAGES, name + ".png"))
        taken.append(name)

    def click(*labels, **how):
        for label in labels:
            w.call("ui_click", label=label, **how)
            w.call("ui_wait", frames=4)

    click("Allow")  # the sample's own script waits for the person's yes
    shot("main-window")
    for feature_name, picture in [("Mounting holes", "hole-panel"), ("Nut pocket", "script-tool")]:
        click(feature_name, button="right")
        click("Edit feature")
        shot(picture)
        w.call("ui_key", key="Escape")
    click("Sketch1", button="right")
    click("Edit Sketch")
    shot("sketch")
    click("Exit Sketch")
    click("Features")
    w.call("ui_key", key="7", modifiers=["ctrl"])
    click("Tools", "Equations…")
    shot("equations")
    click("Close window")
    click("Tools", "Evaluate", "Check for 3D Printing…")
    click("Check")
    shot("print-check")
    click("Close window")
    click("Tools", "Options…")
    shot("options")
    click("Close window")
    click("Versions")
    shot("versions")
    w.close()
    return taken


if __name__ == "__main__":
    os.makedirs(IMAGES, exist_ok=True)
    build_sample()
    print("saved:", ", ".join(take_pictures()))
    shutil.rmtree(WORK, ignore_errors=True)
