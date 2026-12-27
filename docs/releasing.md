# Making a release

Releases are GitHub releases with three files: the Windows setup program, the zip and
`SHA256SUMS.txt`. They are built on a Windows PC (no GitHub Actions minutes) and created as
**drafts**. Publishing, and making the repository public, are the owner's decisions.

## Steps

1. Set `version` in the root `Cargo.toml`, run `cargo update -w`, write
   `docs/release-notes-<version>.md` (it becomes the release page) and add a line to
   `CHANGELOG.md`. Merge to `main`.
   **Update the manual** (`docs/manual/`) for everything that changed since the last release,
   then set the sentence on its first page to
   `This manual describes Collet <version>, as of <date>.` `release.ps1` refuses to build when
   that version differs from `Cargo.toml`.
2. On the Windows PC, at the tip of `main` with a clean tree:

       powershell -ExecutionPolicy Bypass -File packaging\windows\release.ps1 `
           -OcctRoot C:\dev\occt\install -CreateDraft

   It runs the tests, builds both files with the version in their names, writes the checksums
   and creates the draft `v<version>`. Without `-CreateDraft` the files stay in
   `target\release-files\<version>`. Every step has a time limit. It first checks that the
   build folder's drive has 40 GB free (`-MinFreeGB`), and otherwise stops and says what takes
   the room; it deletes nothing. Its test build has no debug information and no incremental
   files.
   - A commit that is not the tip: check it out and add `-Commit <sha>`.
   - A run that failed after the tests and the release build: fix the cause and add
     `-PackageOnly`. It packages only if the commit and the programs are the ones recorded.
   - To use newer scripts on an older commit without touching its tree:
     `git archive --format=zip -o <zip> origin/main packaging/windows`, unpack it elsewhere and
     run that `release.ps1` with `-Repo <tree>`.
3. Check on a PC that has never built Collet:
   - the setup program installs, Collet starts, the sample plate opens, a `.colletprt` file
     opens by double-click, uninstall leaves projects in place;
   - the zip starts after unpacking;
   - the window title shows the version;
   - a project saved by the previous release opens;
   - installing over the previous release keeps the settings, the recent projects, an edited
     sample plate and the file associations;
   - with a signing command, the setup program and `collet.exe` show the signer under
     Properties > Digital Signatures.
4. Publish the draft on GitHub. This creates the tag. Never move a tag that exists; a fix is a
   new patch version.

## What a package holds

The programs, the OpenCASCADE DLLs, the Visual C++ runtime, a sample project, the manual,
release notes, and the licences: `LICENSE`, `THIRD_PARTY_LICENSES.md`, `licenses\opencascade`
and `licenses\rust` (collected by `cargo xtask licenses`). The release notes and
`packaging/windows/README.txt` say where OpenCASCADE's source is, with the tag of the version
shipped (LGPL-2.1); change the tag when OpenCASCADE is upgraded.

## Not done yet

A signing certificate (before the public release), automatic installing of updates, macOS
packages.

## Signing

The files are unsigned until the public release, so Windows SmartScreen warns about the setup
program. With a certificate, give `release.ps1` the signing command, with `{file}` where the
file goes (or set `COLLET_SIGN_COMMAND`):

    -SignCommand 'signtool sign /fd SHA256 /tr <timestamp url> /td SHA256 /n "<name>" {file}'

It signs the programs before they are zipped, and Inno Setup signs the setup program and the
uninstaller, all before the checksums are written. The build stops if a file is left unsigned.
Never put a password or token in the command. A hosted service such as SignPath, which signs
uploaded files, would need a step of its own instead.

## Upgrades and the update notice

A newer setup program installs over the older one. It leaves `%APPDATA%\Collet` (settings,
waiting bug reports), projects and an existing sample plate alone, and replaces the manual,
licences and libraries.

Collet asks once whether it may look for new versions. If yes, each start asks GitHub for the
latest published release, sending nothing about the user, and shows a notice with a link; it
downloads nothing. Drafts and prereleases are not announced, and while the repository is private
the answer is "not found", so nothing shows. Keep release tags as `v<x.y.z>`: the notice reads
them. To try the notice by hand, set `COLLET_UPDATE_URL` to an address that returns
`{"tag_name":"v9.0.0"}`.

## Linux

The Linux package is an AppImage, a `.tar.gz` with `install.sh`, and `SHA256SUMS-linux.txt`.
It is built on any 64-bit x86 Linux machine (or WSL) with git and Docker, without GitHub
minutes:

    packaging/linux/build.sh --test --release

The files land in `target/linux-files/<version>`. Without `--release` the names carry the
commit. The container (`packaging/linux/Dockerfile`) is Ubuntu 22.04, so the programs need
glibc 2.35 or newer; its first build compiles OpenCASCADE, about 40 minutes on 4 cores, and
later runs reuse it. A first run needs about 40 GB free; Docker keeps the image (about 2 GB) in
its own storage. The source tree is mounted read only.

To add the files to a release, after `release.ps1 -CreateDraft` made the draft, check out the
same commit and run:

    packaging/linux/build.sh --test --release --upload

It uploads to a draft on that commit and nothing else: it never publishes and never changes a
published release. Say in the release notes that the Linux files are new.

Before publishing, on a Linux desktop that never built Collet:

- the AppImage starts, and so does the archive after `./install.sh`;
- the 3D view draws on the real graphics driver, on Wayland and on X11 if both are at hand;
- File > Open and Save As show the desktop's file dialogs;
- a `.colletprt` file opens by double-click, and the menu entry shows the Collet icon;
- an API key is kept after a restart (needs a keyring);
- Send to Slicer finds OrcaSlicer;
- `install.sh --uninstall` leaves projects in place.
