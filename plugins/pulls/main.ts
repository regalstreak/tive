import { execFile } from "node:child_process";
import { promisify } from "node:util";
import { serve, ui, type View } from "tive";

type Check = { name: string; state: "working" | "done" | "failed"; url?: string };
type Pull = {
  number: number; title: string; body: string; url: string; headRefName: string; author: { login: string };
  isDraft: boolean; reviewDecision: string; mergeable: string; updatedAt: string; additions: number; deletions: number; statusCheckRollup: any[];
};

const FIELDS = "number,title,body,url,headRefName,author,isDraft,reviewDecision,mergeable,updatedAt,additions,deletions,statusCheckRollup";
const run = promisify(execFile);

/** The command of GitHub, which knows who the user is. */
async function gh(project: string, ...words: string[]) {
  try {
    return (await run("gh", words, { cwd: project, maxBuffer: 50e6 })).stdout;
  } catch (error: any) {
    if (error.code === "ENOENT") throw new Error("This needs GitHub's command line tool: cli.github.com, then `gh auth login`");
    throw new Error((error.stderr || error.message).trim().split("\n")[0]);
  }
}

const load = async (project: string): Promise<Pull[]> => JSON.parse(await gh(project, "pr", "list", "--limit", "50", "--json", FIELDS));

function checks(pull: Pull): Check[] {
  return (pull.statusCheckRollup ?? []).map((one) => {
    const said = (one.conclusion || one.state || "").toUpperCase();
    const isOver = one.status ? one.status === "COMPLETED" : said !== "PENDING";
    const isGood = ["SUCCESS", "NEUTRAL", "SKIPPED"].includes(said);
    return { name: one.name || one.context || "Check", state: !isOver ? "working" : isGood ? "done" : "failed", url: one.detailsUrl || one.targetUrl };
  });
}

/** One state for all of them: what went wrong matters most. */
function standing(pull: Pull): Check["state"] | undefined {
  const all = checks(pull);
  return (["failed", "working", "done"] as const).find((state) => all.some((check) => check.state === state));
}

function ago(date: string) {
  const minutes = (Date.now() - Date.parse(date)) / 60e3;
  return minutes < 60 ? `${Math.max(1, Math.round(minutes))}m` : minutes < 1440 ? `${Math.round(minutes / 60)}h` : `${Math.round(minutes / 1440)}d`;
}

const review = (pull: Pull) =>
  pull.isDraft ? { text: "Draft" } : pull.reviewDecision === "APPROVED" ? { text: "Approved", tone: "good" as const }
    : pull.reviewDecision === "CHANGES_REQUESTED" ? { text: "Changes wanted", tone: "bad" as const } : undefined;

async function refresh(view: View) {
  view.state.loading = true;
  view.update();
  try {
    view.state.pulls = await load(view.project);
    view.state.problem = undefined;
  } catch (error: any) {
    view.state.problem = error.message;
  } finally {
    view.state.loading = false;
  }
}

/** The end of what the failed checks printed, which is where the reason is. */
async function failed(project: string, pull: Pull) {
  const runs = [...new Set(checks(pull).filter((one) => one.state === "failed").map((one) => one.url?.match(/runs\/(\d+)/)?.[1]).filter(Boolean))];
  const logs = await Promise.all(runs.map((id) => gh(project, "run", "view", id!, "--log-failed").catch((error) => String(error.message))));
  return logs.map((log) => log.split("\n").map((line) => line.split("\t").slice(2).join(" ").replace(/^\S+Z /, "")).slice(-120).join("\n")).join("\n\n");
}

async function choose(view: View, number: number) {
  Object.assign(view.state, { chosen: number, tab: "about", diff: undefined });
}

async function show(view: View, tab: string, pull: Pull) {
  view.state.tab = tab;
  view.update();
  if (tab === "diff" && view.state.diff === undefined) view.state.diff = await gh(view.project, "pr", "diff", String(pull.number));
}

