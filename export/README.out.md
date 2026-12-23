---
pretty_name: Lichess rated chess games
license: cc0-1.0
tags:
- chess
- games
- lichess
configs:
- config_name: all
  default: true
  data_files: games/**/*.parquet
- config_name: standard
  data_files: games/standard/**/*.parquet
- config_name: chess960
  data_files: games/chess960/**/*.parquet
- config_name: kingOfTheHill
  data_files: games/kingOfTheHill/**/*.parquet
- config_name: threeCheck
  data_files: games/threeCheck/**/*.parquet
- config_name: antichess
  data_files: games/antichess/**/*.parquet
- config_name: atomic
  data_files: games/atomic/**/*.parquet
- config_name: horde
  data_files: games/horde/**/*.parquet
- config_name: racingKings
  data_files: games/racingKings/**/*.parquet
- config_name: crazyhouse
  data_files: games/crazyhouse/**/*.parquet
- config_name: players
  data_files: players.parquet
size_categories:
- {SIZE_CATEGORY}
---

# Lichess rated chess games

## Dataset description

**{NUM_GAMES}** rated games, played on https://lichess.org, updated monthly.

Includes the moves, players, their ratings, thinking time, and Stockfish
analysis for **{ANALYSED_PCT}** of the games.

The parquet files are organized in directories by chess `variant`
(**{STANDARD_PCT}** of games are `standard` for normal chess) and `speed`
category derived from the time control, then hive-partitioned by `year` and
`month` (UTC) of the last move of the game. For example, to select all standard
blitz games:

```sql
SELECT * FROM 'games/standard/blitz/**/*.parquet'
```

Within each partition, the games are sorted by the `last_move`
timestamp.

Player names and titles are provided in a separate `players.parquet` file which
can be joined by `{white,black}_player_id`.

```
.
├── games
│   ├── standard
│   │   ├── classical
│   │   │   ├── year=2013
│   │   │   │   ├── month=01
│   │   │   │   │   ├── part-0000.parquet
│   │   │   │   │   └── part-0001.parquet
│   │   │   ...
│   │   ├── blitz
│   │   ...
│   ├── crazyhouse
|   ...
└── players.parquet
```

## Games

### `id` (*string*)

Game identifier. Game can be found at `https://lichess.org/game/{id}`.

### `variant` (*string*)

One of: `standard` (normal chess), `chess960`, `kingOfTheHill`,
`threeCheck`, `antichess`, `atomic`, `horde`, `racingKings`,
`crazyhouse`.

### `speed` (*string*)

Category derived from the time control. For standard chess, each
speed also has a distinct rating category.

| `clock_initial + 40 * clock_increment` | `speed` |
| --- | --- |
| 0 to 29 | `ultraBullet` |
| 30 to 179 | `bullet` |
| 180 to 479 | `blitz` |
| 480 to 1499 | `rapid` |
| 1500 to 21599 | `classical` |
| | `correspondence` |

### `arena_id`, `swiss_id` (*string | null*)

If not *null*, the game was played in a tournament,
`https://lichess.org/tournament/{arena_id}` or
`https://lichess.org/swiss/{swiss_id}` respectively.

### `{white,black}_player_id` (*uint32*)

Player identifier to join the `players.parquet` file. These ids have no
significance outside of this dataset.

### `{white,black}_bot` (*boolean*)

Indicates that the player account is registered for automated play via the
bot API.

### `{white,black}_rating`, `{white,black}_rating_diff` (*int16 | null*)

The Glicko-2 rating of the players before the game, in the rating category
of the game (`speed` or non-standard variant), and the rating difference due to
the game result. Both rounded from the internal floating-point representation.

### `result` (*string*)

One of: `1-0` (white win), `0-1` (black win), `1/2-1/2` (draw).

### `termination` (*string*)

One of: `Normal`, `Time forfeit`, `Abandoned`, `Rules infraction`,
`Insufficient material`, `Unknown`.

### `start` (*timestamp*)

Start of the game, in milliseconds since the Unix epoch, truncated to full seconds.

### `last_move` (*timestamp*)

Last move played, in milliseconds since the Unix epoch, truncated to full seconds. This is the sort key of the individual parquet files.

### `clock_initial` (*uint32 | null*), `clock_increment` (*uint8 | null*)

The time control of the game, in seconds (initial time and increment for each
move).

Null for correspondence games.

### `{white,black}_berserk` (*boolean*)

Indicates whether the player used Lichess's beserk option in a tournament game.
At the start of a tournament game, a player may choose to sacrifice half of
their initial time and the increment in exchange for additional tournament
points in case of a win.

### `fen` (*string | null*)

todo

### `plies` (*uint16*)

Number of half-moves played in the game.

### `draw_offers` (*uint16[] | null*)

Turns, between 0 and `plies` (inclusive), where the player to move offered
a draw. `plies` itself stands for an offer in the final position, with no
further move.

Draw offers during the opponent's turn are normalized to have occurred one turn
earlier.

Null for games before 2021-03-13, where Lichess has not historically recorded
draw offers. Empty if there were none.

### `issues` (*string[]*)

Historical known issues that *may* affect the game. Values so far:

| issue | when | description |
| --- | --- | --- |
todo

### `moves` (*binary*)

todo

### `eval_cp` (*(int32 | null)[] | null*), `eval_mate` (*(int16 | null)[] | null*)

todo

### `clocks` (*(int32 | null)[] | null*)

## Players

### `id` (*uint32*)

Identifier of the player in this dataset, referenced by
`{white,black}_player_id`.

### `name` (*string*)

The name of the player on Lichess, `https://lichess.org/@/{name}`. Unique
as an ASCII-case insensitive string. Players may change the case of their name.

### `title` (*string | null*)

Real-world chess title of the player, e.g., `GM`, `WGM`, .., or honorary Lichess
title `LM`. Null if the player has no registered title.

### `bot` (*boolean*)

Indicates that the player account is registered for automated play via the
bot API.

## License

Database exports are released under the Creative Commons CC0 license.
Use them for research, commercial purpose, publication, anything you like.
You can download, modify and redistribute them, without asking for permission.
