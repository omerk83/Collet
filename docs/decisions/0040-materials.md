# 0040: A material is a snapshot stored in the part; the library is our own small table

Status: decided by Claude (task 14-0, format agreed with task 14-2), for the owner's review.

## Context

Mass needs a density per body. A part has to stay self contained: updating the application must
not change the mass of a saved part. Simulation later needs strength data.

## Options

Storage:

- **The record inline** where it is assigned (part, body).
- **A material table in `project.json`**, assignments by id. A second file to merge, and a
  `.colletprt` moved alone must carry it.
- **A name that refers to the built-in library.** The library can then change saved parts.

Source of the library:

- **Our own table** of common materials, a source per entry.
- **A third party database** as a dependency: each needs its licence checked, and most of its
  content is unused.

## Decision

- `part.json` gets an optional `material`: `{"name", "density" (g/cm³), "source"?}`. A body
  entry (`bodies`, ADR-0018) may have its own `material`. Unknown keys are kept, so strength data
  can be added without a format change.
- The built-in library is a table in this repository under the project's licence (ADR-0013),
  with typical values and a `source` text per entry. We do not copy a third party's database or
  material cards. Using one later needs its licence checked first.
- Assigning a library material copies the record. A custom material is a typed name and density.
- A body's mass uses its own material, else the part's, else PLA (1.24). Part totals are summed
  per body. A `mass_below` requirement (ADR-0031) without its own density does the same.
- Appearance: `color` (part), `feature_colors` (by feature id), `face_colors` (by persistent
  face name), `bodies[..].color`. Precedence: face, feature, body, part, default. Face colours
  are an object keyed by name, so that they merge per face.
- Custom properties: `properties`, an ordered list of `{"id", "name", "value", "type"?}`; `type`
  is `text` (when absent), `number`, `yes_no` or `date`. Every list entry has an `id` because
  the merge keys lists by it.
- A part template is an ordinary part file with these set.

## Consequences

- All keys are optional and left out when empty: format stays 1.
- A library correction does not reach saved parts; assigning the material again does.
- Library values are typical values for mass estimates, not design allowables.
