# Архитектура Ru-Meet: текущее состояние

Документ описывает то, что реализовано в коде на зафиксированном снимке. Целевую архитектуру и оценки он не содержит; решения и их обоснования — в `docs/adr/`.

## Снимок

| Поле | Значение |
|---|---|
| Remote | `origin` → `https://github.com/enrey/ru-meet.git` |
| Ветка | `main` |
| HEAD | `8547c92c818267e1182e76b5da13aa5600e0e698` («Убрать запуск встроенной LLM из основного процесса») |
| Рабочее дерево | `frontend/src-tauri/Cargo.toml` помечен изменённым, но `git diff` содержательных правок не показывает (только окончания строк). Неотслеживаемые `astra.md`, `not_astra.md` — рабочие заметки, в архитектуру не входят. |
| Дата наблюдения | 2026-11-23 |
| Частичное обновление | 2026-12-05: миграции и таблицы, озвучка (Higgs), пересказы, раздел 10. Остальное соответствует снимку выше. |
| Граница доказательств | Прочитаны манифесты, `tauri.conf.json`, `lib.rs`, `main.rs`, заголовки и связующий код модулей `audio`, `automation`, `tasks`, `background_*`, `processing`, `summary`, `database`, `paths`, список миграций, структура `frontend/src`, workflow `release.yml`. Тела алгоритмов (VAD, STT, диаризация, нормализация TTS) и UI-компоненты построчно не проверялись. Приложение для этого документа не запускалось. |

Метки утверждений: **OBSERVED** — видно в коде/конфигурации; **DOCUMENTED** — сказано в ADR/README, в коде не перепроверено; **INFERRED** — вывод из нескольких наблюдений; **UNKNOWN** — по репозиторию не установить.

## 1. Контекст системы

Ru-Meet — локальное настольное приложение для записи встреч, распознавания речи (русский в приоритете), диаризации, саммари и озвучивания саммари. Это форк Meetily (`docs/upstream/meetily.md`). Сервера у приложения нет: вся обработка идёт в процессах на машине пользователя. OBSERVED (`agents.md`, `lib.rs`).

```mermaid
graph LR
    User([Пользователь])
    CallApp([Приложение звонка:<br/>Teams, Zoom, браузер])
    subgraph Desktop["Машина пользователя"]
        App["ru_meet<br/>(Tauri: WebView + Rust-ядро)"]
        Worker["ru_meet --background-worker<br/>(тот же exe, headless)"]
        Llama["llama-helper<br/>(sidecar, llama.cpp)"]
        TtsRt["llama-tts<br/>(скачиваемый runtime)"]
        FF["ffmpeg<br/>(sidecar)"]
        FS[("Каталог данных:<br/>SQLite, модели, store-файлы")]
        Rec[("Папка записей:<br/>audio.mp4 по встречам")]
    end
    Cloud([Облачные LLM: OpenAI, Claude,<br/>Groq, OpenRouter, custom OpenAI])
    Ollama([Ollama, localhost:11434])
    GH([GitHub Releases:<br/>обновления, модели])

    User --> App
    CallApp -. "держит микрофон" .-> App
    App --> Worker
    Worker --> Llama
    Worker --> TtsRt
    App --> FF
    App --> FS
    App --> Rec
    Worker --> Rec
    App --> Cloud
    App --> Ollama
    App --> GH
```

- Внешние LLM — опциональные провайдеры саммари. OBSERVED: `LLMProvider` в `summary/llm_client.rs:219` (`OpenAI`, `Claude`, `Groq`, `Ollama`, `OpenRouter`, `BuiltInAI`, `CustomOpenAI`).
- Обновления приходят с `https://github.com/enrey/ru-meet/releases/latest/download/latest.json`, подпись minisign. OBSERVED: `tauri.conf.json` → `plugins.updater`.
- Откуда скачиваются модели STT/диаризации/TTS — UNKNOWN в рамках этого обзора (код загрузки не трассировался).

## 2. Технологии и единицы сборки

