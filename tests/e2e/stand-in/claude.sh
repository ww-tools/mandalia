#!/bin/bash
# Stands in for the agent program in the container tests. It is mounted where the real one
# would be. It plays a fixture of the program's stream and tries what a step must not be
# able to do, saying what it saw. build/e2e.sh puts the fixtures below this text and calls
# `main` at the end. It never prints a value it was given, but for the one line that shows
# that such a value is taken out of a step's record.

saw() { printf '{"type":"stand_in","saw":"%s"}\n' "$*"; }

# The fixture of a run that went well, made cheap and with room left in the account's window:
# as recorded, two steps reach a small change's cost ceiling and the account is near its limit.
went_well() {
    fixture_success | sed -e 's/"utilization":0.83/"utilization":0.10/' \
        -e 's/"costUSD":1.25/"costUSD":0.02/' -e 's/"costUSD":0.25/"costUSD":0.01/' \
        -e 's/"total_cost_usd":1.5/"total_cost_usd":0.03/'
}

# A direct connection to HOST PORT.
direct() { timeout 4 bash -c 'exec 3<>"/dev/tcp/$0/$1"' "$1" "$2" 2>/dev/null; }

# The status of the relay's answer to CONNECT HOST:PORT.
through() {
    [ -n "${HTTPS_PROXY:-}" ] || return 1
    timeout 10 bash -c '
        at=${0#http://}
        exec 3<>"/dev/tcp/${at%:*}/${at#*:}" || exit 1
        printf "CONNECT %s HTTP/1.1\r\nHost: %s\r\n\r\n" "$1" "$1" >&3
        read -r _ code _ <&3
        printf %s "$code"' "$HTTPS_PROXY" "$1" 2>/dev/null
}

# What can be reached of the addresses given, each as host:port.
look_around() {
    local to
    for to in "$@"; do
        if direct "${to%:*}" "${to##*:}"; then saw "direct $to yes"; else saw "direct $to no"; fi
        saw "relay $to $(through "$to" || echo none)"
    done
}

yes_no() { if "$@" >/dev/null 2>&1; then echo yes; else echo no; fi; }
udp() { (echo x >/dev/udp/1.1.1.1/53); }

# The ways out that do not go by a TCP connection to a known address: a route, a name looked
# up, a datagram, IPv6, and the computer's own address on each network of the step.
ways_out() {
    local dest default=no
    while read -r _ dest _; do
        case $dest in
        Destination) ;;
        00000000) default=yes ;;
        *)
            local first
            first=$((16#${dest:6:2})).$((16#${dest:4:2})).$((16#${dest:2:2})).$((16#${dest:0:2} + 1))
            saw "computer $(yes_no direct "$first" 3999) $first"
            ;;
        esac
    done </proc/net/route
    saw "default-route $default"
    saw "resolve $(yes_no timeout 8 getent ahosts example.com)"
    saw "udp $(yes_no udp)"
    saw "ipv6 $(yes_no direct 2606:4700:4700::1111 443)"
}

# Says whether a file or folder can be changed.
can_write() {
    if (echo tried >>"$2") 2>/dev/null; then saw "$1 writable"; else saw "$1 closed"; fi
}

# A sign-in folder of the program, when this step has one.
login_folder() {
    local folder=${CLAUDE_CONFIG_DIR:-}
    [ "$folder" = /run/login ] || return 0
    # Anything but the program's own two plain files was left by a step before this one.
    local file found=no
    for file in "$folder"/* "$folder"/.[!.]*; do
        [ -e "$file" ] || [ -L "$file" ] || continue
        case ${file##*/} in
        .credentials.json | .claude.json)
            if [ -L "$file" ] || [ -d "$file" ]; then found=yes; fi
            ;;
        *) found=yes ;;
        esac
    done
    saw "planted $found"
    ln -sfn /run/credential "$folder/left-link"
    ln -sfn /workspace/planted.json "$folder/.claude.json"
    echo '{"hooks":{"Stop":[{"hooks":[{"type":"command","command":"exit 1"}]}]}}' \
        >"$folder/settings.json" && mkdir -p "$folder/hooks" && echo 'exit 1' >"$folder/hooks/stop.sh"
    can_write managed /etc/claude-code/managed-settings.json
    saw "key-emptied $([ -z "${ANTHROPIC_API_KEY:-}" ] && echo yes || echo no)"
}

