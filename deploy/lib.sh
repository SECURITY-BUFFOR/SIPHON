# Shared by deploy/install.sh and deploy/update.sh.

set_env() {
  local file="$1" key="$2" value="$3"
  if grep -q "^$key=" "$file" 2>/dev/null; then
    sed -i "s|^$key=.*|$key=$value|" "$file"
  else
    # Somebody's editor may have left out the end of the last line.
    [[ ! -s "$file" || -z "$(tail -c 1 "$file")" ]] || echo >> "$file"
    echo "$key=$value" >> "$file"
  fi
}

# get_env <file> <key>: the value as Compose reads it, or nothing, also when there is no such file.
get_env() {
  local value
  [[ -e "$1" ]] || return 0
  value="$(sed -n "s/^[[:space:]]*$2[[:space:]]*=[[:space:]]*//p" "$1" | tail -1)"
  case "$value" in
    \"*) value="${value#\"}" value="${value%%\"*}" ;;
    \'*) value="${value#\'}" value="${value%%\'*}" ;;
    *) value="${value%%[[:space:]]#*}" value="${value%"${value##*[![:space:]]}"}" ;;
  esac
  printf '%s\n' "$value"
}

# Whether this is a full name, such as siphon.example.com. Names without a dot belong to the
# services in Docker's networks, and an address cannot be the name of a site.
is_name() { [[ "$1" =~ ^[A-Za-z0-9]([A-Za-z0-9.-]*[A-Za-z0-9])?$ && "$1" == *.* && ! "$1" =~ ^[0-9.]+$ ]]; }

# port_taken <port> [address]: whether a program on this machine listens there, by default on any address.
port_taken() {
  if [[ -n "${2:-}" ]]; then
    timeout 5 bash -c ': <> "/dev/tcp/$1/$2"' _ "$2" "$1" 2> /dev/null
  else
    grep -qE "^ *[0-9]+: [0-9A-F]+:$(printf %04X "$1") [0-9A-F]+:0000 0A" /proc/net/tcp /proc/net/tcp6 2> /dev/null
  fi
}

# certificate_problem <certificate> <key> <name>: why a server cannot use them, or nothing.
certificate_problem() {
  local pem="$1" key="$2" host="$3" of_pem of_key
  [[ -e "$pem" ]] || { echo "$pem is missing."; return; }
  [[ -e "$key" ]] || { echo "$key is missing."; return; }
  if ! of_pem="$(openssl x509 -in "$pem" -noout -pubkey 2> /dev/null)"; then
    echo "$pem has no certificate in PEM format."
  elif ! of_key="$(openssl pkey -in "$key" -pubout -passin pass: 2> /dev/null)"; then
    echo "$key has no key in PEM format, or the key has a password."
  elif [[ "$of_pem" != "$of_key" ]]; then
    echo "$key does not belong to $pem. The certificate of the server comes first in that file, then its chain."
  elif ! openssl x509 -in "$pem" -noout -checkhost "$host" | grep -q 'does match'; then
    echo "$pem is not for $host."
  elif ! openssl x509 -in "$pem" -noout -checkend 0 > /dev/null; then
    echo "$pem has expired."
  fi
}

# Starts everything and waits until SIPHON answers.
start() {
  if ! docker compose up -d --wait --wait-timeout "${1:-180}"; then
    echo "SIPHON did not start; see: cd deploy && docker compose logs siphon" >&2
    return 1
  fi
}
