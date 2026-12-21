#!/bin/sh
# run the specs, test/spec/*.tl, or the ones named: test/runspec.sh string lock
cd "$(dirname "$0")" && HOTEL_TEST_CANVAS=1 TL_MODULE_PATH=../modules $TOOL ../tl runspec.tl "$@"
