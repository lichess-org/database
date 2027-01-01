#!/bin/bash

month=${1}
dir=${2}

gen_site() {
  echo "Generating website"
  cd web
  nodejs index.js $dir
  cd ..
}

export_variant() {
  echo "---------------------------"
  mkdir -p $dir/$1
  ./export-single-variant.sh $month $dir/$1 $1
}

./export-broadcast.sh $month $dir
./export-puzzle.sh $dir

gen_site

variants="standard chess960 antichess atomic crazyhouse horde kingOfTheHill racingKings threeCheck"

for variant in $variants; do
  export_variant $variant
  gen_site
done

gen_site

./export-eval.sh $dir

gen_site
