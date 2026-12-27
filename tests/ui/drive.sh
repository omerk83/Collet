#!/usr/bin/env bash
# Drives the real Collet window with real X11 mouse and keyboard input (docs/plan/ui-testing.md).
# Linux only. See README.md beside this file.
set -euo pipefail

export LC_ALL=C.UTF-8 # xdotool types non-ASCII text only in a UTF-8 locale
run=${UI_RUN_DIR:-/tmp/collet-ui}
export DISPLAY=${UI_DISPLAY:-:99}
limit=${UI_TIME_LIMIT:-3600}
root=$(cd "$(dirname "$0")/../.." && pwd)

# Starts a program of this run in the background, with the time limit, and records its id.
spawn() {
    local name=$1
    shift
    nohup timeout "$limit" "$@" >"$run/$name.log" 2>&1 &
    echo $! >"$run/$name.pid"
}

kill_one() {
    [ -f "$run/$1.pid" ] || return 0
    local pid
    pid=$(cat "$run/$1.pid")
    kill "$pid" 2>/dev/null || true
    # Wait until it has gone, so that a start straight after a stop finds the display free.
    for _ in $(seq 50); do
        kill -0 "$pid" 2>/dev/null || break
        sleep 0.1
    done
    rm -f "$run/$1.pid"
}

window() { xdotool search --onlyvisible --name ' - Collet ' | head -1; }

cmd=${1:?usage: drive.sh start|app|stop|click|double|drag|move|wheel|type|key|shot ...}
shift
mkdir -p "$run/shots" "$run/home"
case $cmd in
    start) # the X server and the window manager
        spawn xvfb Xvfb "$DISPLAY" -screen 0 "${1:-1920x1080}x24"
        sleep 1
        spawn openbox openbox
        sleep 1
        ;;
    app) # <project folder> [width height]; restarts the application only
        kill_one app
        : "${OCCT_ROOT:?set OCCT_ROOT}"
        LD_LIBRARY_PATH=$OCCT_ROOT/lib HOME=$run/home spawn app \
            "$root/target/release/collet" "$1" --kernel occt
        for _ in $(seq 60); do
            sleep 0.5
            [ -n "$(window)" ] && break
        done
        xdotool windowsize "$(window)" "${2:-1280}" "${3:-800}" windowmove "$(window)" 0 0
        sleep 1
        ;;
    stop)
        kill_one app
        kill_one openbox
        kill_one xvfb
        ;;
    click) # x y [button]
        xdotool mousemove "$1" "$2"
        sleep 0.2
        xdotool mousedown "${3:-1}"
        sleep 0.08
        xdotool mouseup "${3:-1}"
        sleep 0.5
        ;;
    double) # x y
        xdotool mousemove "$1" "$2"
        sleep 0.2
        xdotool click --repeat 2 --delay 80 1
        sleep 0.5
        ;;
    drag) # x1 y1 x2 y2 [button]
        xdotool mousemove "$1" "$2"
        sleep 0.2
        xdotool mousedown "${5:-1}"
        for i in $(seq 1 10); do
            xdotool mousemove $(($1 + ($3 - $1) * i / 10)) $(($2 + ($4 - $2) * i / 10))
            sleep 0.03
        done
        xdotool mouseup "${5:-1}"
        sleep 0.5
        ;;
    move)
        xdotool mousemove "$1" "$2"
        sleep 0.4
        ;;
    wheel) # x y notches (negative is down)
        xdotool mousemove "$1" "$2"
        n=$3
        button=4
        if [ "$n" -lt 0 ]; then button=5 n=$((-n)); fi
        xdotool click --repeat "$n" --delay 60 "$button"
        sleep 0.5
        ;;
    type)
        xdotool type --delay 40 -- "$1"
        sleep 0.4
        ;;
    key) # e.g. Escape, Return, ctrl+z
        xdotool key "$@"
        sleep 0.5
        ;;
    shot) # name
        sleep "${UI_SETTLE:-0.8}"
        import -window root "$run/shots/$1.png"
        echo "$run/shots/$1.png"
        ;;
    *)
        echo "unknown command: $cmd" >&2
        exit 2
        ;;
esac
