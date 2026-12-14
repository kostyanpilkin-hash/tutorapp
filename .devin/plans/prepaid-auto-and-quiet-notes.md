# Авто-предоплата + тихое сохранение заметок — план

**Цели:**
1. При переходе занятия в «Проведено»/«Не пришёл» неоплаченная доля ученика с `paid_lessons > 0` автоматически оплачивается из предоплаты; откат возвращает на счётчик. Оплата из предоплаты отличима от ручной.
2. Правка заметок/текстов без изменения расписания не вызывает overlap-предупреждений; правка только общей заметки ученика не задаёт вопрос про область и не трогает серию.

**Попутный фикс:** `save_lesson_students` (DELETE+INSERT) затирает `debt_archived` и затёр бы `paid_via_prepaid` — сохранять флаги при перезаписи.

## Task 1: Backend — prepaid engine

**Files:** `migrations.rs`, `lessons/repo.rs` (save_lesson_students + reconcile), `lessons.rs` (update/create hooks), `students_bulk.rs` (флаг в bulk-apply), тесты

- [ ] Миграция: `lesson_students` += `paid_via_prepaid INTEGER NOT NULL DEFAULT 0`
- [ ] `save_lesson_students`: перед DELETE читать (student_id → debt_archived, paid_via_prepaid), INSERT сохраняет флаги
- [ ] `reconcile_prepaid(conn, lesson_id, pre_rows)` после записи:
  - consume: status ∈ {completed,no_show} && ls unpaid && cost>0 && counter>0 → paid+flag, counter−1, журнал `prepaid_applied`
  - refund: flag=1 && ¬(status∈{completed,no_show} && paid) → flag=0+unpaid, counter+1, журнал `prepaid_refunded`
  - пересчёт `lessons.payment_status` если все доли оплачены
  - ученики, удалённые из занятия: refund через pre-write снапшот (только update)
- [ ] Вызовы в `update_lesson` и `create_lesson` (create — для материализации исключений, без снапшота)
- [ ] `apply_prepaid_lessons` ставит `paid_via_prepaid=1`
- [ ] Rust-тесты: consume; no-consume при ручной оплате; no-consume при counter=0; refund-on-revert; refund-on-payment-strip; no-refund для ручной оплаты; идемпотентность re-save; групповое независимо; cost=0 не consume; флаги survive re-save; bulk-apply ставит флаг

## Task 2: Frontend — тост предоплаты

- [ ] Общий хелпер: diff запрошенного payment vs сохранённого — unpaid→paid без явного выбора пользователя = prepaid → тост «Оплачено из предоплаты»; подключить в persistLessonChange и форме
- [ ] i18n ru/en/be: тост + журнал `prepaid_refunded` + иконка в HistoryPanel

## Task 3: Frontend — тихое сохранение

- [ ] `src/lib/lessonEdit.ts`: чистые хелперы `scheduleUnchanged(lesson, input, recurrenceTouched)` и `lessonInputMatches(lesson, input)` + vitest
- [ ] doSave: пропуск overlap-precheck когда scheduleUnchanged (кроме создания нового занятия)
- [ ] save/doSave: при lessonInputMatches — пропуск scope-диалога, overlap, записи занятия; только sync заметок учеников + закрытие
- [ ] harness-проверка: правка заметки ученика → нет scope-диалога, нет checkOverlaps, updateStudent вызван; правка заметки занятия с неизменным временем → нет checkOverlaps

## Task 4: gate + changelog + commit

- [ ] verify:frontend / verify:backend зелёные
- [ ] CHANGELOG, privacy-scan, commit

## Review focus

- re-save уже проведённого занятия не должен двойно списывать (идемпотентность consume)
- template-серии: consume не срабатывает на шаблонах со статусом scheduled — только на реальных occurrences
- удаление проведённого занятия целиком: consumption сохраняется (занятие состоялось) — осознанное решение
- group lesson: счётчики учеников независимы
- overlap-проверка по-прежнему обязательна при реальном переносе времени/длительности/правила

## Статус: выполнено (2026-12-14)

- Backend: миграция `paid_via_prepaid`, `reconcile_prepaid` подключён в create/update/update_lesson_status/telegram; consume/refund с журналом; возврат при удалении занятия; bulk-apply — только завершённые занятия + флаг. 8 rust-тестов.
- Frontend: тост через `notifyPrepaidConsumption` (форма + контекстное меню через persistLessonChange); пропуск payment-prompt при покрытии предоплатой; `sameLessonInput` — тихий путь без записи/scope/overlap; пропуск overlap-precheck при неизменном расписании. 9 vitest-тестов компаратора.
- Попутно исправлен латентный баг: save_lesson_students затирал debt_archived (DELETE+INSERT) — теперь флаги переносятся.
- Harness-проверка на копии реальной БД: consume (тост «Списана предоплата…», счётчик −1, флаг, журнал) и refund (возврат в «Запланировано» — счётчик +1, флаг снят, журнал prepaid_refunded), тихий путь (заметка ученика — ни вопросов, ни пересечений, серия не тронута).
