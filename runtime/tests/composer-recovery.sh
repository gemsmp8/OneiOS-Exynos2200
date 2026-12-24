#!/bin/sh
# Exercise recovery helpers without Android or service changes.
set -eu
script=${1:-"$(dirname "$0")/../scripts/oneios_return.sh"}
helpers=$(sed -n '/^# BEGIN composer recovery helpers$/,/^# END composer recovery helpers$/p' "$script")
[ -n "$helpers" ]
eval "$helpers"
sleep() { :; }
getprop() {
    case "${1:-}" in
        "") [ "$case_name" != missing ] && echo "[init.svc.$svc]: [running]" ;;
        "init.svc.$svc") [ "$case_name" != missing ] && echo running ;;
        "init.svc_debug_pid.$svc") echo "$mock_pid" ;;
        *) : ;;
    esac
}
case_name=samsung; svc=vendor.hwcomposer-2-4; mock_pid=1029
[ "$(find_composer_service)" = "$svc" ]
mock_pid=1030
wait_composer_restart "$svc" 1029
mock_pid=1029
if wait_composer_restart "$svc" 1029; then echo 'unchanged PID accepted' >&2; exit 1; fi
case_name=qti; svc=vendor.qti.hardware.display.composer; mock_pid=22
[ "$(find_composer_service)" = "$svc" ]
case_name=missing
[ -z "$(find_composer_service)" ]
echo 'composer recovery helper tests passed'
