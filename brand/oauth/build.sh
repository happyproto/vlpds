#!/bin/sh
# brand/oauth/build.sh <@happyview/design-system checkout>
# tokens.css: happyui.css's fonts and tokens, with the fonts at /fonts/.
# ../oauth.css: tokens.css then theme.css, the OAuth pages' part of the
# --brand-css-file (with ../account.css).
set -eu
here=$(dirname "$0")
dist="$1/dist/happyui/happyui.css"
rev=$(git -C "$1" rev-parse --short HEAD)
{
  echo "/* From @happyview/design-system $rev, dist/happyui/happyui.css: fonts and tokens. Rebuild with build.sh. */"
  sed -n '1,/^\/\* HappyUI base/p' "$dist" | sed '$d' | sed 's#url(\./fonts/#url(/fonts/#'
} > "$here/tokens.css"
cat "$here/tokens.css" "$here/theme.css" > "$here/../oauth.css"
