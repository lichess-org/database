package lila.game

import chess.*
import chess.format.Uci
import chess.format.pgn.SanStr
export cats.syntax.all.*

import lila.db.ByteArray

sealed trait PgnStorage

private object PgnStorage:

  case object OldBin:

    def encode(sans: Vector[SanStr]) =
      ByteArray:
        format.pgn.Binary.writeMoves(sans).get

    def decode(bytes: ByteArray, plies: Ply): Vector[SanStr] =
      format.pgn.Binary.readMoves(bytes.value.toList, plies.value).get.toVector

  case object Huffman:

    import org.lichess.compression.game.{ Board as JavaBoard, Encoder }

    def encode(sans: Vector[SanStr]) =
      ByteArray:
        Encoder.encode(SanStr.raw(sans.toArray)).valueOr(e => sys.error(e.message))

    def decode(bytes: ByteArray, plies: Ply): Decoded =
      val decoded = Encoder.decode(bytes.value, plies.value).valueOr(e => sys.error(e.message))
      Decoded(
        sans = SanStr.from(decoded.pgnMoves.toVector),
        board = chessBoard(decoded.board),
        positionHashes = PositionHash(decoded.positionHashes),
        unmovedRooks = UnmovedRooks(decoded.board.castlingRights.value),
        lastMove = decoded.lastUci.flatMap(Uci.apply),
        castles = Castles(decoded.board.castlingRights.value),
        halfMoveClock = HalfMoveClock(decoded.halfMoveClock)
      )

    private def chessBoard(b: JavaBoard): Board =
      Board(
        occupied = Bitboard(b.occupied.value),
        white = Bitboard(b.white.value),
        black = Bitboard(b.black.value),
        pawns = Bitboard(b.pawns.value),
        knights = Bitboard(b.knights.value),
        bishops = Bitboard(b.bishops.value),
        rooks = Bitboard(b.rooks.value),
        queens = Bitboard(b.queens.value),
        kings = Bitboard(b.kings.value)
      )

  case class Decoded(
      sans: Vector[SanStr],
      board: Board,
      positionHashes: PositionHash, // irrelevant after game ends
      unmovedRooks: UnmovedRooks,   // irrelevant after game ends
      lastMove: Option[Uci],
      castles: Castles,            // irrelevant after game ends
      halfMoveClock: HalfMoveClock // irrelevant after game ends
  )
