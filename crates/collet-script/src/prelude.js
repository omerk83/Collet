// The one host module, `collet`. Everything a script can reach is made here. Evaluated first in a
// fresh context, before any user code; the host's two functions are taken from the global object
// and removed from it.
const host = globalThis.__host;
const hostMath = globalThis.__math;
delete globalThis.__host;
delete globalThis.__math;

const call = (op, args) => JSON.parse(host(op, JSON.stringify(args === undefined ? null : args)));

// ---- Determinism: no time, no randomness, no locale, transcendental maths from libm --------
delete Math.random;
for (const n of ["queueMicrotask", "Atomics", "SharedArrayBuffer"]) delete globalThis[n];
for (const name of ["sin", "cos", "tan", "asin", "acos", "atan", "atan2", "exp", "expm1", "log",
  "log2", "log10", "log1p", "pow", "sinh", "cosh", "tanh", "asinh", "acosh", "atanh", "cbrt",
  "hypot"]) {
  Object.defineProperty(Math, name, {
    value: function (a, b) { return hostMath(name, +a, +b); },
    writable: false, configurable: false, enumerable: false,
  });
}
for (const [owner, names] of [
  [Object.prototype, ["toLocaleString"]], [Number.prototype, ["toLocaleString"]],
  [Array.prototype, ["toLocaleString"]], [String.prototype, ["localeCompare", "toLocaleLowerCase",
    "toLocaleUpperCase"]],
]) for (const n of names) delete owner[n];

// ---- No dynamic code ------------------------------------------------------------------------
{
  const refuse = function () { throw new Error("dynamic code is not available in a script"); };
  delete globalThis.eval;
  const GeneratorFunction = Object.getPrototypeOf(function* () {}).constructor;
  const AsyncFunction = Object.getPrototypeOf(async function () {}).constructor;
  for (const F of [Function, GeneratorFunction, AsyncFunction]) {
    Object.defineProperty(F.prototype, "constructor", { value: refuse, configurable: false, writable: false });
  }
  Object.defineProperty(globalThis, "Function", { value: refuse, configurable: false, writable: false });
}

// ---- Declaring a feature --------------------------------------------------------------------
const NUMBER = /^[A-Za-z_][A-Za-z0-9_]*$/;
const text = (v, what) => {
  if (typeof v !== "string") throw new TypeError(what + ": expected text");
  return v;
};
const quantity = (kind) => (o = {}) => {
  const d = { kind, default: o.default === undefined ? "" : String(o.default) };
  if (d.default === "") throw new TypeError(kind + "(): a default is required, such as \"10 mm\"");
  return Object.freeze(Object.assign(d, {
    label: o.label === undefined ? "" : text(o.label, "label"),
    help: o.help === undefined ? "" : text(o.help, "help"),
    optional: !!o.optional,
    min: o.min === undefined ? null : String(o.min),
    max: o.max === undefined ? null : String(o.max),
  }));
};
const length = quantity("length");
const angle = quantity("angle");
const enumOf = (options, o = {}) => {
  if (!Array.isArray(options) || options.length === 0 || !options.every((x) => typeof x === "string")) {
    throw new TypeError("enumOf(): expected a non-empty list of words");
  }
  const d = o.default === undefined ? options[0] : o.default;
  if (!options.includes(d)) throw new TypeError("enumOf(): the default is not one of the options");
  return Object.freeze({
    kind: "choice", options: Object.freeze([...options]), default: d,
    label: o.label === undefined ? "" : text(o.label, "label"),
    help: o.help === undefined ? "" : text(o.help, "help"), optional: !!o.optional,
  });
};
const selector = (entity) => (o = {}) => Object.freeze({
  kind: "select", entity, facesToo: !!o.facesToo,
  label: o.label === undefined ? "" : text(o.label, "label"),
  help: o.help === undefined ? "" : text(o.help, "help"), optional: !!o.optional,
});
const select = Object.freeze({ face: selector("face"), edge: selector("edge") });

