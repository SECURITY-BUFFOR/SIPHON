#!/usr/bin/env bash
# Browser tests: checks and builds the web app, the server and the agent, starts the server with a throwaway
# database, creates administrators and runs Playwright. The tests start agents of their own.
#
#   scripts/e2e.sh                       everything
#   scripts/e2e.sh company engagement    arguments are passed to playwright test
#
# Uses /usr/bin/chromium, or the browser in CHROMIUM_PATH. Stops only what it started.
# Do not start or stop other containers meanwhile (scripts/test.sh, scripts/install-test.sh):
# Chromium drops its connections when a network interface appears.
set -euo pipefail
cd "$(dirname "$0")/.."

export CHROMIUM_PATH="${CHROMIUM_PATH:-/usr/bin/chromium}"
[[ -x "$CHROMIUM_PATH" ]] || { echo "Chromium not found: set CHROMIUM_PATH" >&2; exit 1; }
work="$(mktemp -d)" name="siphon-e2e-$$" mailbox="siphon-e2e-mailbox-$$" server=""
clean_up() {
  local status=$?
  if [[ -n "$server" ]]; then
    kill "$server" 2>/dev/null && wait "$server" 2>/dev/null || true
  fi
  if [[ $status -ne 0 && -s "$work/server.log" ]]; then
    echo "---- end of the server's log" >&2
    tail -20 "$work/server.log" >&2
  fi
  docker rm -f "$name" "$mailbox" >/dev/null 2>&1 || true
  rm -rf "$work"
}
trap clean_up EXIT

docker run -d --name "$name" -e POSTGRES_PASSWORD=test -p 127.0.0.1::5432 \
  --tmpfs /var/lib/postgresql/data postgres:16-alpine -c fsync=off >/dev/null
# A mailbox for every address, with a certificate from an authority of the client.
mkdir -m 755 "$work/ssl"
openssl req -x509 -newkey rsa:2048 -nodes -days 30 -subj "/CN=Acme CA" \
  -keyout "$work/ca.key" -out "$work/ca.pem" 2>/dev/null
openssl req -newkey rsa:2048 -nodes -subj "/CN=localhost" \
  -keyout "$work/ssl/tls.key" -out "$work/tls.csr" 2>/dev/null
openssl x509 -req -in "$work/tls.csr" -CA "$work/ca.pem" -CAkey "$work/ca.key" -days 30 \
  -extfile <(echo "subjectAltName=DNS:localhost") -out "$work/ssl/tls.crt" 2>/dev/null
# The mail server runs as another user. The key is only for this run.
chmod 644 "$work/ssl/"*
docker run -d --name "$mailbox" -e USER_PASSWORD=Mailbox-pass-1 -p 127.0.0.1::31993 \
  -v "$work/ssl:/etc/dovecot/ssl:ro" --tmpfs /srv/vmail:mode=1777 dovecot/dovecot:2.4.2 >/dev/null
cargo build -q -p siphon -p siphon-agent &
build=$!
[[ -d web/node_modules ]] || (cd web && npm ci --no-audit --no-fund)
(cd web && npm run typecheck) >"$work/types.log" 2>&1 &
types=$!
(cd web && npm run build) >"$work/web.log" 2>&1 \
  || { cat "$work/web.log" >&2; echo "The web app could not be built." >&2; exit 1; }
wait "$types" || { cat "$work/types.log" >&2; echo "The web app has type errors." >&2; exit 1; }
wait "$build"
siphon="${CARGO_TARGET_DIR:-target}/debug/siphon"

for _ in $(seq 60); do
  # Over TCP: while the image sets up a new database it answers on its socket only.
  docker exec "$name" pg_isready -q -h 127.0.0.1 -U postgres && break
  sleep 0.5
done
free_port() { python3 -c 'import socket; s = socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])'; }
port="$(free_port)"
"$siphon" keygen | grep -v '^#' > "$work/env"
set -a
# shellcheck source=/dev/null
source "$work/env"
DATABASE_URL="postgres://postgres:test@127.0.0.1:$(docker port "$name" 5432/tcp | head -1 | sed 's/.*://')/postgres"
BIND_ADDRESS="127.0.0.1:$port" ALLOWED_HOSTS=127.0.0.1
UPDATE_CHECK=false MEDIA_ROOT="$work/files" BACKUP_DIR="$work/backups" FRONTEND_DIR="$PWD/web/dist" RUST_LOG=info
SIPHON_E2E_URL="http://127.0.0.1:$port" PUBLIC_URL="http://127.0.0.1:$port"
E2E_AGENT="$(realpath "${CARGO_TARGET_DIR:-target}/debug/siphon-agent")"
E2E_USERNAME=admin E2E_PASSWORD="Browser-Test-$(head -c 6 /dev/urandom | od -An -tx1 | tr -d ' \n')"
E2E_BACKUP_KEY="$BACKUP_KEY"
E2E_MAILBOX_PORT="$(docker port "$mailbox" 31993/tcp | head -1 | sed 's/.*://')"
E2E_MAILBOX_PASSWORD=Mailbox-pass-1 E2E_MAILBOX_CA="$work/ca.pem"
set +a

"$siphon" serve --migrate >"$work/server.log" 2>&1 &
server=$!
for _ in $(seq 60); do
  curl -fsS "$SIPHON_E2E_URL/api/public/utils/healthcheck" >/dev/null 2>&1 && break
  kill -0 "$server" 2>/dev/null || { echo "The server did not start." >&2; exit 1; }
  sleep 0.5
done
# One for each worker of Playwright: all tests together sign in more often than one account may.
people=()
for n in 0 1 2 3 4 5; do
  SIPHON_PASSWORD="$E2E_PASSWORD" "$siphon" user create --username "$E2E_USERNAME-$n" --superuser >/dev/null 2>&1 &
  people+=($!)
done
wait "${people[@]}"

cd web
npx playwright test "$@"
