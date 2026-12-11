#!/bin/sh
# Fills an example with something to watch: a feed called "patterns", with six short videos that
# ffmpeg draws from scratch. Run it from the same folder as the example, with the same settings:
#
#   examples/seed.sh           # anyone can watch
#   examples/seed.sh teaser    # anyone can look, but only members can watch
#
# Everything goes in the example's data folder, including the account that owns the feed, so this
# doesn't touch your own srv account or videos. To start again, delete the folder.
set -eu

access=${1:-public}
case $access in public|teaser|private) ;; *) echo "Use public, teaser or private, not \"$access\"" >&2; exit 2 ;; esac

here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "${SRV_DATA_DIR:=srv-data}"
SRV_DATA_DIR=$(cd "$SRV_DATA_DIR" && pwd)
: "${SRV_PUBLIC_URL:=http://127.0.0.1:3000/video}"
export SRV_DATA_DIR SRV_PUBLIC_URL

command -v ffmpeg >/dev/null || { echo "This needs ffmpeg, to make the videos" >&2; exit 1; }
if [ -z "${SRV_HOST_BIN:-}" ]; then
    if [ -x "$here/../target/debug/srv-host" ]; then SRV_HOST_BIN=$here/../target/debug/srv-host
    elif command -v srv-host >/dev/null; then SRV_HOST_BIN=srv-host
    else echo "This needs srv-host. Build it with: cargo build -p srv-host" >&2; exit 1
    fi
fi

clips=$(mktemp -d)
trap 'rm -rf "$clips"' EXIT

# A home of its own, which is where srv-host looks for accounts and settings.
srv_host() {
    HOME=$SRV_DATA_DIR/owner XDG_CONFIG_HOME=$SRV_DATA_DIR/owner/config XDG_DATA_HOME=$SRV_DATA_DIR/owner/data "$SRV_HOST_BIN" "$@"
}
mkdir -p "$SRV_DATA_DIR/owner"

if srv_host feed access show patterns >/dev/null 2>&1; then
    echo "There's already a feed called \"patterns\" in $SRV_DATA_DIR. Delete that folder to start again." >&2
    exit 1
fi

# title, pitch of the hum, seconds in to take the thumbnail from, tags, description, then what to draw
video() {
    title=$1 pitch=$2 still=$3 tags=$4 description=$5 source=$6
    echo "Drawing \"$title\"..."
    ffmpeg -nostdin -v error -y -f lavfi -i "$source" -f lavfi -i "sine=frequency=$pitch:sample_rate=48000,tremolo=f=0.4:d=0.8,volume=0.15" \
        -t 20 -r 30 -c:v libx264 -preset veryfast -crf 24 -pix_fmt yuv420p -c:a aac -b:a 96k -movflags +faststart "$clips/clip.mp4"
    ffmpeg -nostdin -v error -y -ss "$still" -i "$clips/clip.mp4" -frames:v 1 -vf scale=640:-2 -q:v 4 -update 1 "$clips/still.jpg"
    set --
    for tag in $tags; do set -- "$@" --tag "$tag"; done
    srv_host video add --feed patterns --path "$clips/clip.mp4" --title "$title" --description "$description" --thumbnail "$clips/still.jpg" "$@" >/dev/null
}

srv_host feed create --slug patterns --title "Slow Patterns" --link "${SRV_PUBLIC_URL%/*}" \
    --description "Short, quiet films of simple rules making complicated pictures." >/dev/null
[ "$access" = public ] || srv_host feed access mode patterns "$access" >/dev/null

video "Colour drift" 110 6 "colour calm" "Four colours, slowly trading places." \
    "gradients=size=1280x720:rate=30:speed=0.012:nb_colors=4:c0=0x14213d:c1=0xe07a5f:c2=0xf2cc8f:c3=0x3d405b:seed=7"
video "Rule 30" 147 12 "automata rules" "One line of cells at a time. Each looks at its neighbours, and that's all there is to it." \
    "cellauto=size=320x180:rate=30:rule=30:scroll=1:random_seed=3,scale=1280:720:flags=neighbor,format=gray,format=gbrp,colorchannelmixer=rr=0.95:gg=0.8:bb=0.56"
video "The Game of Life" 165 4 "automata rules" "Conway's cells, from a random start.

Cells with two or three neighbours live. Empty spaces with exactly three come to life. Everything else is empty a moment later." \
    "life=size=320x180:rate=15:mold=12:random_fill_ratio=0.18:random_seed=11:life_color=#f2cc8f:death_color=#3d405b:mold_color=#14213d,scale=1280:720:flags=neighbor"
video "A carpet with no area" 196 5 "fractals calm" "Sierpinski's carpet. Take out the middle ninth, then do it again to what's left, forever." \
    "sierpinski=size=1280x720:rate=30:type=carpet:seed=5:jump=60,colorchannelmixer=rr=0.88:gg=0.6:bb=0.45"
video "Where waves meet" 220 8 "waves calm" "Rings from a single point, too fine for the picture to hold, making new rings out of nothing." \
    "zoneplate=size=1280x720:rate=30:kx2=38:ky2=38:kt=6,format=gray,format=gbrp,colorchannelmixer=rr=0.88:gg=0.6:bb=0.45"
video "Falling into the Mandelbrot set" 131 15 "fractals rules" "Twenty seconds of getting closer to the edge of one shape. It never gets any simpler." \
    "mandelbrot=size=1280x720:rate=30:maxiter=600:start_scale=2.2:end_scale=0.002:end_pts=600:inner=black"

echo
echo "Done. The feed is $SRV_PUBLIC_URL/feeds/patterns.xml"
echo "Start the example and its videos will appear as they're converted, which takes a moment."
