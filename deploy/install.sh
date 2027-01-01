#!/usr/bin/env bash
# Installs SIPHON with Docker Compose: makes secrets, builds or downloads the image, starts
# everything and creates the first administrator.
#
#   deploy/install.sh [--host siphon.example.com] [--port 127.0.0.1:8100]
#                     [--image registry.example.com/siphon:1.0.0] [--proxy | --local | --no-tls]
#
# Asks for the name under which people open SIPHON, unless --host has it. Offers to install Docker when
# it is missing or too old.
# A TLS reverse proxy belongs in front of SIPHON. --proxy sets one up (deploy/proxy), with the
# certificate in deploy/proxy/certs or an example. Without it, use your own.
# With --local, SIPHON answers HTTPS itself with a certificate of its own: for one machine or a
# closed network. --no-tls is for trying SIPHON out without either.
# The administrator is asked for, or read from SIPHON_ADMIN and SIPHON_PASSWORD.
set -euo pipefail
cd "$(dirname "$0")"
source ./lib.sh

HOST="" PORT="127.0.0.1:8100" IMAGE="" TLS=true LOCAL=false PROXY=false
while [[ $# -gt 0 ]]; do
  case "$1" in
    --host) HOST="${2:?--host needs a name}"; shift 2 ;;
    --port) PORT="${2:?--port needs an address}"; shift 2 ;;
    --image) IMAGE="${2:?--image needs a name}"; shift 2 ;;
    --no-tls) TLS=false; shift ;;
    --local) LOCAL=true; shift ;;
    --proxy) PROXY=true; shift ;;
    -h|--help) sed -n '2,14s/^# \?//p' "${0##*/}"; exit 0 ;;
    *) echo "unknown option $1" >&2; exit 2 ;;
  esac
done

# host_problem: why SIPHON cannot be opened under $HOST, or nothing.
host_problem() {
  if [[ -z "$HOST" ]]; then
    echo "Pass --host <the name people open SIPHON under>."
  elif [[ ! "$HOST" =~ ^([A-Za-z0-9._-]+|\[[0-9A-Fa-f:.]+\])$ ]]; then
    echo "Pass only the name, without https://, port and path: --host siphon.example.com"
  elif [[ "$HOST" == example.com || "$HOST" == *.example.com ]]; then
    echo "$HOST is the example from the guide. Pass the name under which people will open SIPHON."
  elif $PROXY && ! is_name "$HOST"; then
    echo "The proxy needs a full name such as siphon.example.com, not \"$HOST\"."
  fi
}
if [[ ! -t 0 && -n "$(host_problem)" ]]; then
  host_problem >&2
  exit 2
fi
if $LOCAL && ! $TLS; then
  echo "Pass either --local or --no-tls, not both." >&2
  exit 2
fi
if $PROXY && { $LOCAL || ! $TLS; }; then
  echo "Pass --proxy without --local and --no-tls: the proxy answers HTTPS." >&2
  exit 2
fi
if [[ -z "$IMAGE" && ! -e ../Dockerfile ]]; then
  # The archive of a release has no source.
  IMAGE="ghcr.io/security-buffor/siphon:$(version_here)"
  echo "There is no source here to build from, so this installs $IMAGE."
fi
if [[ -n "$IMAGE" ]]; then require_docker; else require_docker build; fi
if [[ -s app.env ]]; then
  echo "SIPHON is installed already (deploy/app.env exists). Use deploy/update.sh to update it." >&2
  echo "To finish an interrupted installation: cd deploy && docker compose up -d, then" >&2
  echo "  docker compose exec siphon siphon user create --username <name> --superuser" >&2
  if [[ -e proxy/.env ]]; then
    echo "and for the proxy in front of it:" >&2
    echo "  cd deploy/proxy && docker compose up -d --wait" >&2
  fi
  exit 1
fi
project="${COMPOSE_PROJECT_NAME:-siphon}"
# An installation that was interrupted here leaves .env, an empty app.env and an empty volume.
if [[ ! ( -s .env && -e app.env ) ]] && docker volume inspect "${project}_db-data" > /dev/null 2>&1; then
  cat >&2 <<MSG
