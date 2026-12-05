# Хранилище в отдельном крейте `ru-meet-storage`

Статус: принято. Первый этап выполнен 02.12.2026, второй — 03.12.2026.

Как выполнен первый этап:

- `Storage::open(db, legacy)` и `Storage::create_empty(db)` заменили `DatabaseManager::new` и создание пустой базы. Обёртки с путями стали свободными функциями в `database/manager.rs` (`open`, `open_empty`, `is_first_launch`, `import_legacy_database`): у чужого типа нельзя объявить свои методы.
- Миграции встроены один раз, в `ru_meet_storage::MIGRATOR`. Тесты приложения берут его или `testing::memory_pool()` вместо `sqlx::migrate!("./migrations")`.
- Нормализация LF в миграциях переехала из `frontend/src-tauri/build/migrations.rs` в `build.rs` крейта.
- `DEFAULT_PARAKEET_MODEL` объявлен в `repositories::setting`, потому что он пишется в строку `transcript_settings`. `config.rs` реэкспортирует его.
- Проверку файла `transcript_with_speakers.md` из теста репозитория транскриптов перенесли в тесты `audio/transcript_export.rs`. Сам репозиторий файлы и раньше не писал.
- Методы, которые открывают транзакцию снаружи (`insert_segment`, `edited_rows`, `keep_speaker_names`, `apply_stored_speaker_turns` и два метода `VoiceprintRepository`), пока стали `pub`. Их нужно спрятать на втором этапе.

Как выполнен второй этап:

- У `meetily` больше нет зависимости `sqlx`. Запрос к базе в обход хранилища теперь не скомпилируется.
- Пул и ошибку приложение получает реэкспортом `ru_meet_storage::{SqlitePool, Error}`. Это отступление от исходного плана: решили не прятать пул за `Storage`, потому что все репозитории уже принимают `&SqlitePool`, а без `sqlx` приложение всё равно не может выполнить по нему запрос. Транзакции наружу не выходят: методы, которые их принимают, теперь `pub(crate)`, а неиспользуемый `Storage::with_transaction` удалён.
- Пересказы получили `RecapRepository`. Тип источника принадлежит приложению, поэтому список источников хранится как JSON, а методы обобщены по типу элемента. `change_sources` выполняет правку под блокировкой записи (`BEGIN IMMEDIATE`) и возвращает ошибку правки внутри `Ok`, чтобы не смешивать её с ошибкой базы.
- Замена транскрипта при перераспознавании (`TranscriptsRepository::replace_transcript`) переехала в хранилище целиком, вместе с правилом, какие правленные вручную строки сохраняются.
- Остальные запросы стали методами существующих репозиториев: `MeetingsRepository::{exists, folder_path}`, `TranscriptsRepository::{timed_rows, has_source_tracks, insert_segments, import_meeting, playback_snapshot}`, `SummaryProcessesRepository::saved_failures`, `VoiceprintRepository::{meetings_to_match, speaker_labels}`.
- Тесты миграции озвучек и сохранённых ошибок саммари переехали в крейт. Тесты приложения берут базу из `testing::memory_pool()` и `testing::read_only_pool()`.

## Контекст

Работа с SQLite формально сосредоточена в `frontend/src-tauri/src/database/`: около 4 тысяч строк, модели, `DatabaseManager`, шесть репозиториев (`meeting`, `transcript`, `summary`, `setting`, `voiceprint`, `transcript_chunk`), Tauri-команды и 20 миграций. Фактически граница не соблюдается, а компилятор её никак не проверяет.

- SQL расползается по приложению. На 29.11.2026 вне `database/` 37 запросов в 10 файлах: `recaps.rs` (15), `audio/voiceprint.rs`, `audio/tts/summary_audio.rs` и `audio/retranscription.rs` (по 4), `tasks/recovery.rs` (3), `audio/diarization.rs` и `api/api.rs` (по 2), `tasks.rs`, `audio/recording_commands.rs`, `audio/import.rs` (по 1). `sqlx::` встречается в 16 файлах за пределами модуля. Новый модуль `recaps.rs` сразу пошёл в обход репозиториев: в нём даже транзакция (`store_sources`) передаётся между функциями.
- Модуль базы зависит от верхних слоёв приложения:
  - `repositories/meeting.rs` и `repositories/transcript.rs` берут DTO из `crate::api` (`MeetingDetails`, `MeetingTranscript`, `TranscriptSegment`, `TranscriptSearchResult`);
  - `repositories/transcript.rs` берёт `SpeakerTurn` из `audio::diarization` и `WordTiming` из `audio::word_timing`;
  - `repositories/setting.rs` берёт `summary::CustomOpenAIConfig`;
  - репозиторий транскриптов вызывает `audio::transcript_export::export_diarized_transcripts`, то есть сам пишет файлы;
  - `manager.rs` принимает `tauri::AppHandle` и сам определяет путь через `portable::app_data_dir`.
