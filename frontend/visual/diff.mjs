// Usage: npm run visual:diff -- <baselineDir> <newDir> [diffOutDir]
// Compares every PNG (same relative path) and writes diff PNGs plus summary.md.
import fs from 'node:fs';
import path from 'node:path';
import { PNG } from 'pngjs';
import pixelmatch from 'pixelmatch';

const [baseDir, newDir, outArg] = process.argv.slice(2);
if (!baseDir || !newDir) {
  console.error('Usage: npm run visual:diff -- <baselineDir> <newDir> [diffOutDir]');
  process.exit(2);
}
const outDir = path.resolve(outArg ?? path.join(newDir, '_diff'));
const THRESHOLD = Number(process.env.DIFF_THRESHOLD ?? 0.1);

function walk(dir, rel = '') {
  if (!fs.existsSync(dir)) return [];
  return fs.readdirSync(dir, { withFileTypes: true }).flatMap((e) => {
    if (e.name.startsWith('_')) return [];
    const r = path.join(rel, e.name);
    return e.isDirectory() ? walk(path.join(dir, e.name), r) : e.name.endsWith('.png') ? [r] : [];
  });
}

const a = new Set(walk(baseDir));
const b = new Set(walk(newDir));
const rows = [];
for (const rel of [...new Set([...a, ...b])].sort()) {
  if (!a.has(rel)) { rows.push({ rel, status: 'only-new' }); continue; }
  if (!b.has(rel)) { rows.push({ rel, status: 'only-baseline' }); continue; }
  const A = PNG.sync.read(fs.readFileSync(path.join(baseDir, rel)));
  const B = PNG.sync.read(fs.readFileSync(path.join(newDir, rel)));
  if (A.width !== B.width || A.height !== B.height) {
    rows.push({ rel, status: 'size', note: `${A.width}x${A.height} -> ${B.width}x${B.height}` });
    continue;
  }
  const diff = new PNG({ width: A.width, height: A.height });
  const n = pixelmatch(A.data, B.data, diff.data, A.width, A.height, { threshold: THRESHOLD });
  const pct = (n / (A.width * A.height)) * 100;
  if (n > 0) {
    const f = path.join(outDir, rel);
    fs.mkdirSync(path.dirname(f), { recursive: true });
    fs.writeFileSync(f, PNG.sync.write(diff));
  }
  rows.push({ rel, status: n === 0 ? 'same' : 'changed', pct, px: n });
}

const lines = ['| Shot | Result | Changed px | Changed % |', '|---|---|---:|---:|'];
for (const r of rows) {
  lines.push(`| ${r.rel.replaceAll('\\', '/')} | ${r.status}${r.note ? ` (${r.note})` : ''} | ${r.px ?? ''} | ${r.pct === undefined ? '' : r.pct.toFixed(4)} |`);
}
const bad = rows.filter((r) => r.status !== 'same');
lines.push('', `Total ${rows.length}, identical ${rows.length - bad.length}, different ${bad.length}.`);
fs.mkdirSync(outDir, { recursive: true });
fs.writeFileSync(path.join(outDir, 'summary.md'), lines.join('\n') + '\n');
console.log(lines.join('\n'));
process.exit(bad.length ? 1 : 0);
