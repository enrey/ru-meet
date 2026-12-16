# Аудит архитектуры — 2026-11-23

Метод: skill `ln-56-architecture-auditor` (read-only аудит реализованной архитектуры). База: [`ARCHITECTURE.md`](../../ARCHITECTURE.md), `agents.md`, ADR 0001–0008.

## Итог

**`CONCERNS`.** Реализованная архитектура в целом соответствует описанию. Подтверждённых дефектов P0/P1 нет. Найдено 4 находки P2 и 4 находки P3.

P2-1 нарушает принятое решение ADR 0002 и может нарушить корректность живого распознавания. Она подтверждена путём вызовов в коде, но не воспроизведена в работающем приложении. Поэтому итог `CONCERNS`, а не `FAIL`.

## Охват

- Снимок: `origin` → `https://github.com/enrey/ru-meet.git`, ветка `main`, HEAD `8547c92`. Значимых правок в рабочем дереве нет.
- Предыдущего аудита нет: деления на новые и закрытые находки нет.
- Аудит только читал код. Приложение не запускалось, `cargo check` не выполнялся.
- Исключено: корректность алгоритмов (VAD, STT, диаризация), локальные SQL-запросы, визуальная часть UI.

## Находки

| ID | Приоритет | Граница | Доказательство | Последствие | Наименьший безопасный шаг |
|---|---|---|---|---|---|
| P2-1 | P2 | ADR 0002: `audio::transcription` единолично владеет жизненным циклом движков | `gigaam_load_model` / `gigaam_unload_model` (`frontend/src-tauri/src/gigaam_engine.rs:359-374`) работают с общим `GIGAAM_ENGINE` без `ENGINE_LIFECYCLE_LOCK` (`audio/transcription/engine.rs:120`). Живой STT берёт тот же `Arc` (`engine.rs:278-285`). Кнопка «Тест» в `frontend/src/components/GigaAMModelManager.tsx:110-120` при записи не блокируется. То же устройство у `whisper_load_model` и `parakeet_load_model`. | «Тест» во время записи с живым STT выгружает модель. Последующие сегменты не распознаются, аудио сохраняется. | Провести команды через `audio::transcription`: брать lock и отказывать при активной сессии записи. |
| P2-2 | P2 | ADR 0001: корректность не должна зависеть от координации с React | `finalize_stop` сохраняет файлы, затем пишет БД в транзакции (`audio/recording_session.rs:328-358`). Если БД падает, папка остаётся без строки в БД. Восстановление живёт только во фронтенде: черновик в IndexedDB (`frontend/src/contexts/TranscriptContext.tsx:96`, `frontend/src/hooks/useTranscriptRecovery.ts`). Черновик сопоставляется по `folderPath` или заголовку (`TranscriptContext.tsx:133-140`). Ядро осиротевшие папки не ищет. | Восстановление работает, только если WebView поймал `recording-started`. При выключенном живом STT (по умолчанию, ADR 0006 §3) в черновике нет транскрипта. | Предложение, требует одобрения: ядро создаёт маркер или строку встречи «запись идёт» при старте и находит такие встречи при запуске. |
| P2-3 | P2 | Контракт между диаризацией и цепочкой `processing` | Итог задания хранится в тексте `message`. `processing.rs:227-229` сравнивает его с литералом `"Speaker diarization stopped"`. Любой другой итог, включая `None`, считается `Done`. Прогресс перезаписывает `message` (`audio/diarization.rs:1035-1043`). | Если изменить текст, остановленная диаризация станет «готовой», и цепочка запустит саммари. | Добавить в `DiarizationJobStatus` поле-перечисление с итогом. |
| P2-4 | P2 | Главный поток Tauri | `get_openrouter_models` — синхронная команда с `reqwest::blocking` (`openrouter/openrouter.rs:41-45`). Документация Tauri 2: «Commands without the async keyword are executed on the main thread unless defined with #[tauri::command(async)]» ([источник](https://v2.tauri.app/develop/calling-rust/)). Вызов: `frontend/src/components/ModelSettingsModal.tsx:479`. | Окно приложения не отвечает до ответа сети или таймаута. | Сделать команду `async` на асинхронном `reqwest`. |
| P3-5 | P3 | Мёртвый код и незавершённые миграции | Некомпилируемые файлы: `lib_old_complex.rs`, `audio/core-old.rs`, `audio/recording_saver_old.rs`, `audio/recording_commands.rs.backup` (6 644 строки) и `audio_v2/` (1 393 строки). `whisper_engine::parallel_*` (812 строк) зарегистрирован с managed state, но UI его не вызывает. 50 из 236 зарегистрированных команд не упоминаются во фронтенде; вызовы из Rust не проверялись. `read_audio_file` (`lib.rs:233`) отдаёт файл целиком через IPC; единственный потребитель `useAudioPlayer` не используется. UI вызывает незарегистрированную `builtin_ai_get_models_directory` (`frontend/src/lib/builtin-ai.ts:97`); у метода нет вызывающих. После `8547c92` остались `force_shutdown_sidecar` при выходе (`lib.rs:947`) и `api.rs:759`, хотя llama-helper запускается только в worker. | Затраты на сопровождение и ложные следы при поиске по коду. | Удалить отдельным изменением после проверки вызовов из Rust. |
| P3-6 | P3 | ADR 0001: команды — адаптеры `RecordingSession` | Из трея остановка идёт в `RecordingSession`, а запуск — через `window.eval`, флаг в `sessionStorage` и перезагрузку страницы (`tray.rs:96-101`). Слушатель `request-recording-toggle` (`frontend/src/app/layout.tsx:168`) событий не получает. | Два механизма запуска записи. Запуск из трея зависит от WebView и перезагружает страницу. | Запускать запись из трея через `RecordingSession::start`, убрать мёртвый слушатель. |
| P3-7 | P3 | Владение настройками | Язык хранится в `localStorage` WebView. Ядро держит его только в памяти со значением по умолчанию `auto-translate` (`lib.rs:177`) и получает из `ConfigContext.tsx:234`. Ядро использует его в `recording_session.rs:400` и `transcription/worker.rs:492`. Настройки разбросаны по SQLite, шести store-файлам, `preferences.json` и `localStorage`. | Автозапись до загрузки UI использует язык по умолчанию. Для GigaAM влияние мало. | Перенести язык в store ядра. |
| P3-8 | P3 | Решения против кода | ADR 0003 выбирает `vosk-tts`, в коде Qwen3-TTS через `llama-tts` (`audio/tts/mod.rs`, `qwen.rs`). `docs/architecture.md` устарел. | Решения вводят в заблуждение. | ADR, заменяющий 0003. |

