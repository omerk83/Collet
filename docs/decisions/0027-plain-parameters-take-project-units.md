# ADR-0027: A plain parameter takes the project unit where it is used

Status: decided with issue 107, for the owner's review.

## Context

A number typed in a feature field is read in the project's default unit. A parameter is not a
field. `width = 40` is a plain number; `width = 40 mm` is a length. The old `Expr::eval_as`
read every plain number as millimetres or degrees, so the same `width` used as a depth in an
inch project was 40 mm.

## Decision

A parameter keeps the dimension of its expression. The parameter table does not convert it,
so one parameter can be a count in one field and a length in another.

Where the value is used as a length or an angle, a plain number is read in the project's unit
for that field, exactly as a plain number typed in the field is. `Expr::eval_in` does this
and is what the rebuild field reader, sketch equations and sketch tools call, each passing
the project's units. `Expr::eval_as` stays for a caller that has no project: a plain number
is then millimetres or degrees.

A number that already carries a unit is unchanged. `2 in` is 50.8 mm in a millimetre project.

An angle follows the same rule. In a project whose angle unit is radians, a plain `30` used
as an angle is 30 radians, not 30 degrees.

## Consequences

An inch project with `width = 2` and an extrude depth `width` is 50.8 mm deep. A millimetre
project with the same parameter is 2 mm deep. Projects that already use millimetres and
degrees are unchanged, because those are the fallback units.

`grep` of `eval_as` and `eval_in` belongs in the pull request, so the list of callers stays
next to the change.
