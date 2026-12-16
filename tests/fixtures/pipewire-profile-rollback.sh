#!/bin/sh
set -eu
fixture="$TEAMS_LINUX_TEST_PROFILE_RESTORE_DIR"

if [ "${0##*/}" = pw-cli ]; then
    [ "$1" = set-param ] && [ "$2" = 7 ] && [ "$3" = Profile ] || exit 1
    case "$4" in
        *1*) index=1 ;;
        *2*) index=2 ;;
        *) exit 1 ;;
    esac
    printf '%s\n' "$index" > "$fixture/active-profile"
    exit 0
fi

read -r index < "$fixture/active-profile"
profile=a2dp-sink
if [ "$index" = 2 ]; then
    profile=headset-head-unit
    if [ ! -e "$fixture/readback-timed-out" ]; then
        : > "$fixture/readback-timed-out"
        exec /bin/sleep 4
    fi
fi

/bin/cat <<EOF
[
    {"id":7,"type":"PipeWire:Interface:Device","info":{
        "props":{"device.api":"bluez5","device.name":"bluez_card.fixture"},
        "params":{
            "EnumProfile":[{"index":1,"name":"a2dp-sink"},{"index":2,"name":"headset-head-unit"}],
            "Profile":[{"index":$index,"name":"$profile"}]
        }
    }}
]
EOF
