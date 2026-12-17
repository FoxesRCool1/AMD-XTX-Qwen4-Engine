#!/bin/sh
# The negative control changes exactly one server argument inside xtx.sh.
exec "${H15_SERVER:?}" "$@" --spec 0