## Порядок исправлений

1. P2-1, P2-4, P2-3 — каждое делается одним ограниченным изменением.
2. P2-2 — после решения владельца о переносе восстановления в ядро.
3. P3 — в любом порядке.

## Проверено и соблюдается

- В `Cargo.lock` одна версия `ort` (2.0.0-rc.13).
- `-map 0` во всех ремуксах: `audio/edge_trim.rs`, `audio/incremental_saver.rs:204,366`, `audio/encode.rs`.
- `reqwest::blocking` в `audio/vad.rs` вызывается внутри `block_in_place`.
- Все миграции в LF.
- `.max_audio_samples(MAX_DIARIZATION_SAMPLES)` на месте (`audio/diarization.rs:229`).
- Worker завершается при смерти родителя: EOF на stdin и `killpg` на Unix (`background_worker.rs:358-368`), Job Object с kill-on-close на Windows (`background_process.rs`).
- Старт, стоп и пауза записи проходят через `RECORDING_SESSION` (`audio/recording_commands.rs`).
- `save_transcript` выполняется в одной транзакции (`database/repositories/transcript.rs:392-439`).
- У всех событий, на которые подписан UI, есть отправитель, кроме `request-recording-toggle` и `model-config-updated`. Второе UI отправляет сам себе.

## Проверка

- Каждая находка подтверждена путём вызовов в коде.
- P2-4 сверена с официальной документацией Tauri 2.
- `cargo tree -i ort --offline` не выполнился: зависимость `alsa` не скачана. Одна версия `ort` проверена по `Cargo.lock`.
- Ни одна находка не воспроизведена в работающем приложении.

## Полнота

`Checklist: 40/46 complete`

Не выполнено:
- Граф зависимостей модулей построен поиском по тексту, без метрик связности. Нужен LSP или `cargo modules`.
- Схемы данных событий сверены только по именам. Нужно сравнить данные `emit` с типами TypeScript.
- Владельцы кода и границы команд неизвестны. Это организационный вопрос.
- Совместно меняемые файлы по истории git не искались. Нужен разбор `git log`.
- Переходы между `StageState` и `tasks::Status` прослежены не полностью.
- P2-1 не воспроизведена. Проверка: включить живой STT, начать запись, нажать «Тест» GigaAM в настройках.

Нужное решение: переносить ли восстановление после сбоя в ядро (P2-2).
