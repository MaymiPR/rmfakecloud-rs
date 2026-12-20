#!/usr/bin/env bash
# Checks that the files people copy to run the server keep their safe defaults: deploy/compose.example.yml, the
# Dockerfile and helm/values.yaml. A change that publishes a port to every interface, publishes MQTT (8883), runs as
# root, or drops one of the container limits fails here, with the file and what is missing. Comment lines are left
# out. `scripts/check_examples.sh self-test` breaks a copy of the compose file one rule at a time and expects each to
# be caught.
set -uo pipefail
cd "$(dirname "$0")/.." || exit 1
found=0
miss() { # file, what
    found=1
    echo "check_examples: $1: $2"
}
live() { # the file without its comment lines
    grep -v -E '^[[:space:]]*#' "$1"
}
need() { # file, extended regular expression, what is missing
    grep -q -E -e "$2" < <(live "$1") || miss "$1" "$3"
}
never() { # file, extended regular expression, what is there
    if grep -q -E -e "$2" < <(live "$1"); then miss "$1" "$3"; fi
}

compose() { # file
    local f=$1 line
    # every published port is bound to this machine, and MQTT is not published
    while IFS= read -r line; do
        case "$line" in
            *8883*) miss "$f" "publishes MQTT on 8883: $line" ;;
        esac
        case "$line" in
            *'"127.0.0.1:'* | *"'127.0.0.1:"* | *'- 127.0.0.1:'*) ;;
            *) miss "$f" "a port is published to every interface, not 127.0.0.1: $line" ;;
        esac
    done < <(live "$f" | grep -E '^[[:space:]]*-[[:space:]]*["'\'']?[][0-9a-fA-F.:]*[0-9]+:[0-9]+(/(tcp|udp))?["'\'']?[[:space:]]*$')
    need "$f" '^[[:space:]]*ports:' "no ports section to check"
    need "$f" '^[[:space:]]*user:[[:space:]]*"?[1-9][0-9]*:[1-9][0-9]*"?[[:space:]]*$' "no numeric user other than root"
    need "$f" '^[[:space:]]*read_only:[[:space:]]*true[[:space:]]*$' "read_only: true is missing"
    need "$f" '^[[:space:]]*cap_drop:[[:space:]]*\[ALL\][[:space:]]*$' "cap_drop: [ALL] is missing"
    need "$f" 'no-new-privileges:true' "no-new-privileges:true is missing"
    need "$f" '^[[:space:]]*pids_limit:[[:space:]]*[1-9][0-9]*[[:space:]]*$' "pids_limit is missing"
    need "$f" '^[[:space:]]*mem_limit:[[:space:]]*[1-9]' "mem_limit is missing"
    need "$f" '^[[:space:]]*healthcheck:' "healthcheck is missing"
    never "$f" '^[[:space:]]*image:.*:latest[[:space:]]*$' "the image is :latest, not a version the reader chooses"
    never "$f" '^[[:space:]]*image:.*:edge[[:space:]]*$' "the image is :edge, the development channel"
    never "$f" '^[[:space:]]*privileged:[[:space:]]*true' "privileged: true"
    never "$f" '^[[:space:]]*(network_mode|pid|ipc):[[:space:]]*"?host' "shares the host's network, processes or memory"
    never "$f" 'docker\.sock' "mounts the Docker socket"
    never "$f" '^[[:space:]]*cap_add:' "adds a capability"
}

self_test() {
    local dir=target/check-examples good bad n=0 rule
    mkdir -p "$dir" || return 1
    good=$dir/good.yml
    bad=$dir/bad.yml
    cp deploy/compose.example.yml "$good"
    found=0
    compose "$good" >/dev/null
    if [ "$found" -ne 0 ]; then
        echo "check_examples: self-test: the example itself fails"
        return 1
    fi
    # one sed edit per rule: each must be caught
    for rule in \
        's/"127\.0\.0\.1:3000:3000"/"3000:3000"/' \
        's/"127\.0\.0\.1:3000:3000"/"0.0.0.0:3000:3000"/' \
        's/^\( *\)- "127\.0\.0\.1:3000:3000"/&\n\1- "127.0.0.1:8883:8883"/' \
        's/user: "65532:65532"/user: "0:0"/' \
        '/user: "65532:65532"/d' \
        's/read_only: true/read_only: false/' \
        '/cap_drop:/d' \
        '/no-new-privileges/d' \
        '/pids_limit:/d' \
        '/mem_limit:/d' \
        's/^\( *\)healthcheck:/\1# healthcheck:/' \
        's/\(image: .*\):CHANGE_ME/\1:latest/' \
        's/\(image: .*\):CHANGE_ME/\1:edge/' \
        's/^\( *\)read_only: true/&\n\1privileged: true/' \
        's/^\( *\)read_only: true/&\n\1network_mode: host/' \
        's/^\( *\)- \.\/data:\/data/&\n\1- \/var\/run\/docker.sock:\/var\/run\/docker.sock/' \
        's/^\( *\)read_only: true/&\n\1cap_add: [NET_ADMIN]/'; do
        n=$((n + 1))
        sed -e "$rule" "$good" >"$bad"
        if cmp -s "$good" "$bad"; then
            echo "check_examples: self-test $n changed nothing: $rule"
            return 1
        fi
        found=0
        compose "$bad" >/dev/null
        if [ "$found" -eq 0 ]; then
            echo "check_examples: self-test $n was not caught: $rule"
            return 1
        fi
    done
    rm -f "$good" "$bad"
    echo "check_examples: self-test: $n broken copies, each caught"
}

if [ "${1:-}" = self-test ]; then
    self_test
    exit $?
fi

compose deploy/compose.example.yml

# the image: a numeric user other than root, and a health check
f=Dockerfile
last_user=$(live "$f" | grep -E '^USER[[:space:]]' | tail -n 1)
case "$last_user" in
    "USER "[1-9]*) ;;
    *) miss "$f" "the last USER is not a numeric user other than root: ${last_user:-none}" ;;
esac
need "$f" '^HEALTHCHECK[[:space:]]' "HEALTHCHECK is missing"

# the chart's defaults
f=helm/values.yaml
need "$f" '^[[:space:]]*runAsNonRoot:[[:space:]]*true[[:space:]]*$' "runAsNonRoot: true is missing"
need "$f" '^[[:space:]]*runAsUser:[[:space:]]*[1-9][0-9]*[[:space:]]*$' "runAsUser is missing or root"
need "$f" '^[[:space:]]*readOnlyRootFilesystem:[[:space:]]*true[[:space:]]*$' "readOnlyRootFilesystem: true is missing"
need "$f" '^[[:space:]]*allowPrivilegeEscalation:[[:space:]]*false[[:space:]]*$' "allowPrivilegeEscalation: false is missing"
need "$f" '^[[:space:]]*drop:[[:space:]]*\[ALL\][[:space:]]*$' "capabilities drop: [ALL] is missing"
need "$f" '^[[:space:]]*type:[[:space:]]*ClusterIP[[:space:]]*$' "the service is not ClusterIP"
need "$f" '^[[:space:]]*memory:[[:space:]]*[1-9]' "no memory limit"
never "$f" '^[[:space:]]*(privileged|hostNetwork|hostPID|hostIPC):[[:space:]]*true' "privileged or shares the host"

exit "$found"
