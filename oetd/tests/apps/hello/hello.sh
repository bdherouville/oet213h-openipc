#!/bin/sh
# Counts taps on its button and tells its web app; shows what the web app sends.
n=0
req() { printf '%s\n' "$1" | /bin/nc -U "$OETD_SOCK" >/dev/null; }
req "ui var count 0"
req "ui var said -"
echo "hello started"
(echo subscribe; while :; do sleep 3600; done) | /bin/nc -U "$OETD_SOCK" | while read -r line; do
	case $line in
	*'"id":"event"'*'"name":"hello.tap"'*)
		n=$((n + 1))
		req "ui var count $n"
		req "app msg hello web {\"taps\":$n}"
		echo "tap $n"
		;;
	*'"id":"app_msg"'*'"name":"hello","to":"app"'*)
		said=$(printf '%s\n' "$line" | sed 's/.*"msg":"\(.*\)"}}$/\1/')
		req "ui var said $said"
		echo "web said: $said"
		;;
	esac
done
