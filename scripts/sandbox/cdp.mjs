// CDP-ключ: выполняет JS-выражение в окне песочницы и печатает результат.
// Запуск: node scripts/sandbox/cdp.mjs "<выражение>"
// Примеры: node scripts/sandbox/cdp.mjs "document.title"
//          node scripts/sandbox/cdp.mjs "await window.__TAURI__.core.invoke('tg_status')"
const PORT = process.env.CDP_PORT || 9223;

const targets = await fetch(`http://127.0.0.1:${PORT}/json`).then(r => r.json());
const page = targets.find(t => t.type === 'page');
if (!page) { console.error('нет page-цели'); process.exit(1); }

const expr = process.argv[2];
if (!expr) { console.error('нужно выражение'); process.exit(1); }

const ws = new WebSocket(page.webSocketDebuggerUrl);
const done = new Promise((resolve) => {
  ws.onopen = () => ws.send(JSON.stringify({
    id: 1, method: 'Runtime.evaluate',
    params: { expression: expr, awaitPromise: true, returnByValue: true },
  }));
  ws.onmessage = (ev) => {
    const msg = JSON.parse(ev.data);
    if (msg.id !== 1) return;
    if (msg.result?.exceptionDetails) {
      console.error('JS-ошибка:', JSON.stringify(msg.result.exceptionDetails.exception?.description || msg.result.exceptionDetails.text).slice(0, 400));
    } else {
      const v = msg.result?.result?.value;
      console.log(v === undefined ? '(undefined)' : typeof v === 'object' ? JSON.stringify(v) : String(v));
    }
    ws.close();
    setTimeout(resolve, 300);
  };
  ws.onerror = (e) => { console.error('ws error'); resolve(); };
});
setTimeout(() => { console.error('таймаут'); process.exit(1); }, 15000);
await done;
setTimeout(() => process.exit(0), 400);
