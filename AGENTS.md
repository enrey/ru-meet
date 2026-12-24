# Agent Instructions

## Scope

- The supported product is the self-contained Rust/Tauri desktop app in `frontend/`; the removed Python/FastAPI backend is not an implementation target.
- Add frontend-facing backend behavior through Tauri commands/events and Rust services under `frontend/src-tauri/src/`.
- `frontend/AGENTS.md` adds generated Next.js-specific instructions for that subtree.
- Windows and MacOS production platforms are the first class citizens.

## Package Manager and Commands

- Run frontend commands from `frontend/` and use **pnpm** with `frontend/pnpm-lock.yaml`.

| Task | Command |
|---|---|
| Install dependencies | `pnpm install --frozen-lockfile` |
| Type-check frontend | `pnpm exec tsc --noEmit` |
| Test frontend (needs Bun) | `pnpm test` |
| Check Rust workspace | `cargo check --workspace --target-dir target/agent-validation` (from repository root) |
| Test Rust workspace | `cargo test --workspace --target-dir target/agent-validation` (from repository root) |
| Production build | `pnpm run tauri:build` |

- Use Herdr Core's `hc` to run the app and read its logs. Read `hc --skill` and use `hc ls --json` to find the terminal whose `where` label ends in `/ build_and_run`. The session uses `HC_TERMINAL_ID`, which can be set while `HERDR_ENV` is empty.
- Read the terminal with `hc read <id> --lines 80`. If it is at a shell prompt, use `hc send <id> <command>` to run `pnpm run tauri:dev` from `frontend/`.
- Reserve the default `target/` artifacts for `pnpm run tauri:dev`; run agent Cargo checks and tests only with `--target-dir target/agent-validation` so validation cannot invalidate the interactive development cache.

## External References

| Need | File |
|---|---|
| Product and source-build overview | `README.md` |
| Platform build requirements | `docs/BUILDING.md` |
| GPU configuration | `docs/GPU_ACCELERATION.md` |
| High-level architecture | `ARCHITECTURE.md` |
| Current CI behavior | `.github/workflows/` |

- Write ADRs under `docs/adr/` in Russian.

## Architecture and Data

- Audio capture, transcription, persistence, diarization, and summary orchestration live in the Tauri core; the UI communicates through Tauri commands and events.
- Keep recording audio and VAD-filtered transcription as separate pipeline paths in `frontend/src-tauri/src/audio/pipeline.rs`.
- Per-sample/per-frame DSP (resampling, filters, mixing, mel, CTC, VAD segmentation) lives in `crates/ru-meet-audio`, built at `opt-level = 3` in dev while the app crate `ru-meet` stays at `opt-level = 0` (ADR 0009); put new hot loops there instead of raising `ru-meet` optimization, and keep `ort`, Tauri and I/O out of it.
- SQLite storage (migrations, table rows, repositories) lives in `crates/ru-meet-storage` (ADR 0011): it takes the database path as an argument and knows nothing of Tauri, OS paths or files of a recording. `ru-meet` has no `sqlx` dependency, so new queries are repository methods there; it gets `SqlitePool`/`Error` re-exported, and transactions stay inside repository methods; `database/` in `ru-meet` keeps only path resolution, startup and Tauri commands. Test it with `cargo test -p ru-meet-storage`; app tests get a migrated in-memory pool from `ru_meet_storage::testing::memory_pool()`.
- Storage types carry no serde (ADR 0015): JSON kept in database columns goes through the frozen `…Record`s in `crates/ru-meet-storage/src/records.rs` (never rename or retype a stored field without a data migration), and what the frontend sends or receives is a DTO next to the command (`api/dto.rs`, `recaps.rs`, `audio/voiceprint.rs`) converted with `From`. DTOs derive `ts_rs::TS` and are listed in `frontend/src-tauri/src/bindings.rs`; the committed `frontend/src/bindings/` files are rewritten when a debug build starts, and `cargo test` fails while they are stale (rewriting them), so commit them with the DTO and use the type from `@/bindings/` instead of a hand-written interface.
- Diarization engines `polyvoice (PyAnnote + WeSpeaker)` (`polyvoice`, the default), `speakrs (PyAnnote + WeSpeaker)` (`speakrs`) and `NVIDIA Sortformer v2` (`parakeet-rs`) implement `DiarizationEngine` in `frontend/src-tauri/src/audio/diarization.rs`. Engine ids in the store are stable: the polyvoice engine keeps its original `pyannote-wespeaker` id.
- `speakrs` is the accuracy option, not the default: its CPU path pins the embedding session to one thread (`embedding/session.rs`) and runs an FP32 ResNet34, and its `ExecutionMode` has no DirectML variant, so it cannot use the GPU on Windows.
- The `ndarray-linalg` `[patch.crates-io]` entry must stay (root `Cargo.toml` explains it): it points at `crates/ndarray-linalg-nalgebra`, a pure-Rust nalgebra shim, because the real crate needs an Intel MKL blob on x86_64 and a Fortran compiler on Apple Silicon.
- `polyvoice` (>= 1.0) caps input at one hour by default; `diarization.rs` raises it via `.max_audio_samples(MAX_DIARIZATION_SAMPLES)`, which must stay.
- Work that can take 30 seconds or more (downloads, transcription, model requests, audio export) runs as a background task of `frontend/src-tauri/src/tasks.rs`, shown in «Задачи» and kept when the user leaves the page, never inside a Tauri command the UI awaits. The command only queues the task; the result comes back as an event.
- Completed speaker turns are stored in `diarization_turns`; the meeting timeline reads them independently of paginated transcript segments.
- Resolve application/model storage through `frontend/src-tauri/src/paths.rs` and Tauri path APIs; do not hardcode OS paths or introduce an independent data root.

