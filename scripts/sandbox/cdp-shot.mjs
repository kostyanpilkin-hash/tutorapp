// CDP-скриншот окна песочницы → sandbox/shots/shot-<время>.png (печатает путь).
// Работает даже со свёрнутым/неактивным окном. Запуск: node scripts/sandbox/cdp-shot.mjs
import { mkdirSync, writeFileSync } from 'node:fs';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const PORT = process.env.CDP_PORT || 9223;
const root = join(dirname(fileURLToPath(import.meta.url)), '..', '..');

const targets = await fetch(`http://127.0.0.1:${PORT}/json`).then(r => r.json());
const page = targets.find(t => t.type === 'page');
if (!page) { console.error('нет page-цели'); process.exit(1); }

const ws = new WebSocket(page.webSocketDebuggerUrl);
let shot = null;
const done = new Promise((resolve) => {
  ws.onopen = () => ws.send(JSON.stringify({
    id: 1, method: 'Page.captureScreenshot',
    params: { format: 'png' },
  }));
  ws.onmessage = (ev) => {
    const msg = JSON.parse(ev.data);
    if (msg.id !== 1) return;
    shot = msg.result?.data;
    ws.close();
    setTimeout(resolve, 300);
  };
  ws.onerror = () => { console.error('ws error'); resolve(); };
});
setTimeout(() => { console.error('таймаут'); process.exit(1); }, 15000);
await done;
if (!shot) { console.error('скриншот не получен'); process.exit(1); }
const dir = join(root, 'sandbox', 'shots');
mkdirSync(dir, { recursive: true });
const ts = new Date().toISOString().replace(/[-:T]/g, '').slice(0, 14);
const out = join(dir, `shot-${ts}.png`);
writeFileSync(out, Buffer.from(shot, 'base64'));
console.log(out);
setTimeout(() => process.exit(0), 400);