let registered = null;

function defineFeature(def) {
  if (registered !== null) throw new Error("defineFeature was called twice; a script defines one feature");
  if (def === null || typeof def !== "object") throw new TypeError("defineFeature(): expected an object");
  if (typeof def.id !== "string" || !/^[a-z][a-z0-9-]{0,63}$/.test(def.id)) {
    throw new TypeError("defineFeature(): `id` must be lower-case words joined by dashes, such as \"counterbore\"");
  }
  if (typeof def.build !== "function") throw new TypeError("defineFeature(): `build` must be a function");
  const params = def.params === undefined ? {} : def.params;
  if (params === null || typeof params !== "object") throw new TypeError("defineFeature(): `params` must be an object");
  for (const [key, p] of Object.entries(params)) {
    if (!NUMBER.test(key)) throw new TypeError("params." + key + ": a name must be a word (letters, digits, _)");
    if (p === null || typeof p !== "object" || typeof p.kind !== "string") {
      throw new TypeError("params." + key + ": use length(), angle(), enumOf() or select.face()");
    }
  }
  registered = def;
  return def;
}

// ---- What a build sees ----------------------------------------------------------------------
const handle = (kind, h) => Object.freeze({ kind, h });
const unwrap = (x, kind, what) => {
  if (x === null || typeof x !== "object" || x.kind !== kind || !Number.isInteger(x.h)) {
    throw new TypeError(what + ": expected a " + kind);
  }
  return x.h;
};
const unwrapAll = (list, kind, what) => {
  if (!Array.isArray(list)) throw new TypeError(what + ": expected a list of " + kind + "s");
  return list.map((x) => unwrap(x, kind, what));
};
const point = (p, what) => {
  if (!Array.isArray(p) || p.length !== 2 || !p.every((v) => typeof v === "number" && isFinite(v))) {
    throw new TypeError(what + ": expected [x, y] in millimetres");
  }
  return [p[0], p[1]];
};
const finite = (v, what) => {
  if (typeof v !== "number" || !isFinite(v)) throw new TypeError(what + ": expected a finite number");
  return v;
};

