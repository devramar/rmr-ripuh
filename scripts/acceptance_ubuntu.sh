#!/usr/bin/env bash
set -Eeuo pipefail

# Destructive end-to-end acceptance test for a disposable Ubuntu VM.
# The explicit opt-in prevents accidental execution on a real host.
if [[ "${RIPUH_ACCEPTANCE_DISPOSABLE:-}" != "YES" ]]; then
  echo "Refusing to run: set RIPUH_ACCEPTANCE_DISPOSABLE=YES on a disposable Ubuntu VM." >&2
  exit 2
fi
if [[ "$(id -u)" -ne 0 ]]; then
  echo "Run this acceptance test as root." >&2
  exit 2
fi
if [[ ! -r /etc/os-release ]]; then
  echo "Unable to identify operating system." >&2
  exit 2
fi
# shellcheck disable=SC1091
source /etc/os-release
if [[ "${ID:-}" != "ubuntu" ]]; then
  echo "This acceptance test currently supports Ubuntu only; found ${ID:-unknown}." >&2
  exit 2
fi

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
SOURCE_ROOT="$(cd -- "$SCRIPT_DIR/.." && pwd)"
if [[ -x "$SCRIPT_DIR/INSTALL" && -x "$SCRIPT_DIR/ripuh" ]]; then
  default_package_dir="$SCRIPT_DIR"
else
  default_package_dir="$SOURCE_ROOT"
fi
PACKAGE_DIR="${1:-$default_package_dir}"
INSTALL="$PACKAGE_DIR/INSTALL"
RIPUH_BIN="$PACKAGE_DIR/ripuh"
RIPUH_PRIV="$PACKAGE_DIR/ripuh-priv"
RIPUH_HOST="$PACKAGE_DIR/ripuh-host"

if [[ ! -x "$INSTALL" || ! -x "$RIPUH_BIN" || ! -x "$RIPUH_PRIV" || ! -x "$RIPUH_HOST" ]]; then
  echo "Expected INSTALL, ripuh, ripuh-host, and ripuh-priv under: $PACKAGE_DIR" >&2
  echo "Run this against an extracted server distribution directory." >&2
  exit 2
fi

case "$(uname -m)" in
  x86_64) runtime="linux-x64" ;;
  aarch64|arm64) runtime="linux-arm64" ;;
  *) echo "Unsupported acceptance-test architecture: $(uname -m)" >&2; exit 2 ;;
esac

work="$(mktemp -d /tmp/ripuh-acceptance.XXXXXX)"
cleanup() {
  rm -rf "$work"
}
trap cleanup EXIT

make_artifact() {
  local version="$1"
  local dir="$work/artifact-$version"
  mkdir -p "$dir"
  cat > "$dir/acceptance-app" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
# Exercise conventional user paths under the actual service identity.
mkdir -p "$HOME/.config/ripuh-acceptance"
if touch ./must-not-write 2>/dev/null; then exit 1; fi
printf '%s\n' "$PWD" > "$HOME/.config/ripuh-acceptance/cwd"
printf 'started\n' >> "$HOME/.config/ripuh-acceptance/starts"
exec sleep infinity
EOF
  if [[ "${2:-}" == "fail" ]]; then
    cat > "$dir/acceptance-app" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
marker="$HOME/.config/ripuh-acceptance/failed-once"
if [[ ! -e "$marker" ]]; then
  touch "$marker"
  sleep 3
  exit 7
fi
exec sleep infinity
EOF
  fi
  chmod 0755 "$dir/acceptance-app"
  cat > "$dir/artifact.json" <<EOF
{
  "schema": 1,
  "application": "acceptance-app",
  "version": "$version",
  "createdUtc": "2026-01-01T00:00:00Z",
  "runtime": "$runtime",
  "configuration": "Release"
}
EOF
  local archive="$work/acceptance-app_${version}_${runtime}.tar.gz"
  tar -C "$dir" -czf "$archive" artifact.json acceptance-app
  sha256sum "$archive" > "$archive.sha256"
  printf '%s\n' "$archive"
}

