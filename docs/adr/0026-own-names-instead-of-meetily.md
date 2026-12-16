# Собственные имена вместо Meetily: идентификатор `io.github.enrey.rumeet` и крейт `ru-meet`

Статус: принято, 16.12.2026.

## Контекст

Ru-Meet унаследовал от Meetily идентификатор Tauri, имя Cargo-пакета и десятки внутренних имён. Самое дорогое из них — идентификатор `com.meetily.ai`. Он записан в `frontend/src-tauri/tauri.conf.json` и в `OWN_BUNDLE_ID` (`frontend/src-tauri/src/automation/macos.rs`), а `agents.md` запрещает его менять. Идентификатор принадлежит чужому домену и продукту. Под ним Ru-Meet виден в macOS (bundle id, разрешения TCC, Keychain, WebKit) и в путях Windows.

От идентификатора зависят:

| Что | Windows | macOS |
|---|---|---|
| `app_data_dir`: база `meeting_minutes.sqlite`, сторы `*.json`, `models/` (Whisper, Parakeet, GigaAM, Silero VAD, TTS, встроенная LLM), `worker-jobs/`, пересказы и озвучки, логи `logging.rs` | `%APPDATA%\com.meetily.ai` | `~/Library/Application Support/com.meetily.ai` |
| `app_local_data_dir`: данные WebView2 `EBWebView` (localStorage, IndexedDB с черновиками транскриптов, ADR 0024) | `%LOCALAPPDATA%\com.meetily.ai` | — |
| Данные WKWebView | — | `~/Library/WebKit/com.meetily.ai` |
| Логи `tauri-plugin-log` (`app_log_dir`) | `%LOCALAPPDATA%\com.meetily.ai\logs` | `~/Library/Logs/com.meetily.ai` |
| Разрешения на микрофон, запись экрана и системного звука | — | TCC, по bundle id |

От идентификатора не зависели «папки продукта» `product_dir`: `Meetily`, если она есть, иначе `Ru-Meet` в `data_local_dir` или `data_dir`. В них, отдельно от папки данных, лежали модели диаризации (`%LOCALAPPDATA%\Meetily\models\diarization`), пользовательские шаблоны саммари и запасные пути моделей Whisper, Parakeet, VAD и встроенной LLM. Это вторая папка данных, которую `agents.md` запрещает.

От идентификатора не зависят: папка записей (`ru-meet-recordings`/`meetily-recordings` в «Музыке», «Фильмах» или «Документах»), автозапуск (имя приложения), канал обновлений (`github.com/enrey/ru-meet`) и ключ подписи обновлений.

## Решение

### Идентификатор

Новый идентификатор — `io.github.enrey.rumeet`:

- обратная запись домена, которым проект владеет: репозиторий `github.com/enrey/ru-meet`. Это обычная схема для проектов без своего домена;
- `rumeet` пишется слитно, потому что подчёркивание запрещено в bundle id macOS, а дефис недопустим в именах пакетов Java/Android;
- окончание `.app` не используется: Tauri предупреждает о нём на macOS.

`productName`/`mainBinaryName = "ru_meet"` не меняются. Внутренние имена переименовываются в том же релизе, см. «Внутренние имена».

### Разовый перенос данных при первом запуске

Перенос выполняет `frontend/src-tauri/src/identifier_migration.rs`. Он вызывается в `run()` (`lib.rs`) до `tauri::Builder`: Tauri создаёт окна из `tauri.conf.json` раньше `setup()`, а вебвью сразу открывает свои данные. Логирование к этому моменту не подключено, поэтому отчёт о переносе пишется в лог в начале `setup()`. Пути считаются так же, как у Tauri: `dirs::data_dir()` и `dirs::data_local_dir()` плюс идентификатор.

