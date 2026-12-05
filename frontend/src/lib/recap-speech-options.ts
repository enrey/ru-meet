import { useEffect, useState } from 'react';

/** How recap blocks are turned into speech; sent with every synthesis and cache lookup. */
export interface RecapSpeechOptions {
  /** Stress marks by RUAccent, for Qwen3-TTS RU-Stress. */
  stress: boolean;
  /** «ё» put back by RUAccent's dictionary, for every model. */
  yo: boolean;
  /** Numbers, dates, money and units read as words in their case. */
  normalizeText: boolean;
  /** Silence trimmed and every sentence brought to one loudness. */
  evenLoudness: boolean;
}

const STORAGE_KEY = 'recap-speech-options';
const CHANGE_EVENT = 'recap-speech-options-change';

// Off by default, so audio already voiced keeps playing from its cache; «ё» is
// on, since a missed «ё» is simply misread by every model.
const DEFAULT_OPTIONS: RecapSpeechOptions = { stress: false, yo: true, normalizeText: false, evenLoudness: false };

export function getRecapSpeechOptions(): RecapSpeechOptions {
  if (typeof window === 'undefined') return DEFAULT_OPTIONS;
  try {
    const saved = JSON.parse(window.localStorage.getItem(STORAGE_KEY) ?? 'null') as Partial<RecapSpeechOptions> | null;
    return {
      stress: saved?.stress === true,
      yo: saved?.yo !== false,
      normalizeText: saved?.normalizeText === true,
      evenLoudness: saved?.evenLoudness === true,
    };
  } catch {
    return DEFAULT_OPTIONS;
  }
}

export function setRecapSpeechOptions(options: RecapSpeechOptions) {
  try {
    window.localStorage.setItem(STORAGE_KEY, JSON.stringify(options));
  } catch {
    // Storage unavailable: the choice lasts until the page reloads.
  }
  window.dispatchEvent(new CustomEvent(CHANGE_EVENT));
}

/** The saved options, kept current when they change anywhere in the app. */
export function useRecapSpeechOptions(): [RecapSpeechOptions, (options: RecapSpeechOptions) => void] {
  const [options, setOptions] = useState<RecapSpeechOptions>(getRecapSpeechOptions);
  useEffect(() => {
    const read = () => setOptions(getRecapSpeechOptions());
    read();
    window.addEventListener(CHANGE_EVENT, read);
    window.addEventListener('storage', read);
    return () => {
      window.removeEventListener(CHANGE_EVENT, read);
      window.removeEventListener('storage', read);
    };
  }, []);
  return [options, setRecapSpeechOptions];
}
