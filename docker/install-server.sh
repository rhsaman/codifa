#!/bin/sh
# Install / upgrade the Codifa web server on this host from the uploaded image
# tarball. Run it from the directory that holds codifa-server.tar.gz.
#
#   ./install.sh              # load the image and (re)start the container
#   ./install.sh --bind 0.0.0.0   # publish on every interface (needs TLS in front)
#
# Docker needs root on this host, so the script re-execs itself through sudo.
set -eu

IMAGE="codifa-server:2.2.0"
TARBALL="codifa-server.tar.gz"
BIND="127.0.0.1"

while [ $# -gt 0 ]; do
	case "$1" in
	--bind)
		BIND="$2"
		shift 2
		;;
	--bind=*)
		BIND="${1#*=}"
		shift
		;;
	*)
		echo "unknown argument: $1" >&2
		exit 2
		;;
	esac
done

if [ "$(id -u)" -ne 0 ]; then
	echo "[install] re-running through sudo (docker needs root here)"
	exec sudo --preserve-env=PWD sh "$0" "$@"
fi

if [ ! -f "$TARBALL" ]; then
	echo "[install] $TARBALL not found in $(pwd)" >&2
	exit 1
fi

echo "[install] loading $TARBALL"
docker load -i "$TARBALL"

echo "[install] stopping the previous container (if any)"
docker rm -f codifa >/dev/null 2>&1 || true

echo "[install] starting $IMAGE on ${BIND}:8787"

# The startup log prints the address to open. Inside a container the detected
# address is the private bridge IP, so hand it the host's real one when the port
# is published on every interface (the loopback case needs no help: the log says
# localhost, which is exactly right through an SSH tunnel).
PUBLIC_HOST=""
if [ "$BIND" = "0.0.0.0" ]; then
	PUBLIC_HOST="$(hostname -I 2>/dev/null | awk '{print $1}')"
fi

docker run -d \
	--name codifa \
	--restart unless-stopped \
	-p "${BIND}:8787:8787" \
	-e "CODIFA_PUBLIC_HOST=${PUBLIC_HOST}" \
	-v codifa-data:/data \
	"$IMAGE" >/dev/null

echo "[install] waiting for /health"
i=0
while [ "$i" -lt 60 ]; do
	if docker exec codifa curl -fsS http://127.0.0.1:8787/health >/dev/null 2>&1; then
		break
	fi
	i=$((i + 1))
	sleep 2
done

# `webmode` persists the token directly in the data root (`HOME=/data`), so the
# path has no `.codifa` segment — reading the wrong one made a perfectly healthy
# start look like a failed one.
TOKEN="$(docker exec codifa cat /data/web-token 2>/dev/null || true)"
if [ -z "$TOKEN" ]; then
	echo "[install] server did not start; recent logs:" >&2
	docker logs --tail 30 codifa >&2 || true
	exit 1
fi

HOST_SHOWN="$BIND"
[ "$HOST_SHOWN" = "0.0.0.0" ] && HOST_SHOWN="$(hostname -I 2>/dev/null | awk '{print $1}')"

cat <<EOF

  Codifa is running.

  Dashboard:  http://${HOST_SHOWN}:8787/?token=${TOKEN}

  token file: docker exec codifa cat /data/web-token
  logs:       docker logs -f codifa
  stop:       docker stop codifa

EOF
