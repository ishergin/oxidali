#!/bin/sh
set -eu
test "$#" -eq 1 || { echo "Usage: $0 image.elf" >&2; exit 2; }
symbols="$(nm "$1")"
echo "$symbols" | grep -q ' stack_top$' || { echo "FAIL $1 has no symbols to check" >&2; exit 1; }
if echo "$symbols" | grep -E '9panicking|slice_index_fail|unwrap_failed|expect_failed'; then
    echo "FAIL a panicking path is linked into $1" >&2
    exit 1
fi
