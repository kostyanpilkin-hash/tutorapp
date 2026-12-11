# Архивация долгов — план реализации

**Цель:** ПКМ на строке долга во вкладке «Долги» → «Убрать в архив». Скрытый долг не показывается в списке, но продолжает учитываться во всех суммах. Восстановление — из сворачиваемой секции «Архивные долги» внизу вкладки.

**Одобренные решения:** гранулярность — конкретный долг (пара lesson+student); скрытые долги учитываются в суммах (карточка «Долг» финансов, карточка ученика).

## Task 1: Backend — флаг, выборка, команда

**Files:** Modify `src-tauri/src/db/migrations.rs`, `src-tauri/src/models/mod.rs` (DebtEntry), `src-tauri/src/commands/finance.rs` (debt_lessons + set_debt_archived + тесты), `src-tauri/src/lib.rs` (регистрация), `src-tauri/src/telegram/handlers.rs` (debts_message фильтр)

- [ ] Миграция: `ALTER TABLE lesson_students ADD COLUMN debt_archived INTEGER NOT NULL DEFAULT 0` (идемпотентно, `let _ =`)
- [ ] `DebtEntry` += `pub debt_archived: bool` (serde camelCase → `debtArchived`)
- [ ] `debt_lessons` SELECT += `COALESCE(ls.debt_archived, 0) != 0` — возвращает ВСЕ строки (видимые+скрытые), суммы не меняются
- [ ] `#[tauri::command] set_debt_archived(lesson_id, student_id, archived)` — транзакция как mark_debt_paid: UPDATE lesson_students, ошибка «Занятие или ученик не найдены» при 0 rows; log_activity("finance", "debt_archived"/"debt_restored", student_id, name, "debt_archived", old, new, lesson_id); регистрация в lib.rs
- [ ] telegram debts_message: скрытые строки пропускаются в списке
- [ ] Тесты: roundtrip флага; строка с флагом возвращается с debt_archived=true; ошибка на несуществующей паре; существующие 8+ debt-тестов зелёные
- [ ] `cargo test` (регенерирует bindings DebtEntry.ts через ts-rs)

## Task 2: Frontend — меню и секция

**Files:** Modify `src/components/finance/FinancePanel.tsx` (DebtsList + секция), `src/lib/api.ts`, `src/i18n/locales/{ru,en,be}.ts`, `src/components/history/HistoryPanel.tsx` (иконки), bindings

- [ ] api.ts: `setDebtArchived(lessonId, studentId, archived)` → invoke("set_debt_archived", camelCase args)
- [ ] i18n: finance.archiveDebt «Убрать в архив», finance.unarchiveDebt «Вернуть из архива», finance.archivedDebts «Архивные долги»; history debt_archived/debt_restored + иконки Archive/ArchiveRestore
- [ ] DebtsList: видимые = !debtArchived; onContextMenu строки → useContextMenu items [«Убрать в архив» с Archive icon]
- [ ] Секция архивных: сворачиваемая (chevron, счётчик N), простая таблица (не виртуализированная), ПКМ → «Вернуть из архива», кнопка «Оплачено» сохраняется
- [ ] useMutation → invalidate keys.finance.debts() только (суммы не меняются)
- [ ] Тесты vitest: фильтрация видимые/скрытые (если есть testable seam), иначе — ручная проверка UI

## Task 3: Gate + changelog + commit

- [ ] npm run verify:frontend, npm run verify:backend — exit 0
- [ ] CHANGELOG.md — запись по-русски
- [ ] Проверка приватности diff → commit

## Review focus

- Старые базы без колонки: миграция идемпотентна, COALESCE в запросе
- Групповые занятия: флаг per-student — архивирование одного не скрывает других
- Exception-строки серий: имеют собственные lesson_students — флаг независим
- Сумма карточки «Долг» ≠ сумма видимых строк — осознанно (архивные в суммах)