| Единица | Что это | Доказательство |
|---|---|---|
| `frontend/` | Next.js (статический экспорт `output: 'export'`), React, BlockNote, Radix/shadcn. Dev-сервер на порту 3118. | `frontend/next.config.js`, `frontend/package.json` |
| `frontend/src-tauri` (крейт `ru-meet`, lib `app_lib`) | Rust-ядро Tauri 2: захват звука, STT, VAD, диаризация, БД, саммари, TTS, автоматизация. | `frontend/src-tauri/Cargo.toml` |
| `llama-helper` | Отдельный бинарник на `llama-cpp-2` для встроенной LLM; поставляется как `externalBin`. | `llama-helper/Cargo.toml`, `tauri.conf.json` → `bundle.externalBin` |
| `crates/ndarray-linalg-nalgebra` | Pure-Rust замена `ndarray-linalg` для `speakrs` через `[patch.crates-io]`. | корневой `Cargo.toml` |
| ffmpeg | Sidecar-бинарник для кодирования и ремукса записи. | `bundle.externalBin`, `audio/ffmpeg.rs` |
| ONNX Runtime | Общий для Parakeet, GigaAM, Silero VAD, speakrs; на Windows грузится динамически из ресурсов (DirectML), на macOS — CoreML EP. | `Cargo.toml` (`ort` по таргетам), `lib.rs` `setup`, `tauri.windows.conf.json` |

Ключевые зависимости: `ort 2.0.0-rc.13`, `whisper-rs 0.13`, `parakeet-rs =0.3.6` (Sortformer), `polyvoice 1.0`, `speakrs 0.5` (форк `enrey/speakrs`), `sqlx 0.8` (SQLite), `cpal` (патч), `cidre` (macOS Core Audio), `windows 0.54` (WASAPI, Job Objects). OBSERVED.

Сборка и выпуск: `pnpm run tauri:build`; `release.yml` собирает матрицу `aarch64-apple-darwin` и `x86_64-pc-windows-msvc` и создаёт черновик релиза. OBSERVED (`.github/workflows/release.yml:98-105`). `tauri.conf.json` также перечисляет `deb`/`appimage`, но в матрице релиза Linux нет (см. «Расхождения»).

## 3. Процессы во время работы

```mermaid
graph TB
    subgraph Main["Основной процесс ru_meet"]
        UI["WebView: Next.js UI"]
        Core["Rust-ядро: команды Tauri, события"]
        Live["Живая запись:<br/>захват → конвейер → STT"]
        Queue["Очередь задач tasks.rs<br/>+ Scheduler background_work.rs"]
        DB[("SQLite<br/>meeting_minutes.sqlite")]
    end
    subgraph W["Фоновый процесс (по одному)"]
        WK["background_worker.rs:<br/>Transcribe / Speakers /<br/>Voiceprints / Summary / PackSpeech"]
    end
    UI -- "invoke (≈236 команд)" --> Core
    Core -- "emit события" --> UI
    Core --> Live
    Core --> Queue
    Queue -- "stdin: Envelope JSON<br/>stdout: RU_MEET_WORKER ..." --> WK
    WK -- "результат" --> Queue
    Queue --> DB
    Live --> DB
```

- **Основной процесс.** `main.rs` сначала вызывает `run_background_worker()`; без флага `--background-worker` управление уходит в `app_lib::run()`. OBSERVED (`main.rs`, `background_worker.rs:345`).
- **Headless worker.** Тот же исполняемый файл с флагом `--background-worker` (`background_worker.rs:24`, `:241`). Получает `Envelope` с запросом и путями моделей, отдаёт прогресс и результат строками с префиксом `RU_MEET_WORKER `. Сохраняет в БД только основной процесс. OBSERVED (типы `Request`/`Output`); DOCUMENTED (ADR 0006 §2).
- **Дерево процессов worker** убивается целиком: Job Object на Windows, process group на Unix. Процесс стартует скрытым и с пониженным приоритетом. OBSERVED (`background_process.rs`).
- **llama-helper** запускается внутри worker для встроенной LLM (`background_worker.rs:737`). С HEAD `8547c92` ветка запуска встроенной LLM из основного процесса удалена. OBSERVED. `summary_engine/sidecar.rs` и `force_shutdown_sidecar()` при `RunEvent::Exit` в основном процессе остались; используются ли они ещё основным процессом — UNKNOWN (не трассировалось).
- **llama-tts** — внешний бинарник llama.cpp для Qwen3-TTS, скачивается в `<app data>/tts-runtime/`. Выбран вместо llama-helper из-за падения Vulkan-бэкенда в вендорной версии. OBSERVED (`audio/tts/mod.rs`, `audio/tts/qwen.rs`).

## 4. Компоненты Rust-ядра

Корень: `frontend/src-tauri/src/`. Модули, объявленные в дереве `mod`, — OBSERVED по `lib.rs:32-63` и `audio/mod.rs`.