version_one="2099-01-01_0001"
version_two="2099-01-01_0002"
make_artifact "$version_one" >/dev/null
artifact_two="$(make_artifact "$version_two")"

cat > "$work/acceptance-app.toml" <<EOF
schema = 1
name = "acceptance-app"
description = "RIPUH disposable-host acceptance application"
install_root = "/opt/ripuh/apps/acceptance-app"
entrypoint = "acceptance-app"
service_user = "ripuh-acceptance-app"
environment_file = "/etc/ripuh/env/acceptance-app.env"
keep_releases = 3
EOF

echo "[1/8] Installing RIPUH on clean/disposable Ubuntu host"
"$INSTALL" --skip-system-upgrade
ripuh doctor

echo "[2/8] Registering acceptance application"
ripuh service add acceptance-app --from "$work/acceptance-app.toml" --non-interactive
ripuh service list | grep -F 'acceptance-app'
ripuh acceptance-app config show > "$work/config-new.toml"
ripuh acceptance-app config > "$work/config-legacy.toml"
cmp "$work/config-new.toml" "$work/config-legacy.toml"

home=/var/lib/ripuh/homes/acceptance-app
report="$home/.config/ripuh-acceptance/cwd"
wait_for_probe() {
  local version="$1" expected_starts="$2"
  for attempt in {1..30}; do
    if [[ -f "$report" && -f "$home/.config/ripuh-acceptance/starts" ]] \
      && [[ "$(cat "$report")" == "/opt/ripuh/apps/acceptance-app/releases/$version" ]] \
      && [[ "$(wc -l < "$home/.config/ripuh-acceptance/starts")" -ge "$expected_starts" ]]; then
      return 0
    fi
    sleep 1
  done
  echo "Runtime probe failed to report $version after $expected_starts starts" >&2
  return 1
}

echo "[3/8] Deploying manually and through sandboxed automatic ingress"
# Exercise the native hierarchical upload command with a plain build archive
# through stdin, using the existing privileged deployment boundary.
tar -C "$work/artifact-$version_one" -czf - acceptance-app |
  ripuh acceptance-app upload - --version "$version_one"
wait_for_probe "$version_one" 1
# Exercise the real systemd.path / sandboxed updater, not just the manual
# root-side deployment path. The ready marker is published last.
systemctl is-active --quiet ripuh-updater.path
base="$(basename "$artifact_two" .tar.gz)"
install -o deploy -g deploy -m 0640 "$artifact_two" "/srv/ripuh/incoming/payloads/$base.tar.gz"
install -o deploy -g deploy -m 0640 "$artifact_two.sha256" "/srv/ripuh/incoming/payloads/$base.tar.gz.sha256"
install -o deploy -g deploy -m 0640 /dev/null "/srv/ripuh/incoming/ready/$base.ready"
if ! wait_for_probe "$version_two" 2; then
  ripuh acceptance-app status || true
  journalctl -u ripuh-updater.service -n 100 --no-pager || true
  exit 1
fi
# The probe can report before the updater releases the per-app transaction lock.
for attempt in {1..30}; do
  if ripuh acceptance-app version current > "$work/versions.txt" 2>/dev/null; then break; fi
  sleep 1
done
grep -F "Selected release: $version_two" "$work/versions.txt"
[[ "$(cat /opt/ripuh/apps/acceptance-app/active-release)" == "$version_two" ]]
[[ -z "$(find /opt/ripuh/apps/acceptance-app/releases -maxdepth 1 -name '.stage-*' -print -quit)" ]]

