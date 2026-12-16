#!/usr/bin/env bash
# A hosted runner can have a virtual display adapter. Give shaderstats
# a private /dev and run the entire compiler process as the calling user.
set -euo pipefail
service=(systemd-run --user)
if [[ ${GITHUB_ACTIONS:-} == true ]]; then
    # Hosted Ubuntu does not guarantee an active user service manager.
    service=(sudo systemd-run --uid="$(id -u)" --gid="$(id -g)")
fi
"${service[@]}" --quiet --wait --collect --pipe --working-directory="$PWD" \
    --property=PrivateDevices=yes --property=NoNewPrivileges=yes \
    /usr/bin/python3 -B tools/ci/rdna.py "$@"
