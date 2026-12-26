#!/usr/bin/env bash
# Development environment: a PostgreSQL container of its own (siphon-dev-db, port 5442) and the
# SIPHON server on https://localhost:8100, with a certificate of its own authority. To get rid of
# the browser's warning, add data/local-ca.pem to it:
# https://siphon.securitybuffor.com/docs/setup/https/#local-certificates
#
#   scripts/dev.sh                 start everything (builds the web app the first time)
#   scripts/dev.sh --web           rebuild the web app first
#   scripts/dev.sh --stop          stop the database container (its data stays)
#   scripts/dev.sh siphon <args>   run a siphon command with the dev settings,
#                                  e.g. scripts/dev.sh siphon user create --username admin --superuser
#   scripts/dev.sh agent ['<command>']  run an agent on this machine, in data/agent and without root, so
#                                  only on ports from 1024 up. The first time it needs the command that
#                                  SIPHON shows for a new agent, in quotes.
#
# Settings live in deploy/dev.env (created on the first run, readable only by you, never
# committed). It is deliberately not a .env in the repository root, so test runs never see it.
set -euo pipefail
cd "$(dirname "$0")/.."
container=siphon-dev-db
envfile=deploy/dev.env

if [[ "${1:-}" == "--stop" ]]; then
  docker stop "$container" > /dev/null
  exit 0
fi

if [[ "${1:-}" == agent ]]; then
  cargo build -q -p siphon-agent
  agent=(${CARGO_TARGET_DIR:-target}/debug/siphon-agent --folder data/agent)
  if [[ -n "${2:-}" ]]; then
    # Only the address, the code and the key are taken from it; nothing of it is run.
    [[ "$2" =~ --\ (https?://[^\ ]+)\ ([a-z2-7-]+)(\ --pin\ \'([^\']+)\')? ]] \
      || { echo "This is not a command for a new agent." >&2; exit 1; }
    "${agent[@]}" enroll "${BASH_REMATCH[1]}" "${BASH_REMATCH[2]}" ${BASH_REMATCH[4]:+--pin "${BASH_REMATCH[4]}"}
  fi
  exec "${agent[@]}" run
fi

cargo build -q -p siphon
siphon=${CARGO_TARGET_DIR:-target}/debug/siphon

if [[ ! -f "$envfile" ]]; then
  echo "Creating $envfile with new development secrets"
  mkdir -p deploy
  (
    umask 077
    {
      "$siphon" keygen | grep -v '^#'
      cat <<'ENV'
DATABASE_URL=postgres://siphon:siphon@127.0.0.1:5442/siphon
BIND_ADDRESS=127.0.0.1:8100
ALLOWED_HOSTS=localhost,127.0.0.1
PUBLIC_URL=https://localhost:8100
LOCAL_TLS=true
MEDIA_ROOT=./data/files
BACKUP_DIR=./data/backups
FRONTEND_DIR=./web/dist
RUST_LOG=info,siphon=debug
ENV
    } > "$envfile.tmp"
    mv "$envfile.tmp" "$envfile"
  )
fi
set -a
# shellcheck source=/dev/null
source "$envfile"
set +a

if docker container inspect "$container" > /dev/null 2>&1; then
  docker start "$container" > /dev/null
else
  docker run -d --name "$container" -p 127.0.0.1:5442:5432 \
    -e POSTGRES_USER=siphon -e POSTGRES_PASSWORD=siphon -e POSTGRES_DB=siphon \
    postgres:16-alpine > /dev/null
fi
# Over TCP: while the image sets up a new database it answers on its socket only.
for _ in $(seq 60); do
  docker exec "$container" pg_isready -q -h 127.0.0.1 -U siphon && break
  sleep 0.5
done

if [[ "${1:-}" == "siphon" ]]; then
  shift
  exec "$siphon" "$@"
fi

if [[ -f web/package.json && ( "${1:-}" == "--web" || ! -f web/dist/index.html ) ]]; then
  (cd web && { [[ -d node_modules ]] || npm ci; } && npm run build)
fi

"$siphon" migrate > /dev/null
if [[ "${LOCAL_TLS:-}" == true ]]; then
  "$siphon" local-ca > data/local-ca.pem
fi
echo "SIPHON on ${PUBLIC_URL:-http://$BIND_ADDRESS} (no account yet? scripts/dev.sh siphon user create --username admin --superuser)"
exec "$siphon" serve
