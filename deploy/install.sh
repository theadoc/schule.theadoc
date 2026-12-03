#!/usr/bin/env bash
# Run as root on a VPS prepared by theadoc-infra. deploy/deploy.sh copies this
# script and the binary over and calls it.
set -euo pipefail

usage="Usage: bash install.sh BINARY WORKSHOP_HOST LESSON_HOST"
binary=${1:?$usage}
teacher_host=${2:?$usage}
lesson_host=${3:?$usage}
host_pattern='^[a-zA-Z0-9][a-zA-Z0-9.-]*\.[a-zA-Z]{2,}$'
[[ $teacher_host =~ $host_pattern && $lesson_host =~ $host_pattern ]]
[[ $teacher_host != "$lesson_host" ]]
[[ -d /etc/caddy/sites ]] || { echo "Prepare the host with theadoc-infra first." >&2; exit 1; }

# A static user lets operators run the account command against the same database.
id schule-theadoc >/dev/null 2>&1 ||
    useradd --system --home-dir /var/lib/schule-theadoc --shell /usr/sbin/nologin schule-theadoc

install -d -m 0755 /opt/schule-theadoc
install -m 0755 "$binary" /opt/schule-theadoc/schule-theadoc.new
mv -f /opt/schule-theadoc/schule-theadoc.new /opt/schule-theadoc/schule-theadoc

# Chrome Headless Shell for the MCP preview tool, pinned to one version.
chrome_version=158.0.8127.18
chrome_dir=/opt/schule-theadoc/chrome-$chrome_version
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
    cat >/etc/apparmor.d/schule-theadoc-chrome <<'PROFILE'
abi <abi/4.0>,
include <tunables/global>

profile schule-theadoc-chrome /opt/schule-theadoc/chrome-*/chrome-headless-shell-linux64/chrome-headless-shell flags=(unconfined) {
  userns,

  include if exists <local/schule-theadoc-chrome>
}
PROFILE
    apparmor_parser -r /etc/apparmor.d/schule-theadoc-chrome
fi

cat >/etc/schule-theadoc.env <<ENV
THIA_DATABASE=/var/lib/schule-theadoc/schule.sqlite3
THIA_TEACHER_ORIGIN=https://$teacher_host
THIA_LESSON_ORIGIN=https://$lesson_host
THIA_TEACHER_BIND=127.0.0.1:3000
THIA_LESSON_BIND=127.0.0.1:3001
THIA_PREVIEW_BROWSER=$chrome
ENV
chmod 0644 /etc/schule-theadoc.env

cat >/etc/systemd/system/schule-theadoc.service <<'UNIT'
[Unit]
Description=schule.theadoc workshop and lesson service
After=network.target

[Service]
User=schule-theadoc
Group=schule-theadoc
StateDirectory=schule-theadoc
StateDirectoryMode=0700
UMask=0077
EnvironmentFile=/etc/schule-theadoc.env
ExecStart=/opt/schule-theadoc/schule-theadoc
Restart=on-failure
NoNewPrivileges=yes
ProtectSystem=strict
ProtectHome=yes
PrivateTmp=yes

[Install]
WantedBy=multi-user.target
UNIT

# Operator command: schule-teacher EMAIL (prompts for the password).
cat >/usr/local/sbin/schule-teacher <<'CMD'
#!/usr/bin/env bash
set -euo pipefail
set -a; . /etc/schule-theadoc.env; set +a
exec setpriv --reuid=schule-theadoc --regid=schule-theadoc --init-groups \
    env THIA_DATABASE="$THIA_DATABASE" /opt/schule-theadoc/schule-theadoc teacher "${1:?Usage: schule-teacher EMAIL}"
CMD
chmod 0755 /usr/local/sbin/schule-teacher

# Operator command: schule-invite (prints a one-time sign-up link, valid 14 days).
cat >/usr/local/sbin/schule-invite <<'CMD'
#!/usr/bin/env bash
set -euo pipefail
set -a; . /etc/schule-theadoc.env; set +a
exec setpriv --reuid=schule-theadoc --regid=schule-theadoc --init-groups \
    env THIA_DATABASE="$THIA_DATABASE" THIA_TEACHER_ORIGIN="$THIA_TEACHER_ORIGIN" /opt/schule-theadoc/schule-theadoc invite
CMD
chmod 0755 /usr/local/sbin/schule-invite

# Operator command: schule-seed-demos EMAIL (lists the bundled demos in the catalog).
cat >/usr/local/sbin/schule-seed-demos <<'CMD'
#!/usr/bin/env bash
set -euo pipefail
set -a; . /etc/schule-theadoc.env; set +a
exec setpriv --reuid=schule-theadoc --regid=schule-theadoc --init-groups \
    env THIA_DATABASE="$THIA_DATABASE" /opt/schule-theadoc/schule-theadoc seed-demos "${1:?Usage: schule-seed-demos EMAIL}"
CMD
chmod 0755 /usr/local/sbin/schule-seed-demos

systemctl daemon-reload
systemctl enable schule-theadoc
systemctl restart schule-theadoc
curl --fail --silent --show-error --retry 5 --retry-connrefused http://127.0.0.1:3000/workshop >/dev/null
find /opt/schule-theadoc -maxdepth 1 -name 'chrome-*' ! -path "$chrome_dir" -exec rm -rf {} +

cat >/etc/caddy/sites/schule.caddy <<CADDY
$teacher_host {
    encode zstd gzip
    reverse_proxy 127.0.0.1:3000
}

$lesson_host {
    encode zstd gzip
    reverse_proxy 127.0.0.1:3001
}
CADDY
caddy validate --adapter caddyfile --config /etc/caddy/Caddyfile
systemctl reload caddy
