// From Tive: says at the tab of a terminal of Tive whether this agent works, waits or is done.
// `tive setup add` writes this file anew, and `tive setup remove` takes it away.
import { spawn } from "node:child_process";

const TIVE = "";

let last = "none";
let queue = Promise.resolve();

// One after the other, so that the last one said is the one that stays. It never fails and never prints.
function say(stand) {
  if (!process.env.TIVE_TERMINAL || stand === last) return queue;
  last = stand;
  queue = queue.then(
    () =>
      new Promise((done) => {
        const said = spawn(TIVE, ["say", stand], { stdio: "ignore", timeout: 5000 });
        said.on("error", done);
        said.on("close", done);
      }),
  ).catch(() => {});
  return queue;
}

