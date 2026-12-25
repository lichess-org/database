# lichess DB

This code exports the Lichess game database as PGN and parquet files, as well as
broadcasts, puzzles and evaluations.

Files are available on [https://database.lichess.org](https://database.lichess.org).

Use them to do great things. Please share the results!

## Usage

```
# export everything for Jan 2026, and generate the website
./export.sh 2026-01 /path/to/website

# export only games, for all missing months until Jan 2026
./export-games.sh 2026-01 /path/to/website
```

Games of a month can only be exported on the 23rd of the following month or
later. Set `GAME_DB` to override the MongoDB connection string.