echo "[4/8] Selecting the first release without restart, then activating it"
old_pid="$(systemctl show -p MainPID --value ripuh-acceptance-app.service)"
ripuh acceptance-app version set "$version_one"
[[ "$(systemctl show -p MainPID --value ripuh-acceptance-app.service)" == "$old_pid" ]]
[[ "$(cat "$report")" == "/opt/ripuh/apps/acceptance-app/releases/$version_two" ]]
ripuh acceptance-app version current | grep -F "Selected release: $version_one"
ripuh acceptance-app version list | grep -F "Running release:  $version_two"
ripuh acceptance-app prune
[[ -d "/opt/ripuh/apps/acceptance-app/releases/$version_two" ]]
ripuh acceptance-app version set "$version_one" --restart-now
current="$(cat /opt/ripuh/apps/acceptance-app/active-release)"
[[ "$current" == "$version_one" ]] || {
  echo "Rollback did not activate $version_one: $current" >&2
  exit 1
}

wait_for_probe "$version_one" 3
# The stop callback must attribute the old process to version_two, not the
# already changed activation marker. The running process remains the app PID.
ripuh acceptance-app version current | grep -F 'Running identity: recorded native invocation'
ripuh acceptance-app version list > "$work/execution-versions.txt"
grep -E "^$version_one[[:space:]].*[[:space:]]Yes[[:space:]]+Stopped[[:space:]]+-[[:space:]]*$" "$work/execution-versions.txt"
grep -E "^$version_two[[:space:]].*[[:space:]]No[[:space:]]+Stopped[[:space:]]+-[[:space:]]*$" "$work/execution-versions.txt"
# The application cannot forge execution data or its launch binding.
if runuser -u ripuh-acceptance-app -- test -w /opt/ripuh/apps/acceptance-app/execution-current.json ||
   runuser -u ripuh-acceptance-app -- test -w "/opt/ripuh/apps/acceptance-app/execution-history/$version_one.json"; then
  echo "Application can modify trusted execution metadata" >&2
  exit 1
fi
[[ "$(stat -c %a "$home")" == 700 ]]
[[ ! -e /opt/ripuh/apps/acceptance-app/releases/$version_one/must-not-write ]]

# Fail once and let the native Restart=always policy launch a new invocation.
# Its running state must not erase the previous completed failure/exit code.
version_three="2099-01-01_0003"
artifact_three="$(make_artifact "$version_three" fail)"
ripuh acceptance-app deploy "$artifact_three" --checksum "$artifact_three.sha256"
for attempt in {1..30}; do
  ripuh acceptance-app version list > "$work/execution-versions.txt"
  if grep -E "^$version_three[[:space:]].*[[:space:]]Yes[[:space:]]+Failed[[:space:]]+7[[:space:]]*$" "$work/execution-versions.txt"; then break; fi
  sleep 1
done
grep -E "^$version_three[[:space:]].*[[:space:]]Yes[[:space:]]+Failed[[:space:]]+7[[:space:]]*$" "$work/execution-versions.txt"
# Check that the completed failure survives another observation while running.
sleep 1
ripuh acceptance-app version list | grep -E "^$version_three[[:space:]].*[[:space:]]Yes[[:space:]]+Failed[[:space:]]+7[[:space:]]*$"
ripuh acceptance-app version set "$version_one" --restart-now
wait_for_probe "$version_one" 4

echo "[5/8] Removing only the control plane"
ripuh uninstall
systemctl is-active --quiet ripuh-acceptance-app.service
[[ -d /opt/ripuh/apps/acceptance-app/releases/$version_one ]]

echo "[6/8] Reinstalling over preserved application state"
"$INSTALL" --skip-system-upgrade
ripuh doctor
systemctl is-active --quiet ripuh-acceptance-app.service

echo "[7/8] Exercising full purge"
ripuh uninstall --purge
[[ ! -e /etc/ripuh ]]
[[ ! -e /var/lib/ripuh ]]
[[ ! -e /srv/ripuh ]]
[[ ! -e /opt/ripuh/apps/acceptance-app ]]
! id -u deploy >/dev/null 2>&1
! id -u updater >/dev/null 2>&1
! systemctl list-unit-files ripuh-updater.path --no-legend 2>/dev/null | grep -q ripuh-updater.path

echo "[8/8] Acceptance test passed"
