#!/bin/bash

month=${1}
dir=${2}
parquet_dir=${3:-$dir/dataset}

if [ -z "$month" ] || [ -z "$dir" ]; then
  echo "Usage: $0 <YYYY-MM> <dir> [<parquet-dir>]"
  exit 1
fi

gen_site() {
  echo "Generating website"
  cd web
  nodejs index.js $dir
  cd ..
}

./export-broadcast.sh $month $dir
./export-puzzle.sh $dir
./export-eval.sh $dir

gen_site

./export-games.sh $month $dir $parquet_dir
status=$?

gen_site

exit $status
