// Writes what Prettier prints for each comparison input, with default options:
// `<name>.yaml`, or `<name>.rejected` with Prettier's message when it does not
// format the input.  Called by regenerate.sh.
import { readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { format } from "prettier";

const [inputs, expected] = process.argv.slice(2);

for (const file of readdirSync(expected)) {
  if (file.endsWith(".yaml") || file.endsWith(".rejected")) {
    rmSync(join(expected, file));
  }
}

let rejected = 0;
const files = readdirSync(inputs).filter((file) => file.endsWith(".yaml")).sort();
for (const file of files) {
  const name = file.slice(0, -".yaml".length);
  const text = readFileSync(join(inputs, file), "utf8");
  try {
    writeFileSync(join(expected, `${name}.yaml`), await format(text, { parser: "yaml" }));
  } catch (error) {
    rejected += 1;
    const message = String(error.message).split("\n")[0];
    writeFileSync(join(expected, `${name}.rejected`), `${message}\n`);
  }
}
console.log(`${files.length} inputs, ${rejected} rejected by Prettier`);