1. **Когда переносить.** Если старая папка данных `com.meetily.ai` существует. С `RU_MEET_DEV_DATA_DIR` перенос не выполняется.
2. **Если новая папка уже есть.** Пустая удаляется. Если в ней есть база `meeting_minutes.sqlite`, данные есть в обеих папках: ничего не трогается, в лог пишется предупреждение, используется новая папка, а старую пользователь разбирает сам. Если она не пуста, но базы нет, она откладывается в `io.github.enrey.rumeet.before-migration`.
3. **Как переносить.** Старая папка переименовывается в новую (`std::fs::rename`, до трёх попыток через 0,5 с на случай антивируса или индексатора). Обе лежат в одном профиле на одном томе, поэтому это мгновенно и не требует места под копию многогигабайтных моделей. Если переименовать не удалось, папка копируется во временную `io.github.enrey.rumeet.partial` с проверкой размера каждого файла, затем `.partial` переименовывается в итоговое имя, и старая папка удаляется. Незавершённая `.partial` от прерванного запуска удаляется, копирование начинается заново.
4. **Если перенос не удался.** `paths::data_root()` в этом запуске возвращает старую папку, как с `RU_MEET_DEV_DATA_DIR`: на неё смотрят база, сторы и модели. Пользователь видит диалог с путями и причиной. При следующем запуске перенос повторяется. Приложение не стартует на пустой новой папке, пока старая с данными на месте, поэтому модели не скачиваются повторно, а встречи не пропадают.
5. **Абсолютные пути.** После переноса в новой папке появляется `identifier-migration.json` со старым и новым путём.
   - Сразу же, до открытия сторов, переписываются строки в сторах `*.json` корня данных. Это обход разобранного JSON, а не текстовая замена, поэтому экранирование `\` в путях Windows не мешает. В маркере отмечается, что сторы готовы.
   - При открытии базы (`database::manager::open`) `DataRootRepository::relocate` из `crates/ru-meet-storage` в одной транзакции переписывает `meetings.folder_path` и `mediaPath` в `recap_sources.sources_json` (вставленные медиафайлы лежат в `recap-media/` папки данных). После этого маркер удаляется.
   - Путь меняется, только если начинается со старой папки и дальше идёт разделитель или конец строки.
6. **Данные вебвью.** Только после переноса основной папки (или если он уже был сделан раньше) тем же способом переносятся `%LOCALAPPDATA%\com.meetily.ai` на Windows (`EBWebView` с localStorage и IndexedDB черновиков, ADR 0024) и `~/Library/WebKit/com.meetily.ai` на macOS. Ошибка пишется в лог и запуск не останавливает: SQLite главнее черновиков.
7. **Разовость.** Признак выполненного переноса — отсутствие старой папки. Логи `tauri-plugin-log` не переносятся.

### Одна папка данных вместо «папок продукта»

- `paths::product_dir` удалён. Модели диаризации (`diarization::models_root`) и пользовательские шаблоны лежат в папке данных: `models/diarization` и `templates`. Запасные пути движков без `AppHandle` берут ту же папку через `paths::default_data_dir()`: `data_root()` или `dirs::data_dir()` плюс `paths::IDENTIFIER`. Тест сверяет `IDENTIFIER` с `tauri.conf.json`.
- При каждом запуске `identifier_migration` проверяет `Meetily` и `Ru-Meet` в `data_local_dir` и `data_dir`. Их `models/` и `templates/` вливаются в папку данных: папка целиком переименовывается, если в папке данных такой ещё нет, иначе переносится по файлам. Уже имеющиеся файлы не заменяются, оставленные пишутся в лог. Опустевшая старая папка удаляется. Если в ней осталось что-то другое, она остаётся, и это пишется в лог. Пока старых папок нет, проверка ничего не стоит.
- Сохранённых путей к этим папкам нет: настройки диаризации хранят только движок, поэтому переписывать пути не нужно.

### macOS: разрешения

TCC привязывает разрешения к bundle id, поэтому после обновления разрешения на микрофон и захват системного звука выдаются заново. Вместе с переписыванием сторов на macOS завершённый онбординг в `onboarding-status.json` открывается заново на шаге разрешений (`completed = false`, `current_step = 4`). Модели онбординг проверяет на диске и повторно не скачивает, а кнопки «Готово» и «Сделаю позже» снова завершают его. Без этого автозапись (ADR 0004, 0021, 0025) молча писала бы тишину.

### Установщик и обновление

- Обновление приходит прежним каналом `tauri-plugin-updater` и ставится поверх старой версии: на macOS заменяется бандл, на Windows запускается NSIS-установщик.
- Производитель NSIS по умолчанию берётся из идентификатора. Чтобы новый установщик не поставил вторую копию рядом со старой и не создал вторую запись в «Приложениях», в `tauri.conf.json` явно задаётся `bundle.publisher = "meetily"` — прежнее значение, которое Tauri выводил из `com.meetily.ai`. Это проверяется вручную: установить последнюю версию с `com.meetily.ai`, обновиться до новой, убедиться, что запись в «Приложениях» одна, удаление работает и автозапуск сохранён.
- Идентификатор меняется в одном релизе вместе с переносом. Код переноса остаётся минимум на два минорных релиза, потом его можно удалить вместе с упоминанием `com.meetily.ai`.

### Внутренние имена

Ни одно из этих имён не определяет, где лежат данные пользователя, поэтому переносить данные не нужно. Исключение — IndexedDB.

- **Cargo-пакет `meetily` → `ru-meet`.** Пакет в `frontend/src-tauri/Cargo.toml` назван в пару к `ru-meet-audio` и `ru-meet-storage`. Имя библиотеки (`app_lib`) и `mainBinaryName` не меняются. Синхронно правятся:
  - `[profile.dev.package.meetily]` в корневом `Cargo.toml` → `[profile.dev.package.ru-meet]`. Иначе `opt-level = 0` из ADR 0009 перестанет действовать (Cargo только предупредит);
  - регулярка `name = "meetily"` в `frontend/scripts/set-version.mjs`, иначе `pnpm version:set` перестанет обновлять версию в `Cargo.toml`;
  - `Cargo.lock`;
  - `cargo test -p meetily` в doc-комментариях (`audio/vad.rs`, `audio/voiceprint.rs`, `audio/diarization.rs`), `RU_MEET_DEV_DATA_DIR` в `frontend/scripts/tauri-dev-onboarding.js`, упоминания крейта `meetily` в `agents.md` и `ARCHITECTURE.md`. Принятые ADR 0009, 0010, 0011, 0015 не переписываются: они описывают решения на момент принятия.
  - Метаданные пакета, оставшиеся от upstream: `description`, `authors = ["Sujith S"]`, `repository = "…/Zackriya-Solutions/meeting-minutes"`. Лицензия MIT и указание на авторство Meetily остаются в `LICENSE`/`README.md`.
- **`frontend/package.json`:** `"name": "meetily"` → `"ru-meet"`.
- **Переменные окружения:** `MEETILY_DEV_DATA_DIR` → `RU_MEET_DEV_DATA_DIR`, `MEETILY_SILERO_VAD_MODEL` → `RU_MEET_SILERO_VAD_MODEL`, `MEETILY_LLAMA_HELPER` → `RU_MEET_LLAMA_HELPER`. Старые имена не читаются: это переменные разработчика, их переименовывают в своём окружении (в том числе в терминале `hc` `build_and_run`).
- **IndexedDB `MeetilyRecoveryDB` → `RuMeetRecoveryDB`** (`frontend/src/services/indexedDBService.ts`). При открытии, если старая база есть (`indexedDB.databases()`), её записи копируются в новую (`put` по тем же ключам, повтор безопасен), после чего старая удаляется. Иначе несохранённые черновики (ADR 0024) пропали бы при обновлении.
- **Строки в коде:** user-agent `meetily/…` и `Meetily/…` в `whisper_engine.rs` → `ru-meet/…` и `Ru-Meet/…`, имя аудио-тапа `meetily-audio-tap` в `audio/capture/core_audio.rs` → `ru-meet-audio-tap`, префикс временных файлов `.meetily_decode_` в `audio/decoder.rs` → `.ru_meet_decode_`, имя архива `meetily-onnxruntime-*.tgz` в `build/onnxruntime.rs` → `ru-meet-onnxruntime-*.tgz` (кэш сборки один раз скачается заново).
- **`log stream --process meetily`** в `console_utils/console_utils.rs` → `--process ru_meet`. После переименования бинарника команда ничего не находит, это действующий баг.
- **CI:** артефакты `meetily-*` в `build-devtest.yml`, `build-linux.yml`, `build-macos.yml`, `build-windows.yml` → `ru-meet-*`. Подсказка про `s3://meetily-updates` в `release.yml` и секреты лицензирования Meetily (`MEETILY_RSA_PUBLIC_KEY`, Supabase) в `build-devtest.yml` удаляются: Ru-Meet их не использует.
- **Интерфейс:** ссылка-заглушка `github.com/your-org/meetily/…` в `BluetoothPlaybackWarning.tsx` ведёт в репозиторий Ru-Meet или удаляется.

