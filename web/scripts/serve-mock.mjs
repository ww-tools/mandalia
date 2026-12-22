// Serves the built bundle (dist/) and the mock kernel's API from one small Node server, for looking at the
// interface without a kernel: `sh build/web.sh serve`, then open http://localhost:5180/?scenario=busy .
// The scenario is chosen by the `scenario` query on any page; one mock kernel is kept per scenario name.
import http from 'node:http';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { createMockKernel } from '../src/api/mock/kernel.ts';
import { isScenario } from '../src/api/mock/scenarios.ts';
import { playToApproval } from '../src/api/mock/play.ts';
import { createMockWizard } from '../src/views/setup/mock-server.ts';
import { listFiles, retried } from './read.ts';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', 'dist');
const port = Number(process.env.PORT ?? 5180);
const TYPES = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.svg': 'image/svg+xml', '.woff2': 'font/woff2', '.woff': 'font/woff', '.json': 'application/json', '.png': 'image/png' };

// The bundle is read once, here. Read for every request from a folder shared into a container, a read now and then
// fails for want of memory (read.ts tries again), and one failed read in the middle of a page took the whole server down.
const built = new Map(
  listFiles(root)
    .map((name) => path.join(root, name))
    .map((file) => [file, retried(() => fs.readFileSync(file))]),
);

let kernel = createMockKernel();
let wizard = createMockWizard({ ticks: 2 });
let current = 'default';
function pick(name) {
  if (name !== null && name !== current && isScenario(name)) {
    kernel.dropStream();
    kernel = createMockKernel({ scenario: name });
    current = name;
  }
}

const server = http.createServer(async (req, res) => {
  const url = new URL(req.url ?? '/', 'http://localhost');
  if (url.pathname === '/__reset') {
    // For the browser tests: a fresh mock kernel and a fresh setup server, in the scenario asked for.
    const asked = url.searchParams.get('scenario') ?? 'default';
    kernel.dropStream();
    kernel = createMockKernel({ scenario: isScenario(asked) ? asked : 'default' });
    current = isScenario(asked) ? asked : 'default';
    wizard = createMockWizard({ ticks: 2 });
    res.writeHead(200, { 'Content-Type': 'text/plain' });
    res.end('reset');
    return;
  }
  if (url.pathname === '/__play') {
    // For the browser tests: the part a worker would play (the mock has none).
    const ok = playToApproval(kernel, url.searchParams.get('ticket') ?? '');
    res.writeHead(ok ? 200 : 404, { 'Content-Type': 'text/plain' });
    res.end(ok ? 'played' : 'no such request');
    return;
  }
  pick(url.searchParams.get('scenario'));
  if (url.pathname.startsWith('/api/') && !url.pathname.startsWith('/api/v1/')) {
    // The setup server's addresses (crates/setup), answered by its mock.
    const chunks = [];
    for await (const c of req) chunks.push(c);
    const body = chunks.length > 0 ? Buffer.concat(chunks).toString('utf8') : undefined;
    const out = await wizard.fetch(url.pathname, { method: req.method, ...(body === undefined ? {} : { body }) }).catch(() => null);
    if (out === null) {
      res.writeHead(503, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ error: 'setup is not answering' }));
      return;
    }
    res.writeHead(out.status, { 'Content-Type': out.headers.get('Content-Type') ?? 'application/json' });
    res.end(await out.text());
    return;
  }
  if (url.pathname.startsWith('/api/')) {
    const chunks = [];
    for await (const c of req) chunks.push(c);
    const body = chunks.length > 0 ? Buffer.concat(chunks).toString('utf8') : undefined;
    const headers = {};
    for (const [k, v] of Object.entries(req.headers)) if (typeof v === 'string') headers[k] = v;
    const controller = new AbortController();
    res.on('close', () => controller.abort());
    let out;
    try {
      out = await kernel.fetch(`http://localhost${req.url}`, { method: req.method, headers, ...(body === undefined ? {} : { body }), signal: controller.signal });
    } catch {
      res.writeHead(503, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ code: 'kernel_unreachable', message: 'The mock kernel is down.' }));
      return;
    }
    res.writeHead(out.status, Object.fromEntries(out.headers.entries()));
    if (out.body === null) return void res.end();
    const reader = out.body.getReader();
    try {
      for (;;) {
        const { done, value } = await reader.read();
        if (done) break;
        res.write(value);
      }
    } catch {
      // the browser went away
    }
    res.end();
    return;
  }
  const found = built.get(path.join(root, url.pathname));
  const file = found === undefined ? path.join(root, 'index.html') : path.join(root, url.pathname);
  res.writeHead(200, { 'Content-Type': TYPES[path.extname(file)] ?? 'application/octet-stream' });
  res.end(found ?? built.get(file));
});

server.listen(port, '0.0.0.0', () => {
  console.log(`mock kernel and interface on http://localhost:${port}/ (add ?scenario=busy, empty, firstRun ...)`);
});
