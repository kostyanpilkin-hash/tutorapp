// Сводный прогон приёмки: все сценарии по порядку, чистые каталоги перед
// каждым (сценарии сами пересоздают), суммарная таблица PASS/FAIL со временем.
// Запуск: node scripts/sync-accept/run-all.mjs [s1 s2 ...] (без аргументов — все)
import { execFileSync } from 'node:child_process';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const ALL = ['smoke', 's1-propagate', 's2-series', 's3-conflict', 's4-hostdown', 's5-coverage', 's6-performance'];
const wanted = process.argv.slice(2).length ? process.argv.slice(2) : ALL;

console.log('сборка бинарей перед прогоном…');
const { buildBinaries } = await import('./harness.mjs');
await buildBinaries();

const results = [];
for (const name of wanted) {
  const file = join(here, `${name}.mjs`);
  const t0 = Date.now();
  let code;
  try {
    execFileSync(process.execPath, [file], { stdio: 'inherit', cwd: join(here, '..', '..') });
    code = 0;
  } catch (e) {
    code = e.status ?? 1;
  }
  results.push({ name, ok: code === 0, sec: ((Date.now() - t0) / 1000).toFixed(0) });
}

console.log('\n===== СВОДКА ПРИЁМКИ =====');
for (const r of results) {
  console.log(`  ${r.ok ? 'PASS' : 'FAIL'}  ${r.name.padEnd(18)} ${r.sec} с`);
}
const failed = results.filter((r) => !r.ok);
console.log(failed.length === 0 ? 'ВСЕ СЦЕНАРИИ ПРОЙДЕНЫ' : `ПРОВАЛЕНО: ${failed.length}`);
process.exit(failed.length === 0 ? 0 : 1);
