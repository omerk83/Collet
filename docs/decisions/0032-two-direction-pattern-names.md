# ADR-0032: Names in a two-direction pattern

Status: decided by Claude (block 5, task 11-2), for the owner's review. Amends ADR-0028 points 2
and 3.

## Context

ADR-0028 named every copy of a two-direction pattern with two indices, so that the number of
indices was fixed by the pattern's type: `#3,#0` on the first row. The second direction is
not a different pattern type in the interface: SolidWorks lets a person turn Direction 2 on
for an existing pattern, and references to its instances stay. With ADR-0028 as written that
edit would rename every copy of the first row and lose them (against N4).

## Decision

A copy `(i, j)` is named `[Face(seed), Index(i)]` when `j = 0` and
`[Face(seed), Index(i), Index(j)]` when `j > 0`. A copy on the second direction's column is
`#0,#j`. The seed `(0, 0)` keeps its names. The indices still come only from the definition.

## Consequences

- Adding or removing Direction 2 keeps references to the first row `Exact`; references to
  other rows are `Lost` when the direction goes.
- A skip entry `i` means `(i, 0)`; `[i, j]` any instance.
- `ModelingApi::replay` takes `[i, j]`.
