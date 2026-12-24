// Жгут приёмки синхронизации: две песочницы-приложения + хост обмена.
// Управление — CDP (window.__TAURI__.core.invoke зовёт настоящие команды,
// правки идут боевым путём с настоящими триггерами). Проверка — прямым
// чтением обеих sqlite-баз. Библиотека для сценариев s1..s6.
//
// Порты: хост 4572 (не дефолтный 4571 — не столкнуться с будущим хостом
// владельца), CDP экземпляров 9223/9224. Данные — sandbox/sync-accept/*
// (унаследованный gitignore /sandbox/).
import { spawn, execFileSync } from 'node:child_process';
import { DatabaseSync } from 'node:sqlite';
import { mkdirSync, existsSync, readFileSync, writeFileSync, rmSync, copyFileSync } from 'node:fs';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

export const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
export const ACCEPT_DIR = join(ROOT, 'sandbox', 'sync-accept');
export const HOST_PORT = 4572;
export const HOST_URL = `http://127.0.0.1:${HOST_PORT}`;
export const APP_EXE = join(ROOT, 'target', 'release', 'tutor-app.exe');
export const HOST_EXE = join(ROOT, 'target', 'release', 'tutor-sync-host.exe');
const PIDFILE = join(ACCEPT_DIR, 'pids.json');

// 12 синхронизируемых таблиц — копия из crates/tutor-core/src/sync_tables.rs.
// Дублирование осознанное: жгут — внешний независимый глаз, не читающий код продукта.
export const SYNCED_TABLES = [
  { name: 'students', pk: ['id'] },
  { name: 'lessons', pk: ['id'] },
  { name: 'lesson_students', pk: ['lesson_id', 'student_id'] },
  { name: 'reminders', pk: ['id'] },
  { name: 'homework', pk: ['id'] },
  { name: 'lesson_reviews', pk: ['id'] },
  { name: 'payment_templates', pk: ['id'] },
  { name: 'reminder_snoozes', pk: ['lesson_id', 'instance_start', 'minutes_before'] },
  { name: 'lesson_archive', pk: ['id'] },
  { name: 'archived_lessons', pk: ['archive_id', 'id'] },
  { name: 'archived_lesson_students', pk: ['archive_id', 'lesson_id', 'student_id'] },
  { name: 'archived_reminders', pk: ['archive_id', 'id'] },
];

function log(...args) {
  console.log(`[${new Date().toISOString().slice(11, 19)}]`, ...args);
}
export { log };

// ---------- сборка ----------

// Приложение обязано собираться через tauri build: только он включает фичу
// custom-protocol, а без неё бинарь считает себя dev-сборкой и грузит devUrl
// (is_dev() = !cfg!(feature = "custom-protocol") в tauri). --no-bundle —
// без MSI: они для релизов, здесь нужен только exe. Заодно beforeBuildCommand
// сам собирает фронт — бинарь всегда встраивает свежий.
export async function buildBinaries() {
  log('tauri build --no-bundle (инкрементально, фронт соберётся сам)…');
  // node + tauri.js напрямую: .cmd-шимы не исполняемы без shell,
  // а shell тащит предупреждения и инъекционные хвосты
  const tauriJs = join(ROOT, 'node_modules', '@tauri-apps', 'cli', 'tauri.js');
  execFileSync(process.execPath, [tauriJs, 'build', '--no-bundle'], {
    cwd: ROOT, stdio: ['ignore', 'ignore', 'inherit'],
  });
  log('сборка хоста…');
  execFileSync('cargo', ['build', '--release', '-p', 'tutor-sync-host'], {
    cwd: ROOT, stdio: ['ignore', 'ignore', 'inherit'],
  });
  for (const exe of [APP_EXE, HOST_EXE]) {
    if (!existsSync(exe)) throw new Error(`бинарь не появился: ${exe}`);
  }
  log('бинари готовы');
}

// ---------- процессы ----------

