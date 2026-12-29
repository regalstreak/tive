export const TiveSays = async () => {
  if (!process.env.TIVE_TERMINAL) return {};
  // Chats that another one started: they end while that one goes on, but what they ask is for the user.
  const helpers = new Set();
  let failed = false;
  return {
    event: async ({ event }) => {
      const about = event.properties ?? {};
      if (about.info?.parentID) helpers.add(about.info.id);
      switch (event.type) {
        case "permission.asked":
        case "question.asked":
          return void say("waiting");
        case "permission.replied":
        case "question.replied":
        case "question.rejected":
          return void say("working");
      }
      if (helpers.has(about.sessionID)) return;
      switch (event.type) {
        case "session.error":
          failed = about.error?.name !== "MessageAbortedError";
          break;
        case "session.status":
          // It says that it is idle more than once.
          if (about.status?.type === "idle") say(failed ? "failed" : "done");
          else {
            failed = false;
            say("working");
          }
          break;
      }
    },
  };
};
