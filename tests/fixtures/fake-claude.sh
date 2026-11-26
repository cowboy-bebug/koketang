#!/bin/sh
printf '%s\n%s\n' "$*" "$PWD" >> "$KN_FAKE_LOG"
sleep 600
