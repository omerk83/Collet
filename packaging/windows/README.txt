Collet for Windows
==================

Collet is an open-source parametric CAD program. It is early software: keep copies of work
that matters.

Requirements
------------
- Windows 10 or 11, 64-bit.
- A graphics driver with DirectX 12 or Vulkan.

Start
-----
Installed with the setup program: start "Collet" from the Start menu.

Unpacked from the zip: double-click collet.exe, or "Open sample plate.bat" for a sample part.

If Collet stops with an error, it says so and writes it to %APPDATA%\Collet\crash.log.

Windows may warn that the publisher is unknown, because this release is not signed. Choose
"More info", then "Run anyway". SHA256SUMS.txt on the release page lets you check the
download.

Documentation
-------------
- docs\manual\README.md   how to use Collet
- docs\mcp.md            drive Collet from an AI chat (MCP)
- docs\local-models.md   run the agent on a local model
- RELEASE-NOTES.md       what changed and what does not work yet

Problems
--------
Help > Report a problem. It can save the report and send it later if you are offline.

If Collet does not start:
- A message about VCRUNTIME140.dll or MSVCP140.dll: install the Microsoft Visual C++
  Redistributable (x64), https://aka.ms/vs/17/release/vc_redist.x64.exe
- The 3D view says there is no graphics device: update the graphics driver.

Updating and removing
---------------------
Run a newer setup program over the old one; your projects and settings stay. Remove Collet in
Windows Settings > Apps. Projects and %APPDATA%\Collet\settings.json are left in place.

Licences
--------
Collet: LICENSE (Apache-2.0). What it is built from: THIRD_PARTY_LICENSES.md and the licenses
folder. The OpenCASCADE libraries (LGPL-2.1 with exception) are separate DLLs that you may
replace with your own build. Their source is at
https://github.com/Open-Cascade-SAS/OCCT (tag V8_0_1).
