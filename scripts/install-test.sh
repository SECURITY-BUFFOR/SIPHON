#!/usr/bin/env bash
# Tests the installation in Docker: installs SIPHON from source in a throwaway copy of the
# repository, updates it, installs it a second time and moves all data there with a backup, by the
# commands of the documentation. In between it installs an agent on a machine of its own (a container)
# with the command from SIPHON, and tries it out. Before all that, it does the same with the proxy in
# deploy/proxy.
#
#   scripts/install-test.sh
#   scripts/install-test.sh proxy    only the part with the proxy
#   scripts/install-test.sh checks   only what needs no Docker: what the scripts check, and what they would do (seconds)
#
# Uses ports 18100 to 18102, 18143 and 18144, and names of its own. Containers, volumes, the image and the copies
# are removed at the end, also after a failure.
set -euo pipefail
cd "$(dirname "$0")/.."

work="$(mktemp -d)"
export SIPHON_IMAGE="siphon-install-test:$$"
export SIPHON_AGENT_IMAGE="siphon-agent-install-test:$$"
machine="siphon-install-test-machine-$$" contained="siphon-install-test-agent-$$"
axiom="siphon-install-test-axiom-$$" other="siphon-install-test-other-$$"
listener=""
export SIPHON_ADMIN=firstadmin SIPHON_PASSWORD="Install-Test-Pass-$$"

