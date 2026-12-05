"use client"

import { invoke } from "@tauri-apps/api/core"
import { listen } from "@tauri-apps/api/event"
import { Download, Volume2 } from "lucide-react"
import { Button } from "./ui/button"
import { Progress } from "./ui/progress"
import { useCallback, useEffect, useRef, useState } from "react"
import { toast } from "sonner"
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "./ui/select"
import { Switch } from "./ui/switch"
import { translate, useI18n } from "@/lib/i18n"

interface TtsModel {
  id: string
  label: string
  installed: boolean
  downloadable: boolean
}

interface TtsStatus {
  enabled: boolean
  model: string
  unloadAfterMinutes: number
  voice: string
  models: TtsModel[]
  problem: string | null
}

interface TtsSettings {
  enabled: boolean
  model: string
  unloadAfterMinutes: number
  voice: string
}

/** The voice is chosen in the recap's voicing settings and kept here as it is. */
function settingsOf(status: TtsStatus): TtsSettings {
  return { enabled: status.enabled, model: status.model, unloadAfterMinutes: status.unloadAfterMinutes, voice: status.voice }
}

/** Higgs Audio v3, run by audio.cpp; its weights are for non-commercial use only. */
const HIGGS_MODEL = "higgs-v3-q8"

/** Minutes without speech before the loaded model is freed; 0 = keep it loaded. */
const UNLOAD_OPTIONS = [1, 5, 15, 30, 0]

