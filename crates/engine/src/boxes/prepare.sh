#!/bin/sh
set -eu
export DEBIAN_FRONTEND=noninteractive LC_ALL=C
apt-get update -qq

available() {
    apt-cache policy "$1" | grep -Eq 'Candidate: [0-9]'
}

set -- sudo git curl ca-certificates python3 procps xz-utils
for package in docker.io docker-cli docker-buildx build-essential python3-venv python3-pip gh ripgrep jq unzip; do
    if available "$package"; then set -- "$@" "$package"; fi
done
for package in docker-compose-v2 docker-compose; do
    if available "$package"; then set -- "$@" "$package"; break; fi
done
for package in libasound2t64 libasound2; do
    if available "$package"; then set -- "$@" "$package"; break; fi
done
apt-get install -y --no-install-recommends "$@"
apt-get clean

# https://nodejs.org/dist/v24.24.0/SHASUMS256.txt
version=v24.24.0
case "$(uname -m)" in
    x86_64) arch=x64; sha=e18f625c59096773a08eabc889e41a9b44a265478ca3ad36441b66f8216dde17 ;;
    aarch64|arm64) arch=arm64; sha=1d72b6c0f94bed300f455af7a57c373b1b899cf6768c51176b336a200db5de31 ;;
    *) exit 1 ;;
esac
archive=$(mktemp)
trap 'rm -f "$archive"' EXIT
curl -fsSL --retry 2 --max-time 90 "https://nodejs.org/dist/$version/node-$version-linux-$arch.tar.xz" -o "$archive"
printf '%s  %s\n' "$sha" "$archive" | sha256sum -c -
tar -xJf "$archive" -C /usr/local --strip-components=1 --no-same-owner
/usr/local/bin/corepack enable

if ! id wavex >/dev/null 2>&1; then
    if id ubuntu >/dev/null 2>&1 && [ "$(id -u ubuntu)" = 1000 ]; then
        usermod -l wavex -d /home/wavex -m ubuntu
    elif getent passwd 1000 >/dev/null; then
        useradd -m -o -u 1000 -s /bin/bash wavex
    else
        useradd -m -u 1000 -s /bin/bash wavex
    fi
fi
printf 'wavex ALL=(ALL) NOPASSWD: ALL\n' >/etc/sudoers.d/wavex
chmod 440 /etc/sudoers.d/wavex
install -d -m 700 -o wavex /home/wavex/.wavex
install -d -m 700 /root/box
if ! getent group docker >/dev/null; then groupadd --system docker; fi
home=/home/wavex
install -d -m 755 -o wavex -g "$(id -gn wavex)" "$home/.local" "$home/.local/bin"
cat >/etc/profile.d/wavex-box.sh <<'PROFILE'
if [ "$HOME" = /home/wavex ]; then
    export PATH="$HOME/.local/bin:$HOME/.cursor/bin:$PATH"
    export npm_config_prefix="$HOME/.local"
fi
PROFILE

cd "$home"
bake() {
    runuser -u wavex -- env -i HOME="$home" USER=wavex LOGNAME=wavex SHELL=/bin/bash \
        PATH="$home/.local/bin:/usr/local/bin:/usr/bin:/bin" npm_config_prefix="$home/.local" \
        CI=1 NONINTERACTIVE=1 TERM=dumb timeout -k 5 150 bash -o pipefail -c "$1" >/dev/null 2>&1 ||
        printf '%s will be installed when first used.\n' "$2"
}

bake 'curl -fsSL https://claude.ai/install.sh | bash' 'Claude Code' &
claude=$!
bake 'curl -fsSL https://chatgpt.com/codex/install.sh | sh' 'Codex' &
codex=$!
wait "$claude"
wait "$codex"
