# Building

## The documentation site

`cargo install mdbook --locked`, then `cargo xtask site` builds the manual and tutorials into
`target/site/`. It publishes nothing.

## Without a kernel

    cargo build --workspace
    cargo test --workspace

This needs only Rust. `collet-kernel-occt` then contains no kernel: `collet-cli rebuild` uses
the test kernel (straight prisms only) and the OpenCASCADE tests report "skipped". CI builds
this way today.

## With OpenCASCADE

OCCT 8.0.1 is linked dynamically (LGPL-2.1 with the Open CASCADE exception). Build it once,
outside the repository, and point `OCCT_ROOT` at the installation.

Linux (tested: Ubuntu 24.04, GCC 13, CMake 3.28, Ninja; about 40 minutes on 4 cores):

    git clone --depth 1 --branch V8_0_1 https://github.com/Open-Cascade-SAS/OCCT occt/src
    cd occt
    cmake -S src -B build -G Ninja -DCMAKE_BUILD_TYPE=Release -DBUILD_LIBRARY_TYPE=Shared \
      -DBUILD_MODULE_FoundationClasses=ON -DBUILD_MODULE_ModelingData=ON \
      -DBUILD_MODULE_ModelingAlgorithms=ON -DBUILD_MODULE_Visualization=OFF \
      -DBUILD_MODULE_ApplicationFramework=OFF -DBUILD_MODULE_DataExchange=OFF \
      -DBUILD_MODULE_Draw=OFF -DBUILD_ADDITIONAL_TOOLKITS="TKDESTEP" \
      -DUSE_TK=OFF -DUSE_FREETYPE=OFF -DUSE_XLIB=OFF -DUSE_OPENGL=OFF -DUSE_GLES2=OFF \
      -DBUILD_DOC_Overview=OFF -DINSTALL_DIR=$PWD/install
    ninja -C build install

The STEP toolkit (`TKDESTEP`) pulls in the application framework and visualisation toolkits
(`TKXCAF`, `TKVCAF`, `TKV3d`, `TKService`); they build without FreeType, Xlib and OpenGL and
are not used by Collet.

Then, in the Collet repository:

    export OCCT_ROOT=/path/to/occt/install
    export LD_LIBRARY_PATH=$OCCT_ROOT/lib          # macOS: DYLD_LIBRARY_PATH
    cargo test --workspace

The slicing tests that need a real OrcaSlicer are skipped unless `COLLET_ORCA` is the path
of its executable: `cargo test -p collet-slicer --test real_orca`. With OrcaSlicer 2.5.4 or later,
`COLLET_ORCA_PACKED` (a folder of `<vendor>.opc` files) also tests packed profiles.

`crates/collet-kernel-occt/build.rs` compiles `shim/shim.cpp` (the only C++ in the project)
against `$OCCT_ROOT/include/opencascade` and links the toolkits it lists. If the libraries are
somewhere else than `$OCCT_ROOT/lib` (Windows installs put them under `win64/vc14/lib`), set
`OCCT_LIB_DIR` to that folder.

Windows: CI builds OCCT with the same options and the Visual Studio 2022 tool chain (the
`OCCT` workflow) and runs every test against it. The `Package` workflow (run by hand from the
Actions tab) makes a zip to try the application: `collet.exe`, `collet-cli.exe`, the OCCT
DLLs, the OCCT licence texts and a sample project. macOS: not tested yet. On Windows the OCCT DLL folder (`win64/vc14/bin`) must be
on `PATH` at run time.

`packaging/windows/build-local.ps1` (the local Windows build and the nightly) has time limits so a
stuck test cannot jam the PC: 20 minutes for any one test program (`-ProgramMinutes`) and 90
minutes for each cargo step (`-StepMinutes`). `limit-watchdog.ps1` stops what passes them and
writes the name of the test program to the output; cargo then reports it as failed.

## The script engine's module

Scripts run in QuickJS compiled to WebAssembly
([ADR-0065](decisions/0065-scripts-in-webassembly.md)). The module,
`crates/collet-script/guest.wasm`, is committed, so a normal build needs nothing extra. After a
change under `crates/collet-script/guest`, rebuild and commit it:

    rustup target add wasm32-wasip1
    export WASI_SDK=/path/to/wasi-sdk       # https://github.com/WebAssembly/wasi-sdk, 27.0
    cargo xtask guest

## With solidcore

solidcore is the experimental second kernel (ADR-0002). It is pure Rust, fetched by cargo from
a pinned git commit, and sits behind a feature because it takes about six minutes to compile
the first time:

    cargo test -p collet-kernel-solidcore --features solidcore
    cargo test --workspace --features collet-app-core/solidcore
    cargo run -p collet-cli --features solidcore -- rebuild --project <dir> --kernel solidcore

It needs nothing but Rust and network access to github.com for the first build. Both kernels
can be in one build; `--kernel occt|solidcore|mock` chooses, and the default is OpenCASCADE
if the build has it, otherwise the test kernel.

Changing `OCCT_ROOT` rebuilds the shim. A build made without it and one made with it share
the same `target` folder without trouble.
