#!/bin/sh
# Installs siphon-agent on this machine, or brings it up to date. SIPHON shows the whole command.
#
#   install.sh <server> <code> [--pin <key>]   install it and make this machine an agent
#   install.sh <server> [--pin <key>]          replace the program and the key to accept from the
#                                              server, keep everything else
#
# It puts one program into /usr/local/bin and makes one folder, /var/lib/siphon-agent, for a user
# of its own, siphon-agent. It starts nothing, neither now nor when the machine starts:
#
#   sudo siphon-agent run
#
# To remove all of it again:
#
#   sudo siphon-agent uninstall
set -eu

program=/usr/local/bin/siphon-agent
folder=/var/lib/siphon-agent
user=siphon-agent

say() { printf '%s\n' "$*" >&2; }
fail() { say "$*"; exit 1; }

add_user() {
  if command -v useradd > /dev/null; then
    useradd --system --user-group --no-create-home --home-dir "$folder" --shell /usr/sbin/nologin "$user"
  else
    addgroup -S "$user" && adduser -S -D -H -h "$folder" -s /sbin/nologin -G "$user" "$user"
  fi
}

remove_user() {
  if command -v userdel > /dev/null; then userdel "$user"; else deluser "$user"; fi
}

new='' new_user='' new_folder=''

# Whatever ends this too early, also Ctrl+C: what it made goes away again.
undo() {
  status=$?
  trap '' INT TERM HUP
  [ -z "$new" ] || rm -f "$new"
  [ -z "$new_folder" ] || rm -rf "$folder"
  if [ -n "$new_user" ] && id "$user" > /dev/null 2>&1; then remove_user; fi
  [ "$status" = 0 ] || say "Nothing was changed on this machine."
  exit "$status"
}

# Everything is in here, so a download that breaks off does nothing.
main() {
  server='' code='' pin='' again=''
  while [ $# -gt 0 ]; do
    case "$1" in
      --pin) [ $# -ge 2 ] || fail "--pin needs a value. Copy the whole command from SIPHON."; pin="$2"; shift ;;
      --again) again=--again ;;
      -*) fail "Unknown option: $1" ;;
      *) if [ -z "$server" ]; then server="${1%/}"; elif [ -z "$code" ]; then code="$1"; else fail "Too many values. Copy the whole command from SIPHON."; fi ;;
    esac
    shift
  done
  [ -n "$server" ] || fail "Copy the whole command from SIPHON."
  [ "$(id -u)" = 0 ] || fail "This needs root. Run the command with sudo, as SIPHON shows it."
  [ "$(uname -s)" = Linux ] || fail "The agent runs on Linux only."
  case "$(uname -m)" in
    x86_64 | amd64) machine=x86_64 ;;
    aarch64 | arm64) machine=aarch64 ;;
    *) fail "There is no agent for this processor, $(uname -m). It needs x86_64 or aarch64." ;;
  esac
  if [ -z "$code" ] && [ ! -d "$folder" ]; then
    fail "There is no agent on this machine yet. Add one in SIPHON under Agents, and use the command from there."
  fi

  # Beside the old program: the new one takes its place at once, or not at all.
  mkdir -p "${program%/*}"
  trap undo EXIT
  trap 'exit 130' INT
  trap 'exit 143' TERM
  trap 'exit 129' HUP
  new="$program.new.$$"
  if [ -n "$pin" ]; then
    curl -fsSk --pinnedpubkey "$pin" -o "$new" "$server/agent/siphon-agent-$machine"
  else
    curl -fsS -o "$new" "$server/agent/siphon-agent-$machine"
  fi || fail "The program cannot be downloaded from $server."
  chmod 755 "$new"
  version="$("$new" --version)" || fail "The program does not run on this machine."

  if [ -n "$code" ]; then
    if ! id "$user" > /dev/null 2>&1; then
      new_user=yes
      add_user || fail "The user $user cannot be added."
    fi
    if [ ! -d "$folder" ]; then
      mkdir -p "${folder%/*}"
      new_folder=yes
      mkdir -m 700 "$folder"
    fi
    chown "$user:$user" "$folder"
    "$new" enroll "$server" "$code" ${pin:+--pin "$pin"} $again
  else
    # Without a key to pin, this machine trusts the certificate: the download just showed it.
    "$new" trust "$server" ${pin:+--pin "$pin"}
  fi
  mv -f "$new" "$program"
  # From here on it is an agent, whatever happens.
  new='' new_user='' new_folder=''
  say "Installed: $version"
  if [ -n "$code" ]; then
    say "Start the agent with: sudo siphon-agent run"
    say "Remove it from this machine with: sudo siphon-agent uninstall"
  else
    say "If the agent is running, end it and start it again with: sudo siphon-agent run"
  fi
}

main "$@"