function detail(view: View, pull: Pull) {
  const all = checks(pull);
  const broken = all.filter((one) => one.state === "failed");
  const act = (words: string[], said: string) => async () => {
    await gh(view.project, "pr", ...words);
    view.toast(said);
    await refresh(view);
  };
  const number = String(pull.number);
  const tab = view.state.tab;
  return ui.column(
    { grow: true },
    ui.heading(pull.title),
    ui.row({ gap: "small", wrap: true },
      ui.badge(`#${pull.number}`), ui.badge(pull.headRefName, undefined, { icon: "branch" }), ui.badge(`+${pull.additions}`, "good"), ui.badge(`−${pull.deletions}`, "bad"),
      review(pull) && ui.badge(review(pull)!.text, review(pull)!.tone)),
    ui.row({ gap: "small", wrap: true },
      ui.button("Merge", act(["merge", number, "--squash", "--delete-branch"], "Merged"), {
        primary: true, icon: "pull", disabled: pull.isDraft || pull.mergeable === "CONFLICTING", confirm: `Merge #${pull.number} and delete its branch?`,
      }),
      pull.isDraft && ui.button("Ready for review", act(["ready", number], "Ready for review")),
      broken.length > 0 && ui.button("Have an agent fix the checks", async () => {
        const log = await failed(view.project, pull);
        await view.agent(`Checks of pull request #${pull.number} (branch ${pull.headRefName}) failed: ${broken.map((one) => one.name).join(", ")}. Check out that branch, find out why, fix it, and push.\n\nThe end of what they printed:\n\n${log.slice(-8000)}`, { name: `Checks of #${pull.number}`, copy: true });
      }, { icon: "sparkle" }),
      ui.button("Open", () => view.openLink(pull.url), { icon: "open" })),
    ui.tabs({
      value: tab, do: (next) => show(view, next, pull),
      options: [{ id: "about", title: "About" }, { id: "checks", title: "Checks", badge: all.length || undefined }, { id: "diff", title: "Changes" }],
    }),
    tab === "about" && ui.markdown(pull.body || "*Nothing was written about it.*"),
    tab === "checks" && ui.list({
      empty: "It has no checks",
      items: all.map((one, id) => ({ id, title: one.name, state: one.state, do: one.url ? () => view.openLink(one.url!) : undefined })),
    }),
    tab === "diff" && (view.state.diff === undefined ? ui.progress(null, { label: "Loading what it changes" }) : ui.diff(view.state.diff, { grow: true })),
  );
}

serve({
  open(view) {
    view.every(60_000, () => refresh(view));
    return refresh(view);
  },
  render(view) {
    const { pulls, problem, loading, chosen } = view.state as { pulls?: Pull[]; problem?: string; loading?: boolean; chosen?: number };
    if (problem) return ui.empty("GitHub cannot be asked", problem, { icon: "pull", action: ui.button("Try again", () => refresh(view), { primary: true }) });
    if (!pulls) return ui.progress(null, { label: "Asking GitHub" });
    const waiting = pulls.filter((pull) => standing(pull) === "failed").length;
    view.note = waiting ? `${waiting} with failed checks` : `${pulls.length} open`;
    view.status = waiting ? "waiting" : "open";
    const pull = pulls.find((one) => one.number === chosen);
    return ui.split({
      id: "pulls", grow: true, ratio: 0.4,
      list: ui.column({ grow: true, gap: "small" },
        ui.row(ui.note(`${pulls.length} open`), ui.space(), ui.button("", () => refresh(view), { icon: "reload", tone: "muted", disabled: loading })),
        ui.list({
          grow: true, chosen: chosen ?? null, empty: "No pull request is open", do: (number) => choose(view, number),
          items: pulls.map((one) => ({
            id: one.number, title: one.title, detail: `#${one.number} by ${one.author.login}`, note: ago(one.updatedAt),
            state: standing(one), icon: "pull", badge: review(one), dim: one.isDraft,
          })),
        })),
      detail: pull ? detail(view, pull) : null,
      back: () => (view.state.chosen = undefined),
    });
  },
  methods: {
    refresh: (_, { view }) => view && refresh(view),
    list: async (_, { project }) => (await load(project)).map(({ statusCheckRollup, body, ...pull }) => ({ ...pull, checks: checks({ statusCheckRollup } as Pull) })),
    failed: async ({ number }, { project }) => {
      const pull = (await load(project)).find((one) => one.number === Number(number));
      if (!pull) throw new Error(`#${number} is not open`);
      return failed(project, pull);
    },
  },
});
