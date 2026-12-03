#!/bin/sh
# Installs forge-server as a package (docs/deploy.md §2): the binary, the app's web build beside
# it (the console: forge-server serves `<exe dir>/../share/forgecad/web` at /console/ when it is
# there), and the backup and restore scripts.
#   sh deploy/install.sh WEB_BUILD [PREFIX]
# WEB_BUILD: the folder interface/forge-render/web/build.sh made. PREFIX (/usr/local) gets
# bin/forge-server, share/forgecad/web/ and lib/forgecad/{backup,restore,restore-pitr,test-backup}.sh.
# FORGE_SERVER: the binary to install (target/release/forge-server).
set -eu
here=$(cd "$(dirname "$0")" && pwd)
web=${1:?usage: install.sh WEB_BUILD [PREFIX]}
prefix=${2:-/usr/local}
server=${FORGE_SERVER:-$here/../target/release/forge-server}
test -f "$web/index.html" || { echo "install: $web is not a web build (no index.html)" >&2; exit 2; }
test -f "$server" || { echo "install: $server: no such binary (cargo build --release -p forge-server)" >&2; exit 2; }
share=$prefix/share/forgecad
mkdir -p "$prefix/bin" "$share" "$prefix/lib/forgecad"
install -m 0755 "$server" "$prefix/bin/forge-server.new"
mv "$prefix/bin/forge-server.new" "$prefix/bin/forge-server"
# the web build replaced whole: copied beside, then swapped in (a running server never serves
# half of one)
rm -rf "$share/web.new" "$share/web.old"
cp -R "$web" "$share/web.new"
chmod -R a+rX,go-w "$share/web.new"
if [ -d "$share/web" ]; then mv "$share/web" "$share/web.old"; fi
mv "$share/web.new" "$share/web"
rm -rf "$share/web.old"
for s in backup.sh restore.sh restore-pitr.sh test-backup.sh; do
  install -m 0755 "$here/$s" "$prefix/lib/forgecad/$s"
done
echo "installed: $prefix/bin/forge-server, the console in $share/web, the scripts in $prefix/lib/forgecad"