- Инварианты базы держатся только на дисциплине: неизменяемые миграции с LF, починка контрольных сумм после смены перевода строк (`repair_line_ending_checksums`), хранение `diarization_turns` отдельно от постраничных сегментов. Любой модуль может писать в любую таблицу.
- Тестам на SQLite в памяти (17 в `database/`, 9 в `audio/voiceprint.rs`, 8 в `background_worker.rs`) нужен тестовый бинарник всего `meetily`, а он собирается и линкуется вместе с Tauri, `ort`, whisper и polyvoice. Цикл «поправил запрос, запустил тест» поэтому стоит минуты.

Главная цель решения — архитектурная: не дать хранилищу расползтись по приложению по мере роста функций. Скорость сборки здесь второстепенна (см. «Последствия»).

## Решение

Хранилище выносится в участника workspace `crates/ru-meet-storage`. На втором этапе у `meetily` убирается зависимость `sqlx`, и с этого момента запрос к базе в обход хранилища не скомпилируется.

### Устройство крейта

```
crates/ru-meet-storage/
  Cargo.toml      sqlx (runtime-tokio, sqlite, chrono), chrono, serde, serde_json,
                  uuid, sha2, log; без tauri, ort, сети и путей ОС
  migrations/     перенесены из frontend/src-tauri/migrations
  src/
    lib.rs        Storage (бывший DatabaseManager): open(db: &Path, legacy: Option<&Path>),
                  pool(), with_transaction(), cleanup()
    migrate.rs    sqlx::migrate!, repair_line_ending_checksums и их тесты
    models.rs     строки таблиц (FromRow)
    types.rs      данные, которые читает и пишет хранилище: SpeakerTurn, WordTiming,
                  TranscriptSegment, MeetingDetails, CustomOpenAIConfig и т. п.
    repo/         meeting, transcript, summary, setting, voiceprint, transcript_chunk,
                  recap и другие по мере переноса запросов
    testing.rs    memory_pool() за feature "testing": пул в памяти с применёнными миграциями
```

### Правила крейта

- Крейт не знает о Tauri, путях ОС, файлах записи, сети и моделях. Путь к базе он получает аргументом. Корень данных по-прежнему определяет только `frontend/src-tauri/src/portable.rs`.
- Типы, которые хранилище читает и пишет, определяются в крейте. Приложение реэкспортирует их со старых путей (`pub use ru_meet_storage::types::SpeakerTurn` в `audio::diarization` и т. д.), как это сделано для `ru-meet-audio` в ADR 0009, поэтому места вызова почти не меняются.
- Репозиторий только читает и пишет базу. Побочные действия (экспорт транскрипта в файл, события Tauri, запуск задач) выполняет вызывающий код в приложении.
- Транзакции открываются и закрываются внутри метода репозитория. `sqlx::Transaction` и `SqlitePool` наружу не передаются: приложение хранит `Storage`.
- Миграции остаются неизменяемыми входами с точными байтами и LF. Правило в `.gitattributes` переезжает на путь `crates/ru-meet-storage/migrations/*.sql`. sqlx хранит хеш содержимого, а не путь, поэтому перенос папки для уже применённых баз ничего не меняет.

### Что остаётся в `meetily`

- `database/mod.rs` реэкспортирует `ru_meet_storage::{models, repositories}`, поэтому импорты `crate::database::...` продолжают работать.
- Обёртки `new_from_app_handle`, `new_empty_from_app_handle`, `is_first_launch` и `import_legacy_database`: они получают пути через `portable.rs` и передают их в `Storage`.
- `database/commands.rs` и `database/setup.rs`, то есть Tauri-команды и запуск базы при старте.
- Состояние `AppState` хранит `Storage` вместо `DatabaseManager`.

### Этапы

