#!/usr/bin/env bash
# Run as root on an Ubuntu VPS. deploy/deploy.sh copies this script and the
# binary over and calls it. Other Caddy sites on the host stay untouched.
set -euo pipefail

usage="Usage: bash ubuntu.sh BINARY WORKSHOP_HOST LESSON_HOST"
binary=${1:?$usage}
teacher_host=${2:?$usage}
lesson_host=${3:?$usage}
host_pattern='^[a-zA-Z0-9][a-zA-Z0-9.-]*\.[a-zA-Z]{2,}$'
[[ $teacher_host =~ $host_pattern && $lesson_host =~ $host_pattern ]]
[[ $teacher_host != "$lesson_host" ]]

if ! command -v caddy >/dev/null; then
    export DEBIAN_FRONTEND=noninteractive
    apt-get update
    apt-get install -y caddy curl
fi

# A static user lets operators run the account command against the same database.
id thia-interaktiv >/dev/null 2>&1 ||
    useradd --system --home-dir /var/lib/thia-interaktiv --shell /usr/sbin/nologin thia-interaktiv

install -d -m 0755 /opt/thia-interaktiv
install -m 0755 "$binary" /opt/thia-interaktiv/thia-interaktiv.new
mv -f /opt/thia-interaktiv/thia-interaktiv.new /opt/thia-interaktiv/thia-interaktiv

# Chrome Headless Shell for the MCP preview tool, pinned to one version.
chrome_version=158.0.8127.18
chrome_dir=/opt/thia-interaktiv/chrome-$chrome_version
chrome=$chrome_dir/chrome-headless-shell-linux64/chrome-headless-shell
if [[ ! -x $chrome ]]; then
    export DEBIAN_FRONTEND=noninteractive
    apt-get update
    # Ubuntu 24.04 renamed some libraries with a t64 suffix; take whichever exists.
    packages=(unzip fonts-liberation fonts-dejavu-core)
    for choices in "libasound2t64 libasound2" "libatk1.0-0t64 libatk1.0-0" \
        "libatk-bridge2.0-0t64 libatk-bridge2.0-0" "libatspi2.0-0t64 libatspi2.0-0" \
        "libglib2.0-0t64 libglib2.0-0" libdbus-1-3 libdrm2 libexpat1 libgbm1 libnspr4 libnss3 \
        libudev1 libx11-6 libxcb1 libxcomposite1 libxdamage1 libxext6 libxfixes3 libxi6 \
        libxkbcommon0 libxrandr2 libxrender1 libxres1; do
        for package in $choices; do
            if apt-cache show "$package" >/dev/null 2>&1; then
                packages+=("$package")
                break
            fi
        done
    done
    apt-get install -y --no-install-recommends "${packages[@]}"
    download=$(mktemp -d)
    curl --fail --silent --show-error --location --output "$download/shell.zip" \
        "https://storage.googleapis.com/chrome-for-testing-public/$chrome_version/linux64/chrome-headless-shell-linux64.zip"
    unzip -q "$download/shell.zip" -d "$download"
    rm -rf "$chrome_dir"
    install -d -m 0755 "$chrome_dir"
    mv "$download/chrome-headless-shell-linux64" "$chrome_dir/"
    rm -rf "$download"
fi

# Ubuntu 23.10+ only grants Chromium's sandbox its user namespaces through a profile.
if [[ -e /etc/apparmor.d/abi/4.0 ]] && command -v apparmor_parser >/dev/null; then
    cat >/etc/apparmor.d/thia-interaktiv-chrome <<'PROFILE'
abi <abi/4.0>,
include <tunables/global>

profile thia-interaktiv-chrome /opt/thia-interaktiv/chrome-*/chrome-headless-shell-linux64/chrome-headless-shell flags=(unconfined) {
  userns,

  include if exists <local/thia-interaktiv-chrome>
}
PROFILE
    apparmor_parser -r /etc/apparmor.d/thia-interaktiv-chrome
