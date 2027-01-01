#!/usr/bin/env bash
# Updates SIPHON: makes a backup, gets the new version, restarts it and its proxy, and checks.
#
#   deploy/update.sh                                # installed from source: git pull and build; from an image: the same one again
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
old_image="$(get_env .env SIPHON_IMAGE)"
# Installed from an image: never build over it.
from_images=true
[[ -n "$IMAGE$old_image" ]] || from_images=false

running() { docker compose exec -T siphon siphon --version < /dev/null 2> /dev/null || true; }
old_version="$(running)" old_commit="" file=""

if $BACKUP; then
  if ! file="$(docker compose exec -T siphon siphon backup < /dev/null)"; then
    echo "The backup failed, so nothing was updated. (--no-backup updates without one.)" >&2
    exit 1
  fi
  echo "$file"
  # Its name in the container: "backup written to /backups/…"
  file="${file##* }"
fi

# Whether git can bring something new here. SIPHON may also lie unpacked inside a repository of somebody else.
has_origin() {
  [[ -e ../.git ]] && git -C .. rev-parse --git-dir > /dev/null \
    && git -C .. rev-parse --verify --quiet '@{upstream}' > /dev/null
}

# docker-compose.yml, the scripts and the proxy of the same version as the image.
get_files_of_image() {
  local tag="v${IMAGE##*:}"
  has_origin || return 0
  if ! { git -C .. fetch --quiet --tags && git -C .. merge --quiet --ff-only "$tag"; }; then
    echo "git could not bring the files of $tag (see above), so docker-compose.yml and the others stay as they are." >&2
  fi
}

if $from_images; then
  [[ -z "$IMAGE" ]] || export SIPHON_IMAGE="$IMAGE"
  if ! docker compose pull siphon; then
    echo "${IMAGE:-$old_image} could not be fetched (see above), so nothing was updated." >&2
    exit 1
  fi
  if [[ -n "$IMAGE" ]]; then
    set_env .env SIPHON_IMAGE "$IMAGE"
    get_files_of_image
  fi
else
  if has_origin; then
    old_commit="$(git -C .. rev-parse --short HEAD)"
    git -C .. pull --ff-only
  else
    echo "Nothing here says where a new version comes from, so the source is used as it is here."
  fi
  build_images
fi
docker compose pull --quiet db \
  || echo "No newer PostgreSQL could be fetched (see above), so it stays as it is." >&2

# After a migration the old version does not start on this database, so it gets an empty one for the backup.
how_to_go_back() {
  local project again
  $BACKUP || return 0
  project="${COMPOSE_PROJECT_NAME:-$(get_env .env COMPOSE_PROJECT_NAME)}"
  if ! $from_images; then
    again="git checkout ${old_commit:-<the version before>} && deploy/update.sh --no-backup"
  elif [[ -n "$IMAGE" && -n "$old_image" && "$IMAGE" != "$old_image" ]]; then
    again="deploy/update.sh --no-backup --image $old_image"
  else
    again="deploy/update.sh --no-backup --image <the image of the version before>"
  fi
  cat >&2 <<MSG

If nothing else helps, this goes back to ${old_version:-the version before} with the data of the backup. What was entered
after it is lost, and results that agents have sent since then, too. Campaigns are paused afterwards.
  (cd deploy && docker compose down && docker volume rm ${project:-siphon}_db-data)
  $again
  cd deploy
  docker compose stop siphon
  docker compose run --rm -T siphon restore --input $file --yes
  docker compose up -d --wait
MSG
}

# The new version brings the database up to date when it starts, which takes a while with much data.
start 600 || { how_to_go_back; exit 1; }
update_proxy
if ! docker compose exec -T siphon siphon check < /dev/null; then
  echo "SIPHON was updated, but the check found problems (see above)." >&2
  how_to_go_back
  exit 1
fi

version="$(running)"
if [[ "$version" != "$old_version" ]]; then
  echo "Updated: $version"
elif $from_images; then
  image="${IMAGE:-$old_image}"
  echo "This is still $version. Another version needs its name: deploy/update.sh --image ${image%:*}:<version>"
else
  echo "This is still $version."
fi
number="${IMAGE##*:}"
if $from_images && [[ ! -e ../.git && "$number" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ && "$number" != "$(version_here)" ]]; then
  echo "The files in deploy are still those of $(version_here). To get those of $number, in the folder above deploy:"
  echo "  curl -fsSL https://github.com/SECURITY-BUFFOR/SIPHON/releases/download/v$number/siphon-$number-deploy.tar.gz | tar -xz --strip-components=1"
  echo "  deploy/update.sh --no-backup"
fi