class Sketch {
  #plane; #entities = []; #next = 1;
  constructor(plane) { this.#plane = plane; Object.freeze(this); }
  get plane() { return this.#plane; }
  get entities() { return this.#entities; }
  #id(o) {
    if (o !== undefined && o.id !== undefined) {
      if (typeof o.id !== "string" || !/^[a-z0-9]{1,30}$/.test(o.id)) {
        throw new TypeError("id: lower-case letters and digits only");
      }
      return "e_" + o.id;
    }
    return "e_s" + this.#next++;
  }
  line(from, to, o) {
    const id = this.#id(o);
    this.#entities.push({ id, geom: "line", from: point(from, "line.from"), to: point(to, "line.to"), construction: !!(o && o.construction) });
    return id;
  }
  circle(center, radius, o) {
    const id = this.#id(o);
    if (!(finite(radius, "circle.radius") > 0)) throw new RangeError("circle.radius: must be more than zero");
    this.#entities.push({ id, geom: "circle", center: point(center, "circle.center"), radius, construction: !!(o && o.construction) });
    return id;
  }
  // A closed outline from corner points, in order. Each side is an entity; returns their ids.
  polyline(points) {
    if (!Array.isArray(points) || points.length < 3) throw new TypeError("polyline: at least three points");
    return points.map((p, i) => this.line(p, points[(i + 1) % points.length]));
  }
  rect(width, height, o = {}) {
    const [cx, cy] = o.center === undefined ? [0, 0] : point(o.center, "rect.center");
    const w = finite(width, "rect.width") / 2, h = finite(height, "rect.height") / 2;
    return this.polyline([[cx - w, cy - h], [cx + w, cy - h], [cx + w, cy + h], [cx - w, cy + h]]);
  }
  // A regular polygon with `sides`; size by `acrossFlats` or `circumradius`.
  polygon(o) {
    const n = o.sides;
    if (!Number.isInteger(n) || n < 3 || n > 64) throw new RangeError("polygon.sides: a whole number from 3 to 64");
    const apothemOver = Math.cos(Math.PI / n);
    const r = o.circumradius !== undefined ? finite(o.circumradius, "polygon.circumradius")
      : finite(o.acrossFlats, "polygon.acrossFlats") / 2 / apothemOver;
    const [cx, cy] = o.center === undefined ? [0, 0] : point(o.center, "polygon.center");
    const turn = o.rotation === undefined ? 0 : finite(o.rotation, "polygon.rotation");
    const pts = [];
    for (let k = 0; k < n; k++) {
      const a = turn + (2 * Math.PI * k) / n;
      pts.push([cx + r * Math.cos(a), cy + r * Math.sin(a)]);
    }
    return this.polyline(pts);
  }
}

const sketchData = (sk) => {
  if (!(sk instanceof Sketch)) throw new TypeError("expected a sketch from ctx.sketch()");
  return { plane: sk.plane, entities: sk.entities };
};

const OPS = ["new", "join", "cut", "intersect", "none"];

function makeContext() {
  const ctx = {
    length: (e) => call("length", text(e, "length")),
    angle: (e) => call("angle", text(e, "angle")),
    number: (e) => call("number", text(e, "number")),
    bodies: () => call("bodies").map((h) => handle("body", h)),
    planeXY: () => Object.freeze(call("plane_xy")),
    plane: (origin, x, normal) => Object.freeze(call("plane", { origin, x, normal })),
    planeOf: (face) => Object.freeze(call("plane_of", unwrap(face, "face", "planeOf"))),
    sketch: (plane) => new Sketch(plane),
    extrude(sk, o = {}) {
      const op = o.op === undefined ? "new" : o.op;
      if (!OPS.includes(op)) throw new RangeError("extrude.op: one of " + OPS.join(", "));
      let from = 0, to;
      if (o.depth !== undefined) {
        to = finite(+o.depth, "extrude.depth");
        const dir = o.direction === undefined ? "forward" : o.direction;
        if (dir === "reverse") [from, to] = [-to, 0];
        else if (dir === "symmetric") [from, to] = [-to / 2, to / 2];
        else if (dir !== "forward") throw new RangeError("extrude.direction: forward, reverse or symmetric");
      } else { from = finite(+o.from, "extrude.from"); to = finite(+o.to, "extrude.to"); }
      return call("extrude", { sketch: sketchData(sk), from, to, op }).map((h) => handle("body", h));
    },
    revolve(sk, o = {}) {
      const op = o.op === undefined ? "new" : o.op;
      if (!OPS.includes(op)) throw new RangeError("revolve.op: one of " + OPS.join(", "));
      if (!Array.isArray(o.axis) || o.axis.length !== 2) throw new TypeError("revolve.axis: two points [[x, y], [x, y]]");
      const axis = o.axis.map((q) => point(q, "revolve.axis"));
      const turn = o.angle === undefined ? 2 * Math.PI : finite(+o.angle, "revolve.angle");
      if (!(turn > 0)) throw new RangeError("revolve.angle: must be more than zero");
      return call("revolve", { sketch: sketchData(sk), axis, from: 0, to: turn, op }).map((h) => handle("body", h));
    },
    boolean: (op, target, tools) => call("boolean", {
      op, target: unwrap(target, "body", "boolean.target"), tools: unwrapAll(tools, "body", "boolean.tools"),
    }).map((h) => handle("body", h)),
    addBody: (b) => { call("add_body", unwrap(b, "body", "addBody")); },
    fillet: (edges, radius) => { call("fillet", { items: unwrapAll(edges, "edge", "fillet.edges"), size: finite(+radius, "fillet.radius") }); },
    chamfer: (edges, distance) => { call("chamfer", { items: unwrapAll(edges, "edge", "chamfer.edges"), size: finite(+distance, "chamfer.distance") }); },
    filletEach: (pairs) => {
      if (!Array.isArray(pairs)) throw new TypeError("filletEach: expected a list of [edge, radius]");
      call("fillet_each", { items: pairs.map((x) => ({
        item: unwrap(Array.isArray(x) ? x[0] : null, "edge", "filletEach"),
        radius: finite(+x[1], "filletEach.radius"),
      })) });
    },
    chamferEach: (pairs) => {
      if (!Array.isArray(pairs)) throw new TypeError("chamferEach: expected a list of [edge, size]");
      call("chamfer_each", { items: pairs.map((x) => {
        const s = Array.isArray(x) && x[1] !== null && typeof x[1] === "object" ? x[1] : {};
        return {
          item: unwrap(Array.isArray(x) ? x[0] : null, "edge", "chamferEach"),
          distance: finite(+s.distance, "chamferEach.distance"),
          distance2: s.distance2 === undefined ? null : finite(+s.distance2, "chamferEach.distance2"),
          angle: s.angle === undefined ? null : finite(+s.angle, "chamferEach.angle"),
        };
      }) });
    },
    draft: (faces, neutral, angle) => {
      call("draft", { items: unwrapAll(faces, "face", "draft.faces"), plane: neutral, angle: finite(+angle, "draft.angle") });
    },
    warn: (message) => { call("warn", String(message)); },
  };
  return Object.freeze(ctx);
}

// What the host reads and runs. Kept off the module's exports so a script cannot import them.
globalThis.__describe = () => {
  if (registered === null) throw new Error("the script does not call defineFeature()");
  const d = registered;
  return JSON.stringify({
    id: d.id, name: d.name === undefined ? d.id : String(d.name),
    group: d.group === undefined ? "" : String(d.group),
    description: d.description === undefined ? "" : String(d.description),
    version: d.version === undefined ? "1" : String(d.version),
    params: Object.entries(d.params === undefined ? {} : d.params).map(([key, p]) => ({ key, ...p })),
  });
};
globalThis.__run = (paramsJson) => {
  const raw = JSON.parse(paramsJson);
  const p = {};
  for (const [key, v] of Object.entries(raw)) {
    if (v !== null && typeof v === "object" && "mm" in v) {
      const q = { mm: v.mm, valueOf() { return this.mm; } };
      p[key] = Object.freeze(q);
    } else if (v !== null && typeof v === "object" && "rad" in v) {
      p[key] = Object.freeze({ rad: v.rad, deg: v.rad * 180 / Math.PI, valueOf() { return this.rad; } });
    } else if (v !== null && typeof v === "object" && "items" in v) {
      p[key] = Object.freeze(v.items.map((i) => handle(v.entity, i)));
    } else p[key] = v;
  }
  const made = registered.build(makeContext(), Object.freeze(p));
  // Promise jobs are never run after `build` returns, so work behind an `await` would be lost
  // without a word.
  if (made !== null && (typeof made === "object" || typeof made === "function") && typeof made.then === "function") {
    throw new Error("build() returned a promise: a build must finish before it returns (no async, no await)");
  }
  return "null";
};

export { defineFeature, length, angle, enumOf, select };
for (const f of [defineFeature, length, angle, enumOf, select.face, select.edge]) Object.freeze(f);

// ---- Nothing in the built-ins can be changed from here on -----------------------------------
for (const o of [Object, Array, String, Number, Boolean, Symbol, Function, Map, Set, WeakMap, WeakSet,
  Promise, RegExp, JSON, Math, Reflect, ArrayBuffer, DataView, Proxy]) {
  if (o === undefined) continue;
  if (o.prototype) Object.freeze(o.prototype);
  Object.freeze(o);
}
Object.freeze(Sketch.prototype); Object.freeze(Sketch);
Object.freeze(Object.getPrototypeOf(function () {}));
