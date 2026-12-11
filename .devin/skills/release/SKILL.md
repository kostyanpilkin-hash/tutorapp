---
name: release
description: Full TutorApp release pipeline — privacy scan, verification gate, version bump, changelog, tag, GitHub Actions build, publish, verify latest.json. Use when the user asks to release, publish a version, or says «выпусти релиз/версию», «собери релиз». For local installer builds without a release see the last section.
---

# Release pipeline (GitHub Actions)

Рабочая директория: `E:\Work\tutor-app`. Релизы строит CI (`/.github/workflows/release.yml`): тег `v*` → verify → черновой релиз с артефактами для Windows и macOS → ручной Publish. Локальная сборка установщика в релизный пайплайн НЕ входит. Запускать шаги по порядку, при ошибке — остановиться и разобраться.

## Шаг 0 — проверка приватности

Репозиторий публичный. До push проверить всё, что уйдёт наружу:

```bash
git log origin/main..HEAD --format="%H%n%B"   # сообщения коммитов
git diff origin/main..HEAD                     # сам diff
```

В diff и сообщениях не должно быть: настоящих имён/контактов учеников и родителей, сумм и количеств из реальной базы, путей с именем пользователя (`C:\Users\<имя>`), личных почт, токенов. Синтетические данные в тестах (Ivan, Test) — норма. Сомнение — спросить пользователя, не пушить.

## Шаг 1 — gate проверок

```bash
npm run verify:frontend   # tsc + eslint + vitest run
npm run verify:backend    # cargo check + cargo test + clippy --workspace --all-targets -D warnings
```

Оба должны быть exit 0 (это же прогоняет CI `verify.yml`, и релизный workflow не стартует сборки без него). `cargo test` часть тестов игнорирует (parity dump) — норма; vitest пропускает `parity.test.ts` без артефактов — норма.

## Шаг 2 — версия и CHANGELOG

Версия поднимается во всех трёх местах + lockfile:

- `src-tauri/tauri.conf.json` → `"version": "X.Y.Z"`
- `package.json` → `"version": "X.Y.Z"`
- `src-tauri/Cargo.toml` → `version = "X.Y.Z"`
- `cargo update --manifest-path src-tauri/Cargo.toml -p tutor-app` — обновляет Cargo.lock

`CHANGELOG.md`: секция даты уже должна существовать с изменениями (пополняется по ходу работы). При релизе заменить строку-плейсхолдер «Невыпущенные изменения…» на `Версия X.Y.Z` (или добавить её после `## YYYY-MM-DD`, если версии ещё нет).

## Шаг 3 — коммит, пуш, тег

```bash
git add -A
git commit -m "chore: версия X.Y.Z"   # + стандартные Generated with Devin/Co-Authored-By строки
git push origin HEAD:main
git tag vX.Y.Z
git push origin vX.Y.Z
```

Перед коммитом: `git status` — не должно быть файла `nul` (см. AGENTS.md «Подводные камни»). Тег — именно `vX.Y.Z`: workflow триггерится на `v*`.

## Шаг 4 — наблюдение за CI (~25 мин)

```bash
gh run list --repo kostyanpilkin-hash/tutorapp --limit 2
gh run view <run-id> --repo kostyanpilkin-hash/tutorapp
```

Структура прогона: `verify` (frontend ~1 мин, backend ~3 мин) → `prepare` (создаёт черновые релизы в tutorapp и зеркале tutorapp_public) → матрица `build`: windows-latest (msi+nsis, ~8 мин) и macos-15 (universal-apple-darwin, ~15–20 мин — самый долгий). macOS-билд долго висит на шаге `tauri-action` — это компиляция двух архитектур, не зависание. При падении — читать лог `gh run view --log --job=<job-id>`, чинить, перевыпускать тег (`git tag -d` + force-push тега только после согласования с пользователем).

## Шаг 5 — проверка артефактов и Publish

Релиз создаётся ЧЕРНОВЫМ — клиенты его не видят, пока не опубликовать. Проверить состав (8 файлов):

```bash
gh release view vX.Y.Z --repo kostyanpilkin-hash/tutorapp
```

Должны быть: `latest.json`, `TutorApp_X.Y.Z_universal.dmg`, `TutorApp_X.Y.Z_x64-setup.exe` + `.sig`, `TutorApp_X.Y.Z_x64_en-US.msi` + `.sig`, `TutorApp_universal.app.tar.gz` + `.sig`. Если всё на месте:

```bash
gh release edit vX.Y.Z --repo kostyanpilkin-hash/tutorapp --draft=false
```

## Шаг 6 — верификация манифеста обновлений

```bash
curl -sL "https://github.com/kostyanpilkin-hash/tutorapp/releases/latest/download/latest.json"
```

Ожидание: `"version": "vX.Y.Z"` и 4 платформы — `windows-x86_64`, `darwin-universal`, `darwin-aarch64`, `darwin-x86_64`. До Publish этот URL отдаёт манифест предыдущего релиза — если версия старая, первым делом проверить, не остался ли релиз черновиком.

## После релиза

Сообщить пользователю: приложение увидит обновление автоматически (проверка через 15 с после запуска и каждые 30 мин) или сразу — Настройки → «О программе» → «Проверить обновления». Зеркало `tutorapp_public` нужно только клиентам ≤0.2.2; когда их не останется, зеркало и секрет `PUBLIC_RELEASES_TOKEN` можно убрать.

## Локальная сборка установщика (НЕ релиз)

Для локальной проверки без публикации версии:

```bash
npm run build:installer   # MSI + NSIS в installers/<дата>/, ~3–5 минут, требует ключ подписи в env
```

Ключ: `TAURI_SIGNING_PRIVATE_KEY="$(cat ~/.tauri/tutorapp.key)" TAURI_SIGNING_PRIVATE_KEY_PASSWORD=…` — вариант с `_PATH` не работает из-за кириллицы в пути профиля.

Тихая установка NSIS:

```bash
MSYS_NO_PATHCONV=1 "installers/<дата>/TutorApp_X.Y.Z_x64-setup.exe" /S
```

Каверзы: процесс setup работает до ~60 с и может вернуть код 1 — это не провал; ждать исчезновения процесса в `tasklist` и сверять размер/mtime `"$LOCALAPPDATA/TutorApp/tutor-app.exe"`. Без `MSYS_NO_PATHCONV=1` git-bash превращает `/S` в путь `S:/` и установщик висит с невидимым окном навсегда — тогда убить setup-процесс и перезапустить правильно.
