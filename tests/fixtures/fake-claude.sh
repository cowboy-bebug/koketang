#!/bin/sh
printf '%s\n%s\n' "$*" "$PWD" >> "$KKT_FAKE_LOG"
sleep 600
