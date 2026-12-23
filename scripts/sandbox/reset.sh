#!/usr/bin/env bash
# Полный сброс песочницы: чистая база + свежий посев. Песочницу перед этим закрыть!
cd "$(dirname "$0")/../.."
rm -f sandbox/tutor.db sandbox/tutor.db-* sandbox/outbox.jsonl
mkdir -p sandbox
export TUTOR_APP_DATA_DIR="$(pwd -W 2>/dev/null || pwd)/sandbox"
node scripts/sandbox/seed.mjs
