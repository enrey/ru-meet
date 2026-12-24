/**
 * Ru-Meet Studio palette for both themes.
 *
 * Components use raw palette classes (`bg-white`, `text-gray-600`,
 * `bg-indigo-50`, ...) rather than semantic tokens, so the look lives here:
 * every neutral family becomes one warm-paper/graphite scale, `indigo` (the
 * only accent family) becomes the acid-lime accent, and each color is a CSS
 * variable whose `.dark` value is chosen per role. Background, text and border
 * get separate variables because one shade plays different parts:
 * `text-gray-900` must turn light while `bg-gray-900` must stay dark under its
 * `text-white`, and `text-indigo-700` must stay readable while
 * `bg-indigo-600` is the bright accent fill.
 */
const colors = require('tailwindcss/colors');

const SHADES = ['50', '100', '200', '300', '400', '500', '600', '700', '800', '900', '950'];
const NEUTRALS = ['gray', 'slate', 'zinc', 'neutral', 'stone'];
const HUES = [
  'red', 'orange', 'amber', 'yellow', 'lime', 'green', 'emerald', 'teal', 'cyan',
  'sky', 'blue', 'violet', 'purple', 'fuchsia', 'pink', 'rose',
];

/** Text on accent fills: ink on lime in light, lime on graphite in dark. */
const ON_ACCENT = { light: '#0D0E10', dark: '#B8FF3C' };

const NEUTRAL = {
  light: {
    bg: { white: '#FFFFFF', 50: '#F6F5F0', 100: '#EDECE6', 200: '#E3E2DB', 300: '#D0CFC8', 400: '#9C9DA1', 500: '#74767C', 600: '#55585E', 700: '#3D4045', 800: '#26292E', 900: '#16181B', 950: '#0D0E10' },
    text: { 50: '#F6F5F0', 100: '#EDECE6', 200: '#E3E2DB', 300: '#C8C7C0', 400: '#909196', 500: '#6E7076', 600: '#52555C', 700: '#3D4045', 800: '#26292E', 900: '#0D0E10', 950: '#0D0E10' },
    border: { white: '#FFFFFF', 50: '#F1F0EA', 100: '#E9E8E1', 200: '#DEDDD6', 300: '#CBCAC3', 400: '#A9A9A6', 500: '#74767C', 600: '#55585E', 700: '#3D4045', 800: '#26292E', 900: '#16181B', 950: '#0D0E10' },
  },
  dark: {
    bg: { white: '#141619', 50: '#0D0E10', 100: '#1B1E22', 200: '#23272C', 300: '#2E3238', 400: '#6E7178', 500: '#6E7178', 600: '#9A9CA2', 700: '#3A3E45', 800: '#2E3238', 900: '#2E3238', 950: '#23272C' },
    text: { 50: '#0D0E10', 100: '#141619', 200: '#23272C', 300: '#3A3E45', 400: '#74767C', 500: '#8C8D91', 600: '#9A9CA2', 700: '#C9C8C1', 800: '#E3E2DB', 900: '#F2F0E8', 950: '#F6F5F0' },
    border: { white: '#141619', 50: '#1B1E22', 100: '#202328', 200: '#282B30', 300: '#34383E', 400: '#4A4E55', 500: '#6E7178', 600: '#8C8D91', 700: '#9A9CA2', 800: '#C9C8C1', 900: '#E3E2DB', 950: '#F2F0E8' },
  },
};

const ACCENT = {
  light: {
    bg: { 50: '#F3FBE2', 100: '#E8F8C6', 200: '#D6F29A', 300: '#C4EC6C', 400: '#ADE442', 500: '#9BD62A', 600: '#B8FF3C', 700: '#A7EF2A', 800: '#8FD41C', 900: '#243800', 950: '#1A2900' },
    text: { 50: '#F3FBE2', 100: '#E8F8C6', 200: '#D6F29A', 300: '#9BC24A', 400: '#6E9A1E', 500: '#557F0C', 600: '#456B00', 700: '#3A5A00', 800: '#2E4700', 900: '#243800', 950: '#1A2900' },
    border: { 50: '#EEF8DA', 100: '#E3F4C0', 200: '#CDEB8E', 300: '#B3DD5C', 400: '#8FC23A', 500: '#0D0E10', 600: '#0D0E10', 700: '#0D0E10', 800: '#0D0E10', 900: '#0D0E10', 950: '#0D0E10' },
  },
  dark: {
    bg: { 50: '#182109', 100: '#1E2A0A', 200: '#2A3B0E', 300: '#3D5514', 400: '#7FB82A', 500: '#A5EB2B', 600: '#1B1E22', 700: '#23272C', 800: '#2E3238', 900: '#1E2A0A', 950: '#141C06' },
    text: { 50: '#141C06', 100: '#1E2A0A', 200: '#2A3B0E', 300: '#D5FF90', 400: '#B8FF3C', 500: '#B8FF3C', 600: '#B8FF3C', 700: '#C8FF66', 800: '#D5FF90', 900: '#E6FFC0', 950: '#F3FFE0' },
    border: { 50: '#1E2A0A', 100: '#26360C', 200: '#33480F', 300: '#4A6618', 400: '#7FB82A', 500: '#B8FF3C', 600: '#B8FF3C', 700: '#B8FF3C', 800: '#C8FF66', 900: '#D5FF90', 950: '#E6FFC0' },
  },
};

