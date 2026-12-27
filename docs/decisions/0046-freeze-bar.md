# 0046 Freeze bar

Status: accepted (2026-12-24). Block 6, task 14-4.

## Decision

`freeze.set {part, through}` freezes the features down to and including `through`, as
SolidWorks' freeze bar. The part file records `freeze: {through, project, part}`: the last
frozen feature and both parameter tables as they were at that moment.

- No command may change a frozen feature (its definition, place or suppression). The bus
  checks this for every mutation, so scripts and the agent are covered. Renaming is allowed.
- Features above the bar are built with the saved parameter values, so a parameter change
  does not rebuild them.

## Why the values are saved

Keeping the earlier result in the cache alone would be as fast, but the same file would then
build differently before and after reopening. With the values in the file, the geometry is a
function of the document.

## Limits

- The bar saves time only when a parameter changes. An early feature cannot be edited while
  frozen, and editing it after unfreezing rebuilds what follows as before.
- Opening a project still builds frozen features once; their geometry is not stored.
- With configurations, frozen features use the values saved at the freeze, whichever
  configuration is active.
