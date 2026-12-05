"use client"

import { convertFileSrc, invoke } from "@tauri-apps/api/core"
import { Loader2, Pause, Play, Plus, Trash2 } from "lucide-react"
import { useCallback, useEffect, useRef, useState } from "react"
import { toast } from "sonner"
import { Button } from "./ui/button"
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "./ui/select"
import { translate, useI18n } from "@/lib/i18n"

interface TtsVoice {
  id: string
  /** Empty for the bundled voice. */
  name: string
  builtIn: boolean
  path: string
  duration: number
}

/** The stored speech settings, sent back whole when the voice changes. */
interface TtsSettings {
  enabled: boolean
  model: string
  unloadAfterMinutes: number
  voice: string
}

export const DEFAULT_TTS_VOICE = "default"

/**
 * Which voice the speech model clones: the bundled one or recordings the user
 * adds. `onChange` reports the voice in use after every change.
 */
export function TtsVoicePicker({ id, onChange }: { id: string; onChange?: (voice: string) => void }) {
  const { t } = useI18n()
  const [settings, setSettings] = useState<TtsSettings | null>(null)
  const [voices, setVoices] = useState<TtsVoice[]>([])
  const [busy, setBusy] = useState(false)
  const [previewing, setPreviewing] = useState<string | null>(null)
  const preview = useRef<HTMLAudioElement | null>(null)

  const refresh = useCallback(async () => {
    try {
      const [status, list] = await Promise.all([
        invoke<TtsSettings>("tts_get_status"),
        invoke<TtsVoice[]>("tts_list_voices"),
      ])
      setSettings({ enabled: status.enabled, model: status.model, unloadAfterMinutes: status.unloadAfterMinutes, voice: status.voice })
      setVoices(list)
    } catch (error) {
      console.error("Could not read the voices:", error)
    }
  }, [])

  useEffect(() => {
    void refresh()
    return () => preview.current?.pause()
  }, [refresh])

  const select = useCallback(async (voice: string) => {
    if (!settings) return
    const next = { ...settings, voice }
    try {
      await invoke("tts_set_settings", { settings: next })
      setSettings(next)
      onChange?.(voice)
    } catch (error) {
      console.error("Could not save the voice:", error)
      toast.error(translate("Could not save the speech settings"))
    }
  }, [settings, onChange])

  function togglePreview(voice: TtsVoice) {
    preview.current?.pause()
    if (previewing === voice.id) {
      setPreviewing(null)
      return
    }
    const audio = new Audio(`${convertFileSrc(voice.path)}?v=${voice.duration}`)
    audio.onended = () => setPreviewing(null)
    preview.current = audio
    setPreviewing(voice.id)
    void audio.play().catch(() => setPreviewing(null))
  }

  async function addVoices() {
    setBusy(true)
    try {
      const added = await invoke<string[]>("tts_add_voices")
      await refresh()
      if (added.length) {
        await select(added[added.length - 1])
        toast.success(added.length === 1
          ? translate("Voice added")
          : translate("Voices added: {count}", { count: String(added.length) }))
      }
    } catch (error) {
      toast.error(translate("Could not add the voice"), { description: String(error) })
    } finally {
      setBusy(false)
    }
  }

  async function removeVoice(voice: TtsVoice) {
    setBusy(true)
    try {
      if (previewing === voice.id) {
        preview.current?.pause()
        setPreviewing(null)
      }
      await invoke("tts_remove_voice", { id: voice.id })
      if (settings?.voice === voice.id) await select(DEFAULT_TTS_VOICE)
      await refresh()
    } catch (error) {
      toast.error(translate("Could not remove the voice"), { description: translate(String(error)) })
    } finally {
      setBusy(false)
    }
  }

  if (!settings) return null
  const current = voices.find((voice) => voice.id === settings.voice) ?? voices.find((voice) => voice.builtIn)

  return (
    <div className="space-y-2">
      <div className="flex gap-2">
        <div className="min-w-0 flex-1">
          <Select value={current?.id ?? DEFAULT_TTS_VOICE} disabled={busy} onValueChange={(voice) => void select(voice)}>
            <SelectTrigger id={id}>
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {voices.map((voice) => (
                <SelectItem key={voice.id} value={voice.id}>{voice.builtIn ? t("Standard voice") : voice.name}</SelectItem>
              ))}
            </SelectContent>
          </Select>
        </div>
        <Button type="button" variant="outline" disabled={busy} onClick={() => void addVoices()}>
          {busy ? <Loader2 aria-hidden="true" className="motion-safe:animate-spin" /> : <Plus aria-hidden="true" />}
          {t("Add voices…")}
        </Button>
      </div>
      {current && (
        <div className="flex items-center justify-between gap-2">
          <Button type="button" variant="ghost" size="sm" className="h-7 px-2 text-slate-700" onClick={() => togglePreview(current)}>
            {previewing === current.id ? <Pause aria-hidden="true" /> : <Play aria-hidden="true" />}
            {t(previewing === current.id ? "Stop" : "Listen")}
            <span className="tabular-nums text-slate-500">{t("{seconds} s", { seconds: current.duration.toFixed(1) })}</span>
          </Button>
          {!current.builtIn && (
            <Button
              type="button"
              variant="ghost"
              size="sm"
              className="h-7 px-2 text-slate-500 hover:text-red-700"
              disabled={busy}
              onClick={() => void removeVoice(current)}
            >
              <Trash2 aria-hidden="true" />
              {t("Remove the voice")}
            </Button>
          )}
        </div>
      )}
    </div>
  )
}