| Компонент | Ответственность | Ключевые места |
|---|---|---|
| Композиция приложения | Плагины Tauri, managed state, `setup`, регистрация команд, закрытие окна в трей, очистка БД при выходе. | `lib.rs` `run()` (с `:366`) |
| Хранилище путей | Каталог данных (Tauri `app_data_dir` под идентификатором `io.github.enrey.rumeet`, перенос из `com.meetily.ai` в `identifier_migration.rs` (ADR 0026), в dev можно переопределить `RU_MEET_DEV_DATA_DIR`), store-файлы, модели (в том числе `models/diarization`) и шаблоны в одной папке данных; старые папки `Meetily`/`Ru-Meet` вливаются в неё при запуске; legacy-папка записей `meetily-recordings`. | `paths.rs` |
| Сессия записи | Единственный владелец жизненного цикла записи: фазы `Idle/Starting/Recording/Paused/Stopping`, поколения, финализация. | `audio/recording_session.rs` (ADR 0001) |
| Захват и конвейер | Устройства, микрофон/системный звук (WASAPI, Core Audio), микширование, путь записи и VAD-путь транскрипции. | `audio/capture/`, `audio/pipeline.rs`, `audio/recording_manager.rs` |
| Сохранение записи | Чекпоинты, склейка ffmpeg, трёхпоточный `audio.mp4` (mix, microphone, system). | `audio/incremental_saver.rs`, `audio/recording_saver.rs`, `audio/encode.rs` (ADR 0005) |
| Транскрипция | Выбор провайдера и жизненный цикл движка (`ProviderId`: Whisper, Parakeet, GigaAm); живой worker STT. | `audio/transcription/`, `gigaam_engine.rs`, `gigaam_onnx.rs`, `parakeet_engine/`, `whisper_engine/` (ADR 0002) |
| VAD | Silero VAD, закреплённая модель с проверкой хэша/размера. | `audio/vad.rs`, `build/silero_vad.rs` |
| Пакетная транскрипция | Транскрипция сохранённого аудио, уточнение смешанных слов по дорожкам. | `audio/saved_transcription.rs`, `audio/retranscription.rs`, `audio/import.rs` (ADR 0008) |
| Диаризация | `DiarizationEngine`: polyvoice (`pyannote-wespeaker`, по умолчанию), speakrs, Sortformer v2. | `audio/diarization.rs` |
| Библиотека голосов | Отпечатки голосов, сопоставление спикеров встреч с людьми. | `audio/voiceprint.rs`, `crates/ru-meet-storage/src/repositories/voiceprint.rs` |
| Очередь задач | FIFO атомарных заданий (`tts`, `diarization`, `summary`, `import`, `retranscription`, `voice-match`), отложенные повторы из `failed-tasks.json`. | `tasks.rs`, `tasks/recovery.rs` (ADR 0006 §4, ADR 0032) |
| Приоритет записи | `Scheduler`: запись резервирует машину и прерывает фоновую работу без ожидания. | `background_work.rs`, `background_process.rs`, `background_worker.rs` |
| Цепочка обработки | После записи последовательно: спикеры → саммари → озвучивание, по настройкам. | `processing.rs` |
| Саммари | Шаблоны, разбиение по секциям, провайдеры LLM, встроенная модель и менеджер её файлов. | `summary/`, `summary/summary_engine/`, `templates/` |
| TTS | Подготовка текста (нормализация, ударения) и синтез: Qwen3-TTS через `llama-tts`, Higgs Audio через `audiocpp_server`; кэш озвучки в папке встречи. | `audio/tts/` (ADR 0010, 0012, 0013) |
| Пересказы | Проекты пересказов лекций: источники, текст пересказа, озвучки, экспорт документов. | `recaps.rs`, `recap_documents.rs`, `recap_markup.rs`, `audio/tts/summary_audio.rs` (ADR 0014) |
| Пересказы на телефон | Вход в Яндекс, отправка озвучек в папку приложения на Диске, список для телефона. | `phone/` (ADR 0041) |
| Автоматизация | Автозапись по приложению звонка, держащему микрофон; остановка по тишине. | `automation/` (ADR 0004) |
| База данных | Пул SQLite, миграции `sqlx::migrate!`, восстановление WAL, репозитории. | `crates/ru-meet-storage`, `database/` |
| Прочее | Трей, уведомления, онбординг, i18n, журнал приложения, release notes. | `tray.rs`, `notifications/`, `onboarding.rs`, `i18n.rs`, `logging.rs` |

