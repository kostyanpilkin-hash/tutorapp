# Песочница — план исполнения

**Goal:** изолированный тестовый экземпляр TutorApp с жгутом управления ботом и глазами в окне, для автономных сквозных прогонов агентом.

**Spec:** `docs/superpowers/specs/2026-12-23-sandbox-harness-design.md` (прочитать первым — там устройство, цели, анти-цели).

**Tech:** Rust/Tauri (testharness в src-tauri), node:sqlite для посева, PowerShell для скриншотов, CDP для ввода (спайк).

## Глобальные ограничения

- Весь жгут активен ТОЛЬКО при заданной `TUTOR_APP_DATA_DIR`; в боевом приложении команды отказывают.
- Никаких реальных имён/токенов в репозитории; `sandbox/` — в .gitignore.
- Ворота перед коммитом: `npm run verify:backend` + `npm run verify:frontend`.
- Коммиты по-русски, нейтральные формулировки.

## Review Focus

- Запуск без переменной: harness-команды должны молча отказывать, а не падать и не работать.
- Две копии приложения одновременно: песочница не должна перехватывать фокус/порт/уведомления боевой.
- Инъекция callback'а с чужим/несуществующим id — обработчик не паникует.
- outbox.jsonl не растёт бесконечно за сессию (приемлемо: ротация не нужна, сессия тестовая — но файл пишется только в песочнице).
- Посев в базу с уже существующими данными — идемпотентность или явное предупреждение.

---

### Задача 1: запуск песочницы (обход single-instance + маркировка окна)

**Files:**
- Modify: `src-tauri/src/lib.rs` (условная регистрация плагина; заголовок окна/трея «🧪 ПЕСОЧНИЦА» при sandbox)
- Modify: `.gitignore` (+`sandbox/`)
- Create: `scripts/sandbox/run.sh` (env + запуск target/release binary)

Шаги: правка lib.rs → `cargo check` → скрипт запуска → ручной прогон: два окна живут одновременно, у песочницы префикс в заголовке, база создаётся в sandbox/.

### Задача 2: перехват исходящих (outbox.jsonl)

**Files:**
- Modify: `src-tauri/src/telegram/api.rs` или где живёт `Bot::send/edit_text/edit_markup` — запись JSON-lines в `<TUTOR_APP_DATA_DIR>/outbox.jsonl` при заданной переменной
- Produces: `outbox_capture_enabled() -> bool`, `capture_outgoing(method: &str, payload_json: &str)`

Шаги: тест на сериализацию записи → реализация → cargo test → прогон: после любого bot.send в sandbox появляется строка.

### Задача 3: tg_inject_update — инъекция обновлений

**Files:**
- Create: `src-tauri/src/testharness.rs` (`#[tauri::command] tg_inject_update(update_json: String) -> Result<(), String>`, парсинг в `Update`, передача в тот же `handlers::handle_update`, что и поллинг; отказ без sandbox-переменной)
- Modify: `src-tauri/src/lib.rs` (регистрация команды), `src/lib/api.ts` (обёртка — для вызова из devtools/скриптов)

Интерфейс команды — точка расширения: дальше агент зовёт её через CDP/pyautogui-независимо.

Шаги: реализация → cargo check/test → инъекция синтетического /start в запущенной песочнице → в outbox появляется ответ бота.

### Задача 4: tg_run_job — внеочередной запуск задач

**Files:** Modify: `src-tauri/src/testharness.rs` (+`tg_run_job(name: String)` — digest/evening/reminders вызывают те же функции из `telegram/jobs.rs`, что и расписание)

Шаги: реализация → прогон: вечерняя сводка прилетает по требованию.

### Задача 5: посев данных

**Files:**
- Create: `scripts/sandbox/seed.mjs` (node:sqlite; ученики Иван/Мария/Пётр, недельные серии, разовые занятия now+5мин, домашки со сроками, должник, правило напоминания пт 18:00)
- Create: `scripts/sandbox/reset.sh` (чистая база песочницы + посев)

Шаги: скрипт → прогон на чистой базе → `db-inspect` проверка: сущности на месте, занятия в окне ±15 мин существуют.

### Задача 6: глаза и руки — скриншоты + спайк CDP

**Files:**
- Create: `scripts/sandbox/shot.ps1` (скриншот окна по заголовку «🧪» → PNG в sandbox/shots/)
- Спайк (30 мин таймбокс): `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222` при запуске → curl localhost:9222/json → если webview виден, CDP становится основным вводом; нет — координатные клики.

Шаги: скриншот запущенной песочницы читается агентом; спайк документирован в файле результата.

### Задача 7: пересборка бинаря + runbook прогон

- `cargo build --release` (инкрементально, без installer bundling) 
- Прогон runbook-сценариев 1–11 из спеки с отчётом; найденные баги — правки или записи в `docs/cloud/17-LIVE-FIXES.md`.

### Задача 8: ворота, CHANGELOG, коммит

- verify:backend + verify:frontend зелёные → CHANGELOG (нейтрально: «тестовая инфраструктура разработчика») → коммит. Токены тестового бота НЕ коммитятся.

## Порядок и зависимости

1 → 2 → 3 → 4 → 5 → 6 → 7 → 8. Задачи 2–4 независимы друг от друга, но все требуют 1. Посев (5) можно параллелить с 2–4.
