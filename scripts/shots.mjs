// Screenshots of the component gallery and the main screens in every built-in theme, for checking a
// styles change by eye or diffing two runs. Needs `npm run dev` running and Microsoft Edge or Chrome.
//   node scripts/shots.mjs [outDir]        (default: ./shots, which is not committed)
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync } from "node:fs";
import { join, resolve } from "node:path";

const out = resolve(process.argv[2] ?? "shots");
mkdirSync(out, { recursive: true });
const browser = [
  "C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe",
  "C:/Program Files/Microsoft/Edge/Application/msedge.exe",
  "C:/Program Files/Google/Chrome/Application/chrome.exe",
].find(existsSync);
if (!browser) throw new Error("no Edge or Chrome found");

const themes = [...readFileSync("src-tauri/src/themes.rs", "utf8").matchAll(/\bts?\("([\w-]+)"/g)].map((m) => m[1]);
const pages = [
  ["gallery", "view=gallery", "1100,1500"],
  ["chat", "view=chat", "1200,800"],
  ["models", "view=settings&page=models", "1200,800"],
  ["accounts", "view=settings&page=accounts", "1200,800"],
];
for (const theme of themes) {
  for (const [name, query, size] of pages) {
    const file = join(out, `${theme}-${name}.png`);
    execFileSync(browser, ["--headless=new", "--disable-gpu", "--hide-scrollbars", `--window-size=${size}`, `--screenshot=${file}`, "--timeout=6000", `http://localhost:1420/?${query}&theme=${theme}`], { stdio: "ignore", timeout: 60000 });
    console.log(file);
  }
}
