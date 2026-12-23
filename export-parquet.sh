#!/bin/bash -e

image=${IMAGE:-ghcr.io/lichess-org/database/export:latest}

out=
podman_args=(--rm --init --network host --user "$(id -u):$(id -g)")
if [ "$(id -u)" -ne 0 ]; then
  podman_args+=(--userns keep-id)
fi
export_args=()

while [ $# -gt 0 ]; do
  case "$1" in
    --out)
      out=${2:?--out requires a directory}
      shift 2
      ;;
    --out=*)
      out=${1#--out=}
      shift
      ;;
    *)
      export_args+=("$1")
      shift
      ;;
  esac
done

if [ -n "$out" ]; then
  mkdir -p "$out"
  podman_args+=(--mount "type=bind,source=$(realpath "$out"),target=/out")
  export_args+=(--out /out)
fi

exec podman run "${podman_args[@]}" "$image" "${export_args[@]}"
