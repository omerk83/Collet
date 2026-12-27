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
