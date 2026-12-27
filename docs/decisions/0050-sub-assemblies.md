# 0050: Sub-assemblies

Status: decided by Claude (task 17-0), for the owner's review. Built in tasks 17-1 and 17-2.

## Decision

- A component may point at an assembly document, in its own file or the same project.
- **Rigid (the default):** it moves as one body. Its parts sit where the sub-assembly's own
  file puts them.
- **Flexible** (`"flexible": true`): its components join the parent's problem. A component that
  is fixed inside the sub-assembly is locked to the sub-assembly's body, the others are free
  under the sub-assembly's mates and the parent's.
- A flexible instance keeps its inner poses in the parent's component file
  (`"inner": {"<component id>": pose}`). The sub-assembly's file is not written, and two
  instances of it can stand in different positions.
- An assembly that contains itself, directly or through others, is refused with a message that
  names the chain (as Insert Part does for parts, ADR-0036).
- Mates reach inside through the component path of ADR-0049.
