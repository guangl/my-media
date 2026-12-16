#!/bin/sh
set -eu
cd "$(dirname "$0")"
: "${CFLAGS:=$(pkg-config --cflags dvdnav dvdread libbluray libpng)}"
: "${LIBS:=$(pkg-config --libs dvdnav dvdread libbluray libpng) -lpthread}"
# shellcheck disable=SC2086
${CC:-cc} -std=gnu11 -Wall -Wextra -Werror -O2 $CFLAGS read.c menu.c $LIBS -o "${1:-mymedia-disc}"