Направление зависимостей (INFERRED по импортам): команды Tauri → сервисы (`recording_session`, `tasks`, `processing`, `summary::service`) → движки и репозитории. Движки не обращаются к UI напрямую; прогресс уходит событиями через `AppHandle`.

## 5. Фронтенд

Корень: `frontend/src/`. OBSERVED по структуре каталогов.

- **Маршруты** (`app/`): главная/запись (`page.tsx`), `meetings`, `meeting-details`, `notes`, `settings`, `tasks`, `voices`.
- **Состояние** (`contexts/`): `RecordingStateContext`, `TranscriptContext`, `TasksContext`, `MeetingPlaybackContext`, `MeetingSpeakersContext`, `ConfigContext` и др.
- **Доступ к ядру**: `invoke(...)` из ~53 файлов, обёртки в `services/` (`recordingService`, `transcriptService`, `voiceprintService`, `configService`, `updateService`).
- **События ядра**, на которые подписан UI: `recording-*`, `transcript-update`, `transcription-*`, `diarization-*`, `summary-*`, `summary-audio-*`, `meeting-processing`/`meeting-processed`, `tts-download-progress`, `voice-library-updated`, `audio-levels`, `mic-*` и др.

## 6. Данные и хранилища

| Хранилище | Содержимое | Владелец |
|---|---|---|
| `<app data>/meeting_minutes.sqlite` (WAL) | Встречи, транскрипты, чанки, саммари, заметки, `diarization_turns`, профили спикеров, библиотека голосов, настройки. | `database/manager.rs` |
| `crates/ru-meet-storage/migrations/` | 21 миграция, неизменяемые; последняя `20261202000000_add_recap_voiceovers.sql`. | `sqlx::migrate!` |
| Папка записей (по умолчанию `Music/ru-meet-recordings` на Windows, `<data root>/recordings` при `RU_MEET_DEV_DATA_DIR`) | Папка на встречу: `audio.mp4` с тремя потоками AAC; кэш озвучки саммари. | `audio/recording_preferences.rs:63`, ADR 0005 |
| `<app data>/models/...` | Модели STT, диаризации (`speakrs`, `sortformer-v2`, ...), TTS (`tts/qwen/<variant>`), встроенной LLM. | `paths.rs`, движки |
| Store-файлы Tauri | `automation.json`, `tts-settings`, настройки диаризации, записи и т.д. через `paths::store_path`. | `tauri-plugin-store` |
| `<app data>/failed-tasks.json` | Незаконченные задания и ошибки заданий для отложенного повтора. | `tasks/recovery.rs:210` |
| Ресурсы бандла | `templates/`, `onnxruntime.dll` (Windows), Silero (`silero/`). | `tauri.windows.conf.json` |

Таблицы (по `CREATE TABLE` в миграциях): `meetings`, `transcripts`, `transcript_chunks`, `summary_processes`, `meeting_notes`, `diarization_turns`, `meeting_speaker_profiles`, `voice_profiles`, `voice_samples`, `settings`, `transcript_settings`, `licensing`, `openai_compatible_connection`, `meeting_recap_titles`, `recap_projects`, `recap_sources`, `recap_texts`, `recap_voiceovers`. OBSERVED.

`diarization_turns` пишется функцией `replace_speaker_turns` (`crates/ru-meet-storage/src/repositories/transcript.rs`) и читается таймлайном встречи независимо от пагинации транскрипта. OBSERVED/DOCUMENTED (`agents.md`).

## 7. Критические потоки

### 7.1 Запуск приложения

1. `main.rs`: настройка `RUST_LOG`, логирование, проверка режима worker.
2. `run()`: single-instance, плагины, managed state.
3. `setup`: на Windows ONNX Runtime инициализируется в отдельном потоке `onnx-runtime-init`; команды, которым он нужен, ждут его до 20 с через `ensure_onnx_runtime_available()`. OBSERVED (`lib.rs`).
4. Асинхронно: доступ WebView к папке записей, трей, уведомления, инициализация Whisper/Parakeet/GigaAM, настройки диаризации, предзагрузка TTS, менеджер встроенной LLM.
5. Синхронно: инициализация БД. Ошибка не роняет процесс, а пишется в `DatabaseStartupStatus` для UI-восстановления.
6. `tasks::initialize`, `recording_sources::initialize`, `automation::initialize`, каталог шаблонов.

### 7.2 Запись встречи

