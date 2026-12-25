#!/usr/bin/env bash
# Prints the release notes for an annotated tag: the tag's message as the overview, then the
# commits since the previous tag as a changelog.
# Usage: packaging/release-notes.sh v0.1.0
set -euo pipefail

tag=$1
previous=$(git describe --tags --abbrev=0 "$tag^" 2>/dev/null || true)
range=${previous:+$previous..}$tag

# The subject and body leave out a GPG or SSH tag signature.
git tag -l --format='%(contents:subject)%0a%0a%(contents:body)' "$tag" | sed -e :a -e '/^\n*$/{$d;N;ba' -e '}'
echo
echo '## Changelog'
echo
echo '```'
# Drops shortlog's "Author (N):" headers, its indentation and the blank lines between authors.
git shortlog --pretty=reference "$range" | grep -vE '^[^ ].* \([0-9]+\):$' | sed -e 's/^      //' -e '/^$/d'
echo '```'
