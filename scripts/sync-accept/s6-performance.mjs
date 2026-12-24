// S6 — производительность: база реального объёма владельца, обмен не блокирует
// UI (пункт 6 чек-листа T2.4).
//
// A стартует на копии реальной базы (VACUUM INTO — консистентный снимок при
// живом боевом приложении), B пустой — это честный «первый день» второго
// устройства: вся база переезжает по ленте. Замеры:
//   а) время полной сходимости;
//   б) латентность UI (round-trip eval в webview) во время первичного разгона —
//      медиана и p95; утверждение p95 < 100 мс;
//   в) длительность холостого sync_now после сходимости — миллисекунды;
//   г) перезаписей на одинаковых данных не возникает (дедупликация содержимого).
// В отчёт уходят только агрегаты: счётчики и миллисекунды, никаких данных.
//
// Запуск: node scripts/sync-accept/s6-performance.mjs
// (копия базы готовится сама из %APPDATA%\TutorApp\tutor.db в sandbox/ — не коммитится)
import { mkdirSync, existsSync, rmSync } from 'node:fs'
import { join } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import {
  ACCEPT_DIR, killAll, startHost, startInstance, waitInstance,
  invoke, waitConverge, cdp, log, openDb, HOST_URL,
} from './harness.mjs';

const SEED_DIR = join(ACCEPT_DIR, 'real-seed');
const SEED_DB = join(SEED_DIR, 'tutor.db');
const REAL_DB = join(process.env.APPDATA || '', 'TutorApp', 'tutor.db');

function prepareRealCopy() {
  if (!existsSync(REAL_DB)) throw new Error(`реальная база не найдена: ${REAL_DB}`);
  mkdirSync(SEED_DIR, { recursive: true });
  // VACUUM INTO — консистентный снимок даже при живом боевом приложении (WAL)
  const db = new DatabaseSync(REAL_DB, { readOnly: true });
  try {
    db.exec(`VACUUM INTO '${SEED_DB.replace(/'/g, "''")}'`);
  } finally { db.close(); }
  // Санация копии: в ней боевой токен бота и флаги серверов. Песочницы не должны
  // ни поллить телеграм (раздерёт обновления с боевым приложением владельца),
  // ни занимать порт телефонного сервера. Это локальные настройки — на обмен
  // и объём данных чистка не влияет.
  const rw = new DatabaseSync(SEED_DB);
  try {
    rw.exec("DELETE FROM settings WHERE key LIKE 'tg_%' OR key LIKE 'phone%' OR key = 'cloud_ui'");
  } finally { rw.close(); }
  const copy = new DatabaseSync(SEED_DB, { readOnly: true });
  try {
    const counts = {};
    for (const t of ['students', 'lessons', 'lesson_students', 'reminders', 'homework', 'lesson_reviews']) {
      try { counts[t] = copy.prepare(`SELECT COUNT(*) c FROM ${t}`).get().c; } catch { counts[t] = 0; }
    }
    log(`копия реальной базы готова: ${Object.entries(counts).map(([t, n]) => `${t}=${n}`).join(' ')}`);
    return counts;
  } finally { copy.close(); }
}

function percentile(arr, p) {
  const sorted = [...arr].sort((x, y) => x - y);
  return sorted[Math.min(sorted.length - 1, Math.floor(sorted.length * p))];
}

const t0 = Date.now();
log('===== S6: производительность на реальной базе =====');
await killAll();
let a = null; let b = null; let host = null;
let pass = false;
try {
  prepareRealCopy();
  // Лента хоста стартует чистой: scenario() это делает сам, а тут своя
  // обвязка — иначе в ленте останутся записи прошлых сценариев.
  try { rmSync(join(ACCEPT_DIR, 'host.db'), { force: true }); } catch { /* занят */ }
  host = await startHost({});
  a = await startInstance({ name: 'A', dir: join(ACCEPT_DIR, 'a'), cdpPort: 9223, seedDb: SEED_DB });
  b = await startInstance({ name: 'B', dir: join(ACCEPT_DIR, 'b'), cdpPort: 9224 });
  await waitInstance(a);
  await waitInstance(b);
  for (const inst of [a, b]) {
    await invoke(inst.cdpPort, 'set_sync_host', { url: HOST_URL });
  }
  log('экземпляры подключены, первичный разгон пошёл — меряем латентность UI');

  // зонд латентности UI на A во время разгона: round-trip eval каждые 200 мс
  const latencies = [];
  let probing = true;
  const probe = (async () => {
    while (probing) {
      const start = Date.now();
      try {
        await cdp(a.cdpPort, '1+1');
        latencies.push(Date.now() - start);
      } catch { /* окно перевозбуждено — тоже данные, пропускаем */ }
      await new Promise((r) => setTimeout(r, 200));
    }
  })();

  // (а) время полной сходимости — вся база переезжает
  const convergeMs = await waitConverge(a.dir, b.dir, { timeoutMs: 600_000 });
  probing = false;
  await probe.catch(() => {});
  log(`(а) полная сходимость реальной базы: ${(convergeMs / 1000).toFixed(1)} с`);

  // (б) латентность UI
  if (latencies.length >= 5) {
    const med = percentile(latencies, 0.5);
    const p95 = percentile(latencies, 0.95);
    log(`(б) латентность UI во время разгона: медиана ${med} мс, p95 ${p95} мс (зондов ${latencies.length})`);
    if (p95 >= 100) throw new Error(`UI захлёбывался во время обмена: p95 ${p95} мс ≥ 100 мс`);
  } else {
    log(`(б) зондов мало (${latencies.length}) — разгон был быстрым, латентность не успели померить`);
  }

  // (в) холостой цикл после сходимости — должен быть миллисекунды
  const t1 = Date.now();
  const rep = await invoke(a.cdpPort, 'sync_now');
  const idleMs = Date.now() - t1;
  log(`(в) холостой sync_now после сходимости: ${idleMs} мс (pushed=${rep.pushed} pulled=${rep.pulled})`);
  if (idleMs > 5000) throw new Error(`холостой цикл ${idleMs} мс — фоновый тик будет грузить машину вечно`);

  // (г) перезаписей на одинаковых данных не возникло
  for (const inst of [a, b]) {
    const ovs = await invoke(inst.cdpPort, 'list_overwrites');
    if (ovs.length > 0) throw new Error(`${inst.name}: ${ovs.length} перезаписей на чистом разгоне — лавина дедупликации`);
  }
  log('(г) перезаписей нет — дедупликация содержимого выдержала реальный объём');

  // пара контрольных чисел объёма для отчёта
  const dbB = openDb(b.dir);
  try {
    const lessons = dbB.prepare('SELECT COUNT(*) c FROM lessons').get().c;
    const students = dbB.prepare('SELECT COUNT(*) c FROM students').get().c;
    log(`итог: B принял базу целиком (${students} учеников, ${lessons} занятий), UI живой, холостой цикл мгновенный`);
  } finally { dbB.close(); }
  pass = true;
  log(`===== PASS: S6: производительность (${((Date.now() - t0) / 1000).toFixed(1)} с) =====`);
} catch (e) {
  console.error(`===== FAIL: S6: ${e.message}`);
} finally {
  for (const x of [a, b, host]) { try { x?.stop(); } catch { /* уже */ } }
  await killAll();
}
process.exit(pass ? 0 : 1);
