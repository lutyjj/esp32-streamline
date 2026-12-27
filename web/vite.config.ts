import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import tailwindcss from '@tailwindcss/vite';
import { msw } from 'msw/vite';
import { type EnvironmentOptions, loadEnv, type ProxyOptions } from 'vite';
import { viteSingleFile } from 'vite-plugin-singlefile';
import { defineConfig, type Plugin } from 'vitest/config';

// Vite never inlines `<link rel="icon">`, so each self-contained page carries the
// icon as a data URL.
const icon = readFileSync(resolve(import.meta.dirname, 'src/icon.svg'), 'utf8');
const inlineIcon: Plugin = {
  name: 'inline-icon',
  transformIndexHtml: () => [
    {
      tag: 'link',
      attrs: { rel: 'icon', href: `data:image/svg+xml,${encodeURIComponent(icon)}` },
      injectTo: 'head',
    },
  ],
};

/**
 * Where the dev and preview servers send the API: to a bridge when there is one, since MSW answers
 * the device page's requests in the browser then, and else to a device, which has
 * this address in its setup network.
 */
function proxy({
  STREAMLINE_BRIDGE: bridge,
  STREAMLINE_DEVICE: device,
}: Record<string, string | undefined>): Record<string, ProxyOptions> {
  if (!bridge) return { '/api': { target: `http://${device || '192.168.71.1'}` } };
  const target = `http://${bridge}`;
  return {
    ...Object.fromEntries(
      ['/api', '/status', '/health', '/streamline.wav'].map((path) => [path, { target }]),
    ),
    // The bridge's own page behind a path prefix, which the proxy strips as
    // Home Assistant's ingress does (tests/e2e/bridge.spec.ts).
    '/ingress/': { target, rewrite: (path) => path.slice('/ingress'.length) },
  };
}

// Tests compile every dependency from its module build, so each one that
// imports React meets preact/compat, as the browser bundle has it. Base UI's
// store shim ships only as CommonJS, which Node would load past the aliases.
const testResolution = {
  alias: [
    {
      find: /^@testing-library\/react$/,
      replacement: '@testing-library/react/dist/@testing-library/react.esm.js',
    },
    {
      find: /^use-sync-external-store\/shim(\/with-selector)?(\/index)?(\.js)?$/,
      replacement: resolve(import.meta.dirname, 'tests/use-sync-external-store.ts'),
    },
  ],
  conditions: ['module', 'browser', 'development', 'import'],
  noExternal: true as const,
};

/** A page that builds into one self-contained file. */
const page = (input: string, emptyOutDir = false): EnvironmentOptions => ({
  consumer: 'client',
  build: { emptyOutDir, rolldownOptions: { input } },
});

export default defineConfig(({ mode }) => ({
  // Outside node_modules, which a Nix build cannot write to.
  cacheDir: '.vite',
  plugins: [tailwindcss(), viteSingleFile(), msw(), inlineIcon],
  // React is Preact, which linen runs on through preact/compat. linen's Motion resolves
  // to its stand-in, so only the animations its stylesheet runs remain.
  resolve: {
    ...(mode === 'test' ? testResolution : {}),
    alias: [
      { find: 'react', replacement: 'preact/compat' },
      { find: 'react-dom', replacement: 'preact/compat' },
      { find: /^motion(\/react)?$/, replacement: 'linen/still' },
      ...(mode === 'test' ? testResolution.alias : []),
    ],
  },
  // The root .env names the device (.env.example).
  server: { proxy: proxy(loadEnv(mode, resolve(import.meta.dirname, '..'), 'STREAMLINE_')) },
  // One environment per page: vite-plugin-singlefile inlines a build with a single input.
  builder: {},
  build: {
    // The dependencies' "use client" directives mean nothing in one bundle.
    rolldownOptions: { checks: { moduleLevelDirective: false } },
  },
  environments: {
    // They build in this order into one directory, which the first one empties.
    client: page('index.html', true),
    bridge: page('bridge.html'),
    flasher: page('flasher.html'),
  },
  test: {
    environment: 'happy-dom',
    pool: 'threads',
    setupFiles: ['tests/setup.ts'],
    // Playwright owns tests/e2e; vitest must not collect its specs.
    exclude: ['tests/e2e/**', 'node_modules/**'],
  },
}));
