# Writing a Collet tool

This one file is everything a chat needs to write a new Collet tool. Attach it to a chat
(Claude, or any other model that writes TypeScript) and say what the tool should make. The
chat answers with one `.ts` file. Do not give it anything else to read.

**You are the chat that reads this.** Write one TypeScript file for Collet, following the
rules below exactly. Then tell the person how to try it (the last section). Ask a question
only when the part to make is unclear; otherwise choose sensible defaults and say what you
chose.

## What a tool is

A tool is a **scripted feature**: a new kind of feature that sits in the feature tree like
Extrude or Fillet. It has a panel made from its parameters, it is rebuilt when anything above
it changes, it can be edited, suppressed, reordered and undone, and the Collet agent and any
MCP chat can place it by name. A tool never makes loose geometry: it always makes features
that a person can open and fine-tune afterward.

A tool is one file, `scripts/<id>.ts` in the project folder. It declares its parameters and a
`build` function that calls the modelling API. That API is the same one the built-in features
use.

## The API on one page

This is the whole of it. It is copied from `crates/collet-script/collet.d.ts` by
`cargo xtask guide`, and CI refuses a copy that has gone stale. The only module a script can
import is `"collet"`. Lengths are millimetres and angles radians.

<!-- generated: crates/collet-script/collet.d.ts -->
```ts
// Type definitions of the `collet` module, for editors (VS Code and others). A script can
// import nothing else. Lengths are millimetres, angles radians.

declare module "collet" {
  /** A length input. `default` is an expression such as "10 mm". `min` and `max` are checked at build. */
  export function length(o: { default: string; label?: string; help?: string; optional?: boolean; min?: string; max?: string }): Input;
  /** An angle input, such as "90 deg". */
  export function angle(o: { default: string; label?: string; help?: string; optional?: boolean; min?: string; max?: string }): Input;
  /** One of a few words. */
  export function enumOf<T extends string>(options: readonly T[], o?: { default?: T; label?: string; help?: string; optional?: boolean }): Input;
  export const select: {
    /** Faces. In `build`, `p.name` is a list of face handles. */
    face(o?: { label?: string; help?: string; optional?: boolean }): Input;
    /** Edges; `facesToo` lets a picked face stand for all its edges. */
    edge(o?: { label?: string; help?: string; optional?: boolean; facesToo?: boolean }): Input;
  };

  export interface Input { readonly kind: string }
  export interface Body { readonly kind: "body"; readonly h: number }
  export interface Face { readonly kind: "face"; readonly h: number }
  export interface Edge { readonly kind: "edge"; readonly h: number }
  export interface Plane { readonly origin: [number, number, number]; readonly x: [number, number, number]; readonly normal: [number, number, number] }
  /** A length parameter's value; also converts to its number of millimetres. */
  export interface Length { readonly mm: number }
  export interface Angle { readonly rad: number; readonly deg: number }

  export type Op = "new" | "join" | "cut" | "intersect" | "none";

  export interface Sketch {
    readonly plane: Plane;
    /** Entity ids become names of faces: give an `id` (lower-case letters and digits) where a later feature refers to a side. */
    line(from: [number, number], to: [number, number], o?: { id?: string; construction?: boolean }): string;
    circle(center: [number, number], radius: number, o?: { id?: string; construction?: boolean }): string;
    polyline(points: [number, number][]): string[];
    rect(width: number, height: number, o?: { center?: [number, number] }): string[];
    polygon(o: { sides: number; acrossFlats?: number; circumradius?: number; center?: [number, number]; rotation?: number }): string[];
  }

  export interface Context {
    length(expression: string): number;
    angle(expression: string): number;
    number(expression: string): number;
    bodies(): Body[];
    planeXY(): Plane;
    plane(origin: [number, number, number], x: [number, number, number], normal: [number, number, number]): Plane;
    /** The plane of a planar face; its normal points out of the material. */
    planeOf(face: Face): Plane;
    sketch(plane: Plane): Sketch;
    /** Sweeps the closed regions of `sketch` (outlines inside outlines are holes). `op` "none" leaves the bodies for `boolean`. */
    extrude(sketch: Sketch, o: { depth?: number | Length; direction?: "forward" | "reverse" | "symmetric"; from?: number; to?: number; op?: Op }): Body[];
    /** Turns the closed regions of `sketch` about `axis` (two points in sketch coordinates) by `angle` radians; a full turn if left out. */
    revolve(sketch: Sketch, o: { axis: [[number, number], [number, number]]; angle?: number; op?: Op }): Body[];
    boolean(op: "union" | "subtract" | "intersect", target: Body, tools: Body[]): Body[];
    addBody(body: Body): void;
    fillet(edges: Edge[], radius: number): void;
    chamfer(edges: Edge[], distance: number): void;
    /** Each edge with its own radius. */
    filletEach(items: [Edge, number][]): void;
    /** Each edge with its own size: one distance, two (`distance2` on the edge's second face), or a distance and an angle in radians. */
    chamferEach(items: [Edge, { distance: number; distance2?: number; angle?: number }][]): void;
    /** Tilts `faces` by `angle` radians about where each crosses `neutral`; the part narrows along the plane's normal for a positive angle. */
    draft(faces: Face[], neutral: Plane, angle: number): void;
    /** A note on the feature that does not fail it. */
    warn(message: string): void;
  }

  export function defineFeature<P extends Record<string, Input>>(def: {
    /** Lower-case words joined by dashes. */
    id: string;
    name?: string;
    group?: string;
    description?: string;
    version?: string;
    params?: P;
    build(ctx: Context, p: { [K in keyof P]: any }): void;
  }): unknown;
}
```
<!-- /generated -->

