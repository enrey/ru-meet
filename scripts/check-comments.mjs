import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync, existsSync } from "node:fs";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const baselinePath = join(root, "scripts", "comment-baseline.json");

const checked = /\.(rs|ts|tsx|js|mjs|cjs)$/;
const skipped = [/^frontend\/src\/bindings\//, /(^|\/)node_modules\//, /\.d\.ts$/, /\/llama_ffi\.rs$/];

const allowed = [
  /^\/\/[/!]/,
  /^\/\*\*(?!\/)/,
  /^\/\*!/,
  /^\/\/\s*SAFETY:/,
  /^\/\/\s*@ts-(expect-error|ignore|nocheck)/,
  /^\/\/\s*eslint-(disable|enable)/,
  /^\/\*\s*eslint-(disable|enable)/,
  /^\/\/\/\s*<reference/,
  /^#!/,
];

function trackedFiles() {
  const out = execFileSync("git", ["ls-files", "-z"], { cwd: root, encoding: "utf8", maxBuffer: 64 << 20 });
  return out.split("\0").filter((f) => f && checked.test(f) && !skipped.some((re) => re.test(f)) && existsSync(join(root, f)));
}

const regexPrecedes = new Set([..."(,=:[!&|?{};+-*%<>~^"]);
const regexKeywords = new Set(["return", "typeof", "case", "do", "else", "in", "of", "void", "yield", "await", "delete", "throw", "new"]);

function comments(source, isRust) {
  const found = [];
  let i = 0;
  let line = 1;
  let lastSignificant = "";
  let word = "";
  let lastWord = "";
  const n = source.length;
  const advance = (to) => {
    for (; i < to && i < n; i++) if (source[i] === "\n") line++;
  };
  while (i < n) {
    const c = source[i];
    const next = source[i + 1];
    if (c === "/" && next === "/") {
      let end = source.indexOf("\n", i);
      if (end === -1) end = n;
      found.push({ line, endLine: line, text: source.slice(i, end).trimEnd() });
      i = end;
      continue;
    }
    if (c === "/" && next === "*") {
      const startLine = line;
      const start = i;
      let depth = 0;
      while (i < n) {
        if (source[i] === "/" && source[i + 1] === "*") {
          depth++;
          advance(i + 2);
        } else if (source[i] === "*" && source[i + 1] === "/") {
          i += 2;
          if (--depth === 0 || !isRust) break;
        } else advance(i + 1);
      }
      found.push({ line: startLine, endLine: line, text: source.slice(start, i) });
      continue;
    }
    if (isRust && c === "r" && /^r#*"/.test(source.slice(i, i + 260)) && (!/[\w$]/.test(source[i - 1] ?? "") || (source[i - 1] === "b" && !/[\w$]/.test(source[i - 2] ?? "")))) {
      const hashes = /^r(#*)"/.exec(source.slice(i, i + 260))[1];
      const close = '"' + hashes;
      const end = source.indexOf(close, i + 2 + hashes.length);
      advance(end === -1 ? n : end + close.length);
      lastSignificant = '"';
      continue;
    }
    if (c === '"' || (!isRust && (c === "'" || c === "`"))) {
      advance(i + 1);
      while (i < n && source[i] !== c) advance(source[i] === "\\" ? i + 2 : i + 1);
      advance(i + 1);
      lastSignificant = c;
      continue;
    }
    if (isRust && c === "'") {
      const m = /^'(?:\\(?:u\{[0-9a-fA-F]+\}|x[0-9a-fA-F]{2}|.)|[^\\'\n])'/u.exec(source.slice(i, i + 16));
      advance(i + (m ? m[0].length : 1));
      lastSignificant = "'";
      continue;
    }
    if (!isRust && c === "/" && (lastSignificant === "" || regexPrecedes.has(lastSignificant) || regexKeywords.has(lastWord))) {
      advance(i + 1);
      let inClass = false;
      while (i < n && source[i] !== "\n") {
        const d = source[i];
        if (d === "\\") { advance(i + 2); continue; }
        if (d === "[") inClass = true;
        else if (d === "]") inClass = false;
        else if (d === "/" && !inClass) break;
        advance(i + 1);
      }
      advance(i + 1);
      lastSignificant = "/";
      continue;
    }
    if (/[\w$]/.test(c)) {
      word += c;
    } else if (word) {
      lastWord = word;
      word = "";
    }
    if (!/\s/.test(c)) {
      lastSignificant = c;
      if (!/[\w$]/.test(c)) lastWord = "";
    }
    advance(i + 1);
  }
  const kept = [];
  let groupAllowed = false;
  let previous = null;
  for (const comment of found) {
    const continues = previous && previous.text.startsWith("//") && comment.text.startsWith("//") && comment.line === previous.endLine + 1;
    groupAllowed = allowed.some((re) => re.test(comment.text)) || (continues && groupAllowed);
    if (!groupAllowed) kept.push(comment);
    previous = comment;
  }
  return kept;
}