Не переименовываются имена, которые указывают на данные или продукт Meetily как на источник:

- папка записей `meetily-recordings` в `paths.rs`: она видна пользователю, путь к ней хранится в настройках записи и в `meetings.folder_path`;
- старая база `meeting_minutes.db`, Homebrew-пути `/…/var/meetily/` и тексты мастера импорта из Meetily (`DatabaseImport/*`, `OnboardingContext.tsx`). Это импорт именно из Meetily; заголовок «Welcome to Meetily!» заменён на «Welcome to Ru-Meet!». Компоненты `DatabaseImport/*` сейчас нигде не подключены;
- `docs/upstream/meetily.md` и ссылки на upstream.

После переименования `rg -i meetily` в коде (`*.rs`, `*.ts`, `*.tsx`, конфиги, CI) находит только перечисленные исключения, код переноса из этого ADR и `bundle.publisher`. Документация (`README.md`, `docs/BUILDING.md`, `docs/GPU_ACCELERATION.md`, `CONTRIBUTING.md`, `PRIVACY_POLICY.md`) и старые скрипты сборки (`frontend/build*.bat|ps1|sh`, `dev-gpu.*`, `scripts/inject_transcript.py`, `scripts/test-update-locally.js`) ещё называют продукт Meetily; их переписывают отдельно.

