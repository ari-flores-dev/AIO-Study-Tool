// Copies the parts of pdf.js that load at run time (character maps for Chinese, Japanese
// and Korean PDFs, standard fonts, and image decoders) into ui/public/pdfjs, so PDF import
// works fully offline. Runs before `dev` and `build`.
import { cpSync, mkdirSync, rmSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const app = join(dirname(fileURLToPath(import.meta.url)), "..");
const src = join(app, "node_modules", "pdfjs-dist");
const dest = join(app, "ui", "public", "pdfjs");
rmSync(dest, { recursive: true, force: true });
mkdirSync(dest, { recursive: true });
for (const dir of ["cmaps", "standard_fonts", "wasm", "iccs"]) {
  cpSync(join(src, dir), join(dest, dir), {
    recursive: true,
    // The scripting sandbox (quickjs) runs PDF JavaScript, which is never enabled here.
    filter: (p) => !p.includes("quickjs"),
  });
}
