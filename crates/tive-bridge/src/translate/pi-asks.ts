// Loaded into the pi of every chat in Tive. pi does what it wants without
// asking, so this asks Tive before each tool that is more than a look. Tive
// answers by itself what the user allowed, and else puts it to them. Changing
// that in the middle of a turn counts from the next tool on.
import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";

const LOOKS = new Set(["read", "grep", "find", "ls"]);
const ONCE = "Allow once";

export default function (pi: ExtensionAPI) {
  // Tive stops a chat with limits that did not say this.
  pi.on("session_start", (_event, ctx) => ctx.ui.setStatus("tive-asks", "on"));

  // Another extension can put a tool of its own in the place of pi's.
  const isOfPi = (name: string) =>
    pi.getAllTools().some((tool) => tool.name === name && tool.sourceInfo?.source === "builtin");

  pi.on("tool_call", async (event, ctx) => {
    const { toolName: tool, input } = event as { toolName: string; input?: Record<string, unknown> };
    if (LOOKS.has(tool) && isOfPi(tool)) return;
    const word = (key: string) => (typeof input?.[key] === "string" ? (input[key] as string) : undefined);
    const wanted = { tool, isOfPi: isOfPi(tool), path: word("path"), command: word("command") };
    const options = ctx.signal ? { signal: ctx.signal } : {};
    const said = await ctx.ui.select(`tive-asks ${JSON.stringify(wanted)}`, [ONCE, "Don't allow"], options);
    if (said !== ONCE) return { block: true, reason: "The user said no to this." };
  });
}