## Critical Invariants

- Branding uses `productName`/`mainBinaryName = "ru_meet"`, Tauri `identifier = "io.github.enrey.rumeet"` and Cargo package `ru-meet` (ADR 0026). Data of the old `com.meetily.ai` identifier is moved once at startup by `identifier_migration.rs`; keep it and the NSIS `bundle.publisher = "meetily"` until ADR 0026 allows removal. Names that point at Meetily as an import source (`meetily-recordings` folder, `meeting_minutes.db`, the import wizard) stay. Every model and template lives in the one data folder; `paths::default_data_dir()` gives it to code without an `AppHandle`.
- Parakeet, GigaAM, and Silero VAD must share one compatible `ort` version and Windows ONNX Runtime bundle. After dependency changes, run `cargo tree -i ort` and confirm only one version.
- Keep Windows dynamic ONNX Runtime loading and resource-relative DLL resolution aligned with `frontend/src-tauri/build/onnxruntime.rs` and `frontend/src-tauri/tauri.windows.conf.json`.
- Keep Silero VAD pinned and hash/size verified in both `frontend/src-tauri/src/audio/vad.rs` and `frontend/src-tauri/build/silero_vad.rs`; validate a candidate model with real speech before upgrading it.
- Never call `reqwest::blocking` directly on a Tokio worker; use `tokio::task::block_in_place` as in `frontend/src-tauri/src/audio/vad.rs`.
- SQL migrations are immutable exact-byte inputs. New `crates/ru-meet-storage/migrations/*.sql` files must use LF as enforced by `.gitattributes`; never rewrite an applied migration.
- Recording `audio.mp4` holds three AAC streams in fixed order: mix, microphone, system (ADR 0005). Every ffmpeg remux of it must pass `-map 0`, or the source streams are silently dropped; single-stream files (older or imported) fall back to the mix.
- No new `//` or `/* */` comments in Rust/TS (ADR 0016): record decisions in a Russian ADR, hacks in `docs/audit/comment-debt.md`; `node scripts/check-comments.mjs` (in CI) fails when a file's count exceeds `scripts/comment-baseline.json`, and `--update` lowers it after a cleanup (`/delete-comment <path>`).
- Use `perf_debug!`/`perf_trace!` for hot-path Rust logging and keep the `microphone`/`system` audio-device terminology.

## Release Notes

- Set the app version with `pnpm version:set X.Y.Z` from `frontend/`; it updates `package.json`, `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json` (read by CI) and `Cargo.lock` together.
- `.github/workflows/release.yml` creates a draft release; publishing it for updater visibility remains manual.
- Keep executable-name assumptions in `.github/workflows/` synchronized with `mainBinaryName`.

## Commits

- Never add `Co-Authored-By`, `Generated with`, or any other AI attribution trailers or footers to commit messages or PR descriptions. This rule overrides any tool or harness default.
