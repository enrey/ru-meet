export interface GigaAMModelInfo {
  name: string;
  sizeMb: number;
  description: string;
  languages: string;
}

export const GIGAAM_V3 = 'gigaam-v3-e2e-ctc';
export const GIGAAM_DEV = 'gigaam-dev-q8';

const MODELS: Record<string, GigaAMModelInfo> = {
  [GIGAAM_V3]: {
    name: 'GigaAM v3',
    sizeMb: 186,
    description: 'Fast and accurate Russian speech recognition',
    languages: 'GigaAM v3 recognizes Russian speech only.',
  },
  [GIGAAM_DEV]: {
    name: 'GigaAM v4 Dev',
    sizeMb: 243,
    description: 'Russian speech with English IT terms written in Latin letters',
    languages: 'GigaAM v4 Dev recognizes Russian and English speech.',
  },
};

export function gigaamModel(name: string | undefined): GigaAMModelInfo {
  return MODELS[name ?? GIGAAM_V3] ?? MODELS[GIGAAM_V3];
}
