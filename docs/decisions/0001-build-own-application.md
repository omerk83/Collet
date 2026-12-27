# ADR-0001: Build our own application; do not fork SolidCraft

Status: accepted by the owner, 2026-11-13. Evidence: [research/solidcraft.md](../research/solidcraft.md).

## Context

SolidCraft 0.41.0 is an open-source Rust CAD application (egui + wgpu, MCP interface) on the
solidcore kernel. We built it, ran it, and read it. It passed our hardest acceptance scenario
and all eight kernel benchmark cases. The brief asks whether to (a) fork it, (b) reuse its crates,
or (c) start fresh.

## Options

- **(a) Fork.** Gains 642 commands, assemblies, sheet metal. But: the UI kit, look and theme
  crates are under a separate Brand and Interface Licence that a fork may not ship; upstream lands
  about 130 commits a day in the files we must restructure, so it is a hard fork of 1.5 M lines
  from day one; and its foundations (single kernel, closed feature enum, one JSON per design, no
  versioning, no copyleft dependencies ever, browser build required) are the opposite of four of
  our core requirements.
- **(b) Depend on its application crates.** Not published, no API stability, monorepo path
  dependencies, daily releases.
- **(c) Build our own**, reusing solidcore (Apache-2.0, three-crate seam) as a kernel adapter and
  SolidCraft's ideas with credit.

## Decision

(c), with a narrow (b): our own application; solidcore pinned as an experimental second kernel
adapter; defects found by our conformance suite are reported upstream.

## Consequences

- We are far behind SolidCraft on feature breadth for a long time. Accepted: the brief values
  foundations over breadth.
- We own every foundation decision (naming, file format, versioning, kernels, scripting).
- Standing question, to revisit at each roadmap phase: if SolidCraft gains versioning, scripted
  features and an agent preview flow, re-evaluate contributing there instead.
- If the owner prefers features now over these foundations, the cheapest path is to use SolidCraft and
  contribute a classic-CAD workspace upstream. Not recommended for this brief.

## Pivot checkpoint (added at the owner's request, 2026-11-13)

Development is bounded by one explicit go/no-go review, placed **after milestone M5 and before
any UI work (M6)**. At that point the headless core exists (file format, commands, OCCT adapter,
naming, rebuild, sketch solver) and nothing SolidCraft-specific has been thrown away, because
the UI is where a fork would save the most.

Inputs to the review, all produced by tests rather than opinion:

1. Scenario 1 and the naming corpus pass headless on OCCT (invariants N1–N6 hold).
2. The solidcore adapter has been run through the conformance suite and the corpus, with a
   report of what passes, what fails and how slow it is (ADR-0002).
3. A fresh look at SolidCraft at that date: has it gained versioning, scripted features, an
   agent preview flow, a kernel interface; has the licence of its UI crates changed.
4. Sessions spent so far against the roadmap sizes.

Outcomes: continue; continue but make solidcore the default kernel; or pivot to forking or
contributing to SolidCraft, carrying over our file format, naming and versioning work. The owner
decides.

## Outcome of the checkpoint, 2026-11-13 (the owner)

**Continue on OpenCASCADE.** solidcore stays as the experimental second kernel; the report is
checkpoint.md. Before the application shell: OCCT built on Windows and in
CI, the naming corpus runner, and the N6 ratchet.
