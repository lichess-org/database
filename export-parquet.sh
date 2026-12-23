#!/bin/bash -e

image=${IMAGE:-ghcr.io/lichess-org/database/export:latest}

out=
docker_args=(--rm --init --network host --user "$(id -u):$(id -g)")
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
  docker_args+=(--mount "type=bind,source=$(realpath "$out"),target=/out")
  export_args+=(--out /out)
fi

exec docker run "${docker_args[@]}" "$image" "${export_args[@]}"
