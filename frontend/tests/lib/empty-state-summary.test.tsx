import { afterAll, describe, expect, mock, test } from 'bun:test';
import { renderToStaticMarkup } from 'react-dom/server';
import { translate } from '../../src/lib/i18n';

const originalConfig = { ...await import('../../src/contexts/ConfigContext') };
mock.module('../../src/contexts/ConfigContext', () => ({
  ...originalConfig,
  useConfig: () => ({ isAutoSummary: false, toggleIsAutoSummary: () => {} }),
}));
const { EmptyStateSummary } = await import('../../src/components/EmptyStateSummary');
afterAll(() => mock.module('../../src/contexts/ConfigContext', () => originalConfig));

describe('empty summary state', () => {
  test('renders a persistent retryable error', () => {
    const html = renderToStaticMarkup(
      <EmptyStateSummary
        error="Summary request failed"
        hasModel
        onGenerate={() => {}}
      />,
    );

    expect(html).toContain('role="alert"');
    expect(html).toContain('Summary request failed');
    expect(html).toContain(translate('Retry summary'));
  });
});