function commentLines(file) {
  const source = readFileSync(join(root, file), "utf8");
  const list = comments(source, file.endsWith(".rs"));
  const lines = new Set();
  for (const comment of list) for (let l = comment.line; l <= comment.endLine; l++) lines.add(l);
  return { count: lines.size, list };
}

function readBaseline() {
  return existsSync(baselinePath) ? JSON.parse(readFileSync(baselinePath, "utf8")) : {};
}

function writeBaseline(counts) {
  const sorted = Object.fromEntries(Object.entries(counts).filter(([, v]) => v > 0).sort(([a], [b]) => a.localeCompare(b)));
  writeFileSync(baselinePath, JSON.stringify(sorted, null, 2) + "\n");
}

const args = process.argv.slice(2);

if (args[0] === "--list") {
  const prefixes = args.slice(1).map((p) => p.replace(/\\/g, "/").replace(/^\.\//, ""));
  for (const file of trackedFiles().filter((f) => prefixes.length === 0 || prefixes.some((p) => f.startsWith(p)))) {
    for (const comment of commentLines(file).list) {
      const where = comment.endLine > comment.line ? `${comment.line}-${comment.endLine}` : `${comment.line}`;
      console.log(`${file}:${where}: ${comment.text.split("\n")[0]}`);
    }
  }
  process.exit(0);
}

const current = {};
for (const file of trackedFiles()) {
  const { count } = commentLines(file);
  if (count > 0) current[file] = count;
}
const baseline = readBaseline();

if (args[0] === "--update" || args[0] === "--init") {
  const next = {};
  const raised = [];
  for (const [file, count] of Object.entries(current)) {
    const allowedCount = baseline[file] ?? 0;
    if (args[0] === "--update" && count > allowedCount) raised.push(`${file}: ${allowedCount} -> ${count}`);
    next[file] = args[0] === "--init" ? count : Math.min(count, allowedCount);
  }
  writeBaseline(next);
  if (raised.length) {
    console.error("The baseline only goes down. Remove the new comments in:\n  " + raised.join("\n  "));
    process.exit(1);
  }
  const total = Object.values(next).reduce((a, b) => a + b, 0);
  console.log(`Comment baseline: ${total} lines in ${Object.keys(next).length} files.`);
  process.exit(0);
}

const grown = [];
const shrunk = [];
for (const file of new Set([...Object.keys(current), ...Object.keys(baseline)])) {
  const now = current[file] ?? 0;
  const limit = baseline[file] ?? 0;
  if (now > limit) grown.push(`${file}: ${now} comment lines, baseline ${limit}`);
  else if (now < limit) shrunk.push(`${file}: ${now} < ${limit}`);
}
if (grown.length) {
  console.error(
    "New code comments (ADR 0016). Delete them: put a decision in an ADR under docs/adr/, a known hack in docs/audit/comment-debt.md.\n  " +
      grown.join("\n  ") +
      "\nList them with: node scripts/check-comments.mjs --list <path>",
  );
}
if (shrunk.length) {
  console.error("Fewer comments than the baseline. Lock it in with: node scripts/check-comments.mjs --update\n  " + shrunk.join("\n  "));
}
if (grown.length || shrunk.length) process.exit(1);
const total = Object.values(current).reduce((a, b) => a + b, 0);
console.log(`Comment ratchet OK: ${total} comment lines left in ${Object.keys(current).length} files.`);
