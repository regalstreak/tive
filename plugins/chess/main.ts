import { draw, serve, ui } from "tive";
import { type Game, called, inCheck, legal, other, outcome, place, play, replay, square, understood } from "./rules.ts";

const SIDE = 48;
// Followed by a sign that it is a letter, and no small picture.
const SIGNS = { king: "♚", queen: "♛", rook: "♜", bishop: "♝", knight: "♞", pawn: "♟" };
const say = (color: string) => color[0].toUpperCase() + color.slice(1);
const gameOf = (shared): Game => replay(shared.moves ?? []);
const stands = (game: Game) => outcome(game) ?? `${say(game.turn)} to move${inCheck(game) ? ", in check" : ""}`;

function move({ move: words, as }, { shared, share }) {
  const game = gameOf(shared);
  if (outcome(game)) throw new Error(`The game is over. ${outcome(game)}`);
  if (as && as !== game.turn) throw new Error(`It is not the turn of ${as}`);
  const wanted = understood(game, String(words ?? ""));
  if (!wanted) throw new Error(`“${words}” is not a move that ${game.turn} has. There is: ${legal(game).map((one) => called(game, one)).join(" ")}`);
  const next = play(game, wanted);
  share({ moves: next.moves });
  return { played: next.names.at(-1), stands: stands(next) };
}

/** In letters, as agents read it best: white in capitals. */
function board(_, { shared }) {
  const game = gameOf(shared);
  const letter = ({ kind, color }) => (color === "white" ? String : (text) => text.toLowerCase())(kind === "knight" ? "N" : kind[0].toUpperCase());
  const rows = [7, 6, 5, 4, 3, 2, 1, 0].map((rank) => `${rank + 1} ${[...Array(8).keys()].map((file) => (game.at[square(file, rank)] ? letter(game.at[square(file, rank)]) : ".")).join(" ")}`);
  return { board: [...rows, "  a b c d e f g h"].join("\n"), turn: game.turn, stands: stands(game), moves: game.names, possible: outcome(game) ? [] : legal(game).map((one) => called(game, one)) };
}

function ground(game: Game, view, seenBy: string) {
  const isWhite = seenBy === "white";
  const spot = (name: string) => {
    const [file, rank] = place(name);
    return { x: (isWhite ? file : 7 - file) * SIDE, y: (isWhite ? 7 - rank : rank) * SIDE };
  };
  const at = (x: number, y: number) => {
    const [across, down] = [Math.floor(x / SIDE), Math.floor(y / SIDE)];
    return square(isWhite ? across : 7 - across, isWhite ? 7 - down : down);
  };
  const { chosen } = view.state;
  const ways = chosen ? legal(game, chosen) : [];
  const go = (to: string, from = chosen) => {
    view.state.chosen = null;
    const wanted = legal(game, from).find((one) => one.to === to);
    if (wanted) return move({ move: wanted.from + wanted.to + (wanted.promotes ? "q" : "") }, view);
    if (game.at[to]?.color === game.turn && to !== from) view.state.chosen = to;
  };
  const squares = [...Array(64).keys()].map((ix) => square(ix % 8, Math.floor(ix / 8)));
  // Of those that are neither light nor dark, as both kinds of pieces stand on them.
  const isDark = (name: string) => (place(name)[0] + place(name)[1]) % 2 === 0;
  const marked = [game.last?.from, game.last?.to];
  const checked = inCheck(game) && Object.keys(game.at).find((name) => game.at[name].kind === "king" && game.at[name].color === game.turn);
  return ui.drawing({
    id: `seen by ${seenBy}`, when: { side: seenBy }, grow: true, moves: false, name: `Chess board, seen by ${seenBy}`,
    view: [-4, -4, SIDE * 8 + 8, SIDE * 8 + 8],
    move: ({ id, x, y }) => go(at(x + SIDE / 2, y + SIDE / 2), Object.keys(game.at).find((name) => game.at[name].id === id)),
    items: [
      ...squares.map((name) => draw.rect({ ...spot(name), w: SIDE, h: SIDE, fill: name === checked ? "red" : name === chosen || marked.includes(name) ? "yellow" : isDark(name) ? "green" : "grey", name, do: () => go(name) })),
      ...Object.entries(game.at).sort(([, a], [, b]) => (a.id < b.id ? -1 : 1)).map(([name, piece]) =>
        draw.text(SIGNS[piece.kind] + "\uFE0E", { id: piece.id, ...spot(name), w: SIDE, h: SIDE, size: 38, align: "center", tone: piece.color, name: `${piece.color} ${piece.kind} on ${name}`, drag: piece.color === game.turn && !outcome(game), do: () => go(name) })),
      ...ways.map((one) => draw.circle({ x: spot(one.to).x + SIDE / 2 - 7, y: spot(one.to).y + SIDE / 2 - 7, w: 14, h: 14, fill: "accent", name: `to ${one.to}`, do: () => go(one.to) })),
    ],
  });
}

const TASK = (color: string) => `Play chess with me as ${color}, in the block Chess of this project. \`tive block call chess board\` shows how it stands. When it is your turn, move with \`tive block call chess move '{"move": "e7e5", "as": "${color}"}'\`. Then wait for my move: look at the board every few seconds until it is your turn again. Think of good moves, say little, and go on until the game is over.`;

serve({
  render(view) {
    const game = gameOf(view.shared), result = outcome(game);
    view.note = stands(game);
    view.menu = [
      { title: "Take back a move", icon: "undo", do: () => view.undo() },
      { title: "New game", icon: "reload", confirm: game.moves.length ? "Begin anew?" : undefined, do: () => view.share({ moves: [] }) },
    ];
    const rows = game.names.reduce((all, name, ix) => (ix % 2 ? [...all.slice(0, -1), `${all.at(-1)} ${name}`] : [...all, `${ix / 2 + 1}. ${name}`]), []);
    return ui.column(
      ui.row(
        { align: "center" },
        ui.text(stands(game), { strong: true, tone: result ? "accent" : inCheck(game) ? "bad" : undefined }),
        ui.space(),
        ui.tabs({ screen: "side", options: [{ id: "white", title: "White" }, { id: "black", title: "Black" }] }),
      ),
      ground(game, view, "white"),
      ground(game, view, "black"),
      ui.row(
        { wrap: true, align: "center" },
        !result && ui.button(`Let an agent play ${other(game.turn)}`, () => view.agent(TASK(other(game.turn)), { new: true, name: "Chess" }), { icon: "sparkle" }),
        result && ui.button("New game", () => view.share({ moves: [] }), { primary: true }),
        ui.note(rows.slice(-4).join("   ") || "White begins. Press a piece, or drag it."),
      ),
    );
  },
  methods: { board, move, start: (_, { share }) => share({ moves: [] }) },
});
