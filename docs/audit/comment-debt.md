# Реестр хаков из удалённых комментариев

Сюда попадают комментарии-оправдания (ADR 0016): комментарий удалён, а код, который он прикрывал, ждёт исправления. Issues в репозитории на GitHub отключены, поэтому долг учитывается здесь. Исправленный пункт удаляется из реестра в том же коммите.

Формат: место, что не так, что сделать, какой комментарий был удалён.

## ru-meet-audio

### NoiseSuppressionProcessor::process возвращает не столько сэмплов, сколько получил

- **Где:** `crates/ru-meet-audio/src/filters.rs`, `NoiseSuppressionProcessor::process`.
- **Что не так:**
  - doc-комментарий обещает «CRITICAL FIX: Always returns same length as input… (SAME LENGTH as input)»;
  - функция отдаёт только целые кадры по 480 сэмплов, а остаток копит до следующего вызова;
  - удалённый комментарий утверждал, что «downstream pipeline handles this correctly via ring buffer», но этого никто не проверял.
- **Сделать:**
  - проверить вызывающий код в `frontend/src-tauri/src/audio/`;
  - либо привести doc-комментарий к поведению, либо выдавать ровно столько сэмплов, сколько пришло (с задержкой на кадр);
  - добавить тест на длину выхода.
- **Удалено:** `// Return processed output without forcing length matching / Frame-based processing naturally creates variable-length output / Downstream pipeline handles this correctly via ring buffer`.

### downsample_to_16k: размер фильтра всегда 2

- **Где:** `crates/ru-meet-audio/src/resample.rs`, `downsample_to_16k`.
- **Что не так:**
  - `filter_size = sample_rate / (0.4 * sample_rate)` при любой частоте равно `2.5` и обрезается до `2`, так что `clamp(1, 5)` ни на что не влияет;
  - «фильтр» — скользящее среднее по 2–3 сэмплам, а не антиалиасинговый ФНЧ с заявленным срезом 0.4 Найквиста.
- **Сделать:**
  - заменить на настоящий ФНЧ (или на `sinc_params`, если быстрый путь для VAD не критичен);
  - либо честно назвать скользящим средним с константным окном;
  - проверить, что VAD не ухудшился.
- **Удалено:** `// Normalized cutoff 0.4 * Nyquist; the window is capped at 5 samples.`

### Уверенность принудительно закрытого сегмента речи выдумана

- **Где:** `crates/ru-meet-audio/src/vad.rs`, `SpeechSegmenter::flush`, `FORCED_END_CONFIDENCE = 0.8`.
- **Что не так:** у сегмента, закрытого при `flush`, уверенность не взята из модели, а задана константой.
- **Сделать:**
  - отдавать, например, среднюю или последнюю вероятность модели за сегмент;
  - либо сделать `confidence` опциональной и найти, кто её читает.
- **Удалено:** `// Estimated confidence for a forced end`.

## ru-meet-storage

### match_saved_recordings ищет черновик по SQLite id «для будущего клиента»

- **Где:** `crates/ru-meet-storage/src/repositories/meeting.rs`, `match_saved_recordings`.
- **Что не так:** первая ветка ищет встречу по `draft_id == id` на случай, если «будущий клиент» узнает SQLite id. Это спекулятивный код. Сейчас идентичность черновика определяется папкой записи.
- **Сделать:**
  - выяснить, передаёт ли кто-то SQLite id в `draft_id`;
  - если нет, удалить ветку.
- **Удалено:** `// Prefer exact identity if a future client already knows SQLite IDs.`

### get_model_config отдаёт API-ключи всем вызывающим

- **Где:** `crates/ru-meet-storage/src/repositories/setting.rs`, `get_model_config` (`SELECT * FROM settings`).
- **Что не так:**
  - строка `Setting` содержит все API-ключи;
  - отсекать их оставлено «вышестоящему слою»: `api_get_model_config` в `frontend/src-tauri/src/api/api.rs`, `processing.rs`;
  - ничто не гарантирует, что ключи не уйдут на фронтенд или в лог.
- **Сделать:**
  - выбирать в запросе только нужные колонки;
  - ключи читать отдельными методами (`get_api_key`).
- **Удалено:** `// NOTE: Handle data exclusion in the higher layer as this is database abstraction layer(using SELECT *)`.

## frontend/src-tauri: сборка и рантайм