1. **Механический вынос, поведение не меняется.**
   - Перенести вниз типы, от которых зависят репозитории.
   - Отвязать `manager.rs` от `AppHandle`.
   - Убрать из репозитория транскриптов вызов экспорта в файл.
   - Перенести модели, репозитории, миграции и их тесты в крейт.
   - Добавить реэкспорт в `meetily`.
   - Обновить `.gitattributes` и `AGENTS.md`.
   - Проверка: `cargo test --workspace` и запуск приложения на существующей базе. Миграции не должны примениться повторно, контрольные суммы должны совпасть, импорт старой базы должен работать.
2. **Перенос запросов из приложения.** Файлы переводятся по одному, каждый отдельным коммитом. Первым идёт `RecapRepository` из `recaps.rs` (вместе с `store_sources` и `change_sources`), затем `summary_audio.rs`, `retranscription.rs`, `tasks/recovery.rs`, `diarization.rs`, `voiceprint.rs`, `api/api.rs` и остальные. Тесты `voiceprint.rs` и `background_worker.rs` переходят на `ru_meet_storage::testing::memory_pool()`. В конце `sqlx` удаляется из `[dependencies]` у `meetily`. После этого граница поддерживается компилятором, а не договорённостью.

## Последствия

- Новый запрос к базе пишется методом репозитория в `ru-meet-storage`, а не через `sqlx` в модуле функции. Для новой функции с собственными таблицами (как пересказы) в крейте создаётся свой репозиторий.
- Тесты хранилища запускаются как `cargo test -p ru-meet-storage`: собираются только sqlx, serde и chrono, без Tauri, `ort` и whisper. Ожидается, что цикл «правка запроса → тест» сократится с минут до секунд. Это оценка, замер нужно сделать после первого этапа.
- Пересборка `tauri dev` почти не ускорится. Если правка не затрагивает хранилище, крейт не пересобирается, но это лишь около 6% строк `meetily` и derive `FromRow`. Используются запросы, которые разбираются во время выполнения, без `query!`, так что тяжёлых proc-macro от sqlx нет. Правка в хранилище пересобирает и крейт, и `meetily`.
- Схема, миграции и их инварианты в одном месте: проверка контрольных сумм, порядок миграций и тесты схемы живут рядом с SQL.
- Становится возможной отдельная утилита для осмотра и починки базы или экспорта без Tauri. Сейчас такой задачи нет.
- Спущенные вниз типы (`SpeakerTurn`, `WordTiming`, DTO транскрипта) меняются в крейте хранилища. Если тип нужен только приложению и не хранится в базе, его в крейт не переносят.
- Крейт собирается в dev с `opt-level = 0`, как и `meetily`: горячих циклов в нём нет, а зависимость `sqlx` оптимизируется правилом `[profile.dev.package."*"]`.

## Риски

- Путь к базе и импорт старой базы. Логика `new_from_app_handle` с повторной попыткой и `import_legacy_database` должна переехать без изменений. После первого этапа их проверяют на реальной базе, а не только в памяти.
- Контрольные суммы миграций. Байты файлов при переносе не должны измениться: проверять через `git diff --stat -M` (100% similarity) и запуском на базе, где миграции уже применены.
- Транзакции, которые сейчас передаются между функциями (`recaps.rs`), придётся спрятать внутрь методов репозитория. Это меняет форму кода, поэтому переносится отдельно и с тестом.

## Отклонённые варианты

- **Оставить модуль `database/` и договориться не писать SQL снаружи.** Договорённость уже нарушена: 37 запросов в 10 файлах, а `recaps.rs` написан в обход репозиториев с самого начала. Модуль внутри одного крейта не позволяет запретить импорт `sqlx`.
- **Запретить `sqlx` вне модуля через clippy (`disallowed_types`, `disallowed_methods`).** Это ловит часть случаев, но не убирает зависимость хранилища от `api`, `audio` и `tauri` и не ускоряет тесты.
- **Разбить весь `meetily` на много крейтов (хранилище, сводки, команды Tauri).** Отклонено в ADR 0009 как перестройка всего приложения. Хранилище — единственная часть с ясной границей и малым числом внешних зависимостей, поэтому начинать стоит с него. Следующие крейты выделяют отдельными решениями.
- **Включить проверку запросов на этапе компиляции (`sqlx::query!`).** Для этого при сборке нужна база или офлайн-кэш `.sqlx`, а proc-macro утяжелят компиляцию. Это можно рассмотреть позже внутри `ru-meet-storage`, где цена ограничена одним крейтом.
