// Phase 2 stress driver: serves frontend/public over http (so the
// app's fetch('data/...') works), mounts the real App inside
// happy-dom, and runs the 20x tab / 20x class+build switch checks
// from stress-entry.ts. Run: npm run stress
import { Window } from 'happy-dom';
import { createServer } from 'node:http';
import { readFile } from 'node:fs/promises';
import { extname, join, normalize } from 'node:path';
import { dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const pubRoot = join(root, 'frontend', 'public');
const types = { '.json': 'application/json', '.png': 'image/png' };
const server = createServer(async (req, res) => {
  const path = normalize(join(pubRoot, decodeURIComponent(req.url.split('?')[0])));
  if (!path.startsWith(pubRoot)) { res.writeHead(403).end(); return; }
  try {
    const body = await readFile(path);
    res.writeHead(200, { 'content-type': types[extname(path)] || 'application/octet-stream' }).end(body);
  } catch { res.writeHead(404).end('not found'); }
});
await new Promise(r => server.listen(0, '127.0.0.1', r));
const port = server.address().port;
const base = `http://127.0.0.1:${port}/`;

const window = new Window({ url: base, settings: { disableJavaScriptFileLoading: true } });
window.document.write('<div id="app"></div>');
// The app fetches relative 'data/...' URLs; route them to the server.
const nodeFetch = fetch;
window.fetch = (url, init) => nodeFetch(new URL(String(url), base), init);
window.requestAnimationFrame = cb => setTimeout(() => cb(Date.now()), 0);
window.cancelAnimationFrame = id => clearTimeout(id);

import { readdirSync } from 'node:fs';
const bundleFile = readdirSync(join(root, 'tests', '.stress-dist')).find(f => f.endsWith('.iife.js'));
if (!bundleFile) { console.error('no iife bundle in tests/.stress-dist'); process.exit(2); }
const bundle = await readFile(join(root, 'tests', '.stress-dist', bundleFile), 'utf8');
window.eval(bundle);
const Stress = window.Stress;
if (!Stress?.runStress) {
  console.error('stress bundle did not expose runStress; files:', await readFile(join(root, 'tests', '.stress-dist'), 'utf8').catch(() => 'unreadable'));
  process.exit(2);
}
try {
  const result = await Stress.runStress();
  console.log(JSON.stringify(result, null, 2));
  server.close();
  process.exit(result.ok ? 0 : 1);
} catch (e) {
  console.error('stress crashed:', e);
  server.close();
  process.exit(2);
}
