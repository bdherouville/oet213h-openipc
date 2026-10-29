#!/bin/sh
# Uploads from the editor (docs/spec/oetd-update.md): the POST body is an app .tar (?app) or the OS tar (?os).
# It goes to /tmp (RAM) and on to oetd, which checks it before anything is written; an OS upload reboots.
echo "Content-Type: application/json"
echo ""
no() { echo "{\"ok\":false,\"error\":\"$1\"}"; exit 0; }
[ "$REQUEST_METHOD" = POST ] || no "POST only"
case $QUERY_STRING in
app) max=33554432 req="app install" ;;
os) max=50331648 req="update os-file" ;;
*) no "upload?app or upload?os" ;;
esac
[ "${CONTENT_LENGTH:-0}" -gt 0 ] && [ "$CONTENT_LENGTH" -le $max ] 2>/dev/null || no "empty, or over $((max >> 20)) MiB"
f=/tmp/oetd-upload-$$.tar
head -c "$CONTENT_LENGTH" > $f
[ "$(wc -c < $f)" -eq "$CONTENT_LENGTH" ] || { rm -f $f; no "upload cut short"; }
printf '%s %s\n' "$req" "$f" | /bin/nc -U /run/oetd.sock
[ "$QUERY_STRING" = os ] || rm -f $f
