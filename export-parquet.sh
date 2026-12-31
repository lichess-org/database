#!/bin/bash -e

image=${IMAGE:-ghcr.io/lichess-org/database/export:latest}

out=
pgns=
openings=()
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
    --pgns)
      pgns=${2:?--pgns requires a directory}
      shift 2
      ;;
    --pgns=*)
      pgns=${1#--pgns=}
      shift
      ;;
    --openings)
      openings+=("${2:?--openings requires a file}")
      shift 2
      ;;
    --openings=*)
      openings+=("${1#--openings=}")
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

if [ -n "$pgns" ]; then
  mkdir -p "$pgns"
  podman_args+=(--mount "type=bind,source=$(realpath "$pgns"),target=/pgns")
  export_args+=(--pgns /pgns)
fi

for i in "${!openings[@]}"; do
  podman_args+=(--mount "type=bind,source=$(realpath "${openings[i]}"),target=/openings/$i.tsv,readonly")
  export_args+=(--openings "/openings/$i.tsv")
done

exec podman run "${podman_args[@]}" "$image" "${export_args[@]}"
