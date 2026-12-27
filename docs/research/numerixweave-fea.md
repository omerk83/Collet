# NumerixWeave (FEA candidate), evaluated 2026-12-13

Status: **on the research list; revisit when simulation planning starts** (the owner, 2026-12-13).
No integration work now.

## What it is
- Python packages for solid mechanics from the CEµM² lab, Technion (github.com/NumerixWeave).
  First public beta 2026.12; six repos, no stars or issues yet.
- Runs on NW Engine, a Taichi fork (Apache-2.0), on CPU or NVIDIA GPU.
- Solvers: tifem (FEM: HEX8/HEX20/Tet4/Tet10; elasticity, plasticity, heat, dynamics; beta),
  tifft (FFT micromechanics; beta), tipf (phase field; alpha).
- `nw-capabilities` (alpha): local HTTP capability service (`serve`, `probe --json`).

## Licences
- Core packages LGPL-3.0-only; engine Apache-2.0; Microgen and Studio MIT; Blender add-on GPL-3.
- Fits our rules only as a separate process or plugin (ADR-0010), never linked.
  If adopted, list it in THIRD_PARTY_LICENSES.md as an optional external tool.

## Checked in the sandbox (Linux x86_64, Python 3.12)
- `pip install nw-tifem nw-engine` works; engine starts on CPU; capability probe lists the
  tifem provider as available. No full solve was run. The HTTP service needs fastapi and uvicorn.

## Blockers today
- No Windows wheel (Linux x86_64/aarch64, macOS arm64 CPU only; CPython 3.12 only).
- No STEP or B-rep input; meshes come from Gmsh or Abaqus `.inp`, output is VTK.
  Collet would build STEP (OCCT) to Gmsh (separate process) to NW.
- Contact is not mentioned. 0.x API may change between minor releases.

## Check again at simulation planning
1. Windows build available?
2. Contact support?
3. Capability service schema (docs/capabilities/studio-setup.md in the repo; not read).
4. Compare with CalculiX (GPL, external process only; has contact) and scikit-fem/FEniCS.
