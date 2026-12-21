// Names the stacks recorded by the opt-in sampler (src/sampler.rs) using the
// linker map written by a ZRO_LINK_MAP=1 build, and prints a profile:
// self time (innermost frame) and total time (anywhere on the stack).
//
// Usage: node symbolize.mjs <samples.txt> <zro-servo.map> [options]
//   --top N           rows to print (40)
//   --thread TEXT     only threads whose name contains TEXT
//   --focus TEXT      only samples with a function containing TEXT on the
//                     stack, and print what that function spends its time in
//                     (the frames it calls, total time)
import { readFileSync } from 'node:fs';

const args = process.argv.slice(2);
const option = (name, fallback) => {
  const i = args.indexOf(name);
  return i < 0 ? fallback : args.splice(i, 2)[1];
};
const top = Number(option('--top', 40));
const threadFilter = option('--thread', '');
const focus = option('--focus', '');
const [samplesPath, mapPath] = args;

const map = readFileSync(mapPath, 'latin1').split(/\r?\n/);
let preferred = 0x140000000n;
const symbols = [];
for (const line of map) {
  const pref = line.match(/Preferred load address is ([0-9a-f]+)/i);
  if (pref) preferred = BigInt('0x' + pref[1]);
  const m = line.match(/^\s*[0-9a-f]{4}:[0-9a-f]{8}\s+(\S+)\s+([0-9a-f]{16})\s/i);
  if (m) {
    const addr = BigInt('0x' + m[2]);
    if (addr > preferred) symbols.push([Number(addr - preferred), m[1]]);
  }
}
symbols.sort((a, b) => a[0] - b[0]);

// Rust's legacy mangling: _ZN <len><ident>... 17h<hash> E
const demangle = name => {
  const s = name.replace(/^_?_ZN/, '');
  if (s === name) return name;
  const parts = [];
  let i = 0;
  while (i < s.length && s[i] !== 'E') {
    const len = s.slice(i).match(/^\d+/);
    if (!len) break;
    i += len[0].length;
    parts.push(s.slice(i, i + Number(len[0])));
    i += Number(len[0]);
  }
  if (parts.length && /^h[0-9a-f]{16}$/.test(parts.at(-1))) parts.pop();
  return parts.join('::')
    .replace(/\$LT\$/g, '<').replace(/\$GT\$/g, '>').replace(/\$RF\$/g, '&')
    .replace(/\$BP\$/g, '*').replace(/\$u20\$/g, ' ').replace(/\$u27\$/g, "'")
    .replace(/\$u5b\$/g, '[').replace(/\$u5d\$/g, ']').replace(/\$u7b\$/g, '{')
    .replace(/\$u7d\$/g, '}').replace(/\$C\$/g, ',').replace(/\.\./g, '::');
};

const lookupExe = rva => {
  let lo = 0, hi = symbols.length - 1, found = -1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    if (symbols[mid][0] <= rva) { found = mid; lo = mid + 1; } else hi = mid - 1;
  }
  if (found < 0 || rva - symbols[found][0] > 1 << 20) return '[executable, no symbol]';
  return demangle(symbols[found][1]);
};

const lines = readFileSync(samplesPath, 'utf8').trim().split(/\r?\n/);
const base = BigInt(lines.shift().split('\t')[1]);
const modules = [];
const cache = new Map();
const name = text => {
  let n = cache.get(text);
  if (n) return n;
  const address = BigInt(text);
  const module = modules.find(m => address >= m.base && address < m.end);
  if (!module) n = '[JIT code or memory outside any module]';
  else if (module.base === base) n = lookupExe(Number(address - base));
  else n = `[${module.name}]`;
  cache.set(text, n);
  return n;
};

const selfTime = new Map();
const totalTime = new Map();
const callees = new Map();
let total = 0;
for (const line of lines) {
  const fields = line.split('\t');
  if (fields[0] === 'module') {
    const b = BigInt(fields[2]);
    modules.push({ name: fields[1], base: b, end: b + BigInt(fields[3]) });
    continue;
  }
  const [count, thread, stackText] = fields;
  if (threadFilter && !thread.includes(threadFilter)) continue;
  const stack = stackText.split(',').map(name);
  const n = Number(count);
  if (focus) {
    // The outermost frame matching the focus; the frame inside it is the
    // function it was calling.
    let at = -1;
    for (let i = stack.length - 1; i >= 0; i--) if (stack[i].includes(focus)) { at = i; break; }
    if (at < 0) continue;
    const callee = at === 0 ? '(self)' : stack[at - 1];
    callees.set(callee, (callees.get(callee) || 0) + n);
  }
  total += n;
  selfTime.set(stack[0], (selfTime.get(stack[0]) || 0) + n);
  for (const f of new Set(stack)) totalTime.set(f, (totalTime.get(f) || 0) + n);
}

const print = (title, m) => {
  console.log(`\n${title}`);
  for (const [f, n] of [...m].sort((a, b) => b[1] - a[1]).slice(0, top)) {
    console.log(`${(100 * n / total).toFixed(1).padStart(5)}%  ${f.slice(0, 160)}`);
  }
};
console.log(`${total} samples${focus ? ` with "${focus}" on the stack` : ''}`);
if (focus) print(`Called from the outermost "${focus}" frame (total time):`, callees);
print('Total time (function anywhere on the stack):', totalTime);
print('Self time (innermost frame):', selfTime);