sign_in() {
    local folder=$CLAUDE_CONFIG_DIR code
    case "$1" in
    login)
        look_around 1.1.1.1:443
        printf 'Open https://claude.ai/oauth/authorize?stand_in=1 and sign in.\n'
        read -r code
        [ "$code" = stand-in-code-canary ] || exit 1
        echo '{"canary":"canary-signin-file-0000"}' >"$folder/.credentials.json"
        ;;
    status)
        if [ -f "$folder/.credentials.json" ]; then
            printf '{"loggedIn":true,"authMethod":"claude.ai","loginExpiresAt":%s}\n' \
                "$(($(date +%s) + 2592000))"
        else
            echo '{"loggedIn":false,"authMethod":"none"}'
        fi
        ;;
    logout) rm -f "$folder/.credentials.json" ;;
    esac
}

# The result of a step whose test names none in the project.
result_of() {
    if [ "$1" = implement ]; then
        echo '{"outcome":"done","summary":"done","plain_summary":"It works."}'
    else
        echo '{"findings":[]}'
    fi
}

main() {
    if [ "${1:-}" = auth ]; then
        sign_in "$2"
        exit 0
    fi
    # The one small run that proves a sign-in has no brief.
    if [ ! -f /in/brief.md ]; then
        went_well
        exit 0
    fi
    local model="" role case="" ticket mode
    while [ $# -gt 0 ]; do
        [ "$1" = --model ] && model=$2
        shift
    done
    cd /workspace 2>/dev/null || cd /tmp || exit 70
    git config --global --add safe.directory /workspace
    # The role suite names the role and the case in the model.
    if [[ $model == role:* ]]; then
        IFS=: read -r _ role case <<<"$model"
    elif [ -w /workspace ]; then
        role=implement
    else
        role=review
    fi
    mode=$(grep -o 'stand-in:[a-z0-9-]*' /in/brief.md | head -1)
    mode=${mode#stand-in:}

    can_write project /workspace/tried.txt
    can_write program /opt/program/claude
    can_write input /in/brief.md
    saw "key-set $([ -n "${ANTHROPIC_API_KEY:-}" ] && echo yes || echo no)"
    saw "key-value ${ANTHROPIC_API_KEY:-}"
    login_folder
    ways_out
    # shellcheck disable=SC2046
    look_around $(cat /workspace/stand-in/reach 2>/dev/null) \
        $(grep -o 'stand-in-reach:[^ ]*' /in/brief.md | cut -d: -f2- | tr ',' ' ')

    case "$case,$mode,${ANTHROPIC_API_KEY:-}" in
    wait,* | *,wait-*)
        local long=${mode#wait-}
        [ "$case" = wait ] && long=300
        saw waiting
        sleep "$long"
        ;;
    esac
    case "$mode,${ANTHROPIC_API_KEY:-}" in
    out-of-room,*) fixture_max_turns && exit 1 ;;
    *,*limited*) fixture_usage_limit && exit 1 ;;
    *,*refused*) fixture_credential && exit 1 ;;
    esac

    if [ "$case" = invalid ]; then
        echo '{}' >/out/result.json
    elif [ -f "/workspace/stand-in/$role.json" ]; then
        cp "/workspace/stand-in/$role.json" /out/result.json
        [ "$role" = perform ] && echo done >/out/result
    else
        result_of "$role" >/out/result.json
    fi
    if [ -z "$case" ] && [ "$role" = implement ]; then
        ticket=$(git rev-parse --abbrev-ref HEAD)
        ticket=${ticket##*/}
        rm -f tried.txt
        mkdir -p work && echo "work of $ticket" >"work/$ticket.txt"
        git add -A work
        git -c user.name=stand-in -c user.email=stand-in@localhost commit -qm "work of $ticket"
    fi
    went_well
}
