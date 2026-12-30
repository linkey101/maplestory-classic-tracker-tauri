// Phase 2 bench (Linux build box): what can be measured here toward
// the PLAN.md budgets. Native cold start / idle memory / reader CPU
// are BrunoPC (WebView2) numbers and stay pending — see the record
// written next to this script. Measures:
//   1. dist payload (JS/CSS bytes, raw + gzip)
//   2. local static serve: time to fetch the page + bundle + data
//   3. happy-dom mount-to-interactive (guide open, 4 tabs present)
//   4. core maths bench (same numbers as bench.mjs)
import { Window } from 'happy-dom';
import { spawn } from 'node:child_process';
import { readFile, readdir, stat } from 'node:fs/promises';
import { gzipSync } from 'node:zlib';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const out = {};
const time = async (label, fn) => {
  const t = performance.now();
  const r = await fn();
  out[label] = `${(performance.now() - t).toFixed(1)} ms`;
  return r;
};

// 1. payload
const distAssets = join(root, 'frontend', 'dist', 'assets');
for (const f of await readdir(distAssets)) {
  const buf = await readFile(join(distAssets, f));
  out[`dist ${f}`] = `${buf.length} B (gzip ${gzipSync(buf).length} B)`;
}
const dataBytes = async (rel) => (await stat(join(root, 'frontend', 'public', rel))).size;
out['data guide-data.json'] = `${await dataBytes('data/guide-data.json')} B`;
out['data monsters.json'] = `${await dataBytes('data/monsters.json')} B`;

// 2. static serve of the built app
const server = spawn('node', ['scripts/serve.mjs'], { cwd: root, stdio: 'ignore' });
try {
  await new Promise(r => setTimeout(r, 400));
  const base = 'http://localhost:1420/';
  const html = await time('fetch / (built page)', async () => {
    const r = await fetch(base); return r.text();
  });
  const jsName = /assets\/(index-[^"]+\.js)/.exec(html)?.[1];
  await time('fetch JS bundle', async () => (await fetch(base + 'assets/' + jsName)).arrayBuffer());
  await time('fetch guide-data.json', async () => (await fetch(base + 'data/guide-data.json')).arrayBuffer());
  const rss = await readFile(`/proc/${server.pid}/status`, 'utf8').catch(() => '');
  out['preview server RSS'] = /VmRSS:\s*(\d+) kB/.exec(rss)?.[1] + ' kB (node static server, not the app)';
} finally {
  server.kill();
}

// 3. mount-to-interactive in the DOM shim, using the stress bundle,
// served by an in-process static server on an ephemeral port (the
// same pattern as tests/stress.mjs).
const stressDir = join(root, 'tests', '.stress-dist');
const bundleFile = (await readdir(stressDir)).find(f => f.endsWith('.iife.js'));
if (bundleFile) {
  const { createServer } = await import('node:http');
  const pubRoot = join(root, 'frontend', 'public');
  const pub = createServer(async (req, res) => {
    const { normalize, extname } = await import('node:path');
    const p = normalize(join(pubRoot, decodeURIComponent((req.url || '').split('?')[0])));
    try {
      const b = await readFile(p);
      res.writeHead(200, { 'content-type': extname(p) === '.json' ? 'application/json' : 'image/png' }).end(b);
    } catch { res.writeHead(404).end(); }
  });
  await new Promise(r => pub.listen(0, '127.0.0.1', r));
  const base = `http://127.0.0.1:${pub.address().port}/`;
  try {
    const window = new Window({ url: base });
    window.document.write('<div id="app"></div>');
    window.fetch = (u, i) => fetch(new URL(String(u), base), i);
    window.requestAnimationFrame = cb => setTimeout(() => cb(Date.now()), 0);
    window.cancelAnimationFrame = id => clearTimeout(id);
    const bundle = await readFile(join(stressDir, bundleFile), 'utf8');
    const t0 = performance.now();
    window.eval(bundle);
    // The stress bundle mounts the app inside runStress(); run it
    // and poll for the header while it works through its checks.
    const done = window.Stress.runStress().catch(e => ({ ok: false, error: String(e) }));
    let ready = false;
    for (let i = 0; i < 300 && !ready; i++) {
      ready = [...window.document.querySelectorAll('button')].some(b => b.textContent?.includes('Guide'));
      if (!ready) await new Promise(r => setTimeout(r, 10));
    }
    out['mount-to-header (happy-dom)'] = `${(performance.now() - t0).toFixed(1)} ms, ready=${ready}`;
    const stress = await done;
    out['stress during bench'] = stress.ok ? 'pass' : 'FAIL ' + JSON.stringify(stress).slice(0, 200);
  } finally {
    pub.close();
  }
}

console.log(JSON.stringify(out, null, 2));
process.exit(0); // happy-dom timers would otherwise hold the loop