- **Лицензии DirectML не приложены.** `build/onnxruntime.rs`: `DirectML.dll`, `dxcompiler.dll`, `dxil.dll` (MIT, отдельные проекты Microsoft) бандлятся без своих лицензий. Удалено: «not bundled here yet - do this properly before a real release build».
- **Пустые модули «для совместимости структуры».** `api/commands.rs`, `console_utils/commands.rs`, `ollama/commands.rs`, `openrouter/commands.rs` и `mod`-объявления к ним ничего не содержат. Сделать: удалить модули. Удалено: «This file exists to maintain module structure compatibility», «Don't re-export commands to avoid conflicts».
- **`audio/capture/microphone.rs` — заглушка.** Сделать: удалить или перенести туда захват микрофона. Удалено: «TODO: Extract microphone AudioStream logic from core.rs / Placeholder for now».
- **Проверка видимости консоли упрощена.** `console_utils/console_utils.rs`: на Windows «переключение» консоли всегда её прячет. Сделать: проверять видимость через `IsWindowVisible`. Удалено: «this is a simplified approach. In a real implementation, you might want to use GetWindowLong».

## Ожидания `sleep` вместо синхронизации

Во всех этих местах фиксированная пауза надеется, что за это время что-то произойдёт. Сделать: ждать события, канала или `JoinHandle`.

- `tray.rs`: 100 мс, «чтобы состояние записи обновилось».
- `tasks/recovery.rs`: 3 и 5 с перед восстановлением задач, «чтобы окно и устройства успели подняться».
- `audio/devices/discovery.rs`, `audio/permissions.rs`: 500 мс, «чтобы появился диалог разрешения».
- `audio/recording_manager.rs`: 50 мс, «дать конвейеру инициализироваться».
- `audio/recording_saver.rs`: 200 мс, «дать время последним кускам».
- `audio/stream.rs`: 50 мс после `abort()`, «чтобы освободились Arc».
- `audio/pipeline.rs`: три сигнала сброса подряд и 20 мс, «чтобы конвейер точно их поймал».
- `audio/transcription/worker.rs`: опрос раз в 5 мс и 1 мс в цикле воркера, повторные проверки с паузой 100 мс.
- `summary/summary_engine/model_manager.rs`: 100 мс, «чтобы UI получил 100%», и 100 мс, «чтобы цикл загрузки заметил отмену».

## Аудио

- **`system_audio_permission` всегда `true`.** `audio/permissions.rs`: проверка разрешения на системный звук на macOS ничего не проверяет. Удалено: «Always return true - the actual permission dialog is triggered by Core Audio API».
- **Фальшивые уровни.** `audio/simple_level_monitor.rs`: модуль шлёт синусоиду вместо реальных уровней. Сделать: удалить модуль, если он не используется, иначе подключить настоящие уровни. Удалено: «For now, create fake level data to test the UI».
- **Тип устройства считается и не используется.** `audio/pipeline.rs`: `AudioPipeline::new` получает тип устройства и игнорирует его. Удалено: «can be used for adaptive buffering in the future».
- **Игнорируемый параметр.** `audio/pipeline.rs`: `target_chunk_duration_ms` принимается и не используется. Удалено: «target_chunk_duration_ms is ignored - VAD controls segmentation now».
- **Сигнал сброса — магический `chunk_id`.** `audio/pipeline.rs`: сброс кодируется `chunk_id >= u64::MAX - 10` и пустыми данными. Сделать: отдельный вариант сообщения в канале.
- **Устаревшее поле.** `audio/transcription/worker.rs`: `chunk_start_time` дублирует `audio_start_time`. Удалено: «Legacy field, kept for compatibility».
- **Комментарий расходился с кодом.** `audio/vad.rs`, `get_speech_chunks`: «BALANCED FIX» говорил о порогах 0.03/0.08, а код отбрасывает короткие куски при `rms < 0.2 || peak < 0.20`. Сделать: выяснить, какие пороги задуманы, и покрыть тестом.
- **Комментарий расходился с кодом.** `audio/ffmpeg_mixer.rs`: `system_ducking: 0.60` был подписан как «System audio at 40%».
- **Устройство микрофона не сохраняется.** `audio/recording_saver.rs`: в `metadata.json` `microphone: None`. Удалено: «Could be enhanced to store actual device names».
- **Временный ремукс.** `audio/recording_commands.rs`: перенос индекса MP4 для старых записей удалить после апреля 2027 (см. `docs/backlog.md`).
- **Детектор железа на догадках.** `audio/hardware_detector.rs`: память берётся из переменной `MEMORY_GB` (по умолчанию 8). На Windows beam size всегда 2 «для стабильности», без объяснения.

## Распознавание

- **Две копии настройки параметров.** `whisper_engine/whisper_engine.rs`: настройка параметров скопирована в двух функциях транскрипции.
- **Уверенность сегмента Whisper считается по длине текста.**
- **Нет защиты от зацикливания по compression ratio:** в whisper-rs её нет, повторы чистятся эвристиками.
- **Тесты без проверок.** `audio/import.rs` (MP3) и `summary/template_commands.rs` (шаблоны) только вызывают функции. Удалено: «we just verify it doesn't panic», «For now, just verify the function compiles and runs».

