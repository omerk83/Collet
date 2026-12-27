# Third-party licences

Status: 2026-12-25. This is the inventory of what the workspace uses and what the architecture
plans to use. Each row gives the licence as checked on the date it was added (crates.io metadata
for Rust crates, the upstream repository for the others). Update this file in the same commit
that adds, removes or upgrades a dependency. `cargo xtask check` fails on a dependency whose
licence is not on the allow-list in `xtask/src/licenses.rs`. OCCT is built apart from the
workspace, and solidcore is built only on request.

OpenCASCADE's source for the version shipped is at
https://github.com/Open-Cascade-SAS/OCCT (tag `V8_0_1`).

In a package, the licence texts are in `licenses/`: OpenCASCADE's, and under `licenses/rust` those
of every crate linked into the programs (`cargo xtask licenses`, run by `build-local.ps1`). The
package also carries the Microsoft Visual C++ runtime DLLs from Visual Studio's redistributable
folder, under Microsoft's redistribution terms for Visual Studio.

## Runtime, build and test dependencies

| Component | Version checked | Licence | How it is used | Obligations |
|---|---|---|---|---|
| Open CASCADE Technology (OCCT) | 8.0.1 | LGPL-2.1 with the Open CASCADE exception | Geometry kernel, **dynamically linked** | Ship the licence text; keep the libraries replaceable by the user; publish changes to OCCT itself if we make any |
| libgit2 (through `git2` / `libgit2-sys`) | git2 0.21.0, libgit2-sys 0.18.8 (libgit2 1.9.7, vendored C source built by `cc`; no OpenSSL, no libssh2: `default-features = false`) | Library: GPL-2.0 **with a linking exception** (checked in `libgit2/COPYING` of the crate, R6-0 and R6-4: unlimited permission to link the compiled library into other programs and distribute the combination); bundled parts: zlib, PCRE2 (BSD), SHA1 collision detection (MIT), wildmatch (BSD), ntlmclient (MIT) and others, all permissive; Rust bindings: MIT OR Apache-2.0; `libz-sys` (zlib, MIT OR Apache-2.0) | Version history inside the part file (`collet-vcs`, ADR-0021) | Ship the libgit2 `COPYING` text with the application; no network features until a sync feature needs them (then OpenSSL or the platform's TLS must be listed here) |
| QuickJS-ng (through `rquickjs` 0.14.0, with `rquickjs-core` and `rquickjs-sys`, features `std` and `loader` only) | rquickjs 0.14.0 (checked 2026-11-16) | rquickjs: MIT; QuickJS-ng: MIT (licence file in the `rquickjs-sys` crate) | Script engine, compiled to WebAssembly in `crates/collet-script/guest.wasm` with `serde_json` and `libm`, which is inside the programs (ADR-0065) | Notice |
| wasi-libc (with dlmalloc, parts of musl and cloudlibc), linked into `guest.wasm` | wasi-sdk 27.0 (checked 2026-12-25) | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT; parts BSD-2-Clause, MIT, CC0 | The C library of the script engine's module | Notice (texts in `crates/collet-script/licenses/wasi-libc`) |
| wasmtime (with Cranelift and their tree; features `cranelift`, `parallel-compilation`, `runtime`, `std` only) | 48.0.12, long-term support line (checked 2026-12-25 on crates.io) | Apache-2.0 WITH LLVM-exception | Runs the script engine's module (`collet-script`) | Notice; follow its security releases |
| egui, eframe (with egui-wgpu, egui-winit, winit, accesskit and their trees), egui_kittest | 0.37.0 | MIT OR Apache-2.0; the tree is MIT, Apache-2.0, Zlib, ISC, BSD, 0BSD, Unlicense or Unicode-3.0 licensed (`cargo tree -p collet-app -f "{p} {l}"`); `self_cell` is Apache-2.0 OR GPL-2.0-only and is used under Apache-2.0 | UI (`collet-ui`), UI tests | Notice |
| epaint_default_fonts (Ubuntu Light, Hack, Noto Emoji, emoji-icon-font) | 0.37.0 | Fonts: Ubuntu font licence 1.0, MIT, OFL-1.1 | The interface's default fonts, embedded in the binary | Ship the font licences |
| colored (unmodified; source at https://crates.io/crates/colored and https://github.com/colored-rs/colored), through egui_kittest and dify | 2.2.0 | MPL-2.0 | Linked into `collet-pilot.exe` only | Ship the licence text and say where the source is; publish changes to its files if we make any |
| winresource (build dependency of `collet-app`, Windows hosts only; uses the Windows SDK resource compiler) | 0.1.34 (checked 2026-12-15 with `cargo info`) | MIT | Embeds `collet.ico` and version info into `collet.exe` | Notice |
| webbrowser (through eframe's `links` feature) | 1.2.8 (checked 2026-12-19) | MIT OR Apache-2.0; pulls in url 2.5.9, form_urlencoded 1.2.3, idna 1.1.0, idna_adapter 1.2.2 (MIT OR Apache-2.0) and icu_normalizer, icu_normalizer_data, icu_properties, icu_properties_data 2.4.0 (Unicode-3.0) | Opens the GitHub issue page of a public bug report in the browser | Notice (Unicode-3.0: keep the licence text) |
| egui_tiles | 0.18.0 | MIT OR Apache-2.0 | Docking | Notice |
| arboard (through eframe's `clipboard` feature, egui-winit) | 3.7.0 | MIT OR Apache-2.0 (checked in the crate's `Cargo.toml`, 2026-11-16); its Linux and Windows dependencies (x11rb, wl-clipboard-rs, clipboard-win, image) are MIT or Apache-2.0 | Copy and paste with other programs | Notice |
| egui_extras (feature `svg` only), with resvg 0.45.1, usvg 0.45.1, svgtypes 0.15.3, roxmltree 0.20.0, simplecss 0.2.2, kurbo 0.11.3, data-url 0.3.2, base64 0.22.1, png 0.17.16, enum-map 3.1.0, enum-map-derive 1.0.1, xmlwriter 0.1.0 | 0.37.0 | MIT OR Apache-2.0 (each of the listed crates) | Loads the icons (`crates/collet-ui/icons/*.svg`) into textures | Notice |
| tiny-skia, tiny-skia-path (0.11.4); arrayref 0.3.9; float-cmp 0.9.0, imagesize 0.13.0, pico-args 0.5.0, rgb 0.8.53, strict-num 0.1.1 | as listed | BSD-3-Clause; BSD-2-Clause; MIT | Pulled in by resvg (rasteriser and its helpers) | Notice (BSD: keep the copyright line and licence text) |
| wgpu (with naga, wgpu-core, wgpu-hal, wgpu-types) | 30.0.2 | MIT OR Apache-2.0 | Rendering: `collet-viewport` | Notice |
| rfd | 0.17.2 (checked 2026-11-15; features `xdg-portal` only: no GTK) | MIT | The system's folder dialog for the File menu (`collet-ui`). On Linux it asks the XDG desktop portal over D-Bus; on Windows and macOS it uses the system dialogs. Pulls in pollster 0.4.0, percent-encoding 2.3.2, log, libc, raw-window-handle (MIT OR Apache-2.0, raw-window-handle also Zlib) and windows-sys or objc2 per platform (MIT OR Apache-2.0) | Notice |
| image | 0.25.10 (features `png`, and `jpeg`, `webp` in `collet-agent`, which pull in zune-jpeg 0.5.15 and zune-core 0.5.3 (MIT OR Apache-2.0 OR Zlib), image-webp 0.2.5, byteorder-lite 0.1.0 (Unlicense OR MIT) and quick-error 2.0.1 (MIT OR Apache-2.0); checked in the crates' `Cargo.toml`, 2026-12-23) | MIT OR Apache-2.0 | Writes the PNG screenshots of `collet-pilot` and the pictures of the agent's `view_picture` and `section_picture`; picture tests of `collet-ui`; the screenshot of Help > Report a problem (marks drawn in, PNG written); reading, turning and scaling the pictures attached to an agent request; reading the PNG and JPEG pictures of a drawing's sheet format (`collet-drawing`) | Notice |
| pollster | 1.0.1 | Apache-2.0 OR MIT | Tests, and `collet-pilot`'s adapter probe: waits for the graphics device | None at run time |
| oxc (`oxc_allocator`, `oxc_parser`, `oxc_semantic`, `oxc_transformer`, `oxc_codegen`, `oxc_span`, pinned with `=`) with their tree (oxc_ast, oxc_diagnostics, oxc_sourcemap 9.0.0, oxc_syntax, oxc_data_structures, oxc_regular_expression, oxc_estree and others of the same release, plus the crates `cargo tree -p collet-script -f "{p} {l}"` lists, among them the ICU crates of the Unicode consortium) | 0.158.0 (checked 2026-11-16; oxc is 0.x and changes its API between releases: exact pins) | MIT (oxc crates); the tree is MIT, Apache-2.0, Unicode-3.0, Unlicense, ISC (`hmac-sha1-compact`), Zlib (`foldhash`) or BSD-3-Clause (`oxc_sourcemap`) licensed | Strips TypeScript types and makes the source map for scripts (`collet-script`, R7-1) | Notice (BSD: keep the `oxc_sourcemap` copyright line and licence text) |
| rmcp | 3.10.0 (checked 2026-11-14; features `server`, `transport-io` only: no HTTP, no auth) | Apache-2.0 | MCP server, `collet-mcp`. Pulls in tokio-util 0.7.20, mio 1.2.5 and tokio-macros 2.7.2 (MIT), futures 0.3.34, chrono 0.4.45, iana-time-zone 0.1.65, socket2 0.6.5, pastey 0.2.3, pin-project-lite 0.2.17 (all MIT OR Apache-2.0) and wasi 0.11.1 (Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT) | Notice |
| keyring | 4.2.0 (checked 2026-11-15; default feature `v1` only: Credential Manager on Windows, Keychain on macOS, Secret Service over D-Bus on Linux through zbus, no C library) | MIT OR Apache-2.0 | The API key of the built-in agent and the token that uploads bug reports, in the OS keychain only (`collet-agent`, `keys`). Pulls in keyring-core 1.0.1, secret-service 5.2.0, zbus-secret-service-keyring-store 1.0.1, windows-native-keyring-store 1.1.0, apple-native-keyring-store 1.0.2 (all MIT OR Apache-2.0) and the RustCrypto crates the Secret Service session needs: aes 0.9.4, cbc 0.2.1, cipher 0.5.2, hkdf 0.13.0, hmac 0.13.0, inout 0.2.6, block-padding 0.4.2, cmov 0.5.4, ctutils 0.4.8, cpubits 0.1.1 (MIT OR Apache-2.0), subtle 2.6.1 (BSD-3-Clause), zeroize 1.9.1, num 0.4.3 with its parts (MIT OR Apache-2.0) | Notice (BSD: keep the copyright line and licence text) |
| cc (with shlex 2.0.1, find-msvc-tools 0.1.15, both MIT OR Apache-2.0) | 1.11.2 | MIT OR Apache-2.0 | Build-time only: compiles the C++ shim of `collet-kernel-occt`. Replaces the planned `cxx`: the shim has one plain C entry point | None at run time |
| solidcore (crates `solidcore` 1.0.1, `solidcore-ops`, `solidcore-convert`, `solidcore-record`, `solidcore-tess` 0.1.0) | git commit `510e41d`, fetched from github.com/bherbruck/solidcore (its manifests name github.com/tangency-labs/solidcore) | Apache-2.0. A Rust port of SMLib from NVIDIA's USD BRep (Apache-2.0); see its NOTICE and ATTRIBUTION.md | Experimental second kernel, `collet-kernel-solidcore`, only in builds with the `solidcore` feature | Ship its NOTICE and licence text when the feature is built in |
| spade 2.15.1, robust 1.2.0, rayon 1.12.0 (rayon-core 1.13.0, crossbeam-deque 0.8.8, crossbeam-epoch 0.9.21, crossbeam-utils 0.8.23, either 1.19.0), smallvec 1.16.5, hashbrown 0.16.1, allocator-api2 0.2.21, num-traits 0.2.19 | as listed | MIT OR Apache-2.0 | Pulled in by solidcore's mesher; only with the `solidcore` feature | Notice |
| foldhash 0.2.0 | 0.2.0 | Zlib | Pulled in by hashbrown; only with the `solidcore` feature | Notice |
| serde, serde_json | 1.0.229, 1.0.154 | MIT OR Apache-2.0 | Serialisation | Notice |
| schemars | 1.2.3 | MIT | JSON Schema generation | Notice |
| sha2 | 0.11.1 | MIT OR Apache-2.0 | Document digests, journal hash chain | Notice |
| tokio | 1.54.1 (checked 2026-11-14) | MIT | Async runtime under `rmcp` in `collet-mcp` (one thread); the window's local endpoint for chats in `collet-agent` (`live`: Unix socket or named pipe, one thread; features `net`, `io-util`, `sync`, `macros`, no new crates) | Notice |
| ureq (instead of the planned reqwest: blocking, no async runtime, far fewer crates) | 3.5.2 (checked 2026-11-15; feature `rustls` only: no gzip, no cookies, no JSON) | MIT OR Apache-2.0 | HTTPS to the Claude Messages API (`collet-agent`, `claude`), the upload of bug reports to GitHub (`collet-agent`, `report_upload`) and reading a package registry (`collet-packages`). Pulls in ureq-proto 0.7.1, http 1.5.0, httparse 1.10.1, utf8-zero 0.8.1, base64 0.23.1 (MIT OR Apache-2.0), rustls 0.23.46 (Apache-2.0 OR ISC OR MIT), rustls-pki-types 1.16.0 (MIT OR Apache-2.0), rustls-webpki 0.103.17 (ISC), untrusted 0.9.0 (ISC), ring 0.17.14 (Apache-2.0 AND ISC; the crate's licence file also carries the BoringSSL/OpenSSL-derived notices) and webpki-roots 1.0.12 (CDLA-Permissive-2.0: the Mozilla root list) | Notice; keep the ring and webpki-roots licence texts |
| nalgebra | 0.35.0 | Apache-2.0 | Solver linear algebra | Notice |
| glam | 0.34.3 | MIT OR Apache-2.0 | Rendering maths | Notice |
| libm | 0.2.16 | MIT | Deterministic maths for scripts | Notice |
| calamine, rust_xlsxwriter | calamine 0.40.0, rust_xlsxwriter 0.107.0 (checked on crates.io 2026-12-23) | MIT; MIT OR Apache-2.0 | Design tables as Excel files (`collet-app-core`, `table_file`). Their trees add deflate to `zip`; the `.colletprt` and 3MF writers name stored entries, so their bytes do not change | Notice |
| zip | 9.6.0 in Cargo.lock (checked 2026-12-23; `default-features = false`; stored entries only when writing; `collet-slicer` adds `deflate-flate2-zlib-rs` to read OrcaSlicer's sliced 3MF, with flate2 1.1.11, MIT OR Apache-2.0, and zlib-rs 0.6.8, Zlib) | MIT | `.colletprt` container (ADR-0017), 3MF container, the zip of Help > Report a problem, reading slicer results (ADR-0043) | Notice |
| threemf | 0.8.1 (checked 2026-11-15; **dev-dependency only**, never in the application) | 0BSD | An independent 3MF reader in the tests of `collet-io` and `collet-app-core`. Its own dependencies, also test-only: quick-xml 0.42.0 (MIT), zopfli 0.8.4 (Apache-2.0), and `zip` with its `deflate` feature | None (not shipped) |
| Liberation Sans (Regular and Bold, unmodified font files in `crates/collet-sketch/fonts/`) | 2.1.5 (checked 2026-12-23) | SIL Open Font License 1.1 | Glyph outlines for sketch text, built into the program (ADR-0038); the text of drawings, embedded in PDFs | Ship `LICENSE-Liberation.txt`; the fonts are never sold by themselves; a modified font must not use the reserved names |
| skrifa (with read-fonts, font-types) | 0.44.0 (checked 2026-12-23) | MIT OR Apache-2.0 | Reads glyph outlines in `collet-sketch`; already in the tree through egui | Ship the licence text |
| pdf-writer | 0.16.0 (checked 2026-12-24) | MIT OR Apache-2.0 (with bitflags, itoa, memchr, ryu) | Writes drawing sheets as PDF (`collet-export`, ADR-0059) | Notice |
| subsetter | 0.2.6 (checked 2026-12-24; `default-features = false`) | MIT OR Apache-2.0 (with rustc-hash) | Embeds only the glyphs a PDF uses | Notice |
| miniz_oxide | 0.9.1 (checked 2026-12-24) | MIT OR Zlib OR Apache-2.0 (with adler2) | Compresses the streams of a PDF | Notice |
| base64 | 0.22.1 (checked in the crate's `Cargo.toml`, 2026-12-25) | MIT OR Apache-2.0 | Holds a sheet format's pictures as text in the drawing file (`collet-doc`) | Notice |
| dxf | 0.6.2 (checked 2026-12-24) | MIT | Writes drawing sheets as DXF. Pulls in chrono, itertools, uuid, num and its parts, byteorder (Unlicense OR MIT), enum_primitive (MIT), encoding_rs ((Apache-2.0 OR MIT) AND BSD-3-Clause), iana-time-zone and `image` (all MIT OR Apache-2.0 unless said) | Notice (BSD: keep the encoding_rs copyright line and licence text) |

## Planned optional or later

| Component | Version checked | Licence | Use |
|---|---|---|---|
| Manifold (`manifold3d`) | 0.4.1 | Apache-2.0 OR MIT | Mesh helper, only if a feature needs it |
| gix | 0.90.0 | MIT OR Apache-2.0 | Possible later replacement for libgit2 |
| proptest | 1.12.0 | MIT OR Apache-2.0 | Tests only |

## External programs we start but never link or ship

| Program | Licence | Boundary |
|---|---|---|
| OrcaSlicer | AGPL-3.0 | We write a 3MF file and start its executable. No code, profiles or binaries are copied or redistributed |
| PrusaSlicer, Bambu Studio | AGPL-3.0 | Same, when adapters are added |
| Cura | LGPL-3.0 | Same |
| git-lfs | MIT (not re-verified) | Invoked for blob transfer if installed |
| Solver back ends for plugins (Gmsh, CalculiX, OpenFOAM, SU2) | GPL family or their own | Wrapped by separate plugin processes with their own licences |

## Build tools (not shipped, not linked)

Inno Setup 6 builds the Windows installer (`packaging/windows/collet.iss`). Its licence allows
use for any purpose, including commercial, and the installers it makes carry no condition
(https://github.com/jrsoftware/issrc/blob/main/license.txt, checked 2026-12-12).

The Linux package (`packaging/linux`) ships one more component: the AppImage
[type2-runtime](https://github.com/AppImage/type2-runtime) 20251108 (MIT, checked 2026-12-25), a
separate executable at the front of the AppImage that mounts and starts it. It statically links
libfuse (LGPL-2.1), musl (MIT), squashfuse (BSD-2-Clause), zstd (BSD-3-Clause) and zlib (Zlib);
its licence file and the LGPL text are in `licenses/appimage-runtime`, and its source is at that
tag. `mksquashfs` (squashfs-tools, GPL-2.0) and Docker only build the package and are not
shipped.

## Used only in the Part A spikes (not shipped)

`cadquery-ocp` 8.0.1.1.0 (Apache-2.0 bindings over OCCT), `usd-brep` 1.0.1 (Apache-2.0),
`trimesh` (MIT), `numpy` (BSD-3-Clause), SolidCraft 0.41.0 built from source (MIT OR Apache-2.0
for the code we ran; its brand and interface crates are under a separate licence and nothing
from them is used).

## Excluded on licence grounds (if the project is Apache-2.0)

popkern (AGPL-3.0), SolveSpace's solver (GPL-3.0), CGAL (GPL/LGPL mix), and any code from
SolidCraft's `ui-kit`, `look` and `theme` crates.
