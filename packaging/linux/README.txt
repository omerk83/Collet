Collet for Linux
================

Collet is an open-source parametric CAD program. It is early software: keep copies of work
that matters. The Linux package is new and has had little use on real desktops.

Requirements
------------
- 64-bit x86, a distribution with glibc 2.35 or newer (Ubuntu 22.04, Debian 12, Fedora 36
  or later).
- A graphics driver with Vulkan (Mesa or the maker's own), and an X11 or Wayland desktop.
- For the file dialogs: an XDG desktop portal (GNOME and KDE have one).
- To keep an API key for the Claude agent: a Secret Service keyring (GNOME Keyring, KWallet).

Start
-----
AppImage: make it executable and run it.

    chmod +x Collet-*.AppImage
    ./Collet-*.AppImage
    ./Collet-*.AppImage mcp --project <folder>     the MCP server for AI chats
    ./Collet-*.AppImage cli --help                 the command line

It needs FUSE (fusermount3). Without it: ./Collet-*.AppImage --appimage-extract-and-run

Archive: unpack it, then run ./collet where it is, or ./install.sh to add Collet to the
application menu and open .colletprt files by double-click (no root needed;
./install.sh --uninstall removes it). To try the sample, run: ./collet samples/plate

Documentation
-------------
- docs/manual/README.md   how to use Collet (it was written for Windows; keys and menus
                          are the same, folders differ)
- docs/mcp.md, docs/local-models.md
- RELEASE-NOTES.md        what changed and what does not work yet

Problems
--------
Help > Report a problem. Run Collet from a terminal to see what it prints.

Where things are kept: settings in ~/.config/collet, projects wherever you saved them.

Licences
--------
Collet: LICENSE (Apache-2.0). What it is built from: THIRD_PARTY_LICENSES.md and the licenses
folder. The OpenCASCADE libraries (LGPL-2.1 with exception) in lib/ are separate files that you
may replace with your own build. Their source is at
https://github.com/Open-Cascade-SAS/OCCT (tag V8_0_1). The AppImage starts through the
type2-runtime (MIT, with libfuse under LGPL-2.1), from
https://github.com/AppImage/type2-runtime (tag 20251108).
