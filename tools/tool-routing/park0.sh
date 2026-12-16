#!/bin/sh
# The control comparison needs guaranteed cold starts: no parked conversations.
exec "${H15_SERVER:?}" "$@" --park 0
