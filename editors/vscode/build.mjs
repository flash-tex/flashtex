// Bundles the extension into dist/, with the licences of what is in it.
import { build } from "esbuild";
import { readdirSync, readFileSync, writeFileSync } from "node:fs";

const { metafile } = await build({
  entryPoints: ["extension.js"],
  bundle: true,
  platform: "node",
  format: "cjs",
  target: "node20",
  external: ["vscode"],
  minify: true,
  metafile: true,
  outfile: "dist/extension.js",
});

const folders = new Set();
for (const file of Object.keys(metafile.inputs)) {
  const inside = file.match(/^(.*node_modules\/(?:@[^/]+\/)?[^/]+)\//);
  if (inside) folders.add(inside[1]);
}
let notices = "The FlashTeX extension for VS Code contains these packages.\n";
for (const folder of [...folders].sort()) {
  const { name, version, license } = JSON.parse(readFileSync(`${folder}/package.json`));
  const texts = readdirSync(folder).filter((f) => /^(licen[cs]e|notice|thirdparty)/i.test(f));
  if (!texts.some((f) => /^licen[cs]e/i.test(f))) {
    throw new Error(`${name} ${version} comes without its licence`);
  }
  if (!["MIT", "ISC", "BSD-2-Clause", "BSD-3-Clause", "Apache-2.0", "BlueOak-1.0.0"].includes(license)) {
    throw new Error(`${name} ${version}: ${license} is a licence to look at first`);
  }
  notices += `\n${"-".repeat(72)}\n${name} ${version} (${license})\n\n`;
  notices += texts.map((f) => readFileSync(`${folder}/${f}`, "utf8").trim()).join("\n\n") + "\n";
}
writeFileSync("dist/THIRD-PARTY-NOTICES", notices);