fi

cat >/etc/thia-interaktiv.env <<ENV
THIA_DATABASE=/var/lib/thia-interaktiv/interaktiv.sqlite3
THIA_TEACHER_ORIGIN=https://$teacher_host
THIA_LESSON_ORIGIN=https://$lesson_host
THIA_TEACHER_BIND=127.0.0.1:3000
THIA_LESSON_BIND=127.0.0.1:3001
THIA_PREVIEW_BROWSER=$chrome
ENV
chmod 0644 /etc/thia-interaktiv.env

cat >/etc/systemd/system/thia-interaktiv.service <<'UNIT'
[Unit]
Description=Thia Interaktiv workshop and lesson service
After=network.target

[Service]
User=thia-interaktiv
Group=thia-interaktiv
StateDirectory=thia-interaktiv
StateDirectoryMode=0700
UMask=0077
EnvironmentFile=/etc/thia-interaktiv.env
ExecStart=/opt/thia-interaktiv/thia-interaktiv
Restart=on-failure
NoNewPrivileges=yes
ProtectSystem=strict
ProtectHome=yes
PrivateTmp=yes

[Install]
WantedBy=multi-user.target
UNIT

# Operator command: thia-interaktiv-teacher EMAIL (prompts for the password).
cat >/usr/local/sbin/thia-interaktiv-teacher <<'CMD'
#!/usr/bin/env bash
set -euo pipefail
set -a; . /etc/thia-interaktiv.env; set +a
exec setpriv --reuid=thia-interaktiv --regid=thia-interaktiv --init-groups \
    env THIA_DATABASE="$THIA_DATABASE" /opt/thia-interaktiv/thia-interaktiv teacher "${1:?Usage: thia-interaktiv-teacher EMAIL}"
CMD
chmod 0755 /usr/local/sbin/thia-interaktiv-teacher

# Operator command: thia-interaktiv-seed-demos EMAIL (lists the bundled demos in the catalog).
cat >/usr/local/sbin/thia-interaktiv-seed-demos <<'CMD'
#!/usr/bin/env bash
set -euo pipefail
set -a; . /etc/thia-interaktiv.env; set +a
exec setpriv --reuid=thia-interaktiv --regid=thia-interaktiv --init-groups \
    env THIA_DATABASE="$THIA_DATABASE" /opt/thia-interaktiv/thia-interaktiv seed-demos "${1:?Usage: thia-interaktiv-seed-demos EMAIL}"
CMD
chmod 0755 /usr/local/sbin/thia-interaktiv-seed-demos

systemctl daemon-reload
systemctl enable thia-interaktiv
systemctl restart thia-interaktiv
curl --fail --silent --show-error --retry 5 --retry-connrefused http://127.0.0.1:3000/workshop >/dev/null
find /opt/thia-interaktiv -maxdepth 1 -name 'chrome-*' ! -path "$chrome_dir" -exec rm -rf {} +

# Keep this site in its own file and import it from the main Caddyfile.
install -d -m 0755 /etc/caddy/conf.d
site=$(mktemp)
trap 'rm -f "$site"' EXIT
cat >"$site" <<CADDY
$teacher_host {
    reverse_proxy 127.0.0.1:3000
}

$lesson_host {
    reverse_proxy 127.0.0.1:3001
}
CADDY
import='import /etc/caddy/conf.d/*.caddy'
touch /etc/caddy/Caddyfile
grep -qxF "$import" /etc/caddy/Caddyfile || printf '\n%s\n' "$import" >>/etc/caddy/Caddyfile
install -m 0644 "$site" /etc/caddy/conf.d/thia-interaktiv.caddy
if ! caddy validate --adapter caddyfile --config /etc/caddy/Caddyfile; then
    rm -f /etc/caddy/conf.d/thia-interaktiv.caddy
    exit 1
fi
systemctl enable --now caddy
systemctl reload caddy
