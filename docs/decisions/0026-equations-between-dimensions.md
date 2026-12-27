# ADR-0026: A dimension has a name, and an expression may use another dimension

Status: decided by Claude (R8-12), for the owner's review. The number is the next free one after
R8-11's likely 0025; the reviewer renumbers if another task took it.

## Context

the owner's round 6 note 19: keep two dimensions in proportion (`D2 = D1 * 2`), as SolidWorks
equations do. A dimension's value was an expression that could name a parameter and nothing
else.

## Decision

**Names.** A driving or driven dimension of a sketch may carry `"name": "D3"` in the sketch
definition (letters, digits and `_`, not a unit or function name, unique in the sketch). A
dimension without one is called `D<position>`, counting from 1, so files written before this
change keep their bytes and keep working. The first edit of a sketch through a command stores
every missing name, so deleting `D1` never turns `D2` into `D1`; a new dimension takes the first
free `D<n>`. `sketch.set_dimension` takes `name` and rewrites the expressions that used the old
one. No format bump: the key is optional and unknown to older readers only as a kept key.

**Expressions.** `D1` is a dimension of the same sketch; `D1@Sketch1` one of an earlier sketch
of the same part, where `Sketch1` is the feature's name in the tree. A name that is not an
identifier is quoted, as SolidWorks does: `"D1@Base plate"`. Inside its own sketch a dimension
hides a parameter of the same name. A feature after a sketch can use `D1@Sketch1` in any value
field (depth, radius, ...). Only driving dimensions can be used: a driven one is a measurement.

**Evaluation.** A dimension's value is what its expression evaluates to, so values are known
before any sketch is solved. The part is evaluated in tree order (`collet-doc::equations`);
inside one sketch the dimensions may refer to each other in any order, and a circle is an error
on the dimensions in it ("circle: D1 -> D2 -> D1"). A plain number is a length in the project's
unit (an angle for an angle dimension), so `D1 + 5 mm` works when `D1` is typed as `10`. The
rebuild engine gives each feature its own scope (parameters, earlier sketches, and its own
dimensions) and its cache re-reads the values a feature used, so a changed `D1` rebuilds exactly
the features that use it.

**Renames.** `feature.rename` on a sketch rewrites `…@OldName` in every feature of the part;
`sketch.set_dimension` with `name` rewrites `Old` (same sketch) and `Old@Sketch` (everywhere).
Only strings that parse as expressions are touched, and only the name is replaced: the rest of
the text stays as typed. Two sketches with one name make `D1@Name` ambiguous for later
features, which says so.

**Window.** Hovering a dimension shows its name (and its expression if it uses another
dimension). While a value is typed, a click on another dimension puts its name into the text.
The left pane has a Name field for a selected dimension. The Parameters panel lists the linked
dimensions under "Equations in <part>". `model.tree` carries the same list.

## Consequences

- Parameters cannot use dimensions (they are evaluated first and have no tree position); a
  global variable that follows a sketch is a parameter that the dimension uses, not the reverse.
- A part's dimension names are part of its public face: renaming one rewrites expressions in
  the same part only. Other parts and the agent's saved text are not rewritten.
- Deleting a dimension that others use leaves them with "unknown name" until fixed, like a
  deleted parameter would, except that nothing refuses the deletion.