## Саммари и встроенная LLM

- **Жёсткие пороги токенов.** `summary/service.rs`: 1748 токенов, если модель не найдена, и 100 000 для облачных провайдеров («effectively unlimited»). Сделать: брать из метаданных модели или настроек.
- **Отмена определяется по префиксу строки.** `summary_engine/model_manager.rs` и `commands.rs`: отмена распознаётся по префиксу `"CANCELLED:"` в тексте ошибки. Сделать: тип ошибки.
- **Дублированная логика.** `summary_engine/sidecar.rs`: поиск бинарника по target triple повторён дважды. Удалено: «code duplication is safer for this tool usage» и артефакт генерации «... (abbreviated for brevity in thought, but must be full in tool)». Сделать: проверить, что ветка, к которой он относился, полна.
- **Догадки о памяти.** `llama-helper`: на Apple Silicon GPU может использовать 60% памяти, а при неудачном определении считается 4 ГБ.

## Уведомления

- **«Зарезервировано на будущее».** `notifications/manager.rs`, `notifications/settings.rs`: поля под `#[allow(dead_code)]`. Сделать: удалить.
- **Очистка уведомлений не работает.** `notifications/system.rs`: `clear_notifications` ничего не делает.

## Фронтенд

- **Мёртвые модули.** Ни откуда не импортируются: `components/TranscriptView.tsx` (фильтр слов-паразитов и повторов, `console.log` на каждый рендер), `components/ChunkProgressDisplay.tsx` с `hooks/useProcessingProgress.ts`, `components/BlockNoteEditor/BasicBlockNoteTest.tsx`. Редактор `components/AISummary/index.tsx` нужен только ради типа `AISummary`. Сделать: удалить, тип перенести.
- **Страница-заглушка с выдуманными данными.** `app/notes/[id]/page.tsx`: четыре захардкоженные заметки. Удалено: «This would normally come from your database». Сделать: удалить страницу.
- **Пустые сеттеры.** `contexts/RecordingPostProcessingProvider.tsx` передаёт в `useRecordingStop` функции, которые ничего не делают. Удалено: «No-op functions since the global RecordingStateContext already handles state updates». Сделать: убрать параметры из хука.
- **Пустая функция «для совместимости».** `app/meeting-details/page.tsx`, `fetchMeetingDetails` только пишет в лог. Удалено: «This function is kept for compatibility with onMeetingUpdated callback». Сделать: убрать из колбэка.
- **Статус ошибки загрузки модели живёт только во фронтенде.** `components/BuiltInModelManager.tsx`: бэкенд не хранит статус ошибки, поэтому фронтенд ставит его локально и не перечитывает список. Сделать: хранить статус в ядре. Отмена там же распознаётся по префиксу `"CANCELLED:"` (см. раздел про саммари).
- **Задержки вместо готовности.** `AISummary/BlockNoteSummaryView.tsx`: флаг «содержимое загружено» ставится через `setTimeout(100)` «чтобы редактор дорисовался». `DatabaseImport/*`: после импорта окно перезагружается через секунду, а `layout.tsx` перезагружает окно после онбординга, чтобы обновить состояние. `shared/DownloadProgressToast.tsx`: время уборки завязано на длительность тостов плюс секунда.
- **Гонка онбординга закрыта флагом.** `contexts/OnboardingContext.tsx`: флаг «идёт завершение» не даёт автосохранению затереть статус «завершено» по событию окончания загрузки. Сделать: одно место записи статуса.
- **Опрос вместо событий.** `GigaAMModelManager.tsx` опрашивает активного провайдера: события «модель загружена» нет. `hooks/usePlatform.ts` опрашивает появление `__TAURI_OS_PLUGIN_INTERNALS__`, иначе `platform()` падает при старте.
- **Порог 2 секунды в восстановлении.** `hooks/useTranscriptRecovery.ts` не показывает черновики моложе 2 с, чтобы не предложить только что остановленную запись. Сделать: опираться на статус сохранения (ADR 0024), а не на время.
- **Пороги уверенности не совпадают с описанием.** `ConfidenceIndicator.tsx`: удалённые комментарии называли диапазоны «70–79%», «40–79%», «ниже 50%» для порогов 0.8/0.7/0.4.
- **Проверка разрешений по списку устройств.** `hooks/usePermissionCheck.ts` считает, что разрешение есть, если есть устройства. Удалённый комментарий ссылался на ScreenCaptureKit, хотя захват идёт через process tap (ADR 0021).
- **Gemini не поддержан в ключах.** `contexts/ConfigContext.tsx`. Удалено: «Gemini omitted for now - add when UI support is added».