function rememberPid(pid) {
  mkdirSync(ACCEPT_DIR, { recursive: true });
  let pids = [];
  try { pids = JSON.parse(readFileSync(PIDFILE, 'utf8')); } catch { /* первый запуск */ }
  pids.push(pid);
  writeFileSync(PIDFILE, JSON.stringify(pids));
}

function killPid(pid) {
  try {
    execFileSync('taskkill', ['/pid', String(pid), '/T', '/F'], { stdio: 'ignore' });
  } catch { /* уже умер — норма */ }
}

/// Зачистка сирот прошлых прогонов по pidfile. Вызывать в начале каждого сценария.
export async function killAll() {
  let pids = [];
  try { pids = JSON.parse(readFileSync(PIDFILE, 'utf8')); } catch { /* нет файла — нет сирот */ }
  for (const pid of pids) killPid(pid);
  try { rmSync(PIDFILE); } catch { /* нет — и ладно */ }
  // плюс страховка по имени образа хоста (он один на машине в приёмке)
  try {
    const out = execFileSync('tasklist', ['/FI', 'IMAGENAME eq tutor-sync-host.exe', '/FO', 'CSV', '/NH'], { encoding: 'utf8' });
    for (const line of out.split('\n')) {
      const m = line.match(/","(\d+)","/);
      if (m) killPid(Number(m[1]));
    }
  } catch { /* нет хоста — хорошо */ }
  // и страховка по пути для сирот-приложений: tutor-app.exe из target/release
  // этого репозитория. Боевое приложение владельца живёт в %LOCALAPPDATA% —
  // путь различает их железно, по имени образа трогать нельзя.
  try {
    const ps = execFileSync('powershell', ['-NoProfile', '-Command',
      'Get-CimInstance Win32_Process -Filter "Name=\'tutor-app.exe\'" | Where-Object { $_.ExecutablePath -like "E:\\Work\\tutor-app\\target\\release\\*" } | Select-Object -ExpandProperty ProcessId'],
      { encoding: 'utf8' });
    for (const line of ps.split('\n')) {
      const pid = Number(line.trim());
      if (pid) killPid(pid);
    }
  } catch { /* нет сирот — хорошо */ }
}

export async function startHost({ port = HOST_PORT, dbPath = join(ACCEPT_DIR, 'host.db') } = {}) {
  const child = spawn(HOST_EXE, [], {
    env: { ...process.env, TUTOR_SYNC_DB: dbPath, TUTOR_SYNC_PORT: String(port) },
    stdio: 'ignore',
  });
  rememberPid(child.pid);
  log(`хост pid ${child.pid} порт ${port}`);
  return {
    pid: child.pid,
    port,
    stop() { killPid(child.pid); },
  };
}

export async function startInstance({ name, dir, cdpPort, seedDb = null }) {
  rmSync(dir, { recursive: true, force: true });
  mkdirSync(dir, { recursive: true });
  if (seedDb) {
    // предзасеянная база (копия реальной в S6): кладём до старта приложения
    copyFileSync(seedDb, join(dir, 'tutor.db'));
  }
  const child = spawn(APP_EXE, [], {
    env: {
      ...process.env,
      TUTOR_APP_DATA_DIR: dir,
      WEBVIEW2_USER_DATA_FOLDER: join(dir, 'webview2'),
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${cdpPort}`,
    },
    stdio: 'ignore',
  });
  rememberPid(child.pid);
  log(`экземпляр ${name} pid ${child.pid} cdp ${cdpPort} данные ${dir}`);
  return {
    name, dir, cdpPort, pid: child.pid,
    dbPath: join(dir, 'tutor.db'),
    stop() { killPid(child.pid); },
  };
}

/// Дождаться готовности экземпляра: CDP отвечает, страница загружена, __TAURI__ на месте.
export async function waitInstance(inst, timeoutMs = 60_000) {
  await waitFor(async () => {
    try {
      const r = await fetch(`http://127.0.0.1:${inst.cdpPort}/json`);
      return (await r.json()).some((t) => t.type === 'page');
    } catch { return false; }
  }, { timeoutMs, label: `${inst.name}: CDP-порт` });
  await waitFor(async () => {
    try {
      return (await cdp(inst.cdpPort, 'document.readyState')) === 'complete'
        && (await cdp(inst.cdpPort, 'typeof window.__TAURI__')) === 'object';
    } catch { return false; }
  }, { timeoutMs, label: `${inst.name}: страница и __TAURI__` });
  await waitFor(async () => existsSync(inst.dbPath), { timeoutMs, label: `${inst.name}: tutor.db` });
  log(`${inst.name} готов`);
}

