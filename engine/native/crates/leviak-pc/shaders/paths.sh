#!/usr/bin/env bash
# The programs of src/render/smooth/paths.rs out of paths.hlsl: DXC=<dxc.exe> shaders/paths.sh
cd "$(dirname "$0")" || exit 1
DXC=${DXC:-/c/Program Files (x86)/Windows Kits/10/bin/10.0.26100.0/x64/dxc.exe}
for e in begin geometry trace sum solve blend even apply apply_plain keep; do
    "$DXC" -nologo -HV 2021 -T cs_6_6 -E $e -O3 -Qstrip_reflect -Qstrip_debug -Fo paths_$e.dxil paths.hlsl || exit 1
done
