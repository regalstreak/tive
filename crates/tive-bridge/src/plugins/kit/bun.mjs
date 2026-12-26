// The same as register.mjs, for Bun.
import { plugin } from "bun";
import { fileURLToPath } from "node:url";

const kit = fileURLToPath(new URL("./tive.mjs", import.meta.url));
plugin({ name: "tive", setup: (build) => build.onResolve({ filter: /^tive$/ }, () => ({ path: kit })) });
