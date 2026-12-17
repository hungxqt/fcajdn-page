// Generates the theme token outputs from docs/UI_DESIGN/tokens.json.
// Usage (from frontend/): `npm run tokens` writes, `npm run tokens:check` fails when outputs are stale.
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, relative, resolve } from 'node:path';
import { generateAll } from '../src/styles/tokens/generateThemeTokens.ts';

const frontendRoot = resolve(import.meta.dirname, '..');
const at = (path: string) => resolve(frontendRoot, path);

const paths = {
  tokensJson: at('../docs/UI_DESIGN/tokens.json'),
  themesCss: at('src/styles/themes.generated.css'),
  paletteTs: at('src/lib/theme/palette.generated.ts'),
  tailwindCss: at('src/styles/tailwind.css'),
  themeInitJs: at('src/theme/theme-init.js'),
};

const read = (path: string) => readFileSync(path, 'utf8');
const readIfExists = (path: string) => (existsSync(path) ? read(path).replace(/\r\n/g, '\n') : null);

const outputs = generateAll(JSON.parse(read(paths.tokensJson)), {
  tailwindCss: read(paths.tailwindCss),
  themeInitJs: read(paths.themeInitJs),
});

const check = process.argv.includes('--check');
const stale: string[] = [];

for (const key of ['themesCss', 'paletteTs', 'tailwindCss', 'themeInitJs'] as const) {
  const path = paths[key];
  if (readIfExists(path) === outputs[key]) continue;
  stale.push(relative(frontendRoot, path).replaceAll('\\', '/'));
  if (!check) {
    mkdirSync(dirname(path), { recursive: true });
    writeFileSync(path, outputs[key]);
  }
}

if (check) {
  if (stale.length > 0) {
    console.error(`Stale theme token outputs (run \`npm run tokens\`):\n${stale.map((p) => `  ${p}`).join('\n')}`);
    process.exit(1);
  }
  console.log('Theme token outputs are up to date.');
} else {
  console.log(stale.length > 0 ? `Wrote:\n${stale.map((p) => `  ${p}`).join('\n')}` : 'Theme token outputs are up to date.');
}