```mermaid
sequenceDiagram
    participant UI as UI / автоматизация
    participant RS as RecordingSession
    participant BW as Scheduler (background_work)
    participant P as AudioPipeline
    participant S as Сохранение (ffmpeg)
    participant T as Живой STT worker
    participant DB as SQLite

    UI->>RS: start / start_automatic
    RS->>BW: reserve_recording (прерывает фоновую задачу)
    RS->>P: захват microphone + system
    P->>S: RecordingFrame (mix, mic, sys) до VAD
    P->>T: VAD-сегменты (если живой STT включён)
    T-->>UI: transcript-update
    UI->>RS: stop
    RS->>P: stop_streams_and_force_flush
    RS->>T: дождаться, выгрузить движок
    RS->>RS: discard_reason (короткая/без речи автозапись)
    RS->>S: save_recording_only → audio.mp4
    RS->>DB: save_transcript → meeting_id
    alt живой STT и нет пост-транскрипции
        RS->>RS: start_recording_diarization, processing::start
    else иначе
        RS->>RS: retranscription::start_with_followup (в очередь)
    end
    RS-->>UI: recording-stopped
```

- Путь записи и VAD-путь транскрипции разделены: кадры для записи отправляются до VAD (`pipeline.rs:944`), сегменты для STT — после (`pipeline.rs:997`, `:1068`). OBSERVED.
- Живой VAD-порог тишины — 500 мс; пакетные пути — 2000 мс (`VAD_REDEMPTION_TIME_MS` в `background_worker.rs:22`). OBSERVED (`pipeline.rs` комментарий, `background_worker.rs`).
- Финализация выполняется в `RecordingSession::finalize_stop` (`recording_session.rs:277`). Прогресс уходит событием `recording-shutdown-progress`. OBSERVED.
- Ветка пост-транскрипции включается, только если провайдер `gigaam`, аудио сохранено и включена настройка `post_recording_transcription`. OBSERVED.

### 7.3 Обработка после записи

```mermaid
graph LR
    A[audio.mp4] --> B["Transcribe (worker):<br/>Silero 2 с → GigaAM по миксу"]
    B --> C["Уточнение смешанных слов<br/>по дорожкам mic/system"]
    C --> D[(transcripts)]
    D --> E["Speakers (worker):<br/>DiarizationEngine"]
    E --> F[(diarization_turns)]
    F --> G[VoiceMatch]
    F --> H["Summary:<br/>облачная LLM или BuiltInAI в worker"]
    H --> I[(summary_processes)]
    I --> J["Speech: Qwen3-TTS<br/>PackSpeech в worker"]
```

- Каждый шаг — задание `tasks::Action` в общей FIFO-очереди; одновременно выполняется одно. OBSERVED (`tasks.rs`); DOCUMENTED (ADR 0006 §2).
- Тяжёлые вычисления идут в worker, результат сохраняет основной процесс. OBSERVED (`Request`/`Output`).
- При старте записи активный worker убивается; прерванная попытка повторяется после записи. DOCUMENTED (ADR 0006 §2); механизм отмены OBSERVED (`background_work.rs`).
- Ошибка задания сохраняется в `failed-tasks.json`; автоповтор не раньше чем через 10 минут после запуска, не более трёх попыток между запусками. DOCUMENTED (ADR 0006 §4).
- Саммари без установленной встроенной модели пропускается до создания задания. DOCUMENTED (ADR 0006 §5).
- Транскрипт строится по миксу; дорожки используются только для уточнения слов со смешанной кириллицей/латиницей. DOCUMENTED (ADR 0008); вызов `has_mixed_word` в worker OBSERVED.

### 7.4 Автозапись

`automation::initialize` читает `automation.json`, запускает `monitor` и `manual_silence`. Сигнал начала — приложение звонка из белого списка держит микрофон (WASAPI-сессии на Windows, Core Audio process objects на macOS 14.4+). Остановка: микрофон отпущен и 30 с без речи, 10 минут без речи, или 5 часов. OBSERVED (`automation/mod.rs:123`, файлы `windows.rs`, `macos.rs`, `call_apps.rs`); пороги DOCUMENTED (ADR 0004). На Windows автозапись открывает микрофон и выход, через которые идёт звонок, и следует за ними; ручной записи на других устройствах предлагается переключиться (`call_devices.rs`, ADR 0025).

### 7.5 Импорт и повторная транскрипция