Reading a parameter in `build(ctx, p)`:

| Declared as | `p.name` is | Use |
|---|---|---|
| `length({...})` | a `Length` | `p.name.mm` is a number in millimetres; in `depth:` it can be passed as is |
| `angle({...})` | an `Angle` | `p.name.rad`, `p.name.deg` |
| `enumOf([...])` | one of the words | compare with `===` |
| `select.face()` / `select.edge()` | a list of handles | `const [face] = p.name;` (a list may be empty when `optional: true`) |

## The rules

1. **Geometry is named, never counted.** Refer to faces and edges through a `select.face()` or
   `select.edge()` parameter (the person picks them; the agent passes names). Never use an
   index, never "the first face", never the nearest one. Give a sketch entity an `id` where a
   later feature may need its side by name.
2. **Nothing but the modelling API.** No files, network, processes, timers, `Date`,
   `Math.random`, `eval`, `Function`, `require`, `fetch`, `import()` or `async`. They do not
   exist, and a script that uses them fails. A tool must give the same result every time for
   the same parameters.
3. **Parameters carry units and limits.** Every dimension is a `length()` or `angle()` with a
   default such as `"6 mm"` and a `min` (and `max` where one is sensible), and a `label` a
   person understands. Never a bare number, never a hidden constant that a person would want
   to change. A value outside its limits fails that feature with a message, not the part.
4. **The panel is the declaration.** There is no second place to describe inputs. Add `help`
   where a label alone is not enough.
5. **Use `op: "cut"` or `"join"` on `extrude`** to change the body that is there, as the
   examples do. `op: "none"` makes a body that you then combine with `ctx.boolean(...)`.
6. **One script, one feature.** Call `defineFeature` once, as the default export. The `id` is
   lower-case words joined by dashes and never changes once a project uses it.
7. **A failure is a message.** `throw new Error("the hole is wider than the plate")` fails only
   this feature and shows that text on it. Use `ctx.warn(...)` for something that should be
   said but does not fail the feature.
8. The script runs under limits (memory, stack, a step count and a cap on API calls). Do not
   loop over thousands of items; make a few bodies and combine them.

## Worked example 1: a counterbore

A hole with a wider counterbore, cut into a face the person picks. Reading it: the face
parameter gives a plane (`planeOf`), the normal of that plane points out of the material, so
`direction: "reverse"` cuts into it. Two sketches, two cuts.

<!-- generated: docs/tool-examples/counterbore.ts -->
```ts
import { defineFeature, length, select } from "collet";

export default defineFeature({
  id: "counterbore",
  name: "Counterbore",
  group: "Holes",
  description: "A hole with a wider counterbore, cut into a planar face",
  params: {
    face: select.face({ label: "Face" }),
    hole: length({ default: "6 mm", min: "0.5 mm", label: "Hole diameter" }),
    bore: length({ default: "10 mm", label: "Counterbore diameter" }),
    boreDepth: length({ default: "4 mm", label: "Counterbore depth" }),
    depth: length({ default: "20 mm", label: "Hole depth" }),
  },
  build(ctx, p) {
    // A face handle names the face; its plane normal points out of the material, so "reverse"
    // cuts into it.
    const [face] = p.face;
    const plane = ctx.planeOf(face);

    const bore = ctx.sketch(plane);
    bore.circle([0, 0], p.bore.mm / 2, { id: "bore" });
    ctx.extrude(bore, { depth: p.boreDepth, direction: "reverse", op: "cut" });

    const hole = ctx.sketch(plane);
    hole.circle([0, 0], p.hole.mm / 2, { id: "hole" });
    ctx.extrude(hole, { depth: p.depth, direction: "reverse", op: "cut" });
  },
});
```
<!-- /generated -->

