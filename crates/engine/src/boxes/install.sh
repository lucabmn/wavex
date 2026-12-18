#!/bin/sh
set -eu
case "$(uname -m)" in
    x86_64|aarch64) arch=$(uname -m) ;;
    *) exit 1 ;;
esac
app=/home/wavex/.wavex/app/current
archive=/root/box/release.tar.gz
file="wavex-$2-linux-$arch.tar.gz"
curl -fsSL --retry 3 --max-time 30 "$1/releases/manifest-$2.json" -o /root/box/manifest.json
curl -fsSL --retry 3 --max-time 180 "$1/releases/$file" -o "$archive"
python3 - "$2" "$file" "$archive" <<'PY'
import hashlib, json, re, sys

def unique(pairs):
    values = dict(pairs)
    if len(values) != len(pairs):
        raise ValueError("Duplicate manifest field")
    return values

with open("/root/box/manifest.json") as source:
    manifest = json.load(source, object_pairs_hook=unique)
expected = manifest["files"][sys.argv[2]]["sha256"]
if manifest["version"] != sys.argv[1] or not re.fullmatch("[0-9a-f]{64}", expected):
    sys.exit("Invalid Wavex release manifest.")
with open(sys.argv[3], "rb") as source:
    if hashlib.file_digest(source, "sha256").hexdigest() != expected:
        sys.exit("The Wavex release failed its integrity check.")
PY
mkdir -p "$app"
tar xzf "$archive" --strip-components=1 -C "$app"
rm "$archive"
"$app/wavex" --version
test -x "$app/wavex-engine"
