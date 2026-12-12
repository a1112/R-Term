#!/bin/sh

[ -t 0 ] && [ -t 1 ] && stty -echo || exit 1
printf 'ready:%s\n' "$$"

while IFS= read -r command; do
    case "$command" in
        ui-probe) printf '%s\n' 'rterm-output:ui-v1' ;;
        probe) printf '%s\n' 'rterm-output:control-v1' ;;
        size) printf 'size:%s\n' "$(stty size)" ;;
        exit) exit 7 ;;
        *) exit 2 ;;
    esac
done
