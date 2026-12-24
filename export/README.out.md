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

All finished rated games played on https://lichess.org. So far
**{NUM_GAMES}** games, updated monthly.

Includes the moves, players, their ratings, thinking time, and Stockfish
analysis for **{ANALYSED_PCT}** of the games.

The parquet files are organized in directories by chess `variant`
(**{STANDARD_PCT}** of games are `standard` for normal chess) and `speed`
category derived from the time control, then hive-partitioned by `year` and
`month` (UTC) of the last move of the game.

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
│   ...
└── players.parquet
```

## Example

Using [DuckDB](https://duckdb.org/) to find the top-rated standard blitz games
of 2015:

```sql
INSTALL httpfs;
LOAD httpfs;

SELECT
    white.name AS white,
    black.name AS black,
    result,
    'https://lichess.org/game/' || games.id AS url
FROM 'hf://datasets/nfiekas/rated-chess-games/games/standard/blitz/**/*.parquet' AS games
JOIN 'hf://datasets/nfiekas/rated-chess-games/players.parquet' AS white ON white.id = white_player_id
JOIN 'hf://datasets/nfiekas/rated-chess-games/players.parquet' AS black ON black.id = black_player_id
WHERE year = 2015 AND white_rating >= 2200 AND black_rating >= 2200
ORDER BY white_rating + black_rating DESC
LIMIT 10;
```

## Games

### `id` (*string*)

Game identifier. The game can be found at `https://lichess.org/game/{id}`.

### `variant` (*string*)

One of: `standard` (normal chess), `chess960`, `kingOfTheHill`,
`threeCheck`, `antichess`, `atomic`, `horde`, `racingKings`,
`crazyhouse`.

### `speed` (*string*)

Category derived from the time control.

| `clock_initial + 40 * clock_increment` | `speed` |
| --- | --- |
| 0 to 29 | `ultraBullet` |
| 30 to 179 | `bullet` |
| 180 to 479 | `blitz` |
| 480 to 1499 | `rapid` |
| 1500 or more | `classical` |
| null | `correspondence` |

In standard chess each speed also has its own rating category. However, the
mapping and rating categories have changed over time:

- Until 2017-12-02, `rapid` games were rated as classical.
- Until 2015-04-25, rating categories were based on
  `clock_initial + 30 * clock_increment`. For example, 5+5 was rated as blitz.
- Until December 2014, `correspondence` games were rated as classical.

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

How the game ended:

| `termination` | description |
| --- | --- |
| `Normal` | Checkmate, variant ending, resignation, stalemate, or any other draw not listed below (including automatic draws by insufficient material). |
| `Time forfeit` | A player ran out of time or left the game. The result is a draw if the opponent had insufficient material to win, or chose to call a draw after the player left. |
| `Abandoned` | A player did not make their first move in time. |
| `Rules infraction` | The game was ended because the account was ruled to have violated the terms of service *during* the game. Not applied retroactively. |
| `Insufficient material` | A player claimed a draw because their opponent had insufficient material to win. Recorded since August 2025. |
| `Unknown` | The reason is not known. |

### `start` (*timestamp*)

Start of the game, in milliseconds since the Unix epoch, truncated to full
seconds.

### `last_move` (*timestamp*)

Last move played, in milliseconds since the Unix epoch, truncated to full
seconds. This is the sort key of the individual parquet files.

### `clock_initial` (*uint32 | null*), `clock_increment` (*uint16 | null*)

The time control of the game, in seconds (initial time and increment for each
move).

Null for correspondence games.

### `{white,black}_berserk` (*boolean*)

Indicates whether the player used Lichess's berserk option in a tournament game.
At the start of a tournament game, a player may choose to sacrifice half of
their initial time (and possibly the entire increment) in exchange for
additional tournament points in case of a win.

### `fen` (*string | null*)

The initial position of the game, as X-FEN, e.g.,
`nnqrbbkr/pppppppp/8/8/8/8/PPPPPPPP/NNQRBBKR w KQkq - 0 1`.