### Что ещё меняется

- `OWN_BUNDLE_ID` в `automation/macos.rs` получает новое значение.
- В `agents.md` правило «keep Tauri `identifier = "com.meetily.ai"` and Cargo package `meetily`» заменяется на `io.github.enrey.rumeet` и `ru-meet` со ссылкой на этот ADR.

## Последствия

- У приложения собственный идентификатор, и в системе оно больше не выдаёт себя за Meetily.
- Пользователь видит перенос только как один чуть более долгий запуск, а на macOS — как повторный запрос разрешений.
- Если данные уже есть в обеих папках (например, после ручного запуска собранной версии), перенос не выполняется. Старую папку пользователь разбирает сам, путь к ней есть в логе.
- Логи старых версий остаются в прежней папке логов.
- После смены имени крейта `target/` и `target/agent-validation` один раз пересобираются полностью. Разработчики переименовывают переменные `MEETILY_*` у себя в окружении.

## Отклонённые варианты

- **Оставить `com.meetily.ai`.** Ничего не ломается, но чужой домен и продукт остаются в системе навсегда, а смена потом будет стоить столько же.
- **`ru.meet.app`, `com.rumeet.app`.** Это чужие домены (`meet.ru`, `rumeet.com`).
- **Копировать вместо переименования.** Временно удваивает место под модели (гигабайты) и надолго замедляет первый запуск. Копирование остаётся только запасным путём.
- **Читать данные из старой папки без переноса.** Привязывает приложение к старому идентификатору навсегда и требует двух корней в `paths.rs`.
- **Не переносить, скачать модели заново.** Встречи пропали бы из интерфейса, а модели скачивались бы повторно.
