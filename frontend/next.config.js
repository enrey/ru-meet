const path = require('path');
const tiptapPmResolveBase = path.dirname(require.resolve('@tiptap/pm/model'));
const resolveFromTiptapPm = (pkg) =>
  require.resolve(pkg, { paths: [tiptapPmResolveBase] });

const prosemirrorPackages = [
  'prosemirror-model',
  'prosemirror-state',
  'prosemirror-view',
  'prosemirror-transform',
  'prosemirror-tables',
  'prosemirror-schema-list',
  'prosemirror-keymap',
  'prosemirror-commands',
  'prosemirror-history',
  'prosemirror-inputrules',
  'prosemirror-gapcursor',
  'prosemirror-dropcursor',
];

const singleInstanceAliases = {
  '@blocknote/core': require.resolve('@blocknote/core'),
  '@blocknote/react': require.resolve('@blocknote/react'),
  '@blocknote/shadcn': require.resolve('@blocknote/shadcn'),
  ...Object.fromEntries(
    prosemirrorPackages.map((pkg) => [pkg, resolveFromTiptapPm(pkg)])
  ),
};

/** @type {import('next').NextConfig} */
const nextConfig = {
  reactStrictMode: false,
  output: 'export',
  images: {
    unoptimized: true,
  },
  basePath: '',
  assetPrefix: '/',

  turbopack: {},

  webpack: (config, { isServer }) => {
    if (!isServer) {
      config.resolve.fallback = {
        ...config.resolve.fallback,
        fs: false,
        path: false,
        os: false,
      };

      config.resolve.alias = {
        ...config.resolve.alias,
        '@blocknote/core$': singleInstanceAliases['@blocknote/core'],
        '@blocknote/react$': singleInstanceAliases['@blocknote/react'],
        '@blocknote/shadcn$': singleInstanceAliases['@blocknote/shadcn'],
        ...Object.fromEntries(
          prosemirrorPackages.map((pkg) => [pkg, singleInstanceAliases[pkg]])
        ),
      };
    }
    return config;
  },
}

module.exports = nextConfig