## Worked example 2: a hex nut pocket

A hexagonal pocket for a nut. `polygon` is sized by the width across flats; the clearance is
added to it, because a printed pocket needs room. The turn is an angle parameter so the hexagon
can be lined up with the part.

<!-- generated: docs/tool-examples/hex-nut-pocket.ts -->
```ts
import { defineFeature, length, angle, select } from "collet";

export default defineFeature({
  id: "hex-nut-pocket",
  name: "Hex nut pocket",
  group: "Holes",
  description: "A hexagonal pocket that holds a nut, cut into a planar face",
  params: {
    face: select.face({ label: "Face" }),
    acrossFlats: length({ default: "13 mm", min: "2 mm", label: "Nut width across flats" }),
    clearance: length({ default: "0.4 mm", min: "0 mm", label: "Clearance (added to the width)" }),
    depth: length({ default: "6.5 mm", min: "0.5 mm", label: "Pocket depth" }),
    rotation: angle({ default: "0 deg", label: "Turn of the hexagon" }),
  },
  build(ctx, p) {
    const [face] = p.face;
    const sk = ctx.sketch(ctx.planeOf(face));
    sk.polygon({
      sides: 6,
      acrossFlats: p.acrossFlats.mm + p.clearance.mm,
      rotation: p.rotation.rad,
    });
    ctx.extrude(sk, { depth: p.depth, direction: "reverse", op: "cut" });
  },
});
```
<!-- /generated -->

Both examples are run by the repository's tests on the real kernel and checked against closed
forms (a block with a counterbore, a block with a hexagonal pocket), so they work as written.

## Usual mistakes

- A bare number for a dimension (`depth: 10`). Declare a `length()` and read `p.depth.mm`.
- Using `p.face` as a single face. It is a list: `const [face] = p.face;`.
- Cutting the wrong way. `planeOf(face)` has its normal pointing **out** of the material, so a
  pocket is `direction: "reverse"`.
- Passing `[x, y]` in the wrong unit. Sketch coordinates and radii are millimetres, not
  metres, not a parameter object: use `p.name.mm`.
- Giving an entity id with capitals, dashes or underscores. Ids are lower-case letters and
  digits, `"bore"`, `"side1"`.
- Radius where a diameter is meant. `circle(center, radius)` takes the **radius**.
- `async build` or any `await`. The build is refused.
- Importing anything but `"collet"`, or using time, randomness, files or the network.
- Two `defineFeature` calls in one file.
- A tool id with capitals or spaces (`"Hex Nut"`). Use `"hex-nut-pocket"`.
- Declaring a face parameter but never using it, so the feature ignores what was picked.
- A hidden constant in `build` that the person will want to change. Make it a parameter.

## Testing it against a number

Do not trust a picture; check a number. Pick a case with a closed form (a block with a
counterbore: block volume minus the two cylinders; a block with a hexagonal pocket: block
volume minus `√3/2 · w² · depth`), then:

1. Put the script in the project (below). With the window open, or with `collet-mcp` running
   on the project (see `docs/mcp.md`), ask the chat that has the Collet tools to make a
   20 mm thick block, place your tool on its top face with `feature_create` (its type is the
   script's `id`; `feature_schema` shows the inputs), and call `rebuild`.
2. Every feature must say `built`. Read the volume of the body from `rebuild` or
   `mass_properties` and compare it with the closed form to within 1e-6 mm³.
3. Change a parameter (`feature_edit`) and compare again. Then undo, and rebuild, and expect
   the first number back.
4. A failed feature shows the script's own file and line. Fix that line, save the file, and
   the feature reloads.

## Installing it in a project

Save the file as `scripts/<id>.ts` inside the project folder (the folder with
`project.json`), using the tool's `id` as the file name. Collet loads every script there when
the project opens and again when a file is saved, so edit it in VS Code or any editor next to
the window. The tool then appears as a feature type with its own panel and ribbon button. A
script with an error stays in the list and shows its error (file and line) on the feature
instead of failing the project.

To share a tool, copy the file into another project's `scripts/` folder; nothing else is
needed.
