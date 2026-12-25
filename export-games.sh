#!/bin/bash -e

month=${1}
dir=${2}
parquet_dir=${3:-$dir/dataset}

if [ -z "$month" ] || [ -z "$dir" ]; then
  echo "Usage: $0 <YYYY-MM> <dir> [<parquet-dir>]"
  exit 1
fi

game_db=${GAME_DB:-mongodb://172.16.0.50:27017,172.16.0.51:27017,172.16.0.52:27017/lichess}

openings=$(mktemp -d)
trap 'rm -rf "$openings"' EXIT

echo "Fetching openings"
curl -sS --fail --fail-early --retry 3 \
  "https://raw.githubusercontent.com/lichess-org/chess-openings/master/{a,b,c,d,e}.tsv" \
  -o "$openings/#1.tsv"

echo "Export games until $month to $dir and $parquet_dir"

nice -n19 ./export-parquet.sh \
  --db "$game_db" \
  --until "$month" \
  --out "$parquet_dir" \
  --pgns "$dir" \
  --openings "$openings/a.tsv" \
  --openings "$openings/b.tsv" \
  --openings "$openings/c.tsv" \
  --openings "$openings/d.tsv" \
  --openings "$openings/e.tsv"

variants="standard chess960 antichess atomic crazyhouse horde kingOfTheHill racingKings threeCheck"

for variant in $variants; do
  echo "---------------------------"
  ./index-pgn.sh "$month" "$dir/$variant" "$variant"
done