clean_up() {
  local status=$?
  if [[ $status -ne 0 ]]; then
    docker exec "$machine" tail -n 20 /tmp/agent.log 2>/dev/null || true
    docker logs --tail 20 "$contained" 2>/dev/null || true
  fi
  [[ -z "$listener" ]] || kill "$listener" 2> /dev/null || true
  docker rm -f "$contained" "$machine" "$axiom" "$other" > /dev/null 2>&1 || true
  docker volume rm "$contained" > /dev/null 2>&1 || true
  for copy in three four; do
    [[ -s "$work/$copy/deploy/proxy/.env" ]] || continue
    (
      # Whatever .env says: the part for AXIOM adds nothing that has to be removed here.
      export COMPOSE_FILE=docker-compose.yml COMPOSE_PROJECT_NAME="siphon-install-test-$$-$copy-proxy"
      cd "$work/$copy/deploy/proxy"
      [[ $status -eq 0 ]] || docker compose logs --tail 30
      docker compose down --volumes
    ) 2> /dev/null || true
  done
  docker network rm "$axiom" > /dev/null 2>&1 || true
  for copy in refused one two three four; do
    [[ -s "$work/$copy/deploy/.env" ]] || continue
    if [[ $status -ne 0 ]]; then
      (cd "$work/$copy/deploy" && docker compose logs --tail 30 siphon) || true
    fi
    (cd "$work/$copy/deploy" && docker compose down --volumes --remove-orphans) > /dev/null 2>&1 || true
  done
  # The backup folders belong to the user in the container, perhaps not to this one.
  rm -rf "$work"/* 2> /dev/null || docker run --rm -v "$work:/work" postgres:16-alpine sh -c 'rm -rf /work/*' || true
  docker image rm "$SIPHON_IMAGE" "$SIPHON_AGENT_IMAGE" > /dev/null 2>&1 || true
  rm -rf "$work"
  if [[ $status -eq 0 ]]; then echo "Installation test: passed"; else echo "Installation test: FAILED" >&2; fi
}
trap clean_up EXIT

step() { echo "== $* ($SECONDS s)"; }
fail() { echo "$*" >&2; exit 1; }

# copy_of_repository <copy>: the installer never runs in the repository itself.
copy_of_repository() {
  mkdir "$work/$1"
  git ls-files -z --cached --others --exclude-standard | tar --null -T - -c | tar -x -C "$work/$1"
}

# install <copy> <port> [arguments]
install() {
  local copy="$work/$1" port="$2"
  shift 2
  copy_of_repository "$(basename "$copy")"
  COMPOSE_PROJECT_NAME="siphon-install-test-$$-$port" \
    "$copy/deploy/install.sh" --host localhost --port "127.0.0.1:$port" "$@" < /dev/null
}

# request <port> <method> <path> [curl arguments]: the answer, or a failure for an error status.
# The first installation answers HTTPS itself, the third one has a proxy: only their own authorities
# are trusted here.
request() {
  local port="$1" method="$2" path="$3" jar="$work/cookies-$1" base="http://localhost:$1" authority=authority
  shift 3
  case "$port" in
    18100) base="https://localhost:$port" ;;
    18143) base="https://siphon.test:$port" authority=proxy-authority ;;
  esac
  curl -sS --cacert "$work/$authority.pem" --resolve siphon.test:18143:127.0.0.1 --fail-with-body -b "$jar" -c "$jar" \
    -o "$work/answer" -X "$method" "$@" "$base$path" || { cat "$work/answer" >&2; fail " <- $method $path"; }
  cat "$work/answer"
}

post() { request "$1" POST "$2" -H 'Content-Type: application/json' --data "$3"; }

# Twice: administrator rights need an identity confirmed a moment ago.
sign_in() {
  local login="{\"username\": \"$SIPHON_ADMIN\", \"password\": \"$SIPHON_PASSWORD\"}"
  post "$1" /api/v1/auth/login "$login" > /dev/null
  post "$1" /api/v1/auth/login "$login" > /dev/null
  post "$1" /api/v1/users/self/admin/enable '{}' > /dev/null
}

compose() { (cd "$work/$1/deploy" && shift && docker compose "$@"); }

# field <path>: one value of the JSON on standard input, such as agent.id or 0.host.
field() {
  python3 -I -c '
import json, sys
value = json.load(sys.stdin)
for part in sys.argv[1].split("."):
    value = value[int(part)] if isinstance(value, list) else value[part]
print(json.dumps(value) if isinstance(value, (bool, list, dict)) else value)' "$1"
}

on() { docker exec "$machine" "$@"; }

# until_true <what> <command …>: waits up to half a minute.
until_true() {
  local what="$1"
  shift
  for _ in $(seq 60); do
    if "$@"; then return; fi
    sleep 0.5
  done
  fail "never happened: $what"
}

# ---- What the installer checks before it asks or writes anything ----

checks_part() {
  local fake="$work/fake" dir="$work/checks/deploy" said
  copy_of_repository checks
  # A Docker as FAKE_… describe it, root, and Docker's script for installing it.
  mkdir "$fake"
  cat > "$fake/docker" <<'SH'
#!/bin/sh
[ ! -e "$FAKE_DIR/installed" ] || { FAKE_VERSION=29.0.0 FAKE_WITHOUT=; }
case "$1 $2" in
  "version "*) [ -n "$FAKE_VERSION" ] || { echo "permission denied" >&2; exit 1; }; echo "$FAKE_VERSION" ;;
  "$FAKE_WITHOUT version") echo "docker: '$FAKE_WITHOUT' is not a docker command." >&2; exit 1 ;;
  "buildx version" | "compose version") echo v9.9.9 ;;
  *) echo "docker $*: not expected here" >&2; exit 1 ;;
esac
SH
  printf '#!/bin/sh\necho 0\n' > "$fake/id"
  cat > "$fake/curl" <<'SH'
#!/bin/sh
case "$*" in *https://get.docker.com*) ;; *) echo "curl $*: not expected here" >&2; exit 1 ;; esac
while [ "$1" != -o ]; do shift; done
echo 'touch "$FAKE_DIR/installed"' > "$2"
SH
  chmod +x "$fake"/*
  # check <version of Docker> <missing plugin> [arguments]: what the installer says.
  check() {
    local version="$1" without="$2"
    shift 2
    env -u SIPHON_ADMIN -u SIPHON_PASSWORD PATH="$fake:$PATH" FAKE_DIR="$fake" FAKE_VERSION="$version" \
      FAKE_WITHOUT="$without" "$dir/install.sh" --port 127.0.0.1:18102 "$@" < /dev/null 2>&1 || true
  }
  # answers <text to type> <arguments>: the same with somebody in front of it, and Docker 20.10.24 without buildx.
  answers() {
    local typed="$1"
    shift
    env -u SIPHON_ADMIN -u SIPHON_PASSWORD PATH="$fake:$PATH" FAKE_DIR="$fake" FAKE_VERSION=20.10.24+dfsg1 \
      FAKE_WITHOUT=buildx timeout 20 python3 -I -c '
import os, pty, sys
pid, fd = pty.fork()
if pid == 0:
    os.execvp(sys.argv[2], sys.argv[2:])
os.write(fd, sys.argv[1].encode())
try:
    while data := os.read(fd, 4096):
        os.write(1, data)
except OSError:
    pass
os.waitpid(pid, 0)' "$typed" "$dir/install.sh" --port 127.0.0.1:18102 "$@" || true
  }
  # says <text> …: whether all of it is in what the installer said.
  says() { local text; for text; do grep -qF -- "$text" <<< "$said" || fail "it does not say \"$text\": $said"; done; }
  written() { [[ -e "$dir/.env" || -e "$dir/app.env" || -e "$dir/proxy/.env" ]]; }

  step "A Docker that cannot do it is refused before anything is asked or written"
  said="$(check 20.10.24+dfsg1 buildx --host siphon.test --proxy)"
  says 'Docker 20.10.24 is too old' '25 or newer' buildx 'https://get.docker.com'
  said="$(check 29.0.0 buildx --host siphon.test --proxy)"
  says buildx 'https://get.docker.com'
  if grep -q 'too old' <<< "$said"; then fail "Docker 29 is new enough: $said"; fi
  said="$(check 29.0.0 compose --host siphon.test)"
  says 'Compose plugin'
  said="$(check '' '' --host siphon.test)"
  says 'does not answer' 'permission denied'
  mkdir "$work/no-docker"
  ln -s /usr/bin/* "$work/no-docker/"
  rm "$work/no-docker/docker"
  said="$(PATH="$work/no-docker" "$dir/install.sh" --host siphon.test < /dev/null 2>&1 || true)"
  says 'Docker is not installed' 'https://get.docker.com'
  if written; then fail "settings were written"; fi

  step "It installs Docker's own packages, but only when somebody says yes"
  said="$(answers $'n\n' --host siphon.test)"
  says '20.10.24 is too old' '[y/N]'
  [[ ! -e "$fake/installed" ]] || fail "it installed Docker without a yes"
  # What comes after the check: here SIPHON is installed already.
  echo ALLOWED_HOSTS=siphon.test > "$dir/app.env"
  said="$(answers $'y\n' --host siphon.test)"
  [[ -e "$fake/installed" ]] || fail "it did not install Docker: $said"
  says 'SIPHON is installed already'
  rm "$fake/installed"
  said="$(check 25.0.0 '' --host siphon.test)"
  says 'SIPHON is installed already'
  # Nothing is built then.
  said="$(check 25.0.0 buildx --host siphon.test --image registry.test/siphon:1)"
  says 'SIPHON is installed already'
  rm "$dir/app.env"

  step "The name from the guide is no name for an installation"
  said="$(check 29.0.0 '' --host siphon.example.com --proxy)"
  says 'example from the guide'
  said="$(check 29.0.0 '' --proxy)"
  says 'Pass --host'
  # Somebody in front of it is asked again. Ctrl+D ends it at the next question.
  touch "$fake/installed"
  said="$(answers $'siphon.test\n\x04' --local)"
  says 'Name under which people will open SIPHON' 'Username of the first administrator'
  said="$(answers $'siphon\nsiphon.test\n\x04' --host siphon.example.com --local)"
  says 'example from the guide' 'Username of the first administrator'
  if written; then fail "settings were written"; fi

  step "It says how to get another example certificate, when an earlier try made one for another name"
  printf '%s\n' SIPHON_HOST=other.test HTTP_PORT=18146 HTTPS_PORT=18147 > "$dir/proxy/.env"
  "$dir/proxy/example-certs.sh" > /dev/null
  said="$(check 29.0.0 '' --host siphon.test --proxy)"
  says 'not for siphon.test' 'rm deploy/proxy/certs/siphon.pem'
  rm "$dir/proxy/certs/siphon.pem"
  said="$(answers $'\x04' --host siphon.test --proxy)"
  says 'Username of the first'
  rm -r "$fake"
}

# ---- What the scripts tell Docker and git ----

scripts_part() {
  # The copy of this check, its folder deploy, and what the Docker of this check knows.
  local number=0 copy dir server said programs="$work/programs"
  # Notes what it is asked. The files in $SERVER say how it answers.
  mkdir "$programs"
  cat > "$programs/docker" <<'SH'
#!/bin/sh
on() { [ -e "$SERVER/$1" ]; }
echo "$* image=$SIPHON_IMAGE packages=$SYSTEM_PACKAGES" >> "$SERVER/calls"
case "$*" in
  "version "*) echo 29.0.0 ;;
  "compose version" | "buildx version") echo v9.9.9 ;;
  "volume inspect "*) on volume ;;
  "compose run "*keygen) printf '%s\n' '# Secrets' SECRET_KEY=new ENCRYPTION_KEYS=new BACKUP_KEY=new ;;
  *" siphon backup") ! on no-backup || exit 1; echo "backup written to /backups/siphon-1.siphonbak" ;;
  *" siphon --version") echo "siphon $(cat "$SERVER/version")" ;;
  "compose pull "*siphon*) ! on no-image ;;
  "compose up "*) ! on no-start || exit 1; ! on next || cp "$SERVER/next" "$SERVER/version" ;;
esac
SH
  chmod +x "$programs/docker"
  asked() { grep -E -- "$1" "$server/calls"; }
  # begin <version> [installed]: a new copy and a new Docker, which runs this version.
  begin() {
    number=$((number + 1))
    copy="$work/scripts-$number" dir="$work/scripts-$number/deploy" server="$work/server-$number"
    copy_of_repository "scripts-$number"
    mkdir "$server"
    echo "$1" > "$server/version"
    : > "$server/calls"
    [[ "${2:-}" == installed ]] || return 0
    printf '%s\n' COMPOSE_PROJECT_NAME=siphon "SIPHON_IMAGE=registry.test/siphon:$1" > "$dir/.env"
    printf '%s\n' ALLOWED_HOSTS=siphon.test > "$dir/app.env"
  }
  # with_server <command …>: with that Docker, and without the names that the other parts use.
  with_server() {
    env -u SIPHON_IMAGE -u COMPOSE_PROJECT_NAME PATH="$programs:$PATH" SERVER="$server" timeout 60 "$@"
  }
  # run <script> [arguments]: its answer is in $said.
  run() { said="$(with_server "$copy/$1" "${@:2}" < /dev/null 2>&1)"; }
  says() { local text; for text; do grep -qF -- "$text" <<< "$said" || fail "it does not say \"$text\": $said"; done; }
  refused() { if run "$@"; then fail "it did not refuse: $said"; fi; }
  # as_git <folder> <arguments>
  as_git() { git -C "$1" -c user.name=Test -c user.email=test@siphon.test "${@:2}"; }

  updates_nothing_without_a_backup() {
    begin 1.1.0 installed
    touch "$server/no-backup"
    refused deploy/update.sh
    says 'nothing was updated' '--no-backup'
    if asked '^compose (pull|up)'; then fail "it went on without a backup"; fi
  }
  keeps_the_settings_when_there_is_no_such_image() {
    begin 1.1.0 installed
    touch "$server/no-image"
    refused deploy/update.sh --image registry.test/siphon:1.2.0
    says 'registry.test/siphon:1.2.0' 'nothing was updated'
    grep -qx SIPHON_IMAGE=registry.test/siphon:1.1.0 "$dir/.env" || fail "the settings name an image that is not there"
    begin 1.1.0 installed
    echo 1.2.0 > "$server/next"
    run deploy/update.sh --image registry.test/siphon:1.2.0 || fail "$said"
    says 'Updated: siphon 1.2.0'
    asked '^compose pull .*image=registry.test/siphon:1.2.0' > /dev/null || fail "it did not get the new image"
    grep -qx SIPHON_IMAGE=registry.test/siphon:1.2.0 "$dir/.env" || fail "the settings name the old image"
  }
  says_when_the_version_is_the_same() {
    begin 1.1.0 installed
    run deploy/update.sh || fail "$said"
    if grep -q Updated <<< "$said"; then fail "nothing was updated: $said"; fi
    says 'still siphon 1.1.0' 'deploy/update.sh --image registry.test/siphon:'
  }
  gets_new_images_of_the_services_too() {
    begin 1.1.0 installed
    run deploy/update.sh
    asked '^compose pull .*db' > /dev/null || fail "PostgreSQL stays as it is"
    # From source: with new system packages every week.
    begin 1.1.0 installed
    sed -i /IMAGE/d "$dir/.env"
    run deploy/update.sh
    asked "^compose build --pull .*packages=$(date +%G-%V)" > /dev/null || fail "the packages in the image stay as they are"
  }
  says_how_to_go_back() {
    begin 1.1.0 installed
    touch "$server/no-start"
    refused deploy/update.sh --image registry.test/siphon:1.2.0
    says 'did not answer' 'docker compose down' 'docker volume rm siphon_db-data' '--image registry.test/siphon:1.1.0' \
      'siphon restore --input /backups/siphon-1.siphonbak'
    begin 1.1.0 installed
    touch "$server/no-start"
    refused deploy/update.sh --no-backup
    if grep -q 'siphon restore' <<< "$said"; then fail "there is no backup to go back to: $said"; fi
  }
  # new_version <version>: the origin of this copy has it, with a new docker-compose.yml, and one more commit after it.
  new_version() {
    local origin="$work/origin-$number" ahead="$work/ahead-$number" what
    as_git "$copy" init -q -b main
    as_git "$copy" add .
    as_git "$copy" commit -qm installed
    git clone -q --bare "$copy" "$origin"
    as_git "$copy" remote add origin "$origin"
    as_git "$copy" fetch -q
    as_git "$copy" branch -q --set-upstream-to origin/main
    git clone -q "$origin" "$ahead"
    for what in "of $1" "after $1"; do
      echo "# $what" >> "$ahead/deploy/docker-compose.yml"
      as_git "$ahead" commit -qam "$what"
      [[ "$what" != of* ]] || as_git "$ahead" tag "v$1"
    done
    as_git "$ahead" push -q --tags origin main
  }
  gets_the_files_that_belong_to_the_image() {
    begin 1.1.0 installed
    new_version 1.2.0
    run deploy/update.sh --image registry.test/siphon:1.2.0 || fail "$said"
    [[ "$(tail -1 "$dir/docker-compose.yml")" == "# of 1.2.0" ]] || fail "docker-compose.yml is not of 1.2.0: $said"
    # Changes of the administrator go before.
    begin 1.1.0 installed
    new_version 1.2.0
    echo "# own" >> "$dir/docker-compose.yml"
    run deploy/update.sh --image registry.test/siphon:1.2.0 || fail "it stopped because of changed files: $said"
    says 'stay as they are'
    # Without git, as in the archive of a release. With a version that the files here never have.
    begin 1.1.0 installed
    run deploy/update.sh --image ghcr.io/security-buffor/siphon:99.0.0 || fail "$said"
    says 'releases/download/v99.0.0/siphon-99.0.0-deploy.tar.gz'
  }
  gets_the_source_only_from_its_own_repository() {
    local around before
    # SIPHON unpacked inside another repository, which has something new.
    begin 1.1.0
    new_version 1.2.0
    around="$copy" before="$(git -C "$copy" rev-parse HEAD)"
    begin 1.1.0 installed
    sed -i /IMAGE/d "$dir/.env"
    mv "$copy" "$around/inside"
    copy="$around/inside" run deploy/update.sh || fail "$said"
    [[ "$(git -C "$around" rev-parse HEAD)" == "$before" ]] || fail "it updated the repository around it"
    says 'as it is here'
    # A branch without a place for new versions.
    begin 1.1.0 installed
    sed -i /IMAGE/d "$dir/.env"
    as_git "$copy" init -q -b main
    as_git "$copy" add .
    as_git "$copy" commit -qm installed
    run deploy/update.sh || fail "$said"
    says 'as it is here'
  }
  # Installs without asking.
  installs() { run deploy/install.sh --host siphon.test --port 127.0.0.1:18102 "$@"; }
  refuses_a_database_of_somebody_else() {
    begin 1.1.0
    touch "$server/volume"
    if installs; then fail "it took the database of another installation"; fi
    says siphon_db-data COMPOSE_PROJECT_NAME
    [[ ! -e "$dir/.env" ]] || fail "it wrote settings"
    # What an interrupted installation left here is no database yet.
    echo COMPOSE_PROJECT_NAME=siphon > "$dir/.env"
    : > "$dir/app.env"
    installs || fail "$said"
  }
  takes_only_a_name() {
    local host
    begin 1.1.0
    for host in siphon.test:8100 'siphon test' 'siphon.test"' 'a$b' a.test,b.test; do
      refused deploy/install.sh --no-tls --host "$host"
      says 'Pass only the name'
    done
    # The port is checked before the image is built.
    python3 -I -c "import socket, time; s = socket.create_server(('127.0.0.1', 18102)); time.sleep(60)" &
    listener=$!
    until_true "the port is taken" bash -c ": <> /dev/tcp/127.0.0.1/18102" 2> /dev/null
    if installs; then fail "it installed on a port that is taken"; fi
    says 'uses port 18102' '--port'
    kill "$listener"
    listener=""
    [[ ! -e "$dir/.env" ]] || fail "it wrote settings"
    begin 1.1.0
    installs --host '[::1]' --local || fail "the address of IPv6 is a name, too: $said"
  }
  explains_the_settings_that_people_change() {
    begin 1.1.0
    installs || fail "$said"
    grep -q EMAIL_USE_SSL "$dir/app.env" || fail "EMAIL_USE_SSL is missing"
    grep -qF "single quotes" "$dir/app.env" || fail "nothing says how to write a password with a dollar sign"
  }
  installs_the_image_of_its_archive() {
    local version
    version="$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)"
    begin 1.1.0
    # What release.yml puts into it.
    mkdir "$work/archive"
    mv "$copy"/{deploy,README.md,CHANGELOG.md,LICENSE,AUTHORS} "$work/archive/"
    copy="$work/archive" dir="$work/archive/deploy"
    installs || fail "$said"
    grep -qx "SIPHON_IMAGE=ghcr.io/security-buffor/siphon:$version" "$dir/.env" || fail "it does not install the image of $version: $said"
    if asked '^compose build'; then fail "there is nothing to build from"; fi
  }
  says_that_an_expired_certificate_is_an_example() {
    begin 1.1.0
    printf '%s\n' SIPHON_HOST=siphon.test HTTP_PORT=18146 HTTPS_PORT=18147 > "$dir/proxy/.env"
    "$dir/proxy/example-certs.sh" > /dev/null
    # The same key and authority, but with a certificate of 2020.
    (
      cd "$server"
      : > index
      echo 07 > serial
      printf '%s\n' [ca] default_ca=d [d] database=index new_certs_dir=. serial=serial default_md=sha256 policy=p [p] commonName=supplied > settings
      openssl req -new -key "$dir/proxy/certs/siphon.key" -subj /CN=siphon.test > request
      openssl ca -batch -notext -config settings -cert "$dir/proxy/authority/authority.pem" -keyfile "$dir/proxy/authority/authority.key" \
        -in request -startdate 20200101000000Z -enddate 20210101000000Z -extfile <(echo subjectAltName=DNS:siphon.test) \
        -out "$dir/proxy/certs/siphon.pem"
    ) > /dev/null 2>&1 || fail "no certificate of 2020"
    if installs --proxy; then fail "it installed with a certificate that has expired"; fi
    says 'has expired' 'It is an example'
  }
  keeps_secrets_out_of_git() {
    local file
    for file in deploy/backups/siphon-1.siphonbak deploy/app.env deploy/app.env.new deploy/app.env.bak deploy/.env deploy/.env.old deploy/other.env \
      deploy/proxy/.env deploy/proxy/certs/siphon.key deploy/proxy/authority/authority.key x.siphonbak; do
      git check-ignore -q "$file" || fail "git would take $file"
    done
    if git check-ignore -q deploy/app.env.example; then fail "git leaves out the example"; fi
  }

  local check
  for check in updates_nothing_without_a_backup keeps_the_settings_when_there_is_no_such_image \
    says_when_the_version_is_the_same gets_new_images_of_the_services_too says_how_to_go_back \
    gets_the_files_that_belong_to_the_image gets_the_source_only_from_its_own_repository \
    refuses_a_database_of_somebody_else takes_only_a_name explains_the_settings_that_people_change \
    installs_the_image_of_its_archive says_that_an_expired_certificate_is_an_example keeps_secrets_out_of_git; do
    step "It ${check//_/ }"
    $check
  done
}

# ---- The proxy, in front of an installation of its own ----

proxy_part() {
  local host=siphon.test https=18143 http=18144 dir="$work/three/deploy/proxy"
  local settings="$dir/.env" own="$work/own" said sums before pin from
  mkdir "$own" "$work/away"

  # install_proxy <copy> [arguments]
  install_proxy() {
    local copy="$1"
    shift
    COMPOSE_PROJECT_NAME="siphon-install-test-$$-$copy" \
      "$work/$copy/deploy/install.sh" --host "$host" --port 127.0.0.1:18102 --proxy "$@" < /dev/null
  }
  in_proxy() { (cd "$dir" && docker compose "$@"); }
  begin_anew() { in_proxy up -d --wait --force-recreate > /dev/null 2>&1; }
  answers_through() { through -fo /dev/null --cacert "$work/proxy-authority.pem" "https://$host:$https/" 2> /dev/null; }
  through() { curl -sS --resolve "$host:$https:127.0.0.1" --resolve "$host:$http:127.0.0.1" "$@"; }

  # An authority of a company, with another one below it that signs the certificates.
  openssl req -x509 -newkey rsa:2048 -nodes -days 30 -subj "/CN=Acme root" -addext keyUsage=critical,keyCertSign \
    -keyout "$own/root.key" -out "$own/root.pem" 2> /dev/null
  openssl req -newkey rsa:2048 -nodes -subj "/CN=Acme servers" -keyout "$own/below.key" \
    -out "$own/below.csr" 2> /dev/null
  openssl x509 -req -in "$own/below.csr" -CA "$own/root.pem" -CAkey "$own/root.key" -days 30 \
    -set_serial 2 -extfile <(printf '%s\n' basicConstraints=critical,CA:TRUE keyUsage=critical,keyCertSign \
      subjectKeyIdentifier=hash authorityKeyIdentifier=keyid) -out "$own/below.pem" 2> /dev/null
  # own_certificate <host>: a new key and its certificate with the chain, as siphon.key and siphon.pem.
  own_certificate() {
    openssl req -newkey rsa:2048 -nodes -subj "/O=Acme" -keyout "$dir/certs/siphon.key" \
      -out "$own/server.csr" 2> /dev/null
    openssl x509 -req -in "$own/server.csr" -CA "$own/below.pem" -CAkey "$own/below.key" -days 30 \
      -set_serial "0x$(openssl rand -hex 8)" -extfile <(printf '%s\n' "subjectAltName=DNS:$1" \
      subjectKeyIdentifier=hash authorityKeyIdentifier=keyid) 2> /dev/null \
      | cat - "$own/below.pem" > "$dir/certs/siphon.pem"
  }

  step "A proxy that cannot work is refused before anything is written"
  copy_of_repository three
  for script in install.sh update.sh proxy/example-certs.sh proxy/check-certs.sh; do
    said="$(cd "$work/three" && "deploy/$script" --help)" || fail "$script does not explain itself"
    [[ "$said" == *"deploy/$script"* && "$said" != *'set -e'* ]] || fail "$script says: $said"
  done
  # refused <reason> [arguments]
  refused() {
    local reason="$1" said
    shift
    if said="$(install_proxy three "$@" 2>&1)"; then
      fail "installed, although: $reason"
    fi
    grep -q -- "$reason" <<< "$said" || fail "no good reason: $said"
    [[ ! -e "$work/three/deploy/app.env" ]] || fail "settings were written, although: $reason"
  }
  refused 'without --local and --no-tls' --local
  refused 'without --local and --no-tls' --no-tls
  refused 'needs a full name' --host 192.0.2.7
  # Docker finds SIPHON's own services under such names.
  refused 'needs a full name' --host siphon
  echo 'HTTPS_PORT=https' > "$settings"
  refused '"https" is not a port'
  # As people write it, also in an editor that leaves out the end of the last line.
  printf 'HTTP_PORT="%s"\r\nSIPHON_LETSENCRYPT=""\nHTTPS_PORT=%s # not the usual one' $http $https > "$settings"
  python3 -I -c "import socket, time; s = socket.create_server(('127.0.0.1', $https)); time.sleep(300)" &
  listener=$!
  until_true "the port is taken" bash -c ": <> /dev/tcp/127.0.0.1/$https" 2> /dev/null
  refused "port $https"
  kill $listener
  wait $listener 2> /dev/null || true
  listener=""
  own_certificate other.test
  refused "not for $host"
  own_certificate "$host"
  openssl genpkey -algorithm RSA -out "$dir/certs/siphon.key" 2> /dev/null
  refused 'does not belong to'
  mv "$dir/certs/siphon.key" "$work/away/"
  refused 'siphon.key is missing'
  mv "$dir/certs/siphon.pem" "$work/away/"

  step "Install with the proxy and example certificates"
  install_proxy three | tee "$work/said"
  grep -qE "^  [0-9.]+ $host\$" "$work/said" || fail "it does not say how computers find $host"
  grep -q 'copy of deploy/proxy/certs' "$work/said" || fail "it does not say that the key of the proxy is in no backup"
  for line in "PUBLIC_URL=https://$host:$https" "ALLOWED_HOSTS=$host" SECURE_SSL_REDIRECT=true USE_X_FORWARDED_FOR=true; do
    grep -qx "$line" "$work/three/deploy/app.env" || fail "not in app.env: $line"
  done
  cp "$dir/authority/authority.pem" "$work/proxy-authority.pem"
  openssl verify -x509_strict -purpose sslserver -verify_hostname "$host" -CAfile "$work/proxy-authority.pem" \
    "$dir/certs/siphon.pem" || fail "not every program accepts the certificate"
  if through "https://$host:$https/" > /dev/null 2>&1; then fail "the certificate is trusted without the authority"; fi
  request $https GET / | grep -q '<div id="app">' || fail "the web app is missing"
  to="$(through -o /dev/null -w '%{http_code} %{redirect_url}' "http://$host:$http/login?next=%2Fa")"
  [[ "$to" == "308 https://$host:$https/login?next=%2Fa" ]] || fail "HTTP leads to: $to"
  sign_in $https
  company="$(post $https /api/v1/companies '{"name": "Acme", "time_zone": "Europe/Warsaw"}' | field id)"
  request $https PUT "/api/v1/companies/$company/logo" -F "file=@$work/logo.png" > /dev/null
  request $https GET "/api/v1/companies/$company/logo" | cmp - "$work/logo.png"

  step "Under the address of this machine and under other names it says only that they are not allowed"
  # Browsers warn before they show the page: nobody has a certificate for such an address.
  elsewhere() { curl -sSk -w '\n%{http_code}' --resolve "other.test:$https:127.0.0.1" --resolve "other.test:$http:127.0.0.1" "$@"; }
  # tells <text>: whether it has the name that is allowed.
  tells() { grep -qiE "$host|siphon" <<< "$1"; }
  for from in "https://127.0.0.1:$https" "http://127.0.0.1:$http" "https://other.test:$https" "http://other.test:$http"; do
    said="$(elsewhere -i "$from/login?next=%2Fa")" || fail "no answer under $from"
    [[ "${said##*$'\n'}" == 421 ]] || fail "$from answers ${said##*$'\n'}"
    if tells "$said"; then fail "$from tells the name that is allowed: $said"; fi
    grep -q 'Address not allowed' <<< "$said" && grep -q 'app.env' <<< "$said" || fail "$from does not say what to do: $said"
    from="${from#*://}"
    grep -q "<b>${from%:*}</b>" <<< "$said" || fail "it does not say what is wrong: $said"
  done
  for from in -noservername "-servername other.test"; do
    said="$(openssl s_client -connect "127.0.0.1:$https" $from -showcerts < /dev/null 2> /dev/null)"
    said="$(openssl x509 -noout -text <<< "$said" 2> /dev/null)" || fail "no certificate with $from"
    if tells "$said"; then fail "the certificate with $from tells the name that is allowed"; fi
  done
  # Nothing of it reaches SIPHON, whatever it is, and nothing that a client writes is part of the page.
  said="$(elsewhere -X POST -d '{}' "https://127.0.0.1:$https/api/v1/auth/login")"
  [[ "${said##*$'\n'}" == 421 ]] || fail "a request under another address gets further: $said"
  said="$(elsewhere -H 'Host: <i>x' "http://127.0.0.1:$http/")"
  if grep -q '<i>' <<< "$said"; then fail "a client can put HTML into the page: $said"; fi
  said="$(elsewhere -H 'Host: [::1]' "http://127.0.0.1:$http/")"
  grep -q '<b>::1</b>\|<b>\[::1\]</b>' <<< "$said" || fail "no page under an IPv6 address: $said"

  step "Keys are for their owner only, and no file is written twice"
  for file in certs/siphon.key authority/authority.key; do
    [[ "$(stat -c %a "$dir/$file")" == 600 ]] || fail "$file can be read by others"
  done
  for file in .env certs/siphon.key certs/siphon.pem authority/authority.key; do
    git check-ignore -q "deploy/proxy/$file" || fail "$file could be committed"
  done
  if in_proxy exec -T caddy sh -c 'touch /certs/siphon.pem' 2> /dev/null; then fail "the proxy can change certificates"; fi
  if in_proxy exec -T caddy sh -c 'cat /certs/*uthority* /certs/*/*uthority*' 2> /dev/null; then fail "the proxy sees the authority"; fi
  sums="$(cd "$dir" && sha256sum certs/* authority/*)"
  "$dir/example-certs.sh" > /dev/null
  [[ "$(cd "$dir" && sha256sum certs/* authority/*)" == "$sums" ]] || fail "a file was written again"

  step "An agent connects through the proxy"
  docker build -q --target agent -t "$SIPHON_AGENT_IMAGE" "$work/three" > /dev/null
  made="$(post $https /api/v1/agents '{"name": "Machine 3"}')"
  agent="$(field agent.id <<< "$made")"
  setup="$(field setup.command <<< "$made")"
  docker run -d --name "$contained" --network "siphon-install-test-$$-three_default" \
    -e SIPHON_SERVER="https://$host:$https" -e SIPHON_CODE="$(grep -oE '[a-z2-7]{5}(-[a-z2-7]{5}){3}' <<< "$setup")" \
    -e SIPHON_PIN="$(pin_in "$setup")" "$SIPHON_AGENT_IMAGE" > /dev/null
  connected() { docker exec "$contained" siphon-agent status > /dev/null 2>&1; }
  until_true "the agent is connected" connected
  shown="$(request $https GET "/api/v1/agents/$agent" | field seen_address)"
  [[ "$shown" == "$(docker inspect -f '{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}' "$contained")" ]] \
    || fail "the address of the agent is lost on the way: $shown"

  step "SIPHON starts anew behind the proxy, as after an update"
  siphon_address() { docker inspect -f '{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}' "$(compose three ps -q siphon)"; }
  before="$(siphon_address)"
  # Without the key of an AXIOM there is nothing at the addresses for it. With one, AXIOM has to sign.
  asked_by_axiom() { through -o /dev/null -w '%{http_code}' --cacert "$work/proxy-authority.pem" "https://$host:$https/api/axiom/me"; }
  [[ "$(asked_by_axiom)" == 404 ]] || fail "it answers an AXIOM that it does not know"
  # in_plugin <field>: from plugin.toml in the plugin that SIPHON hands out.
  in_plugin() {
    post $https /api/v1/utils/axiom/plugin.zip '{}' > "$work/plugin.zip"
    python3 -I -c '
import sys, tomllib, zipfile
manifest = zipfile.ZipFile(sys.argv[1]).read("siphon/plugin.toml").decode()
print(tomllib.loads(manifest)["backend"].get(sys.argv[2], ""))' "$work/plugin.zip" "$1"
  }
  [[ "$(in_plugin secret)" =~ ^[0-9a-f]{64}$ ]] || fail "the plugin for AXIOM has no key"
  [[ "$(in_plugin url)" == "https://$host:$https/api/axiom" ]] || fail "the plugin for AXIOM asks $(in_plugin url)"
  pin="$(openssl x509 -in "$dir/certs/siphon.pem" -noout -pubkey | openssl pkey -pubin -outform der | openssl dgst -sha256 -binary | base64)"
  [[ "$(in_plugin pin)" == "sha256//$pin" ]] || fail "the plugin for AXIOM does not know the certificate of the proxy: $(in_plugin pin)"
  [[ "$(asked_by_axiom)" == 401 ]] || fail "the key of the plugin does not count"
  compose three rm -sf siphon
  # Something else gets the address that it had.
  docker run -d --name "$other" --network "siphon-install-test-$$-three_default" postgres:16-alpine sleep infinity > /dev/null
  # From here on it would sign in whoever a proxy names. This proxy names nobody.
  echo REMOTE_USER_AUTH_ENABLED=true >> "$work/three/deploy/app.env"
  # And it gets the key of an AXIOM.
  grep -qx '# AXIOM_PLUGIN_SECRET=' "$work/three/deploy/app.env" || fail "app.env does not say how to connect AXIOM"
  echo "AXIOM_PLUGIN_SECRET=$(printf 'a%.0s' $(seq 64))" >> "$work/three/deploy/app.env"
  compose three up -d --wait siphon
  [[ "$(siphon_address)" != "$before" ]] || fail "it has its old address, so this proves nothing"
  until_true "the proxy finds it" answers_through
  said="$(asked_by_axiom)"
  [[ "$said" == 401 ]] || fail "the key in app.env does not count: $said"
  [[ "$(in_plugin secret)" == "$(printf 'a%.0s' $(seq 64))" ]] || fail "the plugin does not have the key from app.env"
  said="$(through --cacert "$work/proxy-authority.pem" -H 'Content-Type: application/json' --data '{}' \
    -H "Remote-User: $SIPHON_ADMIN" "https://$host:$https/api/v1/auth/login/remoteuser")"
  grep -q 'did not identify a user' <<< "$said" || fail "people can say themselves who they are: $said"
  until_true "the agent is connected again" connected

  step "An update starts the proxy anew, too"
  # As git does it: a new file in the place of the old one, which the container still has.
  sed -i 's/<h1>Address not allowed/<h1>Changed by the update/' "$dir/other-address.html"
  if elsewhere "https://127.0.0.1:$https/" | grep -q 'Changed by the update'; then fail "it is there already, so this proves nothing"; fi
  "$work/three/deploy/update.sh"
  elsewhere "https://127.0.0.1:$https/" | grep -q 'Changed by the update' || fail "the proxy runs with its old files"
  sed -i 's/<h1>Changed by the update/<h1>Address not allowed/' "$dir/other-address.html"
  until_true "the agent is connected again" connected

  step "A renewed certificate for the same key: the agent goes on"
  mv "$dir/certs/siphon.pem" "$work/away/renewed.pem"
  "$dir/example-certs.sh"
  if cmp -s "$dir/certs/siphon.pem" "$work/away/renewed.pem"; then fail "it is the old certificate"; fi
  begin_anew
  until_true "the agent is connected again" connected
  request $https GET / > /dev/null

  step "An own certificate with a new key: the agent says so, and the command from SIPHON helps"
  own_certificate "$host"
  # As the guide says: looked at before they are put in place.
  said="$(cd "$dir" && ./check-certs.sh certs/siphon.pem certs/siphon.key)" || fail "a good certificate is refused: $said"
  grep -q "is for $host" <<< "$said" || fail "the check does not say what it is for: $said"
  "$dir/example-certs.sh" | grep -q 'certs/siphon.pem is there and stays' || fail "it does not say what it leaves"
  begin_anew
  # Only the root is known here, so the proxy has to send the chain.
  cp "$own/root.pem" "$work/proxy-authority.pem"
  request $https GET / > /dev/null
  names_the_key() { { docker exec "$contained" siphon-agent status 2>&1 || true; } | grep -q 'uses another key'; }
  until_true "the agent names the cause" names_the_key
  pin="$(pin_in "$(request $https GET /api/v1/agents/update-command | field command)")"
  docker exec "$contained" siphon-agent trust "https://$host:$https" --pin "$pin"
  docker restart "$contained" > /dev/null
  until_true "the agent is connected again" connected
  docker rm -f "$contained" > /dev/null

  step "Without its certificate the proxy says what is missing"
  mv "$dir/certs/siphon.pem" "$work/away/own.pem"
  before="$(date +%s)"
  in_proxy restart > /dev/null 2>&1
  names_the_file() { in_proxy logs --since "$before" caddy 2>&1 | grep -q 'siphon.pem: no such file'; }
  until_true "the proxy names the file" names_the_file

  step "With a certificate for another name it asks nobody for a better one, and the check says what is wrong"
  "$dir/check-certs.sh" > /dev/null 2>&1 && fail "the check misses that there is no certificate"
  mv "$dir/certs/siphon.key" "$work/away/own.key"
  own_certificate other.test
  before="$(date +%s)"
  in_proxy restart > /dev/null 2>&1
  tried() { in_proxy logs --since "$before" caddy 2>&1 | grep -q 'https://127.0.0.1:1/'; }
  until_true "it looks for another certificate where nobody is" tried
  if in_proxy logs --since "$before" caddy 2>&1 | grep -qiE 'letsencrypt|zerossl'; then fail "it asks an authority on the internet"; fi
  # It serves with this one all the same, so browsers warn: healthy, but not right.
  if answers_through; then fail "browsers do not notice"; fi
  for check in check-certs example-certs; do
    if said="$("$dir/$check.sh" 2>&1)"; then fail "$check.sh finds nothing wrong"; fi
    grep -q "siphon.pem is not for $host" <<< "$said" || fail "$check.sh says: $said"
  done
  mv "$work/away/own.key" "$dir/certs/siphon.key"
  mv "$work/away/own.pem" "$dir/certs/siphon.pem"
  begin_anew
  request $https GET / > /dev/null
  "$dir/check-certs.sh" || fail "the check refuses the certificate in use"

  step "Let's Encrypt only with an email address, and nobody else then"
  read_by_caddy() { in_proxy run --rm --no-deps -T caddy caddy adapt --config /etc/caddy/Caddyfile 2> /dev/null; }
  said="$(read_by_caddy)"
  if grep -qiE 'letsencrypt|zerossl|email' <<< "$said"; then fail "it would ask Let's Encrypt without being told to"; fi
  # Some certificates name a server that knows whether they were withdrawn. Caddy would ask it.
  grep -q '"disable_ocsp_stapling":true' <<< "$said" || fail "it asks the authority of a certificate about it"
  said="$(SIPHON_LETSENCRYPT=anna@example.com read_by_caddy)"
  grep -q '"email":"anna@example.com"' <<< "$said" || fail "the email address is missing: $said"
  [[ "$(grep -oE 'https://[^"]+' <<< "$said" | grep -v "^https://$host" | sort -u)" == https://acme-v02.api.letsencrypt.org/directory ]] \
    || fail "it would ask somebody else: $said"
  if grep -q '/certs/' <<< "$said"; then fail "it needs the files, too: $said"; fi

  step "AXIOM on the same machine"
  docker network create "$axiom" > /dev/null
  # It says what arrives, as AXIOM would see it.
  docker run -d --name "$axiom" --network "$axiom" --network-alias axiom -v "$own/root.pem:/root.pem:ro" \
    python:3-alpine python -c '
import http.server, json
class Answer(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        size = left = int(self.headers.get("Content-Length") or 0)
        while left:
            got = len(self.rfile.read(min(left, 1 << 20)))
            if not got: return
            left -= got
        said = {name.lower(): value for name, value in self.headers.items()}
        self.send_response(200); self.end_headers()
        self.wfile.write(json.dumps({**said, "size": size}).encode())
    do_POST = do_GET
    def log_message(self, *_): pass
http.server.ThreadingHTTPServer(("", 8000), Answer).serve_forever()' > /dev/null
  printf 'COMPOSE_FILE=docker-compose.yml:axiom.yml\nAXIOM_HOST=axiom.test\nAXIOM_NETWORK=%s\n' "$axiom" >> "$settings"
  sums="$(sha256sum "$dir"/certs/siphon.*)"
  "$dir/example-certs.sh"
  [[ "$(sha256sum "$dir"/certs/siphon.*)" == "$sums" ]] || fail "the own certificate was replaced"
  in_proxy up -d --wait
  to_axiom() {
    curl -sS --cacert "$dir/authority/authority.pem" --resolve "axiom.test:$https:127.0.0.1" "$@" "https://axiom.test:$https/api"
  }
  said="$(to_axiom -H 'X-Forwarded-For: 192.0.2.99' -H 'Remote-User: anna')"
  [[ "$(field host <<< "$said") $(field x-forwarded-proto <<< "$said")" == "axiom.test:$https https" ]] || fail "AXIOM gets: $said"
  if grep -q '192.0.2.99' <<< "$said"; then fail "a client can make up its address: $said"; fi
  if grep -q 'anna' <<< "$said"; then fail "people can say themselves who they are: $said"; fi
  truncate -s 200000000 "$work/large"
  [[ "$(to_axiom -X POST -T "$work/large" | field size)" == 200000000 ]] || fail "200 MB do not arrive"
  truncate -s 220000000 "$work/large"
  [[ "$(to_axiom -X POST -T "$work/large" -o /dev/null -w '%{http_code}')" == 413 ]] || fail "there is no limit for uploads"
  request $https GET / > /dev/null
  said="$(elsewhere "https://127.0.0.1:$https/")"
  grep -q 'Address not allowed' <<< "$said" || fail "no page under another address: $said"
  if tells "$said" || grep -qi axiom <<< "$said"; then fail "the page tells a name that is allowed: $said"; fi
  # The plugin in AXIOM asks SIPHON under its usual name, and knows the authority.
  docker exec "$axiom" python -c "
import ssl, urllib.request
known = ssl.create_default_context(cafile='/root.pem')
print(urllib.request.urlopen('https://$host:$https/api/public/utils/healthcheck', context=known).status)" | grep -qx 200 \
    || fail "AXIOM does not reach SIPHON through the proxy"

  step "On another server with the files of this one, after an installation that was interrupted"
  in_proxy down
  compose three stop
  copy_of_repository four
  cp -a "$dir/.env" "$dir/certs" "$dir/authority" "$work/four/deploy/proxy/"
  if SIPHON_PASSWORD=short install_proxy four; then fail "installed with a password that is too short"; fi
  if said="$(install_proxy four 2>&1)"; then fail "installed over an installation"; fi
  # What it says is what helps.
  compose four up -d --wait
  compose four exec -T -e SIPHON_PASSWORD siphon siphon user create --username "$SIPHON_ADMIN" --superuser < /dev/null
  said="$(sed -n 's/^ *\(cd deploy\/proxy && .*\)$/\1/p' <<< "$said")"
  [[ -n "$said" ]] || fail "it does not say how to start the proxy"
  (cd "$work/four" && bash -c "$said")
  rm "$work/cookies-$https"
  sign_in $https
  # Agents know SIPHON by this key.
  cmp "$dir/certs/siphon.key" "$work/four/deploy/proxy/certs/siphon.key"
}

# pin_in <text>: the key that an agent is to accept.
pin_in() { grep -oE 'sha256//[A-Za-z0-9+/=]+' <<< "$1" | head -1; }

base64 -d > "$work/logo.png" <<< iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==
[[ "${1:-}" == proxy ]] || { checks_part; scripts_part; }
[[ "${1:-}" != checks ]] || exit 0
proxy_part
[[ "${1:-}" != proxy ]] || exit 0

step "A host name with https:// is refused before anything is written"
copy_of_repository refused
for host in https://siphon.example.com siphon.example.com/login; do
  if refused="$(COMPOSE_PROJECT_NAME="siphon-install-test-$$-refused" \
    "$work/refused/deploy/install.sh" --host "$host" --port 127.0.0.1:18102 < /dev/null 2>&1)"; then
    fail "installed with the wrong host name $host"
  fi
  grep -q 'without https://' <<< "$refused" || fail "no good reason: $refused"
done
[[ ! -e "$work/refused/deploy/app.env" ]] || fail "settings were written for a wrong host name"

step "Install from source, with a local certificate"
install one 18100 --local
compose one exec -T siphon siphon local-ca > "$work/authority.pem"
if curl -sS "https://localhost:18100/" > /dev/null 2>&1; then
  fail "the certificate is trusted without the authority"
fi
grep -qx 'PUBLIC_URL=https://localhost:18100' "$work/one/deploy/app.env" || fail "wrong public address"
request 18100 GET / | grep -q '<div id="app">' || fail "the web app is missing"
sign_in 18100
company="$(post 18100 /api/v1/companies '{"name": "Acme", "time_zone": "Europe/Warsaw"}' | grep -o '"id":"[^"]*"' | head -1 | cut -d'"' -f4)"
[[ -n "$company" ]] || fail "no company was created"
request 18100 PUT "/api/v1/companies/$company/logo" -F "file=@$work/logo.png" > /dev/null
compose one exec -T siphon siphon check

step "Secrets are only readable by the owner, and a second installation is refused"
for file in .env app.env; do
  [[ "$(stat -c %a "$work/one/deploy/$file")" == 600 ]] || fail "$file can be read by others"
done
if (cd "$work/one" && deploy/install.sh --host localhost < /dev/null); then
  fail "installed over an installation"
fi

step "Update"
"$work/one/deploy/update.sh"
request 18100 GET "/api/v1/companies/$company" | grep -q '"Acme"' || fail "company lost by the update"
backup="$(compose one exec -T siphon sh -c 'ls /backups/*.siphonbak' | tail -1)"
[[ -n "$backup" ]] || fail "the update made no backup"

step "It asks GitHub for the newest version"
asked() { compose one logs siphon 2>&1 | grep -qE 'periodic task check_updates: .*(is the newest version|is out)'; }
until_true "an answer about the newest version" asked

step "The containers have no rights that they do not need"
rights() { compose one exec -T "$1" sed -n "$2" /proc/self/status < /dev/null | tr -d '\n'; }
[[ "$(rights siphon 's/^CapBnd:\t//p')" == 0000000000000000 ]] || fail "SIPHON has rights of root"
for service in siphon db; do
  [[ "$(rights $service 's/^NoNewPrivs:\t//p')" == 1 ]] || fail "$service could get more rights"
done

step "An update that fails says how to go back, and that works"
settings="$work/one/deploy/app.env"
# A password with special characters, as the file says to write it.
echo "EMAIL_HOST_PASSWORD='pa\$word #1'" >> "$settings"
cp -p "$settings" "$work/good.env"
# With this SIPHON ends as soon as it starts.
sed -i 's|^DATABASE_URL=.*|DATABASE_URL=postgres://siphon:wrong@db:5432/siphon|' "$settings"
if "$work/one/deploy/update.sh" > "$work/said" 2>&1; then cat "$work/said"; fail "the update did not notice that SIPHON does not start"; fi
cp -p "$work/good.env" "$settings"
compose one up -d --wait
[[ "$(compose one exec -T siphon printenv EMAIL_HOST_PASSWORD < /dev/null)" == 'pa$word #1' ]] || fail "SIPHON got another password"
post 18100 /api/v1/companies '{"name": "After the backup", "time_zone": "Europe/Warsaw"}' > /dev/null
# Here is no git that could bring the version before.
sed -n '/this goes back to/,$p' "$work/said" | sed -n 's/^  //p' | sed 's/^git checkout .* && //' > "$work/way-back"
grep -q 'siphon restore' "$work/way-back" || { cat "$work/said"; fail "it does not say how to go back"; }
cat "$work/way-back"
(cd "$work/one" && bash -e "$work/way-back" < /dev/null)
rm "$work/cookies-18100"
sign_in 18100
companies="$(request 18100 GET /api/v1/companies)"
grep -q '"Acme"' <<< "$companies" || fail "the company is not in the backup"
if grep -q 'After the backup' <<< "$companies"; then fail "it is not the state of the backup"; fi
request 18100 GET "/api/v1/companies/$company/logo" | cmp - "$work/logo.png"

step "An agent on another machine: nothing is left behind when it cannot be set up"
network="$(docker inspect -f '{{range $name, $_ := .NetworkSettings.Networks}}{{$name}}{{end}}' "$(compose one ps -q siphon)")"
# On a real machine ports below 1024 need a right; Docker gives it to everybody otherwise.
docker run -d --name "$machine" --network "$network" --sysctl net.ipv4.ip_unprivileged_port_start=1024 \
  debian:bookworm-slim sleep infinity > /dev/null
on sh -c 'apt-get -qq update && apt-get -qq install -y --no-install-recommends curl file procps socat sudo' > /dev/null 2>&1
# The address of SIPHON is https://localhost:18100 in this test, so it has to be that here, too.
docker exec -d "$machine" socat TCP-LISTEN:18100,fork,reuseaddr,bind=127.0.0.1 TCP:siphon:8100
made="$(post 18100 /api/v1/agents '{"name": "Machine 1"}')"
agent="$(field agent.id <<< "$made")"
setup="$(field setup.command <<< "$made")"
code="$(grep -oE '[a-z2-7]{5}(-[a-z2-7]{5}){3}' <<< "$setup")"

nothing_there() {
  on sh -c 'ls -A /usr/local/bin; ls -d /var/lib/siphon-agent; id siphon-agent; grep ^siphon-agent: /etc/group' 2> /dev/null | grep -q . \
    && fail "something was left behind"
  return 0
}
if said="$(on sh -c "${setup//$code/aaaaa-aaaaa-aaaaa-aaaaa}" 2>&1)"; then fail "a wrong code was accepted"; fi
grep -q 'This code is not valid any more' <<< "$said" || fail "no good reason: $said"
nothing_there
if said="$(docker exec -u nobody "$machine" sh -c "${setup/sudo sh/sh}" 2>&1)"; then fail "installed without root"; fi
grep -q 'sudo' <<< "$said" || fail "no good reason: $said"
nothing_there
# Somebody ends it while it waits for SIPHON: here a program that never gets an answer.
docker exec -i "$machine" sh -c 'mkdir /tmp/slow && cat > /tmp/slow/curl && chmod 755 /tmp/slow/curl' << 'EOF'
#!/bin/sh
while [ "$1" != -o ]; do shift; done
printf '#!/bin/sh\n[ "$1" = --version ] || { touch /tmp/waits; sleep 30; }\n' > "$2"
EOF
docker cp -q "$work/one/crates/siphon-agent/install.sh" "$machine:/tmp/install.sh"
for signal in INT TERM HUP; do
  said="$(on sh -c "rm -f /tmp/waits; PATH=/tmp/slow:\$PATH timeout -s $signal 1 sh /tmp/install.sh https://siphon.test aaaaa" 2>&1)" \
    && fail "it goes on after $signal"
  on test -e /tmp/waits || fail "it did not come to that: $said"
  grep -q 'Nothing was changed' <<< "$said" || fail "it does not say what is left after $signal: $said"
  nothing_there
done

step "The command from SIPHON installs the agent and starts nothing"
said="$(on sh -c "$setup" 2>&1)" || fail "$said"
grep -q 'sudo siphon-agent run' <<< "$said" || fail "it does not say how to start: $said"
[[ "$(on stat -c '%U %a' /var/lib/siphon-agent)" == 'siphon-agent 700' ]] || fail "others can read the agent's folder"
if on pgrep siphon-agent; then fail "the agent was started"; fi
if on sh -c 'grep -rls siphon /etc/systemd /etc/init.d /etc/cron* /var/spool/cron 2> /dev/null'; then
  fail "something would start the agent by itself"
fi

start_agent() { docker exec -d "$machine" sh -c 'exec sudo siphon-agent run >> /tmp/agent.log 2>&1'; }
is_online() { [[ "$(request 18100 GET "/api/v1/agents/$1" | field online)" == "${2:-true}" ]]; }
start_agent
until_true "the agent is online" is_online "$agent"
pid="$(on pgrep -x siphon-agent)"
uid="$(on id -u siphon-agent)"
[[ "$(on awk '/^Uid:/ {print $2, $3, $4, $5}' "/proc/$pid/status")" == "$uid $uid $uid $uid" ]] \
  || fail "the agent does not run as its own user"
[[ "$(on awk '/^Cap(Eff|Prm):/ {print $2}' "/proc/$pid/status" | sort -u)" == 0000000000000400 ]] \
  || fail "the agent may do more than open low ports"
[[ "$(on awk '/^Max open files/ {print $4}' "/proc/$pid/limits")" -ge 4096 ]] || fail "too few open files are allowed"

step "Its test page answers over HTTPS on port 443, also without SIPHON"
me="$(request 18100 GET /api/v1/users/self | field id)"
request 18100 PUT "/api/v1/companies/$company/members/$me" -H 'Content-Type: application/json' \
  --data '{"roles": ["operator"]}' > /dev/null
engagement="$(post 18100 "/api/v1/companies/$company/engagements" '{"name": "Staff test"}' | field id)"
request 18100 PATCH "/api/v1/engagements/$engagement" -H 'Content-Type: application/json' --data '{
  "approver": {"name": "Anna Kowalska", "role": "CISO", "contact": "anna@acme.com"},
  "emergency_contact": {"name": "Service desk", "contact": "+48 22 555 01 00"}}' > /dev/null
request 18100 PUT "/api/v1/engagements/$engagement/scope" -H 'Content-Type: application/json' --data "{
  \"domains\": [\"acme.com\"], \"starts_on\": \"$(date -d '-2 days' +%F)\", \"ends_on\": \"$(date -d '+30 days' +%F)\"}" > /dev/null
echo '%PDF-1.4 signed' > "$work/signed.pdf"
request 18100 POST "/api/v1/engagements/$engagement/authorizations" \
  -H "X-CSRFToken: $(awk '$6 == "siphon_csrf" {print $7}' "$work/cookies-18100")" -F "file=@$work/signed.pdf" > /dev/null

# As the documentation says it for trying things out.
openssl req -x509 -newkey rsa:3072 -nodes -days 30 -keyout "$work/pages.key" -out "$work/pages.pem" \
  -subj "/CN=pages.test" -addext "subjectAltName=DNS:pages.test" 2> /dev/null
# address_on <agent> <port> [scenario]: a web address with that certificate; prints its id.
address_on() {
  local id shows=null
  [[ -z "${3:-}" ]] || shows="\"$3\""
  id="$(post 18100 "/api/v1/engagements/$engagement/addresses" \
    "{\"agent\": \"$1\", \"host\": \"pages.test\", \"port\": $2, \"test_scenario\": $shows}" | field id)"
  request 18100 PUT "/api/v1/engagements/$engagement/addresses/$id/certificate" \
    -H "X-CSRFToken: $(awk '$6 == "siphon_csrf" {print $7}' "$work/cookies-18100")" \
    -F "chain=@$work/pages.pem" -F "key=@$work/pages.key" > /dev/null
  echo "$id"
}
test_of() { request 18100 GET "/api/v1/engagements/$engagement/addresses/$1/test"; }
docker cp -q "$work/pages.pem" "$machine:/tmp/pages.pem"
# browse <link> [curl arguments]: as a person's browser that knows the certificate.
browse() {
  local link="$1"
  shift
  on curl -fsSL --cacert /tmp/pages.pem -b /tmp/jar -c /tmp/jar \
    --resolve pages.test:443:127.0.0.1 --resolve pages.test:8443:127.0.0.1 "$@" "$link" 2> /dev/null
}
answers() { browse "$1" | grep -q 'Type anything'; }
address="$(address_on "$agent" 443)"
link="$(test_of "$address" | field link)"
[[ "$link" == https://pages.test/* ]] || fail "a strange link: $link"
until_true "the test page answers" answers "$link"

compose one stop siphon
answers "$link" || fail "the page is gone without SIPHON"
browse "$link" --data 'answer=hello' | grep -q 'It works' || fail "the form does not work without SIPHON"
compose one up -d --wait
arrived() { test_of "$address" | grep -q '"submitted"'; }
until_true "what was sent meanwhile arrives" arrived

step "After a crash the agent goes on when somebody starts it"
on pkill -9 -x siphon-agent
until_true "SIPHON notices" is_online "$agent" false
sleep 2
if on pgrep -x siphon-agent; then fail "the agent came back by itself"; fi
start_agent
until_true "the agent is online again" is_online "$agent"
until_true "the test page answers again" browse "$link"

step "The same script updates the agent, and does not replace it"
until_true "the agent says that it is connected" on sh -c 'sudo siphon-agent status > /tmp/status'
status="$(on cat /tmp/status)"
if said="$(on sh -c "$setup" 2>&1)"; then fail "installed over an agent"; fi
grep -q 'agent of https://localhost:18100 already' <<< "$said" || fail "no good reason: $said"
update="$(request 18100 GET /api/v1/agents/update-command | field command)"
on sh -c "$update" || fail "the update does not work"
[[ "$(on sh -c 'sudo siphon-agent status || true' | grep -E '^(Server|Agent):')" == "$(grep -E '^(Server|Agent):' <<< "$status")" ]] \
  || fail "the update changed the agent"

step "When SIPHON's certificate has another key, the command for an update helps"
on sudo siphon-agent trust https://localhost:18100 --pin 'sha256//AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA='
on pkill -x siphon-agent
until_true "SIPHON notices" is_online "$agent" false
start_agent
says_another_key() { on sh -c 'sudo siphon-agent status || true' 2>&1 | grep -q 'uses another key'; }
until_true "the agent names the cause" says_another_key
on sh -c "$update" || fail "the update does not work"
on pkill -x siphon-agent
sleep 1
start_agent
until_true "the agent is online again" is_online "$agent"
request 18100 GET /agent/siphon-agent-aarch64 > /dev/null
docker cp -q "$work/answer" "$machine:/tmp/arm"
on file /tmp/arm | grep 'ARM aarch64' | grep -q 'static' || fail "not a static ARM program: $(on file /tmp/arm)"

step "The agent is removed from its machine, but not while only it has results"
uninstall() { on sudo siphon-agent uninstall "$@" 2>&1; }
end_agent() { on pkill -x siphon-agent; until_true "the agent has ended" on sh -c '! pgrep -x siphon-agent'; }
if said="$(uninstall)"; then fail "removed while it was running"; fi
grep -q 'is running' <<< "$said" || fail "no good reason: $said"
compose one stop siphon
browse "$link" > /dev/null || fail "the page is gone without SIPHON"
end_agent
if said="$(uninstall)"; then fail "results were lost"; fi
grep -q 'https://localhost:18100 does not have yet' <<< "$said" || fail "no good reason: $said"
compose one up -d --wait
start_agent
until_true "the agent is online after that" is_online "$agent"
nothing_waits() { on sudo siphon-agent status | grep -q '^Waiting: *0 '; }
until_true "it could deliver them" nothing_waits
end_agent
said="$(uninstall)" || fail "it is not removed: $said"
nothing_there
# Set up again, without a word about the one before; this one is given up with what it has.
setup="$(post 18100 /api/v1/agents '{"name": "Machine 1 again"}' | field setup.command)"
on sh -c "$setup" || fail "it cannot be set up again"
uninstall --discard-results > /dev/null || fail "it is not removed again"
nothing_there

step "The agent as a container"
docker build -q --target agent -t "$SIPHON_AGENT_IMAGE" "$work/one" > /dev/null
made="$(post 18100 /api/v1/agents '{"name": "Machine 2"}')"
second="$(field agent.id <<< "$made")"
setup="$(field setup.command <<< "$made")"
# In the network of the other machine, where localhost:18100 leads to SIPHON.
docker run -d --name "$contained" -v "$contained:/var/lib/siphon-agent" --network "container:$machine" \
  -e SIPHON_SERVER=https://localhost:18100 \
  -e SIPHON_CODE="$(grep -oE '[a-z2-7]{5}(-[a-z2-7]{5}){3}' <<< "$setup")" \
  -e SIPHON_PIN="$(pin_in "$setup")" "$SIPHON_AGENT_IMAGE" > /dev/null
until_true "the agent in the container is online" is_online "$second"
entry="$(request 18100 GET /api/v1/library | field 0.id)"
example="$(post 18100 "/api/v1/scenarios/$entry/copy" "{\"company\": \"$company\", \"name\": \"Remote work\"}" | field id)"
address="$(address_on "$second" 8443 "$example")"
link="$(test_of "$address" | field link)"
shows() { grep -q "$1" <<< "$(browse "${@:2}")"; }
until_true "it shows the first page of the example" shows 'Working from home' "$link"
shows 'Sign in with your work account' "$link" --data 'days=None' --data 'device=Both' || fail "the second page does not follow"
sign_in_page="${link%/*}/sign-in"
shows 'Enter your password' "$sign_in_page" --data 'username=anna' || fail "the rule of the example does not work"
shows 'This was a security exercise' "$sign_in_page" --data 'username=anna' --data 'password=secret-of-anna' \
  || fail "the last page does not follow"
until_true "what was sent arrives" arrived
if test_of "$address" | grep -q 'secret-of-anna\|Both'; then fail "a test keeps what was typed"; fi
if docker exec "$contained" grep -rqs 'secret-of-anna' /var/lib/siphon-agent; then fail "it is on the agent's disk"; fi
# A folder that it cannot use is not taken for a new agent.
if said="$(docker run --rm --tmpfs /var/lib/siphon-agent:uid=0,mode=700 "$SIPHON_AGENT_IMAGE" 2>&1)"; then
  fail "it runs without its folder"
fi
grep -q 'SIPHON_' <<< "$said" && fail "it asks for a setup instead of naming the cause: $said"
grep -q '/var/lib/siphon-agent' <<< "$said" || fail "no good reason: $said"
docker restart "$contained" > /dev/null
until_true "it goes on after a restart" is_online "$second"
# As for an update: another container with the same folder is the same agent.
docker rm -f "$contained" > /dev/null
until_true "SIPHON notices" is_online "$second" false
docker run -d --name "$contained" -v "$contained:/var/lib/siphon-agent" --network "container:$machine" "$SIPHON_AGENT_IMAGE" > /dev/null
until_true "it goes on in a new container" is_online "$second"
docker rm -f "$contained" "$machine" > /dev/null

step "Install a second time and restore the backup there"
compose one exec -T siphon siphon backup --output - > "$work/moved.siphonbak"
password="$SIPHON_PASSWORD"
SIPHON_PASSWORD="Another-Pass-$$" install two 18101 --no-tls --image "$SIPHON_IMAGE"
# The alert about a new version names the image.
[[ "$(compose two exec -T siphon printenv SIPHON_IMAGE < /dev/null)" == "$SIPHON_IMAGE" ]] || fail "SIPHON does not know its image"
if compose two run --rm -T siphon restore --input - --yes < "$work/moved.siphonbak"; then
  fail "restored with the wrong keys"
fi
for key in ENCRYPTION_KEYS DEFAULT_ENCRYPTION_KEY_ID BACKUP_KEY; do
  sed -i "/^$key=/d" "$work/two/deploy/app.env"
  grep "^$key=" "$work/one/deploy/app.env" >> "$work/two/deploy/app.env"
done
compose two stop siphon
compose two run --rm -T siphon restore --input - --yes < "$work/moved.siphonbak"
compose two up -d --wait
SIPHON_PASSWORD="$password" sign_in 18101
request 18101 GET "/api/v1/companies/$company" | grep -q '"Acme"' || fail "company missing"
request 18101 GET "/api/v1/companies/$company/logo" | cmp - "$work/logo.png"
compose two exec -T siphon siphon local-ca | cmp - "$work/authority.pem"
compose two exec -T siphon siphon check

step "Lost files are noticed"
compose two exec -T siphon sh -c 'rm -r /data/*'
if found="$(compose two exec -T siphon siphon check)"; then fail "siphon check finds nothing wrong"; fi
# The logo and the signed authorization.
grep -q 'Stored files: 2 of 2 missing' <<< "$found" || fail "not reported: $found"
for lost in $(grep -A2 'Stored files:' <<< "$found" | tail -2); do
  compose one exec -T siphon cat "/data/$lost" > "$work/lost"
  compose two exec -T siphon sh -c "mkdir -p /data/${lost%/*} && cat > /data/$lost" < "$work/lost"
done
compose two exec -T siphon siphon check
request 18101 GET "/api/v1/companies/$company/logo" | cmp - "$work/logo.png"
