#!/bin/sh
# macOS peak process RSS for S002R03. Use the eeg_adaptive.py fixture directory.
set -eu
binary=target/release/biosignal-codec
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
echo cap,profile,model_bytes,encode_peak_bytes
for cap in 65536 262144; do
    for mode in device natural ordered rice ans; do
        if [ "$mode" = device ]; then
            bytes=0
            set -- "$1" pack-spatial 64 "$cap" device
        else
            "$binary" train-spatial 64 "$mode" < "$1/S002R01.i16" > "$tmp/model"
            bytes=$(wc -c < "$tmp/model" | tr -d ' ')
            set -- "$1" pack-upload 64 "$cap" "$tmp/model"
        fi
        folder=$1
        shift
        /usr/bin/time -l "$binary" "$@" < "$folder/S002R03.i16" > "$tmp/data" 2> "$tmp/time"
        "$binary" unpack < "$tmp/data" > "$tmp/out"
        cmp "$folder/S002R03.i16" "$tmp/out"
        echo "$cap,$mode,$bytes,$(awk '/maximum resident/{print $1}' "$tmp/time")"
        set -- "$folder"
    done
done