function rgb(hex) {
  const n = parseInt(hex.slice(1), 16);
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
}

/** `weight` of `a` over `b`, as space-separated channels for `<alpha-value>`. */
function mix(a, b, weight) {
  const [ra, ga, ba] = rgb(a);
  const [rb, gb, bb] = rgb(b);
  const c = (x, y) => Math.round(x * weight + y * (1 - weight));
  return `${c(ra, rb)} ${c(ga, gb)} ${c(ba, bb)}`;
}

const channels = (hex) => rgb(hex).join(' ');

const SURFACE = NEUTRAL.dark.bg.white;
const HUE_DARK = {
  bg: { 50: 0.12, 100: 0.2, 200: 0.3 },
  border: { 50: 0.2, 100: 0.25, 200: 0.3, 300: 0.45 },
  text: { 600: '400', 700: '300', 800: '200', 900: '100', 950: '50' },
};

function build() {
  const light = {};
  const dark = {};
  const roles = { bg: {}, text: {}, border: {} };

  const define = (role, family, shade, lightValue, darkValue) => {
    const name = `--p-${role}-${family}-${shade}`;
    light[name] = lightValue;
    dark[name] = darkValue;
    roles[role][family] ??= {};
    roles[role][family][shade] = `rgb(var(${name}) / <alpha-value>)`;
  };

  for (const role of ['bg', 'text', 'border']) {
    for (const family of NEUTRALS) {
      for (const shade of SHADES) {
        define(role, family, shade, channels(NEUTRAL.light[role][shade]), channels(NEUTRAL.dark[role][shade]));
      }
    }
    for (const shade of SHADES) {
      define(role, 'indigo', shade, channels(ACCENT.light[role][shade]), channels(ACCENT.dark[role][shade]));
    }
    for (const family of HUES) {
      for (const [shade, spec] of Object.entries(HUE_DARK[role])) {
        const value = typeof spec === 'number'
          ? mix(colors[family]['500'], SURFACE, spec)
          : channels(colors[family][spec]);
        define(role, family, shade, channels(colors[family][shade]), value);
      }
    }
  }

  for (const role of ['bg', 'border']) {
    const name = `--p-${role}-white`;
    light[name] = channels(NEUTRAL.light[role].white);
    dark[name] = channels(NEUTRAL.dark[role].white);
    roles[role].white = `rgb(var(${name}) / <alpha-value>)`;
  }
  dark['--p-text-black'] = '255 255 255';
  light['--p-text-black'] = '0 0 0';
  roles.text.black = 'rgb(var(--p-text-black) / <alpha-value>)';
  light['--p-text-on-accent'] = channels(ON_ACCENT.light);
  dark['--p-text-on-accent'] = channels(ON_ACCENT.dark);
  roles.text['on-accent'] = 'rgb(var(--p-text-on-accent) / <alpha-value>)';

  return { light, dark, roles };
}

const { light, dark, roles } = build();

module.exports = {
  /** Spread into `theme.extend`. */
  themeExtend: {
    backgroundColor: roles.bg,
    gradientColorStops: roles.bg,
    textColor: roles.text,
    placeholderColor: roles.text,
    borderColor: roles.border,
    divideColor: roles.border,
    ringColor: roles.border,
    ringOffsetColor: roles.border,
    outlineColor: roles.border,
    accentColor: roles.bg,
  },
  /** Plugin that declares the variables. */
  plugin: ({ addBase }) => addBase({ ':root': light, '.dark': dark }),
};
