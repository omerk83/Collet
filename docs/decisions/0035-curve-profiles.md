# 0035: Ellipses and splines in profiles

Status: Decided by Claude (task 12-1b).

## Decision

- Profiles take full ellipses and splines. They are not split where other curves cross them:
  they may meet other curves only end to end, and a crossing or a resting end is refused by
  name (`collet-sketch/src/freeform.rs`). Lines, arcs and circles are still split as before.
- The kernel profile has `Curve2::Ellipse` and `Curve2::Spline` (cubic Bezier spans). On
  OpenCASCADE a spline is one B-spline edge with chord-length knots, so it is one face, named
  after its sketch entity.
- A body with a free-form face has its volume and centre integrated to a tolerance
  (`BRepGProp::VolumePropertiesGK`): the fixed rule was 1e-4 off across spline joints.
- solidcore refuses both curves.

## Why

Splitting free-form curves in the planar arrangement needs curve-curve intersection for every
pair of kinds. SolidWorks users draw closed contours for extrudes, which this covers; crossing
contours can be added later.

## Not done

Elliptical arcs, splines in sweep paths, thin walls, rib and offset, crossing contours.
