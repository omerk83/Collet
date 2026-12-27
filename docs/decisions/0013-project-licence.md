# ADR-0013: Project licence

Status: **accepted. The owner chose Apache-2.0 on 2026-11-13.**

## Context

The licence is close to irreversible once outside contributors exist. Criteria from the brief:
adoption, contributions, protection against closed forks, compatibility with the kernel and
dependencies.

Dependency facts (checked 2026-11-13, see `THIRD_PARTY_LICENSES.md`): OCCT is LGPL-2.1 with an
exception (dynamic linking keeps the app under its own licence); libgit2 is GPL-2.0 with a
linking exception; everything else planned is MIT, Apache-2.0 or both; solidcore is Apache-2.0.

## Options

| Licence | Adoption and contributions | Closed forks | Compatibility | Notes |
|---|---|---|---|---|
| **Apache-2.0** | Highest. Companies can use, embed and contribute without legal review; matches the Rust ecosystem and solidcore | Allowed. Someone can ship a closed product on our code | Works with everything planned. Excludes AGPL kernels such as popkern | Patent grant; a trademark policy protects the name |
| MIT | As Apache | Allowed | As Apache | No patent grant. No reason to prefer it |
| MPL-2.0 | Good | Changes to our files must be published; new files may stay closed | Works | Weak, file-level protection; unusual for Rust applications |
| **GPL-3.0-or-later** | Lower with companies; fine with hobbyists and the FreeCAD community | Distributed forks must be open | Works (Apache-2.0 and LGPL code can be combined into GPL-3.0). Would also allow linking SolveSpace and CGAL | Plugins stay free of it because they are separate processes; scripts are user data |
| AGPL-3.0 | Lowest | Also covers hosted use | Works, allows popkern | Hosted use is irrelevant for a desktop app |

## Recommendation

**Apache-2.0**, plus a short trademark policy for the project name and a Developer Certificate
of Origin (sign-off) instead of a contributor licence agreement.

Reasoning: the project's value will come from being the place where kernels, scripts, plugins
and agents meet. That depends on the widest possible adoption and on being able to exchange code
with the Apache/MIT Rust CAD ecosystem (solidcore, SolidCraft, truck, Manifold) in both
directions. A GPL project could take their code but not give any back. The realistic risk of a
closed fork is a company wrapping the app with proprietary solvers; under our plugin design they
could do that under GPL too, because plugins are separate processes.

Choose **GPL-3.0-or-later** instead if keeping every distributed derivative open matters more to
you than adoption by companies. It is a legitimate choice (FreeCAD, Blender, OrcaSlicer's family
all thrive under copyleft), and it must be made now: relicensing later needs every contributor's
consent.

## Consequences of Apache-2.0

- OCCT stays dynamically linked, always.
- No GPL or AGPL code is ever linked into the application (SolveSpace, CGAL, popkern excluded).
- `cargo deny` in CI enforces an allow-list of licences.
