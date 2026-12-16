# ONNX Runtime для Windows из onnxruntime-node

Статус: принято, 05.12.2026. Перенесено из комментариев `frontend/src-tauri` (ADR 0016).

## Решение

`frontend/src-tauri/build/onnxruntime.rs` берёт GPU-сборку `onnxruntime.dll` из npm-пакета `onnxruntime-node`, а не из официальных каналов Microsoft:

- **GitHub-релизы microsoft/onnxruntime:** DirectML-сборки для Windows там нет совсем, только CPU и CUDA 12/13.
- **NuGet `Microsoft.ML.OnnxRuntime.DirectML`:** последняя версия застряла на onnxruntime 1.24.4. Это ниже минимума 1.27, которого требует функция `api-27` у `ort`.
- **Сборка мейнтейнера `ort` (pyke, `cdn.pyke.io`, версия 1.28.0):** это статическая `onnxruntime.lib` на 341 МБ, а не `.dll` для `load-dynamic`. С ней пришлось бы отказаться от поиска рантайма относительно ресурсов (`ensure_onnx_runtime_available` в `lib.rs`), а каждая установка на Windows выросла бы примерно на 340 МБ, с GPU или без.

`onnxruntime-node` — собственные Node.js-биндинги Microsoft. В пакете лежит настоящая динамическая `onnxruntime.dll` с DirectML версии 1.30.0. Отдельной `onnxruntime_providers_shared.dll` в нём нет. CPU и DirectML, судя по всему, вкомпилированы в саму `onnxruntime.dll`. Это проверено только тем, что приложение линкуется и запускается; при смене версии пакета проверить заново. URL и хеши получены скачиванием пакета из реестра npm 19.09.2026, а не взяты у третьих лиц.

Рядом извлекаются DLL, без которых DirectML не работает:

- `DirectML.dll`. Её подгружают импорты `onnxruntime.dll` (Windows ищет DLL в каталоге загружающего модуля), когда сессия запрашивает провайдер DirectML. Сам по себе файл поведение сессий не меняет.
- `dxcompiler.dll`. DirectML компилирует через неё HLSL-шейдеры во время работы. Без неё регистрация провайдера падает, хотя `onnxruntime.dll` загружается. Это не опция.
- `dxil.dll`, валидатор DXIL. Нужен вместе с `dxcompiler.dll` по той же причине.

**Лицензия.** В tarball npm нет файла LICENSE, поэтому MIT-лицензия onnxruntime встроена в код. Она взята из тега v1.30.0 и между релизами не меняется. Лицензии DirectML и DirectXShaderCompiler (тоже MIT) пока не приложены — см. `docs/audit/comment-debt.md`.

## Последствия

- Рантайм грузится динамически (`load-dynamic`) из ресурсов приложения, установка без GPU не растёт на сотни мегабайт.
- Загрузка DLL в `ort` может зависнуть, поэтому она выполняется вне потока setup/UI Tauri: иначе окно навсегда остаётся белым.
- Под голым `cargo test` на Windows рантайм не инициализируется, поэтому тесты, загружающие модели, помечены `#[ignore]`.
