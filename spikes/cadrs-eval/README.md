# cadrs evaluation spike

Two test files written against cadrs (github.com/rvdende/cadrs) at commit `904942fb`
(v0.2.7 + 15 commits, 2026-11-13). To reproduce: clone cadrs, copy `eval_scenario1.rs` to
`crates/cadrs_core/tests/` and `eval_bench.rs` to `crates/cadrs_kernel/tests/`, then

    RUSTFLAGS="-Zshare-generics=y" cargo test -r -p cadrs_core --test eval_scenario1 -- --nocapture
    RUSTFLAGS="-Zshare-generics=y" cargo test -r -p cadrs_kernel --test eval_bench -- --nocapture

(`RUSTFLAGS` overrides the repository's `mold` linker setting, which is not installed here.)
Results are in `docs/research/cadrs.md`.
