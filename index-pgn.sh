#!/bin/bash -e

set -o pipefail

month=${1}
dir=${2}
variant=${3}
compressed_file="lichess_db_${variant}_rated_$month.pgn.zst"

if [ ! -f "$dir/$compressed_file" ]; then
  echo "$dir/$compressed_file does not exist. Months can be exported from the 23rd of the following month."
  exit 1
fi

cd "$dir"

echo "Counting games in $compressed_file"

games=$(pzstd -q -d -c -p10 "$compressed_file" | grep --count -F '[Site ')
touch counts.txt
grep -v -F "$compressed_file" counts.txt >counts.txt.new || touch counts.txt.new
echo "$compressed_file $games" >>counts.txt.new
mv counts.txt.new counts.txt

echo "Check summing $compressed_file with $games games"
touch sha256sums.txt
grep -v -F "$compressed_file" sha256sums.txt >sha256sums.txt.new || touch sha256sums.txt.new
sha256sum "$compressed_file" | tee --append sha256sums.txt.new
mv sha256sums.txt.new sha256sums.txt

echo "Creating torrent for $compressed_file"
rm -f "$compressed_file.torrent"
mktorrent --web-seed "https://database.lichess.org/$variant/$compressed_file" --piece-length 20 --announce "udp://tracker.torrent.eu.org:451" "$compressed_file"

echo "Done!"
