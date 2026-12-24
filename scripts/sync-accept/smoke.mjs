// Дымовой прогон жгута: хост + две песочницы поднимаются, подключаются
// к хосту, sync_status enabled на обоих, всё убивается чисто.
// Запуск: node scripts/sync-accept/smoke.mjs
import { buildBinaries, scenario, invoke } from './harness.mjs';

await buildBinaries();

const ok = await scenario('SMOKE: две песочницы и хост', async ({ a, b }) => {
  for (const inst of [a, b]) {
    const st = await invoke(inst.cdpPort, 'sync_status');
    console.log(`${inst.name}: enabled=${st.enabled} device=${(st.device_id || '').slice(0, 8)} host=${st.host_url}`);
    if (!st.enabled) throw new Error(`${inst.name} не подключён`);
  }
  if ((await invoke(a.cdpPort, 'sync_status')).device_id === (await invoke(b.cdpPort, 'sync_status')).device_id) {
    throw new Error('device_id совпали — экземпляры неразличимы для обмена');
  }
});

process.exit(ok ? 0 : 1);