export function SummarySpeechSettings() {
  const { t } = useI18n()
  const [status, setStatus] = useState<TtsStatus | null>(null)
  const [isSaving, setIsSaving] = useState(false)
  const [pendingModel, setPendingModel] = useState<string | null>(null)
  const [download, setDownload] = useState<{ model: string; progress: number } | null>(null)
  const requestedDownload = useRef(false)

  const refresh = useCallback(() => {
    return invoke<TtsStatus>("tts_get_status")
      .then(setStatus)
      .catch((error) => console.error("Could not read TTS status:", error))
  }, [])


  useEffect(() => {
    void refresh()
    const unlisten = listen<{ model: string; progress: number }>("tts-download-progress", ({ payload }) => {
      if (payload.progress < 100 || requestedDownload.current) {
        setDownload(payload)
      } else {
        setDownload(null)
        void refresh()
      }
    })
    return () => { void unlisten.then((stop) => stop()) }
  }, [refresh])

  const downloadModel = async (model: string) => {
    if (requestedDownload.current) return
    requestedDownload.current = true
    setDownload({ model, progress: 0 })
    try {
      await invoke("tts_download_model", { model })
      setPendingModel(null)
      toast.success(translate("The speech model is ready"))
    } catch (error) {
      toast.error(translate("Could not download the speech model"), { description: String(error) })
    } finally {
      await refresh()
      requestedDownload.current = false
      setDownload(null)
    }
  }

  const save = useCallback(
    async (next: TtsSettings) => {
      setIsSaving(true)
      try {
        await invoke("tts_set_settings", { settings: next })
        setStatus((current) => (current ? { ...current, ...next } : current))
      } catch (error) {
        console.error("Could not save TTS settings:", error)
        toast.error(translate("Could not save the speech settings"))
      } finally {
        setIsSaving(false)
      }
    },
    []
  )

  if (!status) return null


  const models = status.models.filter((model) => model.installed || model.downloadable)
  const activeModel = models.find((model) => model.installed && model.id === status.model)
    ?? models.find((model) => model.installed)
  const isInstalled = Boolean(activeModel) && status.problem === null
  const selectedModel = models.find((model) => model.id === (download?.model ?? pendingModel ?? activeModel?.id ?? status.model))
    ?? models[0]
  const busy = isSaving || download !== null

  function selectModel(id: string) {
    const model = models.find((entry) => entry.id === id)
    if (!model || !status) return
    if (model.installed) {
      setPendingModel(null)
      if (id !== status.model) {
        void save({ ...settingsOf(status), model: id })
      }
    } else {
      setPendingModel(id)
    }
  }

  return (
    <div className="bg-white rounded-lg border border-slate-200 p-6 shadow-sm">
      <div className="flex items-center justify-between">
        <div className="flex-1">
          <div className="flex items-center gap-2 mb-2">
            <Volume2 className="h-5 w-5 text-slate-600" />
            <h3 className="text-lg font-semibold text-slate-900">
              {t("Read recaps aloud")}
            </h3>
          </div>
          <p className="text-sm text-slate-600">
            {t("Generate audio for recap blocks on this computer, offline.")}
          </p>
          <p className="mt-2 text-xs text-slate-500">
            {isInstalled
              ? t("Runs on the GPU through llama.cpp.")
              : status.problem ?? t("No speech model is installed.")}
          </p>
        </div>

        <div className="ml-6">
          <Switch
            checked={status.enabled && isInstalled}
            disabled={!isInstalled || busy}
            onCheckedChange={(checked) =>
              void save({ ...settingsOf(status), enabled: checked })
            }
          />
        </div>
      </div>

      {selectedModel && (
        <div className="mt-4 flex flex-col gap-3 border-t border-slate-100 pt-4 sm:flex-row sm:items-start sm:justify-between">
          <div>
            <label htmlFor="speech-model" className="text-sm font-medium text-slate-900">{t("Model")}</label>
            <p className="text-xs text-slate-500">
              {selectedModel.installed
                ? t("Applies to new recap audio.")
                : activeModel && status.enabled && t("Currently using {model}", { model: activeModel.label })}
            </p>
            {selectedModel.id === HIGGS_MODEL && (
              <p className="mt-1 max-w-sm text-xs text-amber-700">
                {t("Higgs Audio v3 runs on audio.cpp. Its weights are licensed for research and non-commercial use only.")}
              </p>
            )}
          </div>
          <div className="w-full shrink-0 sm:w-60">
            <Select value={selectedModel.id} disabled={busy} onValueChange={selectModel}>
              <SelectTrigger id="speech-model">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                {models.map((model) => (
                  <SelectItem key={model.id} value={model.id}>{model.label}</SelectItem>
                ))}
              </SelectContent>
            </Select>
            {download?.model === selectedModel.id ? (
              <div className="mt-2 space-y-1.5">
                <div className="flex justify-between gap-2 text-xs text-slate-600">
                  <span role="status">{t("Downloading...")}</span>
                  <span aria-hidden="true" className="tabular-nums">{download.progress}%</span>
                </div>
                <Progress aria-label={t("Downloading...")} value={download.progress} />
              </div>
            ) : !selectedModel.installed && (
              <div className="mt-2 flex items-center justify-between gap-2">
                <span className="text-xs text-slate-600">{t(selectedModel.id === HIGGS_MODEL ? "About 5.2 GB" : "Up to 1.5 GB")}</span>
                <Button type="button" size="sm" disabled={busy} onClick={() => void downloadModel(selectedModel.id)}>
                  <Download aria-hidden="true" /> {t("Download")}
                </Button>
              </div>
            )}
          </div>
        </div>
      )}

      {isInstalled && (
        <div className="mt-4 flex flex-col gap-3 border-t border-slate-100 pt-4 sm:flex-row sm:items-start sm:justify-between">
          <div>
            <label htmlFor="speech-unload" className="text-sm font-medium text-slate-900">{t("Unload the speech model when idle")}</label>
            <p className="text-xs text-slate-500">
              {t("While loaded, the model answers at once but keeps video memory busy. A recording always frees it.")}
            </p>
          </div>
          <div className="w-full shrink-0 sm:w-60">
            <Select
              value={String(status.unloadAfterMinutes)}
              disabled={busy}
              onValueChange={(value) =>
                void save({ ...settingsOf(status), unloadAfterMinutes: Number(value) })
              }
            >
              <SelectTrigger id="speech-unload">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                {UNLOAD_OPTIONS.map((minutes) => (
                  <SelectItem key={minutes} value={String(minutes)}>
                    {minutes === 0 ? t("Never") : t("After {minutes} min", { minutes: String(minutes) })}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          </div>
        </div>
      )}
    </div>
  )
}
