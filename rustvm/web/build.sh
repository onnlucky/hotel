#!/bin/sh
# Wrapper around rustvm/web/build.tl (all build logic is in hotel).
set -e
web=$(cd "$(dirname "$0")" && pwd)
hotel=$(cd "$web/../.." && pwd)
exec env TL_MODULE_PATH="$hotel/modules" "$hotel/tl" "$web/build.tl" "$@"
