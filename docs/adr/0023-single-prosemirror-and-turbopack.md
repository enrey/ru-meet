# Одна копия ProseMirror, сборка Turbopack

Статус: принято, 05.12.2026. Перенесено из комментариев `frontend/next.config.js` (ADR 0016).

## Контекст

BlockNote и Tiptap оба тянут ProseMirror. Две копии любого пакета `prosemirror-*` в одном бандле ломают редактор во время работы: дублируются прототипы, падает с ошибками вида «Cannot read plugin».

## Решение

- **Сборщик — Turbopack.** Пустой объект `turbopack: {}` в конфиге не декоративный: при наличии своей функции `webpack()` Next не стартует, пока сборщик не выбран явно. Так выбор записан в конфиге, а не флагом в каждом скрипте.
- **У Turbopack нет алиасов.** Он не разрешает абсолютные пути Windows («windows imports are not implemented yet»), и алиасы ему не нужны: lockfile ставит ровно одну копию каждого `@blocknote/*` и `prosemirror-*`. Если в `node_modules/.pnpm` появится вторая копия, её убирают дедупликацией или `pnpm` override, а не алиасом на абсолютный путь.
- **Webpack оставлен запасным путём** (`next dev --webpack`, `next build --webpack`). Его алиасы приводят каждый `prosemirror-*` к копии, которую разрешает `@tiptap/pm`, а `@blocknote/*` к единственной копии. Алиасы `@blocknote/*` точные (`$`), чтобы подпути вроде `@blocknote/core/style.css` разрешались как обычно.
- `reactStrictMode` выключен ради совместимости с BlockNote.

## Последствия

Вторая копия ProseMirror в lockfile ломает редактор в Turbopack без ошибки сборки. Её надо ловить при обновлении зависимостей BlockNote и Tiptap.
