#!/usr/bin/env bash
# Copy one file from AXIOM, rename AXIOM to SIPHON inside it and record where it came from in
# scripts/from-axiom.md, so that fixes made in AXIOM can be carried over later.
#
#   scripts/copy-from-axiom.sh <path in AXIOM> <path in SIPHON>
#
# AXIOM is read from $AXIOM (default: ../AXIOM-security-fixes) and never changed.
set -euo pipefail
cd "$(dirname "$0")/.."
axiom="${AXIOM:-../AXIOM-security-fixes}"
[[ $# -eq 2 ]] || { sed -n '2,7p' "$0"; exit 2; }
source_file="$axiom/$1" target="$2" list=scripts/from-axiom.md

[[ -f "$source_file" ]] || { echo "not found in AXIOM: $1" >&2; exit 1; }
[[ ! -e "$target" ]] || { echo "exists already: $target" >&2; exit 1; }

mkdir -p "$(dirname "$target")"
if grep -qI . "$source_file"; then
  # AXIOMBK1 is the backup format mark; its replacement must also have 8 bytes.
  sed -e 's/pentestusers/users/g' -e 's/AXIOMBK1/SIPHBK01/g' \
      -e 's/\b\([Aa]\)n AXIOM\b/\1 SIPHON/g' \
      -e 's/AXIOM/SIPHON/g' -e 's/Axiom/Siphon/g' -e 's/axiom/siphon/g' "$source_file" > "$target"
  chmod --reference="$source_file" "$target"
else
  cp "$source_file" "$target"
fi

if [[ ! -f "$list" ]]; then
  cat > "$list" <<'MD'
# Files taken from AXIOM

Written by `scripts/copy-from-axiom.sh`. Source: AXIOM 1.0.0 with unreleased changes up to
2026-12-23. The checksum is that of the AXIOM file when it was copied: when it differs from the
file in AXIOM today, AXIOM has changed and the change may be needed here as well. Most files were
trimmed or adapted after copying.

| File in SIPHON | File in AXIOM | SHA-256 of the AXIOM file |
|---|---|---|
MD
fi
echo "| \`$target\` | \`$1\` | \`$(sha256sum "$source_file" | cut -d' ' -f1)\` |" >> "$list"
