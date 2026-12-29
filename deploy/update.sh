#!/usr/bin/env bash
# Updates SIPHON: makes a backup, gets the new version, restarts it and its proxy, and checks.
#
#   deploy/update.sh                                           the source (git pull) or the same image
#   deploy/update.sh --image registry.example.com/siphon:1.1.0
#   deploy/update.sh --no-backup
set -euo pipefail
cd "$(dirname "$0")"
source ./lib.sh

IMAGE="" BACKUP=true
while [[ $# -gt 0 ]]; do
  case "$1" in
    --image) IMAGE="${2:?--image needs a name}"; shift 2 ;;
    --no-backup) BACKUP=false; shift ;;
    -h|--help) sed -n '2,6s/^# \?//p' "${0##*/}"; exit 0 ;;
    *) echo "unknown option $1" >&2; exit 2 ;;
  esac
done
[[ -s app.env ]] || { echo "SIPHON is not installed here: run deploy/install.sh first." >&2; exit 1; }

if $BACKUP && ! docker compose exec -T siphon siphon backup < /dev/null; then
  echo "The backup failed, so nothing was updated. (--no-backup updates without one.)" >&2
  exit 1
fi

if [[ -n "$IMAGE" ]]; then
  set_env .env SIPHON_IMAGE "$IMAGE"
fi
if grep -q '^SIPHON_IMAGE=' .env; then
  docker compose pull siphon
else
  if [[ -e ../.git ]]; then
    if git -C .. rev-parse --verify --quiet '@{upstream}' > /dev/null; then
      git -C .. pull --ff-only
    else
      echo "This branch has nowhere to get a new version from, so the source is used as it is here."
    fi
  fi
  docker compose build siphon
fi

# The new version brings the database up to date when it starts.
start 300
update_proxy
if ! docker compose exec -T siphon siphon check < /dev/null; then
  echo "SIPHON was updated, but the check found problems (see above)." >&2
  exit 1
fi
echo "Updated to $(docker compose exec -T siphon siphon --version < /dev/null)"
