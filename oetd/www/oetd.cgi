#!/bin/sh
# The editor's API (docs/spec/oetd-ui.md §5): one POSTed line = one /run/oetd.sock request, its
# JSON reply back. `editor …` stays socket-only: it is not in the allow-list.
echo "Content-Type: application/json"
echo ""
no() { echo "{\"ok\":false,\"error\":\"$1\"}"; exit 0; }
[ "$REQUEST_METHOD" = POST ] || no "POST only"
[ "${CONTENT_LENGTH:-0}" -le 3145728 ] 2>/dev/null || no "request over 3 MiB"
req=$(head -c "${CONTENT_LENGTH:-0}")
case $req in *"
"*) no "one line only" ;; esac
case ${req%% *} in
describe|get|set|ui|ssh|wifi|app|update|system) printf '%s\n' "$req" | /usr/sbin/oetd ctl ;;
*) no "not allowed" ;;
esac