Null for the standard chess starting position (in `standard` and `chess960`
games).

`threeCheck` games additionally include the numbers of remaining checks that
white and black need to deliver, e.g.,
`rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 3+3 0 1`.

`crazyhouse` games additionally include the pieces in hand (usually `[]`)
and track promoted pieces with `~` (usually none), e.g.,
`rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR[] w KQkq - 0 1`.

`horde` games until 2015-04-09 have black playing the horde (the side without a
king).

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

Historical known issues that *may* affect the game. Depending on your use-case,
you might want to conservatively skip all games with non-empty issue lists.
Values so far, each with one example:

| issue | example | description |
| --- | --- | --- |
| `illegal_move` | [`ltf2weck`](https://lichess.org/ltf2weck) (2013-01-08) | The game contains an illegal move. `moves` stops before it. |
| `missing_moves` | [`1BDZ4S6c`](https://lichess.org/1BDZ4S6c) (2015-05-21) | Fewer moves are stored than were played. `moves` stops at the first gap. Not all such games can be detected. |
| `self_play` | [`wZmDf21B`](https://lichess.org/wZmDf21B) (2014-12-04) | Both players are the same account. |
| `moves_after_end` | [`NrLq6epH`](https://lichess.org/NrLq6epH) (2014-12-25) | Moves were played after the game had already ended. `moves` stops at the end of the game, except after a draw by insufficient material. |
| `result_wrong` | [`fn42iwjc`](https://lichess.org/fn42iwjc) (2013-01-01) | `result` contradicts the final position. |
| `result_suspect` | [`lTs9Ia8d`](https://lichess.org/lTs9Ia8d) (2021-03-12) | `result` may be wrong, because the game ended by time forfeit or abandonment during a server outage (2021-03-08 06:51 to 06:56 UTC, or 2021-03-12 07:02 to 07:07 UTC). |
| `fen_castling_wrong` | [`jGXssOGn`](https://lichess.org/jGXssOGn) (2023-11-11) | The castling rights in the initial `fen` of a Chess960 game do not match the position of the rooks. |
| `last_move_fallback` | [`b379ui8i`](https://lichess.org/b379ui8i) (2013-12-12) | The time of the last move is unknown. `last_move` is set to `start` instead. |
| `rating_suspect` | [`LTsSBxOG`](https://lichess.org/LTsSBxOG) (2022-12-23) | Some ratings were recorded incorrectly in games started on 2022-12-23 from 09:19 to 09:25 UTC. |
| `eval_wrong` | [`zScvp5w0`](https://lichess.org/zScvp5w0) (2016-12-09) | Nearly all evaluations are stuck at the same mate distance. |
| `eval_suspect` | [`gU2jExBi`](https://lichess.org/gU2jExBi) (2020-12-09) | Variant game analysed while evaluations were unreliable: from 2020-07-31 to 2020-08-15 in the opening, or from 2020-11-29 to 2020-12-27 because of using a neural network for standard chess (does not affect Chess960). |

### `moves` (*binary*)

The moves of the game, in a compact binary encoding.

Implementations are available in
[python-chess](https://python-chess.readthedocs.io/en/latest/core.html#chess.Board.unpack_variation)
(2.1.0 or later) and
[shakmaty](https://docs.rs/shakmaty/latest/shakmaty/packed/struct.PackedMoves.html)
for Rust (0.31.0 or later).

A decoder needs to replay the game from its initial position
(see `variant` and `fen`).

Each move is encoded as a sequence of numbers, using the minimum number of bits
for the given number of possible values (so none if there is only one):

1. The index of the moving piece among the pieces of the side to move. In
   `crazyhouse`, there is one more possible value (the last) for drops.
2. The index of the target square among the pseudo-legal targets of the piece.
   Castling moves target the rook.
3. Only for promotions: The new piece type, out of 6 (0 pawn, 1 knight,
   2 bishop, 3 rook, 4 queen, 5 king).

`crazyhouse` drops are instead followed by the piece type, out of 6,
and the target square, out of 64.

Moves that would otherwise not require any bits are encoded as a
single 0 bit.

Squares (and the pieces on them) are ordered A1, B1, ..., H1, A2, ..., H8.
Pseudo-legal targets ignore checks and special variant rules, such as compulsory
captures in `antichess`. For kings on the back rank they include all rooks with
castling rights, even if castling is not currently possible.

The bits of all numbers are concatenated, each number starting with its least
significant bit. The resulting bits fill each byte from the least significant to
the most significant bit. A final 1 bit marks the end, and the last byte is
padded with 0 bits.

For example, 1. d4 in the standard starting position is the piece index 11 out
of 16 (4 bits: 1, 1, 0, 1), followed by the target index 1 out of 2 (1 bit: 1)
and the end marker (1), giving the single byte `0b00111011`.

### `eval_cp` (*(int32 | null)[] | null*), `eval_mate` (*(int16 | null)[] | null*)

Engine evaluations for the position at each turn, as a centipawn value or
signed mate distance. Positive if White has the advantage.

Both lists have `plies + 1` elements.

Before 2026-10-20, the evaluation of the starting position was not recorded and
is stored as null values in both lists.

If the final position is won or lost (by checkmate or a chess variant end
condition), its evaluation is null in both lists. See `result` for the winner.

Mate distances are not proven.

Evaluations were produced by various versions of Stockfish, Multi-Variant
Stockfish, and Fairy Stockfish, with various settings and resources,
sometimes with bugs in the respective harness
or engine, without recording the provenance. However, here we include only
analysis provided within 22 days after the end of the month in which the game
was last played, so the analysis comes from a recent engine version at the time
of the game.

As of 2026-12, standard games are analyzed with Stockfish 19 and about 100,000
to 1,000,000 nodes per position.

Null if not analyzed or omitted due to the date of analysis.

### `move_times` (*(int32 | null)[] | null*)

Approximate time spent on each turn, in seconds. The list has `plies + 1`
elements.

For each move, this is the player's remaining time before the move, minus the
remaining time after the move, plus the increment. There is no increment for
players who berserked, or for a move that ends the game. Remaining times are
compensated for network lag and rounded to full seconds.

The last element is the time spent on the final turn, without making a move,
e.g., before resigning or running out of time. It is null if the game was ended
by a move (checkmate, stalemate, variant ending, or automatic draw).

To reconstruct the remaining times, start each player with `clock_initial`, or
half of it (rounded up) if the player berserked and
`clock_initial >= 40 * clock_increment`. After each move, add the increment
(subject to the exceptions above) and subtract the move time.

Caveats:

* The clock usually starts running only after both players made their first
  move. Until then, no increment is added, so the first move time of each player
  is usually equal to the increment (or 0 if they berserked).
* Players can give their opponent additional time, which can lower the effective
  move times, and even make them negative.
* Games with a `clock_initial` of 0 really start with the increment, but at
  least 3 seconds, on the clock. The first effective move time is lower by that
  amount.

Null for correspondence games, and for older games (before 2017-03-28) where
move times were not historically recorded.

## Players

### `id` (*uint32*)

Identifier of the player in this dataset, referenced by
`{white,black}_player_id`.

### `name` (*string*)

The name of the player on Lichess, `https://lichess.org/@/{name}`. Unique
ignoring ASCII case. Players may change the case of their name.

### `title` (*string | null*)

Real-world chess title of the player, e.g., `GM`, `WGM`, ..., or honorary
Lichess title `LM`. Null if the player has no registered title.

### `bot` (*boolean*)

Indicates that the player account is registered for automated play via the
bot API.

## License

Database exports are released under the Creative Commons CC0 license.
Use them for research, commercial purposes, publication, anything you like.
You can download, modify and redistribute them, without asking for permission.