`audio::import` и `audio::retranscription` регистрируют задания `Import`/`Retranscription` и используют тот же worker `Transcribe`. Файл с одним аудиопотоком обрабатывается как микс. OBSERVED (`retranscription.rs:117`); fallback DOCUMENTED (ADR 0005).

## 8. Развёртывание

- Установщики: NSIS/MSI (Windows), DMG/app (macOS). Linux-таргеты объявлены в `bundle.targets`, но в `release.yml` не собираются. OBSERVED.
- Версия задаётся `pnpm version:set` в четырёх местах. DOCUMENTED (`agents.md`).
- Фактическая топология у пользователей (доля Windows/macOS, GPU) — UNKNOWN.

## 9. Наблюдаемость и отказоустойчивость

- Журнал приложения пишется в файл и просматривается в «О программе»; stderr worker перенаправляется в журнал основного процесса. OBSERVED (`logging.rs`, `background_process.rs`, коммит `40509d6`).
- Горячие пути логируются через `perf_debug!`/`perf_trace!`, которые в release-сборке пусты. OBSERVED (`lib.rs:1-27`).
- Восстановление БД при повреждённом WAL: удаление `-wal`/`-shm` и повторное открытие. OBSERVED (`database/manager.rs`).
- Зависание `CreateEnv` ONNX Runtime на Windows превращается в понятную ошибку через таймаут 20 с. OBSERVED.
- Восстановление записи после сбоя по чекпоинтам. OBSERVED (команды `audio::incremental_saver::*`, контекст `TranscriptRecoveryContext`); полный путь не трассировался.

## 10. Расхождения с документацией

Без оценки серьёзности.

1. Устаревший `docs/architecture.md` из Meetily (UI, Whisper/Parakeet, Summary через Ollama) удалён 2026-12-05; ссылки ведут на этот документ.
2. ADR 0003 выбирал `vosk-tts`; он помечен заменённым ADR 0010 и 0012. В коде TTS — Qwen3-TTS через `llama-tts` и Higgs Audio через audio.cpp: на Windows — наш форк с озвучкой пакетами (ADR 0044), на macOS — официальный релиз.
3. ADR 0003 описывает модули `summary::speech` и `TtsEngine`. В коде их нет; подготовка текста находится в `audio/tts/text.rs`.
4. ADR 0005 предлагал раздельную транскрипцию; ADR 0008 её отменил. Код следует ADR 0008.
5. В `src` лежат файлы, не входящие в дерево модулей: `lib_old_complex.rs`, `audio/core-old.rs`, `audio/recording_saver_old.rs`, `audio/recording_commands.rs.backup`, каталог `audio_v2/`. Они не компилируются.
6. `bundle.targets` включает `deb`/`appimage`, а `agents.md` и матрица `release.yml` нацелены только на Windows и macOS.
7. Нумерация ADR пропускает 0007.

## 11. Что может устареть

- Регистрация команд в `lib.rs` (`generate_handler!`) и список событий UI меняются часто.
- Переход TTS на собственные биндинги llama.cpp вместо `llama-tts` изменит раздел 3.
- Удаление `summary_engine/sidecar.rs` из основного процесса изменит раздел 3 и очистку при выходе.
- Новые миграции меняют раздел 6.

## Индекс доказательств

| Тема | Источник |
|---|---|
| Точки входа | `frontend/src-tauri/src/main.rs`, `lib.rs` `run()` |
| Worker | `background_worker.rs`, `background_process.rs`, `background_work.rs` |
| Очередь | `tasks.rs`, `tasks/recovery.rs`, `processing.rs` |
| Запись | `audio/recording_session.rs`, `audio/pipeline.rs`, `audio/recording_commands.rs` |
| STT | `audio/transcription/engine.rs`, `gigaam_engine.rs`, `audio/saved_transcription.rs` |
| Диаризация | `audio/diarization.rs`, `crates/ru-meet-storage/src/repositories/transcript.rs` |
| Саммари | `summary/llm_client.rs`, `summary/service.rs`, `summary/summary_engine/` |
| TTS | `audio/tts/` |
| Автозапись | `automation/` |
| БД | `crates/ru-meet-storage/src/lib.rs`, `database/manager.rs`, `crates/ru-meet-storage/migrations/` |
| Пути | `paths.rs`, `audio/recording_preferences.rs` |
| Конфигурация | `tauri.conf.json`, `tauri.windows.conf.json`, корневой и крейтовый `Cargo.toml` |
| CI | `.github/workflows/release.yml`, `build.yml` |
| Решения | `docs/adr/0001`–`0008` |
