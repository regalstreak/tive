// The rules of chess, without anything of how it looks.

export type Color = "white" | "black";
/** `id` is where it began, so that a piece stays the same one while it moves. */
export type Piece = { id: string; kind: string; color: Color };
export type Move = { from: string; to: string; piece: Piece; takes?: string; rook?: [string, string]; promotes?: string };
export type Game = { at: Record<string, Piece>; turn: Color; castles: Set<string>; passing: string | null; moves: string[]; names: string[]; quiet: number; last?: Move };

const ROW = ["rook", "knight", "bishop", "queen", "king", "bishop", "knight", "rook"];
const LETTERS: Record<string, string> = { rook: "R", knight: "N", bishop: "B", queen: "Q", king: "K", pawn: "" };
const STRAIGHT = [[1, 0], [-1, 0], [0, 1], [0, -1]];
const DIAGONAL = [[1, 1], [1, -1], [-1, 1], [-1, -1]];
const JUMPS = [[1, 2], [2, 1], [-1, 2], [-2, 1], [1, -2], [2, -1], [-1, -2], [-2, -1]];

export const other = (color: Color): Color => (color === "white" ? "black" : "white");
export const square = (file: number, rank: number) => (file < 0 || file > 7 || rank < 0 || rank > 7 ? null : "abcdefgh"[file] + (rank + 1));
export const place = (name: string) => [name.charCodeAt(0) - 97, Number(name[1]) - 1];

export function fresh(): Game {
  const at: Game["at"] = {};
  ROW.forEach((kind, file) => {
    for (const [color, back, front] of [["white", 0, 1], ["black", 7, 6]] as [Color, number, number][]) {
      at[square(file, back)] = { id: square(file, back), kind, color };
      at[square(file, front)] = { id: square(file, front), kind: "pawn", color };
    }
  });
  return { at, turn: "white", castles: new Set(["white short", "white long", "black short", "black long"]), passing: null, moves: [], names: [], quiet: 0 };
}

function attacked(at: Game["at"], target: string, by: Color) {
  const [file, rank] = place(target);
  const is = (name: string | null, ...kinds: string[]) => name && at[name]?.color === by && kinds.includes(at[name].kind);
  const up = by === "white" ? -1 : 1;
  if (is(square(file - 1, rank + up), "pawn") || is(square(file + 1, rank + up), "pawn")) return true;
  if (JUMPS.some(([x, y]) => is(square(file + x, rank + y), "knight"))) return true;
  if ([...STRAIGHT, ...DIAGONAL].some(([x, y]) => is(square(file + x, rank + y), "king"))) return true;
  const slides = (ways: number[][], kind: string) => ways.some(([x, y]) => {
    for (let step = 1; ; step++) {
      const name = square(file + x * step, rank + y * step);
      if (!name) return false;
      if (at[name]) return is(name, kind, "queen");
    }
  });
  return slides(STRAIGHT, "rook") || slides(DIAGONAL, "bishop");
}

const kingOf = (at: Game["at"], color: Color) => Object.keys(at).find((name) => at[name].kind === "king" && at[name].color === color);
export const inCheck = (game: Game, color = game.turn) => attacked(game.at, kingOf(game.at, color), other(color));

function after(at: Game["at"], move: Move) {
  const next = { ...at };
  delete next[move.from];
  if (move.takes) delete next[move.takes];
  next[move.to] = move.promotes ? { ...move.piece, kind: move.promotes } : move.piece;
  if (move.rook) {
    next[move.rook[1]] = next[move.rook[0]];
    delete next[move.rook[0]];
  }
  return next;
}