This machine has the database of another SIPHON (Docker volume ${project}_db-data).
To go on with it, put its deploy/.env and deploy/app.env back here, then run deploy/update.sh.
For a second SIPHON beside it, give this one another name: COMPOSE_PROJECT_NAME=${project}2 deploy/install.sh
If nobody needs it, remove it first: docker volume rm ${project}_db-data ${project}_app-data
MSG
  exit 1
fi

while [[ -n "$(host_problem)" ]]; do
  [[ -z "$HOST" ]] || host_problem >&2
  read -rp "Name under which people will open SIPHON, such as siphon.your-company.com: " HOST
done

number="${PORT##*:}" address=""
[[ "$PORT" != *:* ]] || address="${PORT%:*}"
if [[ ! "$number" =~ ^[0-9]{1,5}$ ]]; then
  echo "\"$PORT\" is not a port. Pass --port 8100 or --port 127.0.0.1:8100." >&2
  exit 2
elif port_taken "$number" "$(tr -d '[]' <<< "$address")"; then
  echo "Another program uses port $number. End it, or choose another one for SIPHON: --port 127.0.0.1:$((number + 1))" >&2
  exit 1
fi

# The proxy uses what is in deploy/proxy/.env and deploy/proxy/certs already.
HTTP_PORT="$(get_env proxy/.env HTTP_PORT)" HTTPS_PORT="$(get_env proxy/.env HTTPS_PORT)"
HTTP_PORT="${HTTP_PORT:-80}" HTTPS_PORT="${HTTPS_PORT:-443}"
# with_proxy <arguments of docker compose>
with_proxy() { (cd proxy && COMPOSE_PROJECT_NAME="$project-proxy" docker compose "$@"); }

# Everything that can go wrong with the proxy later, while nothing is written yet.
check_proxy() {
  local number name host problem
  command -v openssl > /dev/null || { echo "openssl is required for --proxy." >&2; exit 1; }
  for number in "$HTTP_PORT" "$HTTPS_PORT"; do
    if [[ ! "$number" =~ ^[0-9]{1,5}$ ]]; then
      echo "\"$number\" is not a port. Change it in deploy/proxy/.env." >&2
      exit 1
    fi
    if port_taken "$number" "$(get_env proxy/.env BIND)"; then
      echo "Another program uses port $number, which the proxy needs. End it, or set HTTP_PORT and" >&2
      echo "HTTPS_PORT in deploy/proxy/.env (see .env.example there)." >&2
      exit 1
    fi
  done
  for name in siphon axiom; do
    host="$(get_env proxy/.env "${name^^}_HOST")"
    [[ $name == axiom ]] || host="$HOST"
    # Without a .pem it gets an example certificate, also for a key that is there.
    [[ -n "$host" && -z "$(get_env proxy/.env "${name^^}_LETSENCRYPT")" && -e "proxy/certs/$name.pem" ]] || continue
    problem="$(certificate_problem "proxy/certs/$name.pem" "proxy/certs/$name.key" "$host")"
    if [[ -n "$problem" ]]; then
      echo "The proxy cannot use this certificate: deploy/$problem" >&2
      if openssl verify -no_check_time -CAfile proxy/authority/authority.pem "proxy/certs/$name.pem" > /dev/null 2>&1; then
        echo "It is an example. Remove it and start this again to get a new one for the same key:" >&2
        echo "  rm deploy/proxy/certs/$name.pem" >&2
      fi
      exit 1
    fi
  done
}
if $PROXY; then check_proxy; fi

ask_password() {
  local repeated
  while :; do
    read -rsp "Password (12 or more characters): " SIPHON_PASSWORD; echo
    read -rsp "Repeat the password: " repeated; echo
    [[ "$SIPHON_PASSWORD" != "$repeated" ]] || break
    echo "The passwords differ; try again." >&2
  done
}
# Asked up front, so nobody has to wait for the build.
asked=false
if [[ -z "${SIPHON_ADMIN:-}" ]]; then
  asked=true
  read -rp "Username of the first administrator: " SIPHON_ADMIN
  ask_password
fi
export SIPHON_PASSWORD="${SIPHON_PASSWORD:?set SIPHON_PASSWORD together with SIPHON_ADMIN}"

# Behind a proxy people use the usual port, otherwise SIPHON's own.
if $PROXY && [[ "$HTTPS_PORT" != 443 ]]; then
  URL="https://$HOST:$HTTPS_PORT"
elif $TLS && ! $LOCAL; then
  URL="https://$HOST"