// ---------- CDP ----------

export async function cdp(cdpPort, expr) {
  const targets = await fetch(`http://127.0.0.1:${cdpPort}/json`).then((r) => r.json());
  const page = targets.find((t) => t.type === 'page');
  if (!page) throw new Error('нет page-цели');
  const ws = new WebSocket(page.webSocketDebuggerUrl);
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => { ws.close(); reject(new Error('cdp таймаут')); }, 15_000);
    ws.onopen = () => ws.send(JSON.stringify({
      id: 1, method: 'Runtime.evaluate',
      params: { expression: expr, awaitPromise: true, returnByValue: true },
    }));
    ws.onmessage = (ev) => {
      const msg = JSON.parse(ev.data);
      if (msg.id !== 1) return;
      clearTimeout(timer);
      ws.close();
      if (msg.result?.exceptionDetails) {
        const desc = msg.result.exceptionDetails.exception?.description || msg.result.exceptionDetails.text;
        reject(new Error(String(desc).slice(0, 500)));
      } else {
        resolve(msg.result?.result?.value);
      }
    };
    ws.onerror = () => { clearTimeout(timer); reject(new Error('ws error')); };
  });
}

export async function invoke(cdpPort, cmd, args = {}) {
  const jsonArgs = JSON.stringify(args).replace(/\\/g, '\\\\').replace(/`/g, '\\`').replace(/\$/g, '\\$');
  // Ошибки tauri-команд — строки: rejected promise с ними теряет текст
  // в exceptionDetails. Ловим на стороне страницы и возвращаем значением.
  const expr = `(async () => { try { return { ok: true, value: await window.__TAURI__.core.invoke(${JSON.stringify(cmd)}, JSON.parse(\`${jsonArgs}\`)) }; } catch (e) { return { ok: false, error: typeof e === 'string' ? e : (e?.message || JSON.stringify(e) || String(e)) }; } })()`;
  const r = await cdp(cdpPort, expr);
  if (r && typeof r === 'object' && 'ok' in r) {
    if (!r.ok) throw new Error(`${cmd}: ${r.error}`);
    return r.value;
  }
  return r;
}

// ---------- ожидание ----------

export async function waitFor(fn, { timeoutMs = 30_000, intervalMs = 500, label = 'условие' } = {}) {
  const start = Date.now();
  for (;;) {
    if (await fn()) return Date.now() - start;
    if (Date.now() - start > timeoutMs) throw new Error(`таймаут ожидания: ${label} (${timeoutMs} мс)`);
    await new Promise((r) => setTimeout(r, intervalMs));
  }
}

// ---------- базы ----------

export function openDb(dir) {
  return new DatabaseSync(join(dir, 'tutor.db'));
}

/// Строки с нормализованным порядком ключей. База с многолетней историей
/// (копия владельца в S6) и свежая база имеют РАЗНЫЙ физический порядок
/// колонок: ALTER TABLE добавляет в конец, а CREATE TABLE свежей базы
/// создаёт сразу в финальном. SELECT * отдаёт ключи в физическом порядке —
/// без сортировки построчное сравнение ложно расходится всегда. Продукту
/// порядок безразличен (везде именованные колонки), жгут обязан тоже.
export function rows(db, sql, params = []) {
  return db.prepare(sql).all(...params).map((row) => {
    if (row === null || typeof row !== 'object' || Array.isArray(row)) return row;
    const out = {};
    for (const k of Object.keys(row).sort()) out[k] = row[k];
    return out;
  });
}

/// Построчное сравнение таблиц двух баз. Возвращает null при равенстве,
/// иначе отчёт с первым различием на таблицу.
export function convergeEqual(dirA, dirB, tables = SYNCED_TABLES) {
  const diffs = [];
  const dbA = openDb(dirA);
  const dbB = openDb(dirB);
  try {
    for (const t of tables) {
      const order = t.pk.join(', ');
      let a, b;
      try { a = rows(dbA, `SELECT * FROM ${t.name} ORDER BY ${order}`); } catch (e) { a = `ошибка чтения A: ${e.message}`; }
      try { b = rows(dbB, `SELECT * FROM ${t.name} ORDER BY ${order}`); } catch (e) { b = `ошибка чтения B: ${e.message}`; }
      const ja = JSON.stringify(a);
      const jb = JSON.stringify(b);
      if (ja !== jb) {
        const lenA = Array.isArray(a) ? a.length : -1;
        const lenB = Array.isArray(b) ? b.length : -1;
        let firstDiff = '';
        if (Array.isArray(a) && Array.isArray(b)) {
          for (let i = 0; i < Math.max(a.length, b.length); i++) {
            if (JSON.stringify(a[i]) !== JSON.stringify(b[i])) {
              firstDiff = `строка ${i}: A=${JSON.stringify(a[i])?.slice(0, 160)} B=${JSON.stringify(b[i])?.slice(0, 160)}`;
              break;
            }
          }
        }
        diffs.push(`${t.name}: строк A=${lenA} B=${lenB}. ${firstDiff}`);
      }
    }
  } finally {
    dbA.close();
    dbB.close();
  }
  return diffs.length ? diffs : null;
}

/// Дождаться сходимости всех таблиц. Возвращает сколько ждали.
export async function waitConverge(dirA, dirB, { timeoutMs = 45_000, tables } = {}) {
  return waitFor(() => convergeEqual(dirA, dirB, tables) === null, {
    timeoutMs, intervalMs: 700, label: 'сходимость баз',
  });
}

// ---------- каркас сценария ----------

/// Общий каркас: зачистка сирот, host + A + B, обвязка try/finally.
/// body получает { host, a, b } и делает сценарную работу.
export async function scenario(title, body, { seedHost = true } = {}) {
  log(`===== ${title} =====`);
  await killAll();
  mkdirSync(ACCEPT_DIR, { recursive: true });
  let host = null; let a = null; let b = null;
  const t0 = Date.now();
  try {
    if (seedHost) {
      try { rmSync(join(ACCEPT_DIR, 'host.db'), { force: true }); } catch { /* занят */ }
      host = await startHost({});
    }
    a = await startInstance({ name: 'A', dir: join(ACCEPT_DIR, 'a'), cdpPort: 9223 });
    b = await startInstance({ name: 'B', dir: join(ACCEPT_DIR, 'b'), cdpPort: 9224 });
    await waitInstance(a);
    await waitInstance(b);
    if (seedHost) {
      for (const inst of [a, b]) {
        await invoke(inst.cdpPort, 'set_sync_host', { url: HOST_URL });
        const st = await invoke(inst.cdpPort, 'sync_status');
        if (!st?.enabled) throw new Error(`${inst.name}: sync не включился`);
      }
      log('оба экземпляра подключены к хосту');
    }
    await body({ host, a, b });
    log(`===== PASS: ${title} (${((Date.now() - t0) / 1000).toFixed(1)} с) =====`);
    return true;
  } catch (e) {
    console.error(`===== FAIL: ${title}: ${e.message}`);
    return false;
  } finally {
    for (const x of [a, b, host]) { try { x?.stop(); } catch { /* уже */ } }
    await killAll();
  }
}
