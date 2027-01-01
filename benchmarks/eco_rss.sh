#!/bin/sh
# macOS peak RSS using eeg_adaptive.py's interleaved fixture directory.
set -eu
binary=target/release/biosignal-codec
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
echo cap,profile,model_bytes,encode_peak_bytes
for cap in 16384 32768 65536 131072 262144; do
    for mode in ordered eco; do
        if [ "$mode" = eco ]; then
            "$binary" train-spatial 64 eco "$cap" < "$1/S002R01.i16" > "$tmp/model"
        else
            "$binary" train-spatial 64 ordered < "$1/S002R01.i16" > "$tmp/model"
        fi
        /usr/bin/time -l "$binary" pack-upload 64 "$cap" "$tmp/model" < "$1/S002R03.i16" > "$tmp/data" 2> "$tmp/time"
        "$binary" unpack < "$tmp/data" > "$tmp/out"
        cmp "$1/S002R03.i16" "$tmp/out"
        echo "$cap,$mode,$(wc -c < "$tmp/model" | tr -d ' '),$(awk '/maximum resident/{print $1}' "$tmp/time")"
    done
done