elif $LOCAL; then
  URL="https://$HOST:${PORT##*:}"
else
  URL="http://$HOST:${PORT##*:}"
fi

umask 077
PG_PASSWORD="$(head -c 24 /dev/urandom | od -An -tx1 | tr -d ' \n')"
{
  echo "COMPOSE_PROJECT_NAME=$project"
  echo "POSTGRES_PASSWORD=$PG_PASSWORD"
  echo "BIND_PORT=$PORT"
  [[ -z "$IMAGE" ]] || echo "SIPHON_IMAGE=$IMAGE"
} > .env
# Compose needs app.env to exist before it can build; it is filled below.
: > app.env

if $PROXY; then
  [[ -e proxy/.env ]] || cp proxy/.env.example proxy/.env
  set_env proxy/.env COMPOSE_PROJECT_NAME "$project-proxy"
  set_env proxy/.env SIPHON_HOST "$HOST"
  set_env proxy/.env SIPHON_NETWORK "${project}_default"
  proxy/example-certs.sh
  with_proxy pull --quiet --policy missing
fi

if [[ -n "$IMAGE" ]]; then
  docker compose pull --policy missing siphon
else
  build_images
fi

# SIPHON runs as user 1000 in its container and must be able to write there.
mkdir -p backups
docker compose run --rm --no-deps -T --user 0 --cap-add CHOWN --entrypoint chown siphon \
  1000:1000 /backups < /dev/null

secrets="$(docker compose run --rm --no-deps -T siphon keygen < /dev/null)"
{
  grep -v '^#' <<< "$secrets"
  echo "ALLOWED_HOSTS=$HOST"
  echo "PUBLIC_URL=$URL"
  if $LOCAL; then
    echo "LOCAL_TLS=true"
  else
    echo "SECURE_SSL_REDIRECT=$TLS"
    echo "USE_X_FORWARDED_FOR=$TLS"
  fi
  echo "DATABASE_URL=postgres://siphon:$PG_PASSWORD@db:5432/siphon"
  echo
  sed -n '/^# ---- Optional/,$p' app.env.example
} > app.env.new
mv app.env.new app.env

echo "Starting SIPHON…"
start 300

until docker compose exec -T -e SIPHON_PASSWORD siphon \
  siphon user create --username "$SIPHON_ADMIN" --superuser < /dev/null; do
  $asked || exit 1
  echo "Creating the administrator failed (see above). Try another name or password." >&2
  read -rp "Username: " SIPHON_ADMIN
  ask_password
done

if $PROXY; then
  echo "Starting the proxy…"
  if ! with_proxy up -d --wait --wait-timeout 180; then
    echo "SIPHON runs, but the proxy in front of it does not answer. See what it says, then start it again:" >&2
    echo "  cd deploy/proxy && docker compose logs && docker compose up -d" >&2
    exit 1
  fi
fi

echo
if $PROXY; then
  echo "SIPHON runs on $URL, behind the proxy in deploy/proxy."
  echo "How to replace its certificate: https://siphon.securitybuffor.com/docs/setup/https/"
  if openssl verify -CAfile proxy/authority/authority.pem proxy/certs/siphon.pem > /dev/null 2>&1; then
    echo "Browsers warn until they trust deploy/proxy/authority/authority.pem, the authority of the example."
  fi
elif $LOCAL; then
  echo "SIPHON runs on $URL. Browsers warn until they trust its certificate."
  echo "How to add it: https://siphon.securitybuffor.com/docs/setup/https/#local-certificates"
elif $TLS; then
  echo "SIPHON runs on $PORT. Put a TLS reverse proxy for $URL in front of it"
  echo "(https://siphon.securitybuffor.com/docs/setup/https/#your-own-reverse-proxy)."
else
  echo "SIPHON runs on $URL. Without TLS this is only for trying it out."
fi
how_to_find "$HOST"
cat <<'MSG'

To do now (https://siphon.securitybuffor.com/docs/setup/backups/):
  * Store a copy of deploy/app.env in a safe place, not together with the backups. Without its
    keys nobody can read the evidence or the backups again.
  * Copy the folder deploy/backups to another machine regularly. A backup is added every night.
MSG
if $PROXY; then
  echo "  * Keep a copy of deploy/proxy/certs and deploy/proxy/authority, too. Agents know SIPHON by the key"
  echo "    in there, and no backup has it."
fi
