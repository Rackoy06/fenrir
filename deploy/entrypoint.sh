#!/bin/sh
# Docker creates a missing config folder as root. Take ownership of it, then
# run the server as an unprivileged user.
set -e
if [ "$(id -u)" = 0 ]; then
  uid="${PUID:-568}"
  gid="${PGID:-568}"
  if [ "$uid" = 0 ]; then
    echo "PUID must not be 0: Fenrir does not run as root." >&2
    exit 1
  fi
  chown -R "$uid:$gid" /config
  exec setpriv --reuid="$uid" --regid="$gid" --clear-groups fenrir-server "$@"
fi
exec fenrir-server "$@"
