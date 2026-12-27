# 0036: A feature can build from another part

Status: Decided by Claude (Insert Part, task 12-5b).

## Decision

- A feature kind lists the parts it builds from (`FeatureKind::source_parts`). The engine
  builds them first, each up to its own rollback bar, and `ModelingApi::insert_part` gives the
  feature copies of their bodies. The link is live: the source's state is part of the cache
  key, so editing it rebuilds the host.
- Inserted faces are named as copy 1 of the source's faces, under the inserting feature, so
  two inserts do not collide and surviving names survive source edits.
- Parts that insert each other, a deleted source and a source with a failed feature make the
  inserting feature fail with a message saying which.

## Not done

Sketches, planes and parameters of the source part are not brought in, only bodies.
