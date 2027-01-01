#!/usr/bin/env bash
# Formatting, clippy and all Rust tests, with a throwaway PostgreSQL in Docker.
#
#   scripts/test.sh                        everything
#   scripts/test.sh -p siphon-http audit   arguments are passed to cargo test
#
# Every test creates its own database. The container is removed at the end, also after a failure.
# Set TEST_DATABASE_URL to use a PostgreSQL that runs already.
set -euo pipefail
cd "$(dirname "$0")/.."

if [[ -z "${TEST_DATABASE_URL:-}" ]]; then
  name="siphon-test-$$"
  trap 'docker rm -f "$name" >/dev/null 2>&1 || true' EXIT
  docker run -d --name "$name" -e POSTGRES_PASSWORD=test -p 127.0.0.1::5432 \
    --tmpfs /var/lib/postgresql/data postgres:16-alpine \
    -c fsync=off -c max_connections=400 >/dev/null
  port="$(docker port "$name" 5432/tcp | head -1 | sed 's/.*://')"
  for _ in $(seq 60); do
    # The first start restarts once after initialising: ask over TCP, which works only afterwards.
    docker exec "$name" pg_isready -q -h 127.0.0.1 -U postgres && break
    sleep 0.5
  done
  docker exec "$name" pg_isready -q -h 127.0.0.1 -U postgres || { echo "PostgreSQL did not start" >&2; exit 1; }
  export TEST_DATABASE_URL="postgres://postgres:test@127.0.0.1:$port/postgres"
fi

cargo fmt --all --check
# Clippy has its own build folder, so it can run beside the tests instead of before them.
CARGO_TARGET_DIR=target/clippy cargo clippy --locked --workspace --all-targets --quiet -- -D warnings &
clippy=$!
tests=0
[[ $# -gt 0 ]] || set -- --workspace
cargo test --locked --no-fail-fast "$@" || tests=$?
wait "$clippy" || { echo "clippy found problems, see above" >&2; exit 1; }
exit "$tests"
