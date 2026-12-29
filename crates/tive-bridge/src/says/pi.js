export default function (pi) {
  // Helpers that it starts run in the same terminal, and are not what the user looks at.
  const on = (event, stand) =>
    pi.on(event, async (said, ctx) => {
      if (ctx.mode === "tui") await stand(said);
    });
  let works = false;
  let failed = false;
  on("agent_start", () => {
    works = true;
    say("working");
  });
  on("agent_end", ({ messages }) => {
    failed = messages.at(-1)?.stopReason === "error";
  });
  on("agent_settled", () => {
    works = false;
    say(failed ? "failed" : "done");
  });
  // Also a menu that the user opened, for which nobody has to be told.
  on("ui_prompt_start", () => {
    if (works) say("waiting");
  });
  on("ui_prompt_end", () => {
    if (works) say("working");
  });
  // It is awaited, or the program would be gone first.
  on("session_shutdown", () => say("none"));
}
