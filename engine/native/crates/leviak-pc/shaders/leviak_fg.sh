#!/usr/bin/env bash
# Compiles leviak_fg.hlsl, each of its entries into a program of its own beside it (or in the folder named).
cd "$(dirname "$0")" || exit 1
DXC=${DXC:-/c/Program Files (x86)/Windows Kits/10/bin/10.0.26100.0/x64/dxc.exe}
for e in light shrink prepare coarse fine choose clear scatter resolve picture; do
    "$DXC" -nologo ${MORE:-} -T cs_6_0 -E $e -O3 -Qstrip_debug -Fo "${1:-.}/leviak_fg_$e.dxil" leviak_fg.hlsl || exit 1
done
