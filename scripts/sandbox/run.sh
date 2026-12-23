#!/usr/bin/env bash
# Запуск песочницы: отдельная база в ./sandbox, обход single-instance,
# заголовок окна с 🧪, жгут на 127.0.0.1:45399.
cd "$(dirname "$0")/../.."
mkdir -p sandbox
export TUTOR_APP_DATA_DIR="$(pwd -W 2>/dev/null || pwd)/sandbox"
# Отдельная папка данных WebView2 — без неё вторая копия падает с HRESULT 0x8007139F,
# пока запущено боевое приложение.
export WEBVIEW2_USER_DATA_FOLDER="$(pwd -W 2>/dev/null || pwd)/sandbox/webview2"
# CDP-доступ к webview для автоматизации (проверенный спайк: порт отвечает)
export WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=9223"
exe="target/release/tutor-app.exe"
[ -f "$exe" ] || exe="target/release/TutorApp.exe"
[ -f "$exe" ] || { echo "бинарь не найден — сначала cargo build --release"; exit 1; }
echo "песочница: $TUTOR_APP_DATA_DIR"
"$exe" &
echo "запущена, pid $!"
