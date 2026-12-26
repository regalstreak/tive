// So that a plugin can `import { serve, ui } from "tive"` wherever it is, without installing anything.
import module from "node:module";

const kit = new URL("./tive.mjs", import.meta.url).href;
if (module.registerHooks) {
  module.registerHooks({
    resolve: (name, context, next) => (name === "tive" ? { url: kit, shortCircuit: true } : next(name, context)),
  });
} else {
  const hook = `export const resolve = (name, context, next) => name === "tive" ? { url: ${JSON.stringify(kit)}, shortCircuit: true } : next(name, context);`;
  module.register(`data:text/javascript,${encodeURIComponent(hook)}`);
}