/** All moves that the rules allow whoever's turn it is, or those from one square. */
export function legal(game: Game, only?: string): Move[] {
  const { at, turn } = game, found: Move[] = [];
  for (const [from, piece] of Object.entries(at)) {
    if (piece.color !== turn || (only && from !== only)) continue;
    const [file, rank] = place(from);
    const add = (to: string | null, more: Partial<Move> = {}) => {
      if (to && at[to]?.color !== turn) found.push({ from, to, piece, ...(at[to] && { takes: to }), ...more });
    };
    const slide = (ways: number[][]) => ways.forEach(([x, y]) => {
      for (let step = 1; ; step++) {
        const to = square(file + x * step, rank + y * step);
        if (!to) return;
        add(to);
        if (at[to]) return;
      }
    });
    if (piece.kind === "pawn") {
      const up = turn === "white" ? 1 : -1;
      const pawn = (to: string, more = {}) => (rank + up) % 7 === 0 ? ["queen", "rook", "bishop", "knight"].forEach((promotes) => add(to, { ...more, promotes })) : add(to, more);
      const one = square(file, rank + up), two = square(file, rank + 2 * up);
      if (!at[one]) {
        pawn(one);
        if (rank === (turn === "white" ? 1 : 6) && !at[two]) pawn(two);
      }
      for (const side of [-1, 1]) {
        const to = square(file + side, rank + up);
        if (to && at[to] && at[to].color !== turn) pawn(to);
        if (to && to === game.passing) pawn(to, { takes: square(file + side, rank) });
      }
    } else if (piece.kind === "knight") JUMPS.forEach(([x, y]) => add(square(file + x, rank + y)));
    else if (piece.kind === "king") {
      [...STRAIGHT, ...DIAGONAL].forEach(([x, y]) => add(square(file + x, rank + y)));
      const name = (file: number) => square(file, rank);
      const safe = (...files: number[]) => files.every((file) => !attacked(at, name(file), other(turn)));
      if (game.castles.has(`${turn} short`) && !at[name(5)] && !at[name(6)] && safe(4, 5, 6)) add(name(6), { rook: [name(7), name(5)] });
      if (game.castles.has(`${turn} long`) && !at[name(1)] && !at[name(2)] && !at[name(3)] && safe(4, 3, 2)) add(name(2), { rook: [name(0), name(3)] });
    } else slide(piece.kind === "rook" ? STRAIGHT : piece.kind === "bishop" ? DIAGONAL : [...STRAIGHT, ...DIAGONAL]);
  }
  return found.filter((move) => {
    const next = after(at, move);
    return !attacked(next, kingOf(next, turn), other(turn));
  });
}

export const short = (move: Move) => move.from + move.to + (move.promotes ? (LETTERS[move.promotes] || "").toLowerCase() : "");

export function play(game: Game, move: Move): Game {
  const castles = new Set(game.castles);
  for (const name of [move.from, move.to]) {
    for (const [corner, what] of [["a1", "white long"], ["h1", "white short"], ["a8", "black long"], ["h8", "black short"]]) if (name === corner) castles.delete(what);
  }
  if (move.piece.kind === "king") ["short", "long"].forEach((side) => castles.delete(`${game.turn} ${side}`));
  const [file, from] = place(move.from), to = place(move.to)[1];
  const isPawn = move.piece.kind === "pawn";
  const next: Game = {
    at: after(game.at, move), turn: other(game.turn), castles, passing: isPawn && Math.abs(to - from) === 2 ? square(file, (from + to) / 2) : null,
    moves: [...game.moves, short(move)], names: [], quiet: isPawn || move.takes ? 0 : game.quiet + 1, last: move,
  };
  const check = inCheck(next) ? (legal(next).length ? "+" : "#") : "";
  next.names = [...game.names, called(game, move) + check];
  return next;
}

/** As people write it, such as Nf3. */
export function called(game: Game, move: Move): string {
  if (move.rook) return move.to[0] === "g" ? "O-O" : "O-O-O";
  const takes = move.takes ? "x" : "";
  if (move.piece.kind === "pawn") return (takes && move.from[0]) + takes + move.to + (move.promotes ? "=" + LETTERS[move.promotes] : "");
  const rivals = legal(game).filter((one) => one.to === move.to && one.from !== move.from && one.piece.kind === move.piece.kind);
  const which = !rivals.length ? "" : rivals.every((one) => one.from[0] !== move.from[0]) ? move.from[0] : rivals.every((one) => one.from[1] !== move.from[1]) ? move.from[1] : move.from;
  return LETTERS[move.piece.kind] + which + takes + move.to + (move.promotes ? "=" + LETTERS[move.promotes] : "");
}

/** From “e2e4”, “Nf3”, “exd5”, “O-O” or “e8=N”. */
export function understood(game: Game, words: string): Move | undefined {
  const bare = (text: string) => text.replace(/[+#!?=x\-\s]/g, "").replace(/^0+$/, (zeros) => "O".repeat(zeros.length));
  const all = legal(game), wanted = bare(words);
  return all.find((move) => short(move) === wanted.toLowerCase()) ?? all.find((move) => bare(called(game, move)) === wanted)
    ?? all.find((move) => move.promotes === "queen" && [move.from + move.to, bare(called(game, move)).slice(0, -1)].includes(wanted));
}

export function replay(moves: string[]): Game {
  return moves.reduce((game, words) => {
    const move = understood(game, words);
    return move ? play(game, move) : game;
  }, fresh());
}

/** Null while it goes on. */
export function outcome(game: Game): string | null {
  const isOver = !legal(game).length;
  if (isOver && inCheck(game)) return `${other(game.turn) === "white" ? "White" : "Black"} wins by checkmate`;
  if (isOver) return "A draw: no move is left";
  if (game.quiet >= 100) return "A draw: fifty moves without a pawn or a capture";
  const others = Object.values(game.at).filter((piece) => piece.kind !== "king");
  return others.length < 2 && others.every((piece) => ["bishop", "knight"].includes(piece.kind)) ? "A draw: nobody can win any more" : null;
}
