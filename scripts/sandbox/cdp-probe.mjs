// Ловец крашей: включает консольный захват, выполняет JS в окне, собирает
// консольные сообщения/исключения N миллисекунд и печатает всё.
// Запуск: node scripts/sandbox/cdp-probe.mjs "<js>" [waitMs]
const PORT = process.env.CDP_PORT || 9223;
const expr = process.argv[2];
const waitMs = Number(process.argv[3] || 2500);

const targets = await fetch(`http://127.0.0.1:${PORT}/json`).then(r => r.json());
const page = targets.find(t => t.type === 'page');
if (!page) { console.error('нет page-цели'); process.exit(1); }

const ws = new WebSocket(page.webSocketDebuggerUrl);
const logs = [];
let idc = 0;
const send = (method, params) => ws.send(JSON.stringify({ id: ++idc, method, params }));

ws.onopen = () => {
  send('Runtime.enable');
  send('Log.enable');
  if (expr) {
    setTimeout(() => send('Runtime.evaluate', { expression: expr, awaitPromise: true, returnByValue: true }), 300);
  }
  setTimeout(() => {
    for (const l of logs) console.log(l);
    console.log(`--- body len: ${'замер отдельно'}`);
    send('Runtime.evaluate', { expression: "document.body.innerText.slice(0,150).replace(/\\n/g,'|') + ' [len:' + document.body.innerHTML.length + ']'", returnByValue: true });
  }, waitMs);
};
ws.onmessage = (ev) => {
  const msg = JSON.parse(ev.data);
  if (msg.method === 'Runtime.exceptionThrown') {
    const d = msg.params.exceptionDetails;
    logs.push(`ИСКЛЮЧЕНИЕ: ${(d.exception?.description || d.text || '').slice(0, 500)}`);
  }
  if (msg.method === 'Runtime.consoleAPICalled' && ['error', 'warning'].includes(msg.params.type)) {
    logs.push(`console.${msg.params.type}: ${msg.params.args.map(a => a.value ?? a.description ?? '').join(' ').slice(0, 400)}`);
  }
  if (msg.method === 'Log.entryAdded' && msg.params.entry.level === 'error') {
    logs.push(`log.error: ${(msg.params.entry.text || '').slice(0, 400)}`);
  }
  if (msg.id === idc && msg.result?.result?.value !== undefined) {
    console.log('body:', String(msg.result.result.value).slice(0, 300));
    ws.close();
    setTimeout(() => process.exit(0), 400);
  }
};
setTimeout(() => { console.log('таймаут'); process.exit(1); }, waitMs + 8000);
