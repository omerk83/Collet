# Hands-on UI testing

`drive.sh` runs the real window (release build, OpenCASCADE) on a private X server and works it
with real mouse and keyboard events. The plan and the edge cases are in
docs/plan/ui-testing.md.

    apt-get install xvfb openbox xdotool imagemagick mesa-vulkan-drivers libxkbcommon-x11-0
    export OCCT_ROOT=<occt install>
    cargo build --release -p collet-app -p collet-cli
    target/release/collet-cli new /tmp/ui-proj          # needs LD_LIBRARY_PATH=$OCCT_ROOT/lib
    tests/ui/drive.sh start
    tests/ui/drive.sh app /tmp/ui-proj                  # 1280 x 800; or: app <dir> 1920 1080
    tests/ui/drive.sh click 290 90                      # screen pixels, window at 0,0
    tests/ui/drive.sh shot new-part                     # prints the PNG's path; look at it
    tests/ui/drive.sh stop

Every process it starts ends after `UI_TIME_LIMIT` seconds (default one hour), and `stop` ends
only those. Check the model after a step by saving (`ctrl+s`) and reading the project's files.

## Report

One file per round, `reports/<round>-<date>.md`:

    # <round> on <commit>, <date>
    | # | Area | Did | Expected | Saw | Result |
    |---|------|-----|----------|-----|--------|

Result is `pass`, `fail (#issue)` or `not run (why)`. A failure becomes a GitHub issue with the
steps and a screenshot.
